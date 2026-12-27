//! Numerical generation of Xplanet’s binary and RGBA Rayleigh lookup tables.
use super::{Family, Tables, invalid};
use crate::{
    output_file::write_atomically,
    math::{Rounding, multiply_add},
    parallel,
};
use std::{
    cmp::Ordering,
    f64::consts::{FRAC_PI_2, PI},
    io::{self, BufWriter, Write},
    path::Path,
};
#[cfg(feature = "png-codec")]
#[path = "atmosphere_generation_command.rs"]
mod command;
#[cfg(feature = "png-codec")]
pub use command::run_generation_command;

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
        // Original Apple clang contracts b*b - 4*c as b*b + the
        // separately computed -4*c, not the other product. This is observable
        // in disk path lengths at intermediate emission angles.
        ((self.madd(b, b, -4. * c)).sqrt() - b) / 2.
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
    fn disk_reaches(&self, inc: f64, ems: f64, phase: f64) -> bool {
        !(Self::shadow_offset(inc) * self.p.radius > self.top
            || phase > ems + inc + 2. * RAD
            || phase < (ems - inc).abs() - 2. * RAD)
    }
    fn disk(&self, inc: f64, ems: f64, cross: f64) -> io::Result<f64> {
        let min = Self::shadow_offset(inc) * self.p.radius;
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
        Ok(sum)
    }
    fn limb_reaches(&self, inc: f64, phase: f64) -> bool {
        !(phase > FRAC_PI_2 + inc + 2. * RAD
            || phase < (FRAC_PI_2 - inc).abs() - 2. * RAD
            || self.top < Self::shadow_offset(inc) * self.p.radius)
    }
    /// The phase matters only through its order relative to a right angle.
    fn limb(&self, inc: f64, at: f64, side: Ordering, cross: f64) -> io::Result<f64> {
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
                    side == Ordering::Less
                } else {
                    side == Ordering::Greater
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
        Ok(sum)
    }
}
const PHASES: usize = 181;
// The shipped Earth recipe requires ~3.311 billion eligible quadrature steps.
// Factor the exact angle/phase skips and path lengths rather than charging
// every row the maximum tangent path. This calibrated ceiling includes the
// stock recipe, still bounds hostile input, and is not an unlimited override.
const WORK_LIMIT: u64 = 3_500_000_000;
const COEFFICIENT_BYTES_LIMIT: u64 = 256 * 1024 * 1024;
const TABLE_BYTES_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "png-codec", derive(serde::Serialize))]
struct GenerationPlan {
    tables: u64,
    coefficients: u64,
    decoded_bytes: u64,
    encoded_table_bytes_upper_bound: u64,
    integration_steps: u64,
}

impl Tables {
    fn integration(&self, rounding: Rounding) -> io::Result<Integration> {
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
        if !s.scale.is_finite()
            || s.scale <= 0.
            || !top.is_finite()
            || top <= 0.
            || self.tangent[0] < 0.
            || !s.p.radius.is_finite()
            || !(0.0..=1400.0).contains(&(s.p.radius / s.scale))
            || self.incidence.iter().any(|x| !(0.0..=PI).contains(x))
            || self.emission.iter().any(|x| !(0.0..=FRAC_PI_2).contains(x))
        {
            return Err(invalid(
                "atmosphere dimensions are outside the supported integration range",
            ));
        }
        Ok(s)
    }

    fn generation_plan(&self, rounding: Rounding) -> io::Result<GenerationPlan> {
        let s = self.integration(rounding)?;
        let width = self.incidence.len() as u64;
        let phases: Vec<_> = (0..PHASES).map(|p| p as f64 * RAD).collect();
        let phase_count = |low: f64, high: f64| {
            (phases.partition_point(|p| *p <= high) - phases.partition_point(|p| *p < low)) as u64
        };
        let disk_steps: Vec<_> = self
            .emission
            .iter()
            .map(|&ems| {
                let dist = s.slant_length(ems, s.top / s.p.radius) * s.p.radius;
                Ok(u64::try_from((s.count(dist)? - 1).max(0)).unwrap())
            })
            .collect::<io::Result<_>>()?;
        let limb_steps = self.tangent.iter().try_fold(0u64, |sum, &at| {
            let r = s.p.radius + at;
            let dist = s.slant_length(FRAC_PI_2, (s.top - at) / r) * r;
            Ok::<_, io::Error>(sum + 2 * u64::try_from((s.count(dist)? - 1).max(0)).unwrap())
        })?;
        let mut work = 0u64;
        for &inc in &self.incidence {
            if Integration::shadow_offset(inc) * s.p.radius > s.top {
                continue;
            }
            work += 3
                * limb_steps
                * phase_count(
                    (FRAC_PI_2 - inc).abs() - 2. * RAD,
                    FRAC_PI_2 + inc + 2. * RAD,
                );
            for (&ems, steps) in self.emission.iter().zip(&disk_steps) {
                work += 3 * steps * phase_count((ems - inc).abs() - 2. * RAD, ems + inc + 2. * RAD);
            }
            if work > WORK_LIMIT {
                return Err(invalid(
                    "scattering recipe exceeds the 3.5-billion-step work limit",
                ));
            }
        }
        let mut coefficients = 0;
        let mut bytes_bound = 0;
        for (rows, template) in [
            (self.emission.len(), &self.disk),
            (self.tangent.len(), &self.limb),
        ] {
            let rows = rows as u64;
            let values = width * rows * 3;
            let bytes = if template.png {
                // Worst-case uncompressed RGBA scanlines plus a conservative
                // deflate/chunk allowance; actual emitted lengths are checked.
                let scan = (4 * width + 1) * 3 * rows;
                scan + scan / 16 + 64 * 1024
            } else {
                3 * std::mem::size_of::<usize>() as u64 + 8 * values
            };
            if bytes > TABLE_BYTES_LIMIT {
                return Err(invalid("scattering table exceeds 16 MiB"));
            }
            coefficients += values * PHASES as u64;
            bytes_bound += bytes * PHASES as u64;
        }
        if coefficients * 8 > COEFFICIENT_BYTES_LIMIT || bytes_bound > COEFFICIENT_BYTES_LIMIT {
            return Err(invalid("scattering table set exceeds 256 MiB"));
        }
        Ok(GenerationPlan {
            tables: 2 * PHASES as u64,
            coefficients,
            decoded_bytes: coefficients * 8,
            encoded_table_bytes_upper_bound: bytes_bound,
            integration_steps: work,
        })
    }

