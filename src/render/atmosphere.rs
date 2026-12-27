//! Rayleigh tables and the native renderer's four-corner and phase interpolation.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

#[path = "atmosphere_tables.rs"]
mod generate;
#[cfg(feature = "png-codec")]
pub use generate::run_generation_command;

use crate::math::{Rounding, multiply_add};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

const RADIANS: f64 = std::f64::consts::PI / 180.;
const MAX_VALUES: usize = 1024 * 1024;
const CACHE_VALUES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// The atmosphere table family used for a surface or tangential ray.
pub enum Family {
    /// Incidence × emission angle.
    Disk,
    /// Incidence × tangent height in meters.
    Limb,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

#[derive(Clone)]
struct Template {
    prefix: String,
    suffix: String,
    width: usize,
    pad: bool,
    png: bool,
}
impl Template {
    fn parse(word: &str) -> io::Result<Self> {
        if word.is_empty() || word.len() > 47 || word.contains(['/', '\\']) {
            return Err(invalid("invalid scattering table filename"));
        }
        let mut prefix = String::new();
        let mut suffix = String::new();
        let mut spec = None;
        let mut chars = word.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '%' {
                if spec.is_some() {
                    suffix.push(c);
                } else {
                    prefix.push(c);
                }
            } else if chars.next_if_eq(&'%').is_some() {
                if spec.is_some() {
                    suffix.push('%');
                } else {
                    prefix.push('%');
                }
            } else {
                if spec.is_some() {
                    return Err(invalid("multiple phase fields in scattering template"));
                }
                let mut digits = String::new();
                while let Some(c) = chars.next_if(|ch| ch.is_ascii_digit()) {
                    digits.push(c);
                    if digits.len() > 2 {
                        return Err(invalid("invalid scattering phase width"));
                    }
                }
                if chars.next() != Some('d') || (digits.len() == 2 && !digits.starts_with('0')) {
                    return Err(invalid("invalid scattering phase field"));
                }
                spec = Some((
                    digits.parse::<usize>().unwrap_or(0),
                    digits.starts_with('0'),
                ));
            }
        }
        let (width, pad) = spec.ok_or_else(|| invalid("missing scattering phase field"))?;
        let png = suffix.to_ascii_lowercase().ends_with(".png");
        if !png && !suffix.to_ascii_lowercase().ends_with(".bin") {
            return Err(invalid("expected binary or PNG Rayleigh lookup tables"));
        }
        Ok(Self {
            prefix,
            suffix,
            width,
            pad,
            png,
        })
    }
    fn name(&self, phase: i32) -> String {
        let Self {
            prefix,
            suffix,
            width,
            pad,
            ..
        } = self;
        let width = *width;
        if *pad {
            format!("{prefix}{phase:0width$}{suffix}")
        } else {
            format!("{prefix}{phase:>width$}{suffix}")
        }
    }
}

/// A scattering recipe and bounded cache of phase tables.
pub struct Tables {
    directory: PathBuf,
    incidence: Vec<f64>,
    emission: Vec<f64>,
    tangent: Vec<f64>,
    disk: Template,
    limb: Template,
    scale_height: f64,
    parameters: Option<generate::Parameters>,
    cache: BTreeMap<(Family, i32), Option<Vec<f64>>>,
    cached_values: usize,
}
impl Tables {
    /// Read the recipe; lookup table files are opened on demand.
    pub fn load(file: &Path) -> io::Result<Self> {
        let mut text = String::new();
        File::open(file)?
            .take(64 * 1024 + 1)
            .read_to_string(&mut text)?;
        Self::parse(file, &text)
    }

