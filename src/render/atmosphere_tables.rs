//! Numerical generation of Xplanet’s binary and RGBA Rayleigh lookup tables.
use super::{Family, Tables, invalid};
use crate::{
    output_file::write_atomically,
    math::{Rounding, multiply_add},
};
use std::{
    f64::consts::{FRAC_PI_2, PI},
    io::{self, BufWriter, Write},
    path::Path,
};
const RAD: f64 = PI / 180.;
const PLANCK_1: f64 = 1.19104e-6;
const PLANCK_2: f64 = 0.0143883;
const TEMP: f64 = 5700.;

#[derive(Clone)]
pub(super) struct Parameters {
    pub(super) wavelengths: [f64; 3],
    pub(super) radius: f64,
    pub(super) density: f64,
    pub(super) refraction: f64,
}

impl Parameters {
    pub(super) fn parse(text: impl Iterator<Item = String>) -> Option<Self> {
        let words = text.collect::<Vec<_>>();
        let scalar = |key: &str| -> Option<f64> {
            words
                .get(words.iter().position(|v| v == key)? + 1)?
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.)
        };
        let i = words.iter().position(|v| v == "WAVELENGTHS")?;
        if words.get(i + 1)?.as_str() != "3" {
            return None;
        }
        let mut wavelengths = [0.; 3];
        for (j, output) in wavelengths.iter_mut().enumerate() {
            let n = words.get(i + 2 + j)?.parse::<f64>().ok()?;
            if !n.is_finite() || n <= 0. {
                return None;
            }
            *output = n * 1e-9;
        }
        Some(Self {
            wavelengths,
            radius: scalar("RADIUS")? * 1000.,
            density: scalar("DENSITY")?,
            refraction: scalar("INDEX_OF_REFRACTION")?,
        })
    }
}

