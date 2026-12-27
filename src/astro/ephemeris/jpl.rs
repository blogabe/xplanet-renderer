//! Reader for the packed, direct-access JPL DE files consumed by Xplanet 1.6.2.
//! This is not a SPICE SPK reader. Coordinates are in AU and dates in ephemeris JD.

use xplanet_native_math::LegacyFma;

use crate::math::Rounding;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const HEADER_OFFSET: u64 = 2652;
const HEADER_LEN: usize = 204;
const MAX_TERMS: usize = 18;

#[derive(Clone, Copy)]
enum ByteOrder {
    Little,
    Big,
}

impl ByteOrder {
    fn integer(self, data: &[u8], offset: usize) -> u32 {
        let raw = data[offset..offset + 4].try_into().unwrap();
        match self {
            Self::Little => u32::from_le_bytes(raw),
            Self::Big => u32::from_be_bytes(raw),
        }
    }

    fn float(self, data: &[u8], offset: usize) -> f64 {
        let raw = data[offset..offset + 8].try_into().unwrap();
        match self {
            Self::Little => f64::from_le_bytes(raw),
            Self::Big => f64::from_be_bytes(raw),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Coefficients {
    first: usize,
    terms: usize,
    subdivisions: usize,
}

struct Header {
    version: u32,
    start: f64,
    end: f64,
    step: f64,
    au: f64,
    earth_moon_ratio: f64,
    byte_order: ByteOrder,
    columns: [Coefficients; 13],
    record_size: usize,
    record_count: u64,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Header {
    fn parse(data: &[u8; HEADER_LEN], byte_order: ByteOrder, len: u64) -> Option<Self> {
        let start = byte_order.float(data, 0);
        let end = byte_order.float(data, 8);
        let step = byte_order.float(data, 16);
        let constants = byte_order.integer(data, 24);
        let au = byte_order.float(data, 28);
        let earth_moon_ratio = byte_order.float(data, 36);
        if ![start, end, step, au, earth_moon_ratio]
            .into_iter()
            .all(f64::is_finite)
            || !(1..=65536).contains(&constants)
            || !(0.0 < start && start < end && step > 0.0 && au > 0.0 && earth_moon_ratio > 0.0)
        {
            return None;
        }
        let mut columns = [Coefficients::default(); 13];
        let mut record_words = 2usize;
        for (i, column) in columns.iter_mut().enumerate() {
            // The version word precedes the final, libration, descriptor.
            let offset = if i == 12 { 192 } else { 44 + 12 * i };
            let first = byte_order.integer(data, offset) as usize;
            let terms = byte_order.integer(data, offset + 4) as usize;
            let subdivisions = byte_order.integer(data, offset + 8) as usize;
            if (terms, subdivisions) == (0, 0) && i > 10 {
                continue;
            }
            if first < 3
                || !(1..=MAX_TERMS).contains(&terms)
                || !matches!(subdivisions, 1 | 2 | 4 | 8)
            {
                return None;
            }
            *column = Coefficients {
                first: first - 1,
                terms,
                subdivisions,
            };
            record_words += terms * subdivisions * if i == 11 { 2 } else { 3 };
        }
        let mut spans = Vec::with_capacity(13);
        for (i, col) in columns.iter().enumerate().filter(|(_, c)| c.terms != 0) {
            let end = col
                .first
                .checked_add(col.terms * col.subdivisions * if i == 11 { 2 } else { 3 })?;
            if end > record_words || spans.iter().any(|&(a, b)| a < end && col.first < b) {
                return None;
            }
            spans.push((col.first, end));
        }
        let record_size = record_words.checked_mul(8)?;
        if (record_size as u64) < HEADER_OFFSET + HEADER_LEN as u64 {
            return None;
        }
        let records = (end - start) / step;
        if records < 1.0
            || records.fract() != 0.0
            || records > (len / record_size as u64).checked_sub(2)? as f64
        {
            return None;
        }
        Some(Self {
            version: byte_order.integer(data, 188),
            start,
            end,
            step,
            au,
            earth_moon_ratio,
            byte_order,
            columns,
            record_size,
            record_count: records as u64,
        })
    }
}

/// An opened ephemeris. A bounded cache holds only the coefficient record in use.
pub struct JplEphemeris {
    input: File,
    strict: bool,
    header: Header,
    record: Vec<u8>,
    cached: Option<u64>,
}

impl JplEphemeris {
    /// Opens and validates the header and record layout without reading the whole file.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::from_file(File::open(path)?)
    }

    #[cfg(feature = "png-codec")]
    pub(crate) const AUTHORED_FILE_LIMIT: u64 = 1024 * 1024 * 1024;

    /// Strict authored reader opens only the separately selected canonical target.
    #[cfg(feature = "png-codec")]
    pub(crate) fn open_authored(path: &Path) -> io::Result<Self> {
        if path.canonicalize()? != path {
            return Err(invalid(
                "JPL ephemeris must be inside the project, without symlinks",
            ));
        }
        let input = xplanet_receipt_fs::open(path)?;
        if input.metadata()?.len() > Self::AUTHORED_FILE_LIMIT {
            return Err(invalid("JPL ephemeris must be at most 1 GiB"));
        }
        let identity = xplanet_receipt_fs::identity(&input)?;
        let size = input.metadata()?.len();
        let mut value = Self::from_file(input)?;
        if !matches!(value.header.version, 200 | 405 | 406) {
            return Err(invalid(
                "authored native JPL supports classic DE200, DE405, and DE406 only",
            ));
        }
        if size != (value.header.record_count + 2) * value.header.record_size as u64 {
            return Err(invalid(
                "JPL ephemeris file length does not match the classic header record count",
            ));
        }
        value.strict = true;
        if path.canonicalize()? != path
            || identity != xplanet_receipt_fs::identity(&value.input)?
            || identity != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(path)?)?
        {
            return Err(invalid("JPL ephemeris changed while opening"));
        }
        Ok(value)
    }

    fn from_file(mut input: File) -> io::Result<Self> {
        if !input.metadata()?.file_type().is_file() {
            return Err(invalid("JPL ephemeris is not a regular file"));
        }
        let len = input.metadata()?.len();
        input.seek(SeekFrom::Start(HEADER_OFFSET))?;
        let mut bytes = [0; HEADER_LEN];
        input.read_exact(&mut bytes)?;
        let header = [ByteOrder::Little, ByteOrder::Big]
            .into_iter()
            .find_map(|order| Header::parse(&bytes, order, len))
            .ok_or_else(|| invalid("invalid or unsupported JPL ephemeris header"))?;
        let record = vec![0; header.record_size];
        Ok(Self {
            input,
            strict: false,
            header,
            record,
            cached: None,
        })
    }

    /// Packed DE version number in the native binary header.
    pub fn version(&self) -> u32 {
        self.header.version
    }

    /// Inclusive bounds in ephemeris Julian days.
    pub fn range(&self) -> (f64, f64) {
        (self.header.start, self.header.end)
    }

    /// Xplanet's JPL body numbers: Mercury 1 through Pluto 9, Moon 10, Sun 11.
    pub fn heliocentric_au(
        &mut self,
        body: u8,
        jd: f64,
        rounding: Rounding,
    ) -> io::Result<[f64; 3]> {
        if body == 11 {
            return Ok([0.0; 3]);
        }
        if !(1..=10).contains(&body) {
            return Err(invalid("unsupported JPL body number"));
        }
        let (start, end) = self.range();
        if !(start..=end).contains(&jd) {
            return Err(invalid("date outside JPL ephemeris range"));
        }
        let since_midday = jd - 0.5;
        let midnight = since_midday.floor() + 0.5;
        let time_of_day = since_midday - since_midday.floor();
        let step = self.header.step;
        let index = (((midnight - start) / step) as u64).min(self.header.record_count - 1);
        let fraction = (midnight - mix(index as f64, step, start, rounding) + time_of_day) / step;
        if !(0.0..=1.0).contains(&fraction) {
            return Err(invalid("date outside JPL coefficient interval"));
        }
        if self.cached != Some(index) {
            self.cached = None;
            self.input.seek(SeekFrom::Start(
                (index + 2) * self.header.record_size as u64,
            ))?;
            self.input.read_exact(&mut self.record)?;
            if self.strict {
                let expected = start + index as f64 * step;
                if self.header.byte_order.float(&self.record, 0) != expected
                    || self.header.byte_order.float(&self.record, 8) != expected + step
                {
                    return Err(invalid(
                        "JPL ephemeris sampled record has inconsistent interval bounds",
                    ));
                }
            }
            self.cached = Some(index);
        }
        let sun = self.interpolate(10, fraction, rounding);
        let mut target = match body {
            3 | 10 => {
                let barycenter = self.interpolate(2, fraction, rounding);
                let moon = self.interpolate(9, fraction, rounding);
                let earth = std::array::from_fn(|i| {
                    barycenter[i] - moon[i] / (1.0 + self.header.earth_moon_ratio)
                });
                if body == 10 {
                    std::array::from_fn(|i| moon[i] + earth[i])
                } else {
                    earth
                }
            }
            _ => self.interpolate(usize::from(body - 1), fraction, rounding),
        };
        for i in 0..3 {
            target[i] -= sun[i];
        }
        if !target.into_iter().all(f64::is_finite) {
            return Err(invalid("nonfinite position in JPL ephemeris"));
        }
        Ok(target)
    }

    fn interpolate(&self, index: usize, fraction: f64, rounding: Rounding) -> [f64; 3] {
        let Coefficients {
            first,
            terms,
            subdivisions,
        } = self.header.columns[index];
        let whole = fraction.trunc();
        let t = fraction * subdivisions as f64;
        let slot = (t - whole) as usize;
        let tc = mix(2.0, t.fract() + whole, -1.0, rounding);
        let mut polys = [0.0; MAX_TERMS];
        polys[0] = 1.0;
        polys[1] = tc;
        for i in 2..terms {
            polys[i] = mix(tc + tc, polys[i - 1], -polys[i - 2], rounding);
        }
        let aufac = 1.0 / self.header.au;
        std::array::from_fn(|axis| {
            let first = first + (slot * 3 + axis) * terms;
            let sum = (0..terms).rev().fold(0.0, |total, i| {
                let coef = self.header.byte_order.float(&self.record, 8 * (first + i));
                mix(polys[i], coef, total, rounding)
            });
            sum * aufac
        })
    }
}

fn mix(a: f64, b: f64, c: f64, rounding: Rounding) -> f64 {
    match rounding {
        Rounding::Shipping => a.legacy_fma(b, c),
        Rounding::Diagnostic => a * b + c,
    }
}