    fn parse(file: &Path, text: &str) -> io::Result<Self> {
        if text.len() > 64 * 1024 {
            return Err(invalid("scattering recipe exceeds 64 KiB"));
        }
        let mut tokens = text
            .lines()
            .flat_map(|row| row.split('#').next().unwrap_or("").split_whitespace());
        let mut axis = |key, scale| {
            if tokens.next() != Some(key) {
                return Err(invalid("missing atmosphere axis"));
            }
            let n = tokens
                .next()
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|&n| (2..=1024).contains(&n))
                .ok_or_else(|| invalid("invalid atmosphere axis length"))?;
            let values: Vec<f64> = tokens
                .by_ref()
                .take(n)
                .map(|v| {
                    v.parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(|v| v * scale)
                        .ok_or_else(|| invalid("invalid atmosphere axis value"))
                })
                .collect::<io::Result<_>>()?;
            if values.len() != n || values.windows(2).any(|v| v[1] <= v[0]) {
                return Err(invalid("atmosphere axis is not strictly increasing"));
            }
            Ok(values)
        };
        let incidence = axis("INCIDENCE", RADIANS)?;
        let emission = axis("EMISSION", RADIANS)?;
        let tangent = axis("TANGENT_HEIGHT", 1000.)?;
        if 3 * incidence.len() * emission.len().max(tangent.len()) > MAX_VALUES
            || tokens.next() != Some("TEMPLATES")
        {
            return Err(invalid(
                "invalid atmosphere table dimensions or template declaration",
            ));
        }
        let disk = Template::parse(tokens.next().unwrap_or(""))?;
        let limb = Template::parse(tokens.next().unwrap_or(""))?;
        let scale_height = tokens
            .clone()
            .skip_while(|s| *s != "SCALE_HEIGHT")
            .nth(1)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s > 0.)
            .unwrap_or(0.);
        let parameters = generate::Parameters::parse(tokens.map(str::to_owned));
        Ok(Self {
            directory: file.parent().unwrap_or_else(|| Path::new("")).to_owned(),
            incidence,
            emission,
            tangent,
            disk,
            limb,
            scale_height,
            parameters,
            cache: BTreeMap::new(),
            cached_values: 0,
        })
    }

    /// Atmospheric scale height from the recipe, in meters.
    pub fn scale_height(&self) -> f64 {
        self.scale_height
    }

    fn table(&mut self, kind: Family, phase: i32) -> Option<&[f64]> {
        let key = (kind, phase);
        if !self.cache.contains_key(&key) {
            let (rows, template) = match kind {
                Family::Disk => (self.emission.len(), &self.disk),
                Family::Limb => (self.tangent.len(), &self.limb),
            };
            let path = self.directory.join(template.name(phase));
            let table = if template.png {
                read_png(&path, self.incidence.len(), rows).ok()
            } else {
                read_binary(&path, self.incidence.len(), rows).ok()
            };
            if let Some(table) = &table {
                if self.cached_values + table.len() > CACHE_VALUES {
                    self.cache.clear();
                    self.cached_values = 0;
                }
                self.cached_values += table.len();
            }
            self.cache.insert(key, table);
        }
        self.cache.get(&key)?.as_deref()
    }

    /// Estimate RGB Rayleigh scattering at a requested incidence, emission or
    /// height, and phase. Missing tables, invalid inputs and values outside
    /// the recipe's domain yield zero, as in the 1.6.2 lookup.
    pub fn sample(
        &mut self,
        kind: Family,
        inc: f64,
        y: f64,
        mut phase: f64,
        mode: Rounding,
    ) -> [f64; 3] {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        if !(0.0..=std::f64::consts::PI).contains(&phase) {
            return [0.; 3];
        }
        if kind == Family::Disk && phase > std::f64::consts::FRAC_PI_2 {
            phase = std::f64::consts::PI - phase;
        }
        let axis = match kind {
            Family::Disk => &self.emission,
            Family::Limb => &self.tangent,
        };
        let rows = axis.len();
        let cols = self.incidence.len();
        let Some((x0, x1, t)) = bracket(&self.incidence, inc) else {
            return [0.; 3];
        };
        let Some((y0, y1, f)) = bracket(axis, y) else {
            return [0.; 3];
        };
        let u = 1. - f;
        let tr = t * u;
        let weight = [u - tr, tr, 1. - t - u + tr, t - tr];
        let offset = [
            y0 * cols + x0,
            y0 * cols + x1,
            y1 * cols + x0,
            y1 * cols + x1,
        ];
        let average = |values: &[f64]| -> [f64; 3] {
            std::array::from_fn(|channel| {
                offset.iter().zip(weight).fold(0., |sum, (ix, w)| {
                    m(w, values[channel * rows * cols + ix], sum)
                })
            })
        };
        let deg = phase / RADIANS;
        let lo = deg.floor() as i32;
        let hi = if deg.ceil() - deg < 1e-3 {
            lo + 1
        } else {
            deg.ceil() as i32
        };
        let Some(lower) = self.table(kind, lo).map(average) else {
            return [0.; 3];
        };
        let Some(upper) = self.table(kind, hi).map(average) else {
            return [0.; 3];
        };
        std::array::from_fn(|i| {
            if hi == lo {
                lower[i]
            } else {
                m(
                    (deg - f64::from(lo)) / f64::from(hi - lo),
                    upper[i] - lower[i],
                    lower[i],
                )
            }
        })
    }
}
fn bracket(axis: &[f64], value: f64) -> Option<(usize, usize, f64)> {
    if !(axis[0]..=*axis.last()?).contains(&value) {
        return None;
    }
    let hi = axis.partition_point(|v| *v <= value).min(axis.len());
    let low = hi.checked_sub(1)?;
    let up = hi.min(axis.len() - 1);
    Some((
        low,
        up,
        if low == up {
            0.
        } else {
            (value - axis[low]) / (axis[up] - axis[low])
        },
    ))
}

