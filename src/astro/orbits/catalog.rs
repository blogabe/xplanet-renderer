//! Bounded input for the renderer’s legacy TLE and CelesTrak GP/OMM catalogs.

#![allow(
    clippy::approx_constant,
    reason = "Preserve literal coefficients and constants from the compatibility reference."
)]

use xplanet_native_math::LegacyFma;

use crate::{clock::SceneTime, math::Rounding};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
};

/// Unscaled mean orbital elements in the units used by the original reader.
#[derive(Clone, Debug, PartialEq)]
pub struct OrbitElements {
    /// Decimal NORAD catalog number; may be decoded from an Alpha-5 TLE field.
    pub id: u32,
    /// The source used OMM rather than a TLE with legacy epoch semantics.
    pub is_omm: bool,
    /// Display name supplied by the catalog.
    pub name: String,
    /// UTC Julian day, with the fractional epoch preserved.
    pub epoch: f64,
    /// Legacy TLE precision for the deep-space epoch; OMM uses the full date.
    pub deep_epoch_ds50: f64,
    /// Mean motion in revolutions per day.
    pub mean_motion: f64,
    /// Eccentricity in the range [0, 1).
    pub eccentricity: f64,
    /// Inclination in degrees.
    pub inclination: f64,
    /// Right ascension of the ascending node in degrees.
    pub node: f64,
    /// Argument of perigee in degrees.
    pub perigee: f64,
    /// Mean anomaly in degrees.
    pub anomaly: f64,
    /// SGP4 drag coefficient.
    pub bstar: f64,
    /// First mean-motion derivative in the feed’s legacy units.
    pub mean_motion_dot: f64,
    /// Second mean-motion derivative in the feed’s legacy units.
    pub mean_motion_ddot: f64,
}

/// A catalog error that can be reported while keeping later valid records.
#[derive(Debug, PartialEq, Eq)]
pub struct CatalogDiagnostic {
    /// One-based source line.
    pub line: usize,
    /// User-facing reason the record was not loaded.
    pub message: String,
}

/// Usable orbital records and diagnostics, both in file order.
#[derive(Debug, Default)]
pub struct OrbitCatalog {
    /// Valid records, in file order.
    pub records: Vec<OrbitElements>,
    /// Problems found while reading the input.
    pub diagnostics: Vec<CatalogDiagnostic>,
}

impl OrbitCatalog {
    fn warn(&mut self, line: usize, message: impl Into<String>) {
        self.diagnostics.push(CatalogDiagnostic {
            line,
            message: message.into(),
        });
    }
}

/// Converts a decimal annotation selector. An optional leading plus sign
/// is accepted here, but not in an OMM catalog’s NORAD_CAT_ID field.
pub fn selector_id(value: &str) -> Option<u32> {
    decimal_id(value.strip_prefix('+').unwrap_or(value))
}

fn decimal_id(raw: &str) -> Option<u32> {
    if raw.is_empty() || raw.len() > 9 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u32>().ok().filter(|id| *id != 0)
}

/// Parses TLE pairs, validating both checksums and the NORAD field.
/// The first line of a two-line pair need not have a preceding name.
pub fn read_tle(mut input: impl BufRead) -> io::Result<OrbitCatalog> {
    let mut result = OrbitCatalog::default();
    let mut first = None::<(usize, Vec<u8>)>;
    let mut name = String::new();
    let mut number = 0;
    while let Some(line) = bounded_line(&mut input, 79)? {
        number += 1;
        let Some(line) = line else {
            result.warn(number, "TLE line is too long");
            first = None;
            name.clear();
            continue;
        };
        if line.starts_with(b"1 ") {
            if let Some((old, _)) = first.take() {
                result.warn(old, "Incomplete TLE record");
                name.clear();
            }
            first = Some((number, line));
        } else if line.starts_with(b"2 ") {
            if let Some((old, a)) = first.take() {
                match tle_record(&a, &line, std::mem::take(&mut name)) {
                    Some(record) => result.records.push(record),
                    None => result.warn(old, "Bad TLE data"),
                }
            } else {
                result.warn(number, "Unpaired TLE line 2");
            }
        } else {
            if let Some((old, _)) = first.take() {
                result.warn(old, "Incomplete TLE record");
            }
            let cut = line
                .iter()
                .position(|&b| b == 0 || b == b'\r')
                .unwrap_or(line.len())
                .min(25);
            name = String::from_utf8_lossy(&line[..cut])
                .trim_end_matches(' ')
                .to_owned();
        }
    }
    if let Some((old, _)) = first {
        result.warn(old, "Incomplete final TLE record");
    }
    if result.records.is_empty() {
        result.warn(number.max(1), "No usable TLE orbital records found");
    }
    Ok(result)
}

