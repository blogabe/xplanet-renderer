//! Origin file parsing shared by the camera and read-only diagnostics.
use xplanet_native_math::LegacyFma;

use crate::{clock::SceneTime, earth_geometry::Geographic, math::Rounding};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

/// How camera records will be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginMode {
    /// Each row sets the next date; position is optional.
    Stepped,
    /// Strictly ascending dates, each with a position.
    Interpolated,
    /// Take the last usable position; a row date does not set the scene clock.
    Dynamic,
}

/// Camera location on the reference body, or an optional local solar time.
#[derive(Clone, Copy, Debug)]
pub struct OriginPosition {
    /// Latitude and longitude, in radians.
    pub coordinates: Geographic,
    /// Distance from the center, in equatorial radii.
    pub range: f64,
    /// Local solar hour, if supplied.
    pub hour: Option<f64>,
}

/// A dated camera record.
#[derive(Clone, Copy, Debug)]
pub struct OriginRecord {
    /// Time stamp from the first column.
    pub time: SceneTime,
    /// Position when all required position columns are supplied.
    pub position: Option<OriginPosition>,
}

/// An ignored row and the reason.
#[derive(Debug)]
pub struct RowProblem {
    /// One-based input line number.
    pub line: usize,
    /// Legacy diagnostic text.
    pub reason: &'static str,
}

/// Parsed records and rejected rows, in input order.
#[derive(Debug, Default)]
pub struct OriginFile {
    /// Usable data rows.
    pub rows: Vec<OriginRecord>,
    /// Skipped nonempty rows.
    pub problems: Vec<RowProblem>,
}

impl OriginFile {
    /// Load a bounded origin file without changing it.
    pub fn read(path: &Path, mode: OriginMode) -> io::Result<Self> {
        Self::read_input(File::open(path)?, mode)
    }

    pub(crate) fn read_input(input: impl Read, mode: OriginMode) -> io::Result<Self> {
        const MAX_BYTES: u64 = 4 * 1024 * 1024;
        let mut text = String::new();
        input.take(MAX_BYTES + 1).read_to_string(&mut text)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "origin file exceeds 4 MiB",
            ));
        }
        let mut file = Self::default();
        for (i, row) in text.lines().enumerate() {
            let line = i + 1;
            if row.len() > 4095 {
                file.problems.push(RowProblem {
                    line,
                    reason: "origin line is too long",
                });
                continue;
            }
            let row = row
                .split_once('#')
                .map_or(row, |(content, _)| content)
                .trim();
            if row.is_empty() {
                continue;
            }
            if let Some(point) = parse(row, mode) {
                let ascending = file
                    .rows
                    .last()
                    .is_none_or(|p| p.time.julian_day() < point.time.julian_day());
                if mode != OriginMode::Interpolated || ascending {
                    file.rows.push(point);
                    continue;
                }
            }
            file.problems.push(RowProblem {
                line,
                reason: "ignoring invalid origin record",
            });
        }
        Ok(file)
    }

    /// Sample an interpolated camera path using the shortest circular angles.
    pub fn interpolate(&self, time: SceneTime, rounding: Rounding) -> Option<OriginPosition> {
        let jd = time.julian_day();
        let first = *self.rows.first()?;
        let end = *self.rows.last()?;
        if jd <= first.time.julian_day() {
            return first.position;
        }
        if jd >= end.time.julian_day() {
            return end.position;
        }
        let i = self
            .rows
            .partition_point(|point| point.time.julian_day() <= jd);
        let (previous, next) = (self.rows[i - 1], self.rows[i]);
        let prior = previous.time.julian_day();
        let ratio = (jd - prior) / (next.time.julian_day() - prior);
        let a = previous.position?;
        let b = next.position?;
        let lerp = |a: f64, b: f64| match rounding {
            Rounding::Shipping => ratio.legacy_fma(b - a, a),
            Rounding::Diagnostic => ratio * (b - a) + a,
        };
        let circular = |mut a: f64, mut b: f64, limit| {
            let larger = a.max(b);
            let smaller = a.min(b);
            if larger - smaller > smaller - larger + limit {
                if a < b {
                    a += limit
                } else {
                    b += limit
                }
            }
            let value = lerp(a, b);
            if value > limit {
                value - limit
            } else {
                value
            }
        };
        Some(OriginPosition {
            coordinates: Geographic {
                latitude: lerp(a.coordinates.latitude, b.coordinates.latitude),
                longitude: circular(
                    a.coordinates.longitude,
                    b.coordinates.longitude,
                    std::f64::consts::TAU,
                ),
            },
            range: lerp(a.range, b.range),
            hour: a.hour.zip(b.hour).map(|(a, b)| circular(a, b, 24.)),
        })
    }
}

fn parse(line: &str, mode: OriginMode) -> Option<OriginRecord> {
    let mut fields = line.split_whitespace();
    let time: SceneTime = fields.next()?.parse().ok()?;
    let Some(radius) = fields.next() else {
        return (mode == OriginMode::Stepped).then_some(OriginRecord {
            time,
            position: None,
        });
    };
    let range: f64 = radius.parse().ok()?;
    let lat: f64 = fields.next()?.parse().ok()?;
    let lon: f64 = fields.next()?.parse().ok()?;
    if !range.is_finite() || range <= 0. || !(-90.0..=90.).contains(&lat) || !lon.is_finite() {
        return None;
    }
    let hour = if let Some(raw) = fields.next() {
        let hour: f64 = raw.parse().ok()?;
        if !(0.0..=24.).contains(&hour) || fields.next().is_some() {
            return None;
        }
        Some(hour)
    } else {
        None
    };
    Some(OriginRecord {
        time,
        position: Some(OriginPosition {
            coordinates: Geographic {
                latitude: lat.to_radians(),
                longitude: lon.to_radians(),
            },
            range,
            hour,
        }),
    })
}
