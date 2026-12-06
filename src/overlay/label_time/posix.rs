//! Recurring rules from the POSIX footer of a TZif v2+ file.

use chrono::{DateTime, Datelike, Days, NaiveDate, Utc};

#[derive(Clone, Copy)]
enum Day {
    Month { month: u32, week: u32, weekday: u32 },
    Julian(u32),
    Ordinal(u32),
}

struct Transition {
    day: Day,
    seconds: i32,
}

impl Transition {
    fn utc(&self, year: i32, before: i32) -> Option<i64> {
        let first = NaiveDate::from_ymd_opt(year, 1, 1)?;
        let date = match self.day {
            Day::Month {
                month,
                week,
                weekday,
            } => {
                let month_start = NaiveDate::from_ymd_opt(year, month, 1)?;
                let start_weekday = month_start.weekday().num_days_from_sunday();
                let mut ordinal = 1 + (weekday + 7 - start_weekday) % 7 + (week - 1) * 7;
                if week == 5 && NaiveDate::from_ymd_opt(year, month, ordinal).is_none() {
                    ordinal -= 7;
                }
                NaiveDate::from_ymd_opt(year, month, ordinal)?
            }
            Day::Julian(n) => {
                let leap_day = first.leap_year() && n >= 60;
                first.checked_add_days(Days::new(u64::from(n - 1 + u32::from(leap_day))))?
            }
            Day::Ordinal(n) => first.checked_add_days(Days::new(u64::from(n)))?,
        };
        Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp() + i64::from(self.seconds - before))
    }
}

fn take_while<'a>(input: &mut &'a str, test: impl Fn(u8) -> bool) -> &'a str {
    let len = input.bytes().take_while(|&byte| test(byte)).count();
    let (result, rest) = input.split_at(len);
    *input = rest;
    result
}

fn name<'a>(input: &mut &'a str) -> Option<&'a str> {
    let value = if let Some(rest) = input.strip_prefix('<') {
        let (name, tail) = rest.split_once('>')?;
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-'))
        {
            return None;
        }
        *input = tail;
        name
    } else {
        take_while(input, |b| b.is_ascii_alphabetic())
    };
    (value.len() >= 3).then_some(value)
}

fn number(input: &mut &str, min: u32, max: u32) -> Option<u32> {
    let n = take_while(input, |b| b.is_ascii_digit()).parse().ok()?;
    (min..=max).contains(&n).then_some(n)
}

fn time(input: &mut &str, max_hours: u32) -> Option<i32> {
    let sign = match input.as_bytes().first()? {
        b'+' => {
            *input = &input[1..];
            1
        }
        b'-' => {
            *input = &input[1..];
            -1
        }
        _ => 1,
    };
    let mut result = number(input, 0, max_hours)? * 3600;
    for unit in [60, 1] {
        let Some(rest) = input.strip_prefix(':') else {
            break;
        };
        *input = rest;
        result += unit * number(input, 0, 59)?;
    }
    Some(sign * result as i32)
}

fn transition(input: &mut &str) -> Option<Transition> {
    let day = match input.as_bytes().first()? {
        b'M' => {
            *input = &input[1..];
            let month = number(input, 1, 12)?;
            *input = input.strip_prefix('.')?;
            let week = number(input, 1, 5)?;
            *input = input.strip_prefix('.')?;
            let weekday = number(input, 0, 6)?;
            Day::Month {
                month,
                week,
                weekday,
            }
        }
        b'J' => {
            *input = &input[1..];
            Day::Julian(number(input, 1, 365)?)
        }
        _ => Day::Ordinal(number(input, 0, 365)?),
    };
    let seconds = if let Some(rest) = input.strip_prefix('/') {
        *input = rest;
        time(input, 167)?
    } else {
        2 * 3600
    };
    Some(Transition { day, seconds })
}

/// POSIX offsets are west of UTC, the opposite of offsets stored in TZif.
/// Transition times use the wall clock immediately before the transition.
pub(super) fn at(mut input: &str, second: i64) -> Option<(i32, &str)> {
    let standard_name = name(&mut input)?;
    let standard_offset = -time(&mut input, 24)?;
    let standard = (standard_offset, standard_name);
    if input.is_empty() {
        return Some(standard);
    }
    let dst_name = name(&mut input)?;
    let dst_offset = if input.starts_with(',') {
        standard_offset + 3600
    } else {
        -time(&mut input, 24)?
    };
    input = input.strip_prefix(',')?;
    let start = transition(&mut input)?;
    input = input.strip_prefix(',')?;
    let end = transition(&mut input)?;
    if !input.is_empty() {
        return None;
    }

    let year = DateTime::<Utc>::from_timestamp(second, 0)?.year();
    // Include adjacent years: in the Southern Hemisphere the DST season
    // spans New Year, and signed transition hours can cross a year boundary.
    let mut latest = None;
    for year in year - 1..=year + 1 {
        for (at, is_dst, zone) in [
            (
                start.utc(year, standard_offset),
                true,
                (dst_offset, dst_name),
            ),
            (end.utc(year, dst_offset), false, standard),
        ] {
            if let Some(at) = at {
                if at <= second && latest.is_none_or(|(prev, _)| (at, is_dst) > prev) {
                    latest = Some(((at, is_dst), zone));
                }
            }
        }
    }
    latest.map(|(_, zone)| zone)
}

#[cfg(test)]
mod tests {
    use super::at;

    fn epoch(date: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(date)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn northern_dst_uses_the_offset_before_each_transition() {
        let rule = "EST5EDT,M3.2.0,M11.1.0";
        assert_eq!(
            at(rule, epoch("2040-01-02T12:00:00Z")),
            Some((-18_000, "EST"))
        );
        assert_eq!(
            at(rule, epoch("2040-07-02T12:00:00Z")),
            Some((-14_400, "EDT"))
        );
        assert_eq!(
            at(rule, epoch("2040-11-04T06:00:00Z")),
            Some((-18_000, "EST"))
        );
    }

    #[test]
    fn julian_and_zero_based_ordinal_rules_treat_leap_day_differently() {
        let second = epoch("2040-02-29T12:00:00Z");
        assert_eq!(at("STD0DST,J60/0,J61/0", second), Some((0, "STD")));
        assert_eq!(at("STD0DST,59/0,60/0", second), Some((3600, "DST")));
    }
}