fn tle_record(a: &[u8], b: &[u8], name: String) -> Option<OrbitElements> {
    let good_sum = |line: &[u8]| {
        line.get(68).is_some_and(|&expected| {
            let sum: u32 = line[..68]
                .iter()
                .map(|&digit| match digit {
                    b'0'..=b'9' => u32::from(digit - b'0'),
                    b'-' => 1,
                    _ => 0,
                })
                .sum();
            expected == b'0' + (sum % 10) as u8
        })
    };
    if !good_sum(a)
        || !good_sum(b)
        || a[2..7] != b[2..7]
        || a[23] != b'.'
        || a[34] != b'.'
        || a[61..64] != *b" 0 "
        || [11, 20, 37, 46, 54].into_iter().any(|i| b[i] != b'.')
    {
        return None;
    }
    const ALPHA: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    let field = a.get(2..7)?;
    let id = if let Some(prefix) = ALPHA.iter().position(|&n| n == field[0]) {
        let rest = std::str::from_utf8(&field[1..]).ok()?;
        if !rest.bytes().all(|v| v.is_ascii_digit()) {
            return None;
        }
        (prefix as u32 + 10) * 10000 + rest.parse::<u32>().ok()?
    } else {
        decimal_id(std::str::from_utf8(field).ok()?.trim_start_matches(' '))?
    };
    let decimal = |n: &[u8]| finite(std::str::from_utf8(n).ok()?.trim());
    let exponent = |n: &[u8]| -> Option<f64> {
        let [sign, a, b, c, d, e, power_sign, power] = <[u8; 8]>::try_from(n).ok()?;
        let text =
            String::from_utf8(vec![sign, b'.', a, b, c, d, e, b'E', power_sign, power]).ok()?;
        finite(text.trim())
    };
    let combined = decimal(a.get(18..32)?)? * 0.001;
    let y = combined.trunc() as i32;
    let year = y + if y < 57 { 2000 } else { 1900 };
    Some(OrbitElements {
        id,
        is_omm: false,
        name,
        epoch: year_start(year)? + combined.fract() * 1000.0,
        deep_epoch_ds50: {
            let day = combined.fract() * 1000.0;
            year_start(year)? + day.trunc() - 2433281.5 + day.fract()
        },
        mean_motion: decimal(&b[52..62])?,
        eccentricity: finite(&format!(".{}", std::str::from_utf8(&b[26..33]).ok()?))?,
        inclination: decimal(&b[8..16])?,
        node: decimal(&b[17..25])?,
        perigee: decimal(&b[34..42])?,
        anomaly: decimal(&b[43..51])?,
        bstar: exponent(&a[53..61])?,
        mean_motion_dot: decimal(&a[33..43])?,
        mean_motion_ddot: exponent(&a[44..52])?,
    })
}

const NUMBERS: [&str; 9] = [
    "MEAN_MOTION",
    "ECCENTRICITY",
    "INCLINATION",
    "RA_OF_ASC_NODE",
    "ARG_OF_PERICENTER",
    "MEAN_ANOMALY",
    "BSTAR",
    "MEAN_MOTION_DOT",
    "MEAN_MOTION_DDOT",
];