struct Integration {
    p: Parameters,
    top: f64,
    scale: f64,
    round: Rounding,
}
impl Integration {
    fn madd(&self, x: f64, y: f64, z: f64) -> f64 {
        multiply_add(self.round, x, y, z)
    }
    fn chapman(&self, x: f64, chi: f64) -> f64 {
        let y = (x / 2.).sqrt() * chi.cos().abs();
        if chi < FRAC_PI_2 {
            (x * FRAC_PI_2).sqrt() * (y * y).exp() * xplanet_native_math::erfc(y)
        } else {
            let sine = chi.sin();
            let tail = (0.5 * (y * y).exp()) * xplanet_native_math::erfc(y);
            (2.0 * PI * x).sqrt() * self.madd(sine.sqrt(), (x * (1. - sine)).exp(), -tail)
        }
    }
    fn shadow_offset(angle: f64) -> f64 {
        if angle.cos() > 0. {
            0.
        } else {
            1. / angle.sin() - 1.
        }
    }
    fn slant_length(&self, angle: f64, height: f64) -> f64 {
        let b = 2. * angle.cos();
        let c = -height * (height + 2.);
        ((self.madd(-4., c, b * b)).sqrt() - b) / 2.
    }
    fn slant_height(&self, angle: f64, slant: f64) -> f64 {
        let c = -slant * self.madd(2., angle.cos(), slant);
        ((self.madd(-4., c, 4.)).sqrt() - 2.) / 2.
    }
    fn tangent_zenith(angle: f64, height: f64, near: bool) -> f64 {
        let a = (1. / (1. + height)).asin();
        let b = FRAC_PI_2 - angle;
        if near {
            a - b
        } else {
            PI - a - b
        }
    }
    fn count(&self, distance: f64) -> io::Result<i32> {
        let n = (distance / (self.scale / 5.)).ceil();
        if !(0.0..=200000.).contains(&n) {
            return Err(invalid("scattering path exceeds the integration limit"));
        }
        Ok(n as i32)
    }
    fn scale_for(&self, lambda: f64, phase: f64, kind: Family, channel: usize) -> (f64, f64) {
        let radiance =
            |value: f64| PLANCK_1 / (value.powf(5.) * ((PLANCK_2 / (value * TEMP)).exp() - 1.));
        let peak = radiance(510e-9);
        let n = self.madd(self.p.refraction, self.p.refraction, -1.);
        let mut ray = 1. / peak;
        ray *= radiance(lambda);
        ray *= (2. * (PI * n).powf(2.)) / (3. * self.p.density);
        let l4 = lambda.powf(4.);
        let cross = 4. * PI * ray / (self.p.density * l4);
        if kind == Family::Limb && channel == 0 {
            ray *= 0.5 * (1. + (1. - (phase / 2.).cos()));
        }
        (0.75 * (1. + phase.cos() * phase.cos()) * ray / l4, cross)
    }
    fn step(&self, dx: f64, h: f64, inc: f64, view: f64, cross: f64, prior: f64) -> f64 {
        let dens = (-h / self.scale).exp();
        let tau_scale = self.p.density * dens * self.scale * cross;
        let ray = (h + self.p.radius) / self.scale;
        let tau_sun = self.chapman(ray, inc);
        let tau_view = self.chapman(ray, view);
        self.madd(dx * dens, (-(tau_sun + tau_view) * tau_scale).exp(), prior)
    }
    fn disk(&self, inc: f64, ems: f64, phase: f64, scale: f64, cross: f64) -> io::Result<f64> {
        let min = Self::shadow_offset(inc) * self.p.radius;
        if min > self.top || phase > ems + inc + 2. * RAD || phase < (ems - inc).abs() - 2. * RAD {
            return Ok(0.);
        }
        let dist = self.slant_length(ems, self.top / self.p.radius) * self.p.radius;
        let n = self.count(dist)?;
        let dx = dist / f64::from(n - 1);
        let mut sum = 0.;
        for i in 0..n - 1 {
            let x = (f64::from(i) + 0.5) * dx;
            let h = self.slant_height(ems, x / self.p.radius);
            let inc = (inc.sin() / (1. + h)).asin();
            let ems = (ems.sin() / (1. + h)).asin();
            let height = h * self.p.radius;
            if height >= min {
                sum = self.step(dx, height, inc, ems, cross, sum);
            }
        }
        Ok(sum * scale)
    }
    fn limb(&self, inc: f64, at: f64, phase: f64, scale: f64, cross: f64) -> io::Result<f64> {
        if phase > FRAC_PI_2 + inc + 2. * RAD
            || phase < (FRAC_PI_2 - inc).abs() - 2. * RAD
            || self.top < Self::shadow_offset(inc) * self.p.radius
        {
            return Ok(0.);
        }
        let r = self.p.radius + at;
        let dist = self.slant_length(FRAC_PI_2, (self.top - at) / r) * r;
        let n = self.count(dist)?;
        let dx = dist / f64::from(n - 1);
        let mut sum = 0.;
        let sample = |i: i32, near: bool, sum: f64| {
            let x = (f64::from(i) + 0.5) * dx;
            let h = self.slant_height(FRAC_PI_2, x / r);
            let sun = Self::tangent_zenith(
                inc,
                h,
                if near {
                    phase < FRAC_PI_2
                } else {
                    phase > FRAC_PI_2
                },
            );
            let view = Self::tangent_zenith(FRAC_PI_2, h, near);
            let height = h * r + at;
            if height < Self::shadow_offset(sun) * self.p.radius {
                return sum;
            }
            self.step(dx, height, sun, view, cross, sum)
        };
        for i in (0..n - 1).rev() {
            sum = sample(i, false, sum);
        }
        for i in 0..n - 1 {
            sum = sample(i, true, sum);
        }
        Ok(sum * scale)
    }
}
impl Tables {
    /// Generate the lookup tables in the designated directory, never changing the recipe.
    pub fn generate(&self, output: &Path, rounding: Rounding) -> io::Result<()> {
        let p = self
            .parameters
            .clone()
            .ok_or_else(|| invalid("scattering recipe has no generation parameters"))?;
        let top = *self
            .tangent
            .last()
            .ok_or_else(|| invalid("missing tangent heights"))?;
        let s = Integration {
            p,
            top,
            scale: self.scale_height,
            round: rounding,
        };
        if s.scale <= 0. || top <= 0. || self.tangent[0] < 0. || s.p.radius / s.scale > 1400. {
            return Err(invalid(
                "atmosphere dimensions are outside the supported integration range",
            ));
        }
        let step_count = s.count(s.slant_length(FRAC_PI_2, top / s.p.radius) * s.p.radius)?;
        let width = self.incidence.len();
        if (step_count as u128)
            * 3
            * 181
            * (width as u128)
            * ((2 * self.tangent.len() + self.emission.len()) as u128)
            > 1_500_000_000
        {
            return Err(invalid("scattering recipe exceeds the work limit"));
        }
        for (kind, axes, template) in [
            (Family::Limb, &self.tangent, &self.limb),
            (Family::Disk, &self.emission, &self.disk),
        ] {
            let height = axes.len();
            for i in 0..181 {
                let phase = f64::from(i) * RAD;
                let mut values = Vec::with_capacity(3 * width * height);
                for (channel, &lambda) in s.p.wavelengths.iter().enumerate() {
                    let (scale, cross) = s.scale_for(lambda, phase, kind, channel);
                    for &axis in axes {
                        for &inc in &self.incidence {
                            let value = match kind {
                                Family::Limb => s.limb(inc, axis, phase, scale, cross)?,
                                Family::Disk => s.disk(inc, axis, phase, scale, cross)?,
                            };
                            values.push(value);
                        }
                    }
                }
                let path = output.join(template.name(i));
                write_atomically(&path, |file| {
                    let mut writer = BufWriter::new(file);
                    if template.png {
                        write_png(&mut writer, width, height, &values)
                    } else {
                        for n in [3, width, height] {
                            writer.write_all(&n.to_ne_bytes())?;
                        }
                        for value in values {
                            writer.write_all(&value.to_ne_bytes())?;
                        }
                        writer.flush()
                    }
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(feature = "png-codec")]
fn write_png(writer: impl Write, w: usize, h: usize, values: &[f64]) -> io::Result<()> {
    let data = values
        .iter()
        .flat_map(|v| {
            let [a, r, g, b] = ((v * f64::from(u32::MAX)) as u32).to_be_bytes();
            [r, g, b, a]
        })
        .collect();
    let image = crate::annotation::RgbaImage::from_rgba(w as u32, (3 * h) as u32, data)
        .ok_or_else(|| invalid("scattering image is too large"))?;
    crate::png_codec::write_rgba8(writer, &image)
}

#[cfg(not(feature = "png-codec"))]
fn write_png(_writer: impl Write, _w: usize, _h: usize, _values: &[f64]) -> io::Result<()> {
    Err(invalid(
        "PNG scattering tables require the png-codec feature",
    ))
}
