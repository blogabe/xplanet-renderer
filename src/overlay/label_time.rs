//! Marker and host time-zone formatting without changing process TZ.
mod posix;

use chrono::{
    DateTime, FixedOffset, Utc,
    format::{Fixed, Item, StrftimeItems},
};
use std::{
    fmt::Write as _,
    io::{self, Read},
    path::{Component, Path},
};

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid timezone data")
}

struct Block {
    leap: usize,
    time: usize,
    kind: usize,
    chars: usize,
    standard: usize,
    utc: usize,
}
impl Block {
    fn parse(data: &[u8], header: usize) -> Option<Self> {
        if data.get(header..header + 4)? != b"TZif" {
            return None;
        }
        let read = |offset| {
            data.get(header + offset..header + offset + 4)
                .and_then(|n| n.try_into().ok())
                .map(u32::from_be_bytes)
                .map(|n| n as usize)
        };
        Some(Self {
            utc: read(20)?,
            standard: read(24)?,
            leap: read(28)?,
            time: read(32)?,
            kind: read(36)?,
            chars: read(40)?,
        })
    }
    fn length(&self, width: usize) -> usize {
        self.time * (width + 1)
            + self.kind * 6
            + self.chars
            + self.leap * (width + 4)
            + self.standard
            + self.utc
    }
}
fn zone_at(bytes: &[u8], second: i64) -> Option<(i32, &str)> {
    let mut header = 0;
    let mut width = 4;
    let mut block = Block::parse(bytes, header)?;
    if bytes
        .get(4)
        .is_some_and(|v| matches!(v, b'2' | b'3' | b'4'))
    {
        header = 44 + block.length(width);
        width = 8;
        block = Block::parse(bytes, header)?;
    }
    let start = header + 44;
    let block_end = start + block.length(width);
    bytes.get(start..block_end)?;
    let end = start + block.time * width;
    let mut kind = 0;
    let mut after_last_transition = true;
    for i in 0..block.time {
        let row = start + i * width;
        let transition = if width == 8 {
            i64::from_be_bytes(bytes.get(row..row + 8)?.try_into().ok()?)
        } else {
            i64::from(i32::from_be_bytes(
                bytes.get(row..row + 4)?.try_into().ok()?,
            ))
        };
        if transition >= second {
            after_last_transition = false;
        }
        if transition > second {
            break;
        }
        kind = usize::from(*bytes.get(end + i)?);
    }
    if width == 8 && after_last_transition {
        let footer = bytes
            .get(block_end..)?
            .strip_prefix(b"\n")?
            .strip_suffix(b"\n")?;
        if !footer.is_empty() {
            return posix::at(std::str::from_utf8(footer).ok()?, second);
        }
    }
    if kind >= block.kind {
        return None;
    }
    let kind_start = end + block.time;
    let record = kind_start + kind * 6;
    let offset = i32::from_be_bytes(bytes.get(record..record + 4)?.try_into().ok()?);
    let abbrev = usize::from(*bytes.get(record + 5)?);
    let table = kind_start + 6 * block.kind;
    let names = bytes.get(table + abbrev..table + block.chars)?;
    let name = std::str::from_utf8(names.split(|b| *b == 0).next()?).ok()?;
    Some((offset, name))
}

/// Format a scene instant in an IANA timezone from system zoneinfo or the embedded Windows database.
pub fn format_named(label: &str, zone: &str, seconds: i64) -> io::Result<String> {
    // UTC needs no operating-system TZif database (plain Windows has none).
    if zone == "UTC" {
        return format_offset(label, seconds, 0, "UTC");
    }
    let path = Path::new(zone);
    if zone.is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid IANA time zone {zone:?}"),
        ));
    }
    #[cfg(not(windows))]
    return format_file(label, &Path::new("/usr/share/zoneinfo").join(path), seconds)
        .map_err(|e| io::Error::new(e.kind(), format!("time zone {zone:?}: {e}")));
    #[cfg(windows)]
    {
        let (_, bytes) = jiff_tzdb::get(zone).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("unknown IANA time zone {zone:?}"),
            )
        })?;
        format_tzif(label, bytes, seconds)
            .map_err(|e| io::Error::new(e.kind(), format!("time zone {zone:?}: {e}")))
    }
}

pub(crate) fn format_host(label: &str, seconds: i64) -> io::Result<String> {
    let zone = std::env::var("TZ");
    let (rendered, warning) = format_host_or_utc(label, seconds, zone)?;
    if let Some(warning) = warning {
        eprintln!("Warning: {warning}");
    }
    Ok(rendered)
}