    /// Generate the lookup tables in the designated directory, never changing the recipe.
    pub fn generate(&self, output: &Path, rounding: Rounding) -> io::Result<()> {
        self.generation_plan(rounding)?;
        self.generate_each(rounding, |template, width, height, phase, values| {
            let path = output.join(template.name(phase));
            write_atomically(&path, |file| {
                write_table(file, template, width, height, values)
            })
        })
    }

    fn generate_each(
        &self,
        rounding: Rounding,
        mut emit: impl FnMut(&super::Template, usize, usize, i32, &[f64]) -> io::Result<()>,
    ) -> io::Result<()> {
        let s = self.integration(rounding)?;
        let width = self.incidence.len();
        for (kind, axes, template) in [
            (Family::Limb, &self.tangent, &self.limb),
            (Family::Disk, &self.emission, &self.disk),
        ] {
            let height = axes.len();
            let reaches = |inc, axis, phase| match kind {
                Family::Limb => s.limb_reaches(inc, phase),
                Family::Disk => s.disk_reaches(inc, axis, phase),
            };
            // A path integral depends on the phase at most through its side of
            // a right angle; the phase otherwise selects and scales it. So
            // integrate each path once and share it among all the phases.
            let side_of = |phase: f64| match kind {
                Family::Limb => phase.total_cmp(&FRAC_PI_2),
                Family::Disk => Ordering::Less,
            };
            let sides = [Ordering::Less, Ordering::Equal, Ordering::Greater];
            let mut rows = Vec::with_capacity(3 * 3 * height);
            for side in sides {
                for &lambda in &s.p.wavelengths {
                    rows.extend(axes.iter().map(|&axis| (side, lambda, axis)));
                }
            }
            let paths = parallel::map(&rows, |&(side, lambda, axis)| -> io::Result<Vec<f64>> {
                // The absorption cross section is the same for every phase.
                let (_, cross) = s.scale_for(lambda, 0., kind, 0);
                self.incidence
                    .iter()
                    .map(|&inc| {
                        let used = (0..PHASES).any(|i| {
                            let phase = i as f64 * RAD;
                            side_of(phase) == side && reaches(inc, axis, phase)
                        });
                        match kind {
                            _ if !used => Ok(0.),
                            Family::Limb => s.limb(inc, axis, side, cross),
                            Family::Disk => s.disk(inc, axis, cross),
                        }
                    })
                    .collect()
            })
            .into_iter()
            .collect::<io::Result<Vec<_>>>()?;
            for i in 0..PHASES as i32 {
                let phase = f64::from(i) * RAD;
                let side = sides
                    .iter()
                    .position(|&side| side == side_of(phase))
                    .expect("every order is listed");
                let mut values = Vec::with_capacity(3 * width * height);
                for (channel, &lambda) in s.p.wavelengths.iter().enumerate() {
                    let (scale, _) = s.scale_for(lambda, phase, kind, channel);
                    for (row, &axis) in axes.iter().enumerate() {
                        let paths = &paths[(3 * side + channel) * height + row];
                        for (&inc, path) in self.incidence.iter().zip(paths) {
                            let value = if reaches(inc, axis, phase) {
                                path * scale
                            } else {
                                0.
                            };
                            if !value.is_finite() || value < 0.0 {
                                return Err(invalid(
                                    "scattering generated a nonfinite or negative coefficient",
                                ));
                            }
                            values.push(value);
                        }
                    }
                }
                emit(template, width, height, i, &values)?;
            }
        }
        Ok(())
    }
}

fn write_table(
    file: &mut std::fs::File,
    template: &super::Template,
    width: usize,
    height: usize,
    values: &[f64],
) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    if template.png {
        write_png(&mut writer, width, height, values)?;
    } else {
        for n in [3, width, height] {
            writer.write_all(&n.to_ne_bytes())?;
        }
        for value in values {
            writer.write_all(&value.to_ne_bytes())?;
        }
    }
    writer.flush()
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