/// Parses a CelesTrak GP CSV, retaining the first valid row for each ID.
pub fn read_omm(mut input: impl BufRead, mode: Rounding) -> io::Result<OrbitCatalog> {
    let mut result = OrbitCatalog::default();
    let mut columns = BTreeMap::<String, usize>::new();
    let mut ids = BTreeSet::new();
    let mut number = 0;
    while let Some(line) = bounded_line(&mut input, 8190)? {
        number += 1;
        let Some(line) = line else {
            result.warn(number, "OMM CSV line is too long");
            if columns.is_empty() {
                return Ok(result);
            }
            continue;
        };
        let line = if number == 1 {
            line.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&line)
        } else {
            &line
        };
        let parsed = std::str::from_utf8(line).ok();
        if parsed.is_some_and(|line| trim(line).is_empty()) {
            continue;
        }
        let Some(fields) = parsed.and_then(split_csv) else {
            result.warn(number, "Malformed OMM CSV record");
            if columns.is_empty() {
                return Ok(result);
            }
            continue;
        };
        if columns.is_empty() {
            for (i, name) in fields.into_iter().enumerate() {
                if name.is_empty() || columns.insert(name, i).is_some() {
                    result.warn(number, "Empty or duplicate OMM CSV column name");
                    return Ok(result);
                }
            }
            for k in ["NORAD_CAT_ID", "EPOCH"].into_iter().chain(NUMBERS) {
                if !columns.contains_key(k) {
                    result.warn(number, format!("Missing OMM CSV column {k}"));
                }
            }
            if !result.diagnostics.is_empty() {
                return Ok(result);
            }
            continue;
        }
        if fields.len() != columns.len() {
            result.warn(number, "OMM CSV row does not match the header");
            continue;
        }
        let field = |name: &str| columns.get(name).map_or("", |&i| fields[i].as_str());
        match omm_record(field, mode) {
            Ok(row) if ids.insert(row.id) => result.records.push(row),
            Ok(_) => result.warn(
                number,
                "Duplicate NORAD_CAT_ID; keeping the first valid row",
            ),
            Err(error) => result.warn(number, error),
        }
    }
    if result.records.is_empty() && result.diagnostics.is_empty() {
        result.warn(number.max(1), "No OMM orbital records found");
    }
    Ok(result)
}

fn omm_record<'a>(
    field: impl Fn(&str) -> &'a str,
    mode: Rounding,
) -> Result<OrbitElements, String> {
    let id = decimal_id(field("NORAD_CAT_ID"))
        .ok_or("NORAD_CAT_ID must be a positive decimal ID of at most nine digits")?;
    let epoch = omm_epoch(field("EPOCH"), mode).ok_or(
        "EPOCH must be a valid UTC calendar timestamp (YYYY-MM-DDTHH:MM:SS[.fraction][Z])",
    )?;
    for (key, value) in [
        ("CENTER_NAME", "EARTH"),
        ("REF_FRAME", "TEME"),
        ("TIME_SYSTEM", "UTC"),
        ("MEAN_ELEMENT_THEORY", "SGP4"),
    ] {
        let actual = field(key);
        if !actual.is_empty() && actual != value {
            return Err(format!("{key} must be {value}"));
        }
    }
    if !matches!(field("EPHEMERIS_TYPE"), "" | "0" | "2") {
        return Err("EPHEMERIS_TYPE must be 0 (automatic) or 2 (SGP4)".into());
    }
    let mut values = [0.0; 9];
    for (i, key) in NUMBERS.into_iter().enumerate() {
        values[i] = finite(field(key)).ok_or_else(|| format!("{key} must be a finite number"))?;
    }
    let [mean_motion, eccentricity, inclination, node, perigee, anomaly, bstar, mean_motion_dot, mean_motion_ddot] =
        values;
    if !(0.0001..=20.0).contains(&mean_motion) {
        return Err("MEAN_MOTION must be between 0.0001 and 20 revolutions per day".into());
    }
    if !(0.0..1.0).contains(&eccentricity) {
        return Err("ECCENTRICITY must be in [0, 1)".into());
    }
    // NORAD numerical constants intentionally retain their reference precision.
    const NORAD_TAU: f64 = 6.2831853071796;
    if (0.0743669161 / (mean_motion * NORAD_TAU / 1440.0)).powf(2.0 / 3.0) * (1.0 - eccentricity)
        < 0.99
    {
        return Err("Mean elements put perigee below Earth's surface".into());
    }
    if !(0.0..=180.0).contains(&inclination) {
        return Err("INCLINATION must be in [0, 180]".into());
    }
    for (n, key) in [
        (node, "RA_OF_ASC_NODE"),
        (perigee, "ARG_OF_PERICENTER"),
        (anomaly, "MEAN_ANOMALY"),
    ] {
        if !(0.0..=360.0).contains(&n) {
            return Err(format!("{key} must be in [0, 360]"));
        }
    }
    let name = match field("OBJECT_NAME") {
        "" => field("NORAD_CAT_ID"),
        name => name,
    }
    .to_owned();
    Ok(OrbitElements {
        id,
        is_omm: true,
        name,
        epoch,
        deep_epoch_ds50: epoch - 2433281.5,
        mean_motion,
        eccentricity,
        inclination,
        node,
        perigee,
        anomaly,
        bstar,
        mean_motion_dot,
        mean_motion_ddot,
    })
}

