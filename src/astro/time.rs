//! Scene time as consumed by the 1.6.2 renderer.

/// A scene instant in UTC, represented as an astronomical Julian day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneTime(f64);

const MODERN_UNIX_SECONDS: std::ops::RangeInclusive<i64> = -2_208_988_800..=253_402_300_799;

/// The argument did not name a valid render date.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidRenderDate;

impl std::fmt::Display for InvalidRenderDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid render date")
    }
}

impl std::error::Error for InvalidRenderDate {}

impl SceneTime {
    /// Returns the Julian day (whose integer boundary is noon UTC).
    pub fn julian_day(self) -> f64 {
        self.0
    }
    /// Sets a scene instant directly, as in the legacy `-jdate` option.
    pub fn from_julian_day(days: f64) -> Result<Self, InvalidRenderDate> {
        if days.is_finite() && (-10_000_000.0..=10_000_000.0).contains(&days) {
            Ok(Self(days))
        } else {
            Err(InvalidRenderDate)
        }
    }

    /// Advances by a fractional number of seconds using the legacy Julian clock.
    pub fn advance(self, seconds: f64) -> Result<Self, InvalidRenderDate> {
        Self::from_julian_day(self.0 + seconds / 86_400.0)
    }

    /// Returns the nearest Unix second for the civil-time label.
    pub fn unix_seconds(self) -> i64 {
        ((self.0 - 2_440_587.5) * 86_400.0).round() as i64
    }

    /// Parse fixed-width `YYYY-MM-DDTHH:MM:SSZ` using the legacy calendar.
    ///
    /// Numeric UTC offsets, leap seconds and fractional seconds are not accepted.
    /// As for legacy `-date`, dates before 1582-10-15 use the Julian calendar.
    pub fn parse_iso_utc(value: &str) -> Result<Self, InvalidRenderDate> {
        let b = value.as_bytes();
        if b.len() != 20
            || !b.iter().enumerate().all(|(i, &c)| match i {
                4 | 7 => c == b'-',
                10 => c == b'T',
                13 | 16 => c == b':',
                19 => c == b'Z',
                _ => c.is_ascii_digit(),
            })
        {
            return Err(InvalidRenderDate);
        }
        format!(
            "{}{}{}.{}{}{}",
            &value[..4],
            &value[5..7],
            &value[8..10],
            &value[11..13],
            &value[14..16],
            &value[17..19]
        )
        .parse()
    }

    /// Format UTC as `YYYY-MM-DDTHH:MM:SSZ` (1900–9999), rounding to
    /// the nearest Unix second as the legacy civil labels do.
    pub fn to_iso_utc(self) -> Result<String, InvalidRenderDate> {
        let t = self.unix_seconds();
        if !MODERN_UNIX_SECONDS.contains(&t) {
            return Err(InvalidRenderDate);
        }
        let (year, month, day) = unix_civil(t);
        let s = t.rem_euclid(86_400);
        Ok(format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            s / 3600,
            s / 60 % 60,
            s % 60
        ))
    }

    /// Uses the host's UTC clock, truncated to the current second like 1.6.2.
    pub fn now() -> Result<Self, InvalidRenderDate> {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| InvalidRenderDate)?;
        Self::from_unix_seconds(i64::try_from(t.as_secs()).map_err(|_| InvalidRenderDate)?)
    }

    /// Converts a modern Unix timestamp to the same sampled Julian day as
    /// the explicit UTC scene-date parser.
    pub fn from_unix_seconds(t: i64) -> Result<Self, InvalidRenderDate> {
        if !MODERN_UNIX_SECONDS.contains(&t) {
            return Err(InvalidRenderDate);
        }
        let (year, month, day) = unix_civil(t);
        let s = t.rem_euclid(86_400);
        format!(
            "{year:04}{month:02}{day:02}.{:02}{:02}{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60
        )
        .parse()
    }
}

// Proleptic Gregorian date, as returned by gmtime for the Unix clock.
fn unix_civil(t: i64) -> (i64, i64, i64) {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = month_index + if month_index < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

pub(crate) fn trail_utc(t: i64) -> String {
    let (year, month, day) = unix_civil(t);
    let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let weekday = weekdays[(t.div_euclid(86_400) + 4).rem_euclid(7) as usize];
    let month = months[(month - 1) as usize];
    let s = t.rem_euclid(86_400);
    format!(
        "{weekday} {month} {day:>2} {:02}:{:02}:{:02} {year:04}
",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

impl std::str::FromStr for SceneTime {
    type Err = InvalidRenderDate;

    /// Parses `YYYYMMDD[.HHMMSS]`, including the legacy optional minus sign
    /// and short numeric clock suffix (which is interpreted as left-padded).
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let (negative, unsigned) = raw.strip_prefix('-').map_or((false, raw), |s| (true, s));
        let (date, clock) = match unsigned.split_once('.') {
            Some((date, clock)) if (1..=6).contains(&clock.len()) => (date, digits(clock)?),
            Some(_) => return Err(InvalidRenderDate),
            None => (unsigned, 0),
        };
        if date.len() != 8 || !date.bytes().all(|b| b.is_ascii_digit()) {
            return Err(InvalidRenderDate);
        }

        let year = digits(&date[..4])? * if negative { -1 } else { 1 };
        let month = digits(&date[4..6])?;
        let day = digits(&date[6..])?;
        let hour = clock / 10_000;
        let minute = clock / 100 % 100;
        let second = clock % 100;
        if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
            return Err(InvalidRenderDate);
        }
        let leap = year % 4 == 0 && (year < 1582 || year % 100 != 0 || year % 400 == 0);
        let month_days = match month {
            2 => 28 + i32::from(leap),
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if !(1..=month_days).contains(&day) {
            return Err(InvalidRenderDate);
        }

        let gregorian = (year, month, day) >= (1582, 10, 15);
        let (y, m) = if month < 3 {
            (year - 1, month + 12)
        } else {
            (year, month)
        };
        let correction = if gregorian {
            let century = y / 100;
            2 - century + century / 4
        } else {
            0
        };
        // Calendar terms are exact integers. Keep the legacy time-of-day
        // operation order, since regrouping the fractional day can round differently.
        let whole = (1461 * (y + 4716)).div_euclid(4) + (306_001 * (m + 1)) / 10_000;
        let fractional =
            ((f64::from(second) / 60.0 + f64::from(minute)) / 60.0 + f64::from(hour)) / 24.0;
        let day_with_time = f64::from(day) + fractional;
        Ok(Self(f64::from(correction + whole) + day_with_time - 1524.5))
    }
}

fn digits(s: &str) -> Result<i32, InvalidRenderDate> {
    s.bytes().try_fold(0, |n, b| {
        if b.is_ascii_digit() {
            Ok(n * 10 + i32::from(b - b'0'))
        } else {
            Err(InvalidRenderDate)
        }
    })
}
