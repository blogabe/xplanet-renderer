//! Bright Star Catalogue parsing and legacy perspective background.

use xplanet_native_math::LegacyFma;

use std::collections::HashMap;
use std::f64::consts::PI;
use std::io::{self, BufRead};

use crate::{math::Rounding, view::View};

/// A star record from the legacy Declination / Right Ascension / Magnitude list.
#[derive(Clone, Copy, Debug)]
pub struct Star {
    /// Declination in degrees.
    pub declination: f64,
    /// Right ascension in hours.
    pub ascension: f64,
    /// Visual magnitude.
    pub magnitude: f64,
}

/// Reads the first three columns of the legacy catalog.
/// Extra columns and comments are not needed to draw the sky.
pub fn read_catalog(reader: impl BufRead) -> io::Result<Vec<Star>> {
    let mut stars = Vec::new();
    for line in reader.lines().take(100_000) {
        let line = line?;
        let mut fields = line.split_whitespace().map(str::parse::<f64>);
        if let (Some(Ok(declination)), Some(Ok(ascension)), Some(Ok(magnitude))) =
            (fields.next(), fields.next(), fields.next())
        {
            if declination.is_finite() && ascension.is_finite() && magnitude.is_finite() {
                stars.push(Star {
                    declination,
                    ascension,
                    magnitude,
                });
            }
        }
    }
    Ok(stars)
}

/// Exposure controls for the perspective star catalogue.
#[derive(Clone, Copy)]
pub struct Exposure {
    /// A magnitude that yields one output intensity unit at full weight.
    pub base_magnitude: f64,
    /// Logarithmic brightness change per magnitude.
    pub log_step: f64,
}
impl Default for Exposure {
    fn default() -> Self {
        Self {
            base_magnitude: 10.,
            log_step: 0.4,
        }
    }
}

pub(crate) fn background(
    stars: &[Star],
    width: u32,
    height: u32,
    center: [f64; 2],
    view: View,
    rounding: Rounding,
    exposure: Exposure,
) -> HashMap<usize, u8> {
    const RAD: f64 = PI / 180.0;
    let area = width as usize * height as usize;
    let stride = width as usize;
    let mut intensity: HashMap<usize, f64> = HashMap::new();
    for star in stars {
        let (sdec, cdec) = sine_cosine(star.declination * RAD);
        let (sra, cra) = sine_cosine((star.ascension * RAD) * 15.0);
        let point = [(1e6 * cdec) * cra, (1e6 * cdec) * sra, 1e6 * sdec];
        let Some([x, y, z]) = view.to_pixel(point) else {
            continue;
        };
        let (x, y) = (x + center[0], y + center[1]);
        if z < 0.0
            || !(0.0..f64::from(width)).contains(&x)
            || !(0.0..f64::from(height)).contains(&y)
        {
            continue;
        }
        let base = y.floor() as usize * stride + x.floor() as usize;
        let offsets = [base, base + 1, base + stride, base + stride + 1];
        let t = x - x.floor();
        let u = 1.0 - (y - y.floor());
        let tr = t * u;
        let weights = [u - tr, tr, 1.0 - t - u + tr, t - tr];
        let value = 10.0_f64.powf(-0.4 * star.magnitude);
        for (i, w) in offsets.into_iter().zip(weights) {
            let sum = intensity
                .entry(if i < area { i } else { base })
                .or_default();
            *sum = match rounding {
                Rounding::Shipping => w.legacy_fma(value, *sum),
                Rounding::Diagnostic => *sum + w * value,
            };
        }
    }
    intensity
        .into_iter()
        .map(|(i, f)| {
            let magnitude = -2.5 * f.log10();
            let brightness = 10.0_f64
                .powf(-exposure.log_step * (magnitude - exposure.base_magnitude))
                .min(255.0);
            (i, brightness as u8)
        })
        .collect()
}

#[inline(never)]
fn sine_cosine(x: f64) -> (f64, f64) {
    x.sin_cos()
}

/// Draw the projected background while advancing the distinct scene state.
pub fn background_from(
    rng: &mut LegacyRandom,
    width: u32,
    height: u32,
    frequency: f64,
) -> Option<crate::raster::RgbImage> {
    if !(0.0..=1.0).contains(&frequency)
        || width == 0
        || height == 0
        || width > 32768
        || height > 32768
        || u64::from(width) * u64::from(height) > 24_000_000
    {
        return None;
    }
    use crate::raster::RgbImage;
    let mut data = vec![0; RgbImage::rgb_byte_count(width, height)?];
    if frequency > 0.0 {
        let stars = (f64::from(width) * f64::from(height) * frequency) as usize;
        for _ in 0..stars {
            let x = rng.word() % width;
            let y = rng.word() % height;
            let value = rng.word() as u8;
            let index = 3 * (y as usize * width as usize + x as usize);
            data[index..index + 3].fill(value);
        }
    }
    RgbImage::from_rgb_bytes(width, height, data)
}

/// Deterministic state for the legacy 31-word process generator.
#[derive(Clone)]
pub struct LegacyRandom {
    ring: [u32; 31],
    front: usize,
    rear: usize,
}
impl LegacyRandom {
    /// Create a process sequence with the supplied unsigned seed.
    pub fn new(seed: u32) -> Self {
        let mut ring = [0u32; 31];
        ring[0] = seed;
        for i in 1..31 {
            let previous = if ring[i - 1] == 0 {
                123459876
            } else {
                i64::from(ring[i - 1] as i32)
            };
            ring[i] = (16807 * previous).rem_euclid(2147483647) as u32;
        }
        let mut r = Self {
            ring,
            front: 3,
            rear: 0,
        };
        for _ in 0..310 {
            r.word();
        }
        r
    }
    /// Consume the RNG draws used by invisible stars on a full-image projection.
    pub fn skip_stars(&mut self, count: usize) {
        for _ in 0..count.saturating_mul(3) {
            self.word();
        }
    }

    /// The next legacy observer latitude, longitude and roll in radians.
    pub fn observer(&mut self) -> [f64; 3] {
        let deg = PI / 180.0;
        let longitude = f64::from(self.word() % 360) * deg;
        let latitude = (f64::from(self.word() % 2000) / 1000. - 1.).asin();
        let roll = f64::from(self.word() % 360) * deg;
        [latitude, longitude, roll]
    }

    /// One raw nonnegative draw from the reference process sequence.
    pub fn word(&mut self) -> u32 {
        let next = self.ring[self.front].wrapping_add(self.ring[self.rear]);
        self.ring[self.front] = next;
        self.front = (self.front + 1) % 31;
        self.rear = (self.rear + 1) % 31;
        next >> 1
    }
}

#[cfg(test)]
mod tests {
    use super::LegacyRandom;
    #[test]
    fn native_macos_seed_sequences() {
        for (seed, expected) in [
            (0, [577655601, 1248161417, 192959563, 143633695]),
            (1, [1804289383, 846930886, 1681692777, 1714636915]),
            (2, [1505335290, 1738766719, 190686788, 260874575]),
        ] {
            let mut random = LegacyRandom::new(seed);
            assert_eq!(std::array::from_fn(|_| random.word()), expected);
        }
    }
}