fn omm_epoch(text: &str, mode: Rounding) -> Option<f64> {
    let s = text.strip_suffix('Z').unwrap_or(text);
    if !s.is_ascii() || s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let integer = |a: usize, z: usize| -> Option<i32> {
        let t = s.get(a..z)?;
        if !t.bytes().all(|d| d.is_ascii_digit()) {
            return None;
        }
        t.parse().ok()
    };
    let (y, m, d, h, min, sec) = (
        integer(0, 4)?,
        integer(5, 7)?,
        integer(8, 10)?,
        integer(11, 13)?,
        integer(14, 16)?,
        integer(17, 19)?,
    );
    if y < 1900 || !(1..=12).contains(&m) || h > 23 || min > 59 || sec > 59 {
        return None;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let lengths = [
        31,
        28 + i32::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let before = (m - 1) as usize;
    if !(1..=lengths[before]).contains(&d) {
        return None;
    }
    let doy = d + lengths[..before].iter().sum::<i32>();
    let mut fraction = 0.0;
    if s.len() != 19 {
        if s.len() < 21 || b[19] != b'.' {
            return None;
        }
        let mut scale = 0.1;
        for &digit in &b[20..] {
            if !digit.is_ascii_digit() {
                return None;
            }
            let digit = f64::from(digit - b'0');
            fraction = if mode == Rounding::Shipping {
                digit.legacy_fma(scale, fraction)
            } else {
                fraction + digit * scale
            };
            scale *= 0.1;
        }
    }
    Some(
        year_start(y)?
            + f64::from(doy)
            + (f64::from(h * 3600 + min * 60 + sec) + fraction) / 86400.0,
    )
}

fn year_start(year: i32) -> Option<f64> {
    Some(
        format!("{year:04}0101")
            .parse::<SceneTime>()
            .ok()?
            .julian_day()
            - 1.0,
    )
}

fn finite(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r'])
}

fn split_csv(mut s: &str) -> Option<Vec<String>> {
    if s.contains('\0') {
        return None;
    }
    let mut fields = Vec::new();
    loop {
        let mut string;
        if let Some(t) = s.strip_prefix('"') {
            string = String::new();
            s = t;
            loop {
                let (portion, rest) = s.split_once('"')?;
                string.push_str(portion);
                if let Some(remaining) = rest.strip_prefix('"') {
                    string.push('"');
                    s = remaining;
                } else {
                    s = rest;
                    break;
                }
            }
        } else {
            let end = s.find(',').unwrap_or(s.len());
            let raw = &s[..end];
            if raw.contains('"') {
                return None;
            }
            string = raw.to_owned();
            s = &s[end..];
        }
        fields.push(trim(&string).to_owned());
        if s.is_empty() {
            return Some(fields);
        }
        s = s.strip_prefix(',')?;
    }
}

/// A bounded line reader that consumes an overlong row without allocating
/// a buffer proportional to that row. An inner None is an overlong row.
fn bounded_line(input: &mut impl BufRead, limit: usize) -> io::Result<Option<Option<Vec<u8>>>> {
    let mut overflow = false;
    let mut line = Vec::new();
    loop {
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            return Ok(if overflow {
                Some(None)
            } else if line.is_empty() {
                None
            } else {
                Some(Some(line))
            });
        }
        let eol = bytes.iter().position(|&b| b == b'\n');
        let count = eol.unwrap_or(bytes.len());
        if !overflow {
            if line.len() + count > limit {
                overflow = true;
            } else {
                line.extend_from_slice(&bytes[..count]);
            }
        }
        input.consume(count + usize::from(eol.is_some()));
        if eol.is_some() {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(Some((!overflow).then_some(line)));
        }
    }
}