fn format_host_or_utc(
    label: &str,
    seconds: i64,
    zone: Result<String, std::env::VarError>,
) -> io::Result<(String, Option<String>)> {
    // Validate the pattern before attempting any fallbacks, so a malformed
    // format is reported as a format error and not as a timezone failure.
    let utc = format_offset(label, seconds, 0, "UTC")
        .map_err(|_| io::Error::other("unsupported status-label date format"))?;
    let source = match &zone {
        Ok(zone) => format!("TZ={zone:?}"),
        #[cfg(not(windows))]
        Err(std::env::VarError::NotPresent) => "host time zone (/etc/localtime)".to_owned(),
        #[cfg(windows)]
        Err(std::env::VarError::NotPresent) => "Windows local time zone".to_owned(),
        Err(std::env::VarError::NotUnicode(_)) => "non-UTF-8 TZ".to_owned(),
    };
    match format_host_zone(label, seconds, zone) {
        Ok(local) => Ok((local, None)),
        Err(error) => {
            // Mark UTC even when the user's selected pattern has no zone.
            let utc = if StrftimeItems::new(label)
                .any(|item| matches!(item, Item::Fixed(Fixed::TimezoneName)))
            {
                utc
            } else {
                format!("{utc} (UTC)")
            };
            Ok((
                utc,
                Some(format!("could not use {source}: {error}; showing UTC")),
            ))
        }
    }
}

fn format_host_zone(
    label: &str,
    seconds: i64,
    zone: Result<String, std::env::VarError>,
) -> io::Result<String> {
    match zone {
        Ok(zone) => {
            let name = zone.strip_prefix(':').unwrap_or(&zone);
            if name.is_empty() {
                return format_offset(label, seconds, 0, "UTC");
            }
            if Path::new(name).is_absolute() {
                return format_file(label, Path::new(name), seconds);
            }
            match format_named(label, name, seconds) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let (offset, abbreviation) = posix::at(name, seconds).ok_or(error)?;
                    format_offset(label, seconds, offset, abbreviation)
                }
                result => result,
            }
        }
        #[cfg(not(windows))]
        Err(std::env::VarError::NotPresent) => {
            format_file(label, Path::new("/etc/localtime"), seconds)
        }
        #[cfg(windows)]
        Err(std::env::VarError::NotPresent) => {
            // Windows local time is provided by the OS, not /etc/localtime.
            // Chrono's Windows offset supplies a numeric value for %Z.
            let utc: DateTime<Utc> = DateTime::from_timestamp(seconds, 0).ok_or_else(broken)?;
            let local = utc.with_timezone(&chrono::Local);
            let mut output = String::new();
            write!(&mut output, "{}", local.format(label)).map_err(io::Error::other)?;
            Ok(output)
        }
        Err(_) => Err(broken()),
    }
}

fn format_file(label: &str, path: &Path, seconds: i64) -> io::Result<String> {
    let read_zone = || {
        let mut bytes = Vec::new();
        // An explicit host TZ file may be a symlink, but never a pipe or device.
        xplanet_receipt_fs::open_regular_data(path)?
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 1024 * 1024 {
            return Err(broken());
        }
        format_tzif(label, &bytes, seconds)
    };
    read_zone().map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}

fn format_tzif(label: &str, bytes: &[u8], seconds: i64) -> io::Result<String> {
    let (offset, name) = zone_at(bytes, seconds).ok_or_else(broken)?;
    format_offset(label, seconds, offset, name)
}