fn read_binary(path: &Path, cols: usize, rows: usize) -> io::Result<Vec<f64>> {
    decode_binary(File::open(path)?, cols, rows)
}

fn decode_binary(mut file: impl Read, cols: usize, rows: usize) -> io::Result<Vec<f64>> {
    for dimension in [3, cols, rows] {
        let mut data = [0u8; std::mem::size_of::<usize>()];
        file.read_exact(&mut data)?;
        if usize::from_ne_bytes(data) != dimension {
            return Err(invalid(
                "atmosphere table dimensions do not match the recipe",
            ));
        }
    }
    let n = 3 * cols * rows;
    let mut raw = vec![0u8; n * 8];
    file.read_exact(&mut raw)?;
    Ok(raw
        .chunks_exact(8)
        .map(|v| f64::from_ne_bytes(v.try_into().unwrap()))
        .collect())
}

#[cfg(feature = "png-codec")]
fn read_png(path: &Path, cols: usize, rows: usize) -> io::Result<Vec<f64>> {
    decode_png(std::io::BufReader::new(File::open(path)?), cols, rows)
}

#[cfg(feature = "png-codec")]
fn decode_png(
    input: impl std::io::BufRead + std::io::Seek,
    cols: usize,
    rows: usize,
) -> io::Result<Vec<f64>> {
    let image = crate::png_codec::read_rgba8(input, MAX_VALUES * 4)?;
    if image.dimensions() != (cols as u32, (3 * rows) as u32) {
        return Err(invalid(
            "atmosphere image dimensions do not match the recipe",
        ));
    }
    Ok(image
        .rgba_bytes()
        .chunks_exact(4)
        .map(|p| f64::from(u32::from_be_bytes([p[3], p[0], p[1], p[2]])) / f64::from(u32::MAX))
        .collect())
}
#[cfg(not(feature = "png-codec"))]
fn read_png(_path: &Path, _cols: usize, _rows: usize) -> io::Result<Vec<f64>> {
    Err(invalid(
        "PNG Rayleigh tables require the png-codec build feature",
    ))
}