fn format_offset(label: &str, seconds: i64, offset: i32, name: &str) -> io::Result<String> {
    let time: DateTime<Utc> = DateTime::from_timestamp(seconds, 0).ok_or_else(broken)?;
    let timestamp = time.with_timezone(&FixedOffset::east_opt(offset).ok_or_else(broken)?);
    let fields = StrftimeItems::new(label).map(|token| match token {
        Item::Fixed(Fixed::TimezoneName) => Item::Literal(name),
        other => other,
    });
    let mut output = String::new();
    write!(&mut output, "{}", timestamp.format_with_items(fields)).map_err(io::Error::other)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::{format_host_or_utc, format_host_zone, format_named, zone_at};

    #[test]
    fn utc_formats_without_a_zoneinfo_file() {
        let format = "%Y-%m-%d %H:%M:%S %Z %z";
        let expected = "1970-01-01 00:00:00 UTC +0000";
        assert_eq!(format_named(format, "UTC", 0).unwrap(), expected);
        assert_eq!(
            format_host_zone(format, 0, Ok("UTC".to_owned())).unwrap(),
            expected
        );
    }

    #[test]
    fn explicit_host_posix_rules_preserve_abbreviations_and_offsets() {
        let pattern = "%Y-%m-%d %H:%M %Z %z";
        let rule = "PST8PDT,M3.2.0,M11.1.0";
        for (second, expected) in [
            (1_767_225_600, "2025-12-31 16:00 PST -0800"),
            (1_782_864_000, "2026-06-30 17:00 PDT -0700"),
        ] {
            let (rendered, warning) =
                format_host_or_utc(pattern, second, Ok(rule.to_owned())).unwrap();
            assert_eq!(rendered, expected);
            assert!(warning.is_none());
        }
        assert_eq!(
            format_host_zone("%H:%M %Z", 0, Ok("<+0530>-5:30".to_owned())).unwrap(),
            "05:30 +0530"
        );
    }

    #[test]
    fn bad_host_zone_warns_and_visibly_labels_the_utc_fallback() {
        let zone = Ok("NoSuch/Zone".to_owned());
        let (rendered, warning) = format_host_or_utc("%H:%M", 0, zone.clone()).unwrap();
        assert_eq!(rendered, "00:00 (UTC)");
        assert!(warning.unwrap().contains("NoSuch/Zone"));
        assert_eq!(
            format_host_or_utc("%H:%M %Z", 0, zone.clone()).unwrap().0,
            "00:00 UTC"
        );
        assert!(format_host_or_utc("%Q", 0, zone)
            .unwrap_err()
            .to_string()
            .contains("format"));
        let error = format_named("%H:%M %Z", "NoSuch/Zone", 0).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert!(error.to_string().contains("NoSuch/Zone"));
    }

    #[cfg(unix)]
    #[test]
    fn absolute_host_tzif_paths_and_colon_prefix_work() {
        let path = std::env::temp_dir().join(format!("xplanet-host-zone-{}", std::process::id()));
        std::fs::write(&path, fixture("<+0530>-5:30")).unwrap();
        let position = 1_767_225_600;
        for prefix in ["", ":"] {
            let zone = format!("{prefix}{}", path.display());
            let (rendered, warning) =
                format_host_or_utc("%H:%M %Z %z", position, Ok(zone)).unwrap();
            assert_eq!(rendered, "05:30 +0530 +0530");
            assert!(warning.is_none());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_named_markers_use_iana_time_without_system_files() {
        let format = "%Y-%m-%d %H:%M %Z %z";
        assert_eq!(
            format_named(format, "Pacific/Auckland", 1_767_225_600).unwrap(),
            "2026-01-01 13:00 NZDT +1300"
        );
        assert_eq!(
            format_named(format, "Pacific/Auckland", 1_782_864_000).unwrap(),
            "2026-07-01 12:00 NZST +1200"
        );
        assert_eq!(
            format_named(format, "Pacific/NoSuchCity", 0)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_without_tz_uses_the_host_offset() {
        let format = "%Y-%m-%d %H:%M:%S %Z %z";
        let seconds = 1_800_000_000;
        let local = chrono::DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(
            format_host_zone(format, seconds, Err(std::env::VarError::NotPresent)).unwrap(),
            local.format(format).to_string()
        );
    }

    fn fixture(footer: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        for width in [4, 8] {
            bytes.extend_from_slice(b"TZif2");
            bytes.extend_from_slice(&[0; 15]);
            // No leap corrections; one transition and one local time type.
            for count in [0_u32, 0, 0, 1, 1, 4] {
                bytes.extend_from_slice(&count.to_be_bytes());
            }
            bytes.extend_from_slice(&[0; 8][..width]);
            bytes.push(0);
            bytes.extend_from_slice(&3600_i32.to_be_bytes());
            bytes.extend_from_slice(b"\0\0OLD\0");
        }
        bytes.extend_from_slice(format!("\n{footer}\n").as_bytes());
        bytes
    }

    #[test]
    fn tzif_footer_repeats_southern_dst_beyond_the_final_transition() {
        let bytes = fixture("NZST-12NZDT,M9.5.0,M4.1.0/3");
        for (second, expected) in [
            (0, (3600, "OLD")),
            (2_208_942_000, (46_800, "NZDT")), // Southern summer crosses New Year.
            (2_216_815_199, (46_800, "NZDT")), // Last tick before DST ends.
            (2_216_815_200, (43_200, "NZST")),
            (2_229_180_315, (43_200, "NZST")), // August 2040, standard time.
            (2_232_539_999, (43_200, "NZST")), // Last tick before DST resumes.
            (2_232_540_000, (46_800, "NZDT")),
        ] {
            assert_eq!(zone_at(&bytes, second), Some(expected), "{second}");
        }
    }

    #[test]
    fn tzif_footer_supports_fixed_offsets_and_empty_footer() {
        let bytes = fixture("<+0545>-5:45");
        assert_eq!(zone_at(&bytes, 2_229_180_315), Some((20_700, "+0545")));
        assert_eq!(zone_at(&fixture(""), 2_229_180_315), Some((3600, "OLD")));
    }
}
