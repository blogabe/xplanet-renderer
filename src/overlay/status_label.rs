//! Content and time formatting for a legacy Earth status label.

#![allow(
    clippy::too_many_arguments,
    reason = "Keep the existing parity interfaces; parameter-object refactors are separate work."
)]

use crate::{
    clock::SceneTime,
    earth_geometry::{EarthGeometry, Geographic},
};
use chrono::{DateTime, Local, Utc};
use std::{fmt::Write, io};

/// Format the scene time for the UTC or local label.
pub fn date_string(date: SceneTime, pattern: &str, utc: bool) -> io::Result<String> {
    let datetime: DateTime<Utc> = DateTime::from_timestamp(date.unix_seconds(), 0)
        .ok_or_else(|| io::Error::other("date outside supported status-label range"))?;
    let mut rendered = String::new();
    if utc {
        write!(rendered, "{}", datetime.format(pattern))
            .map_err(|_| io::Error::other("unsupported status-label date format"))?;
    } else {
        match crate::marker_time::format_host(pattern, date.unix_seconds()) {
            Ok(local) => rendered = local,
            Err(e) if pattern.contains("%Z") => return Err(e),
            Err(_) => write!(
                rendered,
                "{}",
                datetime.with_timezone(&Local).format(pattern)
            )
            .map_err(|_| io::Error::other("unsupported status-label date format"))?,
        }
    }
    if rendered.len() > 510 {
        return Err(io::Error::other("status-label date exceeds size limit"));
    }
    Ok(rendered)
}

/// Builds the status lines using the resolved target and camera geometry.
pub fn lines(
    geometry: EarthGeometry,
    view_geometry: EarthGeometry,
    dimensions: (u32, u32),
    radius: f64,
    perspective: bool,
    planet_name: &str,
    origin: Option<&str>,
    named_origin: bool,
    opposite: bool,
    orbital_plane: Option<bool>,
    title: Option<&str>,
    time: String,
    altitude: bool,
) -> Vec<String> {
    let look = if let Some(raw) = title.filter(|s| !s.is_empty()) {
        let mut result = String::new();
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%' {
                match chars.peek() {
                    Some('t') => {
                        chars.next();
                        result.push_str(planet_name);
                    }
                    Some('o') => {
                        chars.next();
                        result.push_str(origin.unwrap_or("%o"));
                    }
                    Some('%') => {
                        chars.next();
                        result.push('%');
                    }
                    _ => result.push(c),
                }
            } else {
                result.push(c);
            }
        }
        result
    } else if let Some(below) = orbital_plane.filter(|_| perspective) {
        format!(
            "{planet_name} from {}",
            if below { "below" } else { "above" }
        )
    } else if perspective && named_origin && opposite {
        format!("{} from behind {planet_name}", origin.unwrap_or(""))
    } else if perspective && named_origin {
        format!("{planet_name} seen from {}", origin.unwrap_or(""))
    } else {
        planet_name.to_owned()
    };
    let coordinate = |name, point: Geographic| {
        let rad = std::f64::consts::PI / 180.0;
        let latitude = point.latitude / rad;
        let mut longitude = point.longitude / rad;
        if longitude > 180.0 {
            longitude -= 360.0;
        }
        let ns = if latitude < 0.0 { 'S' } else { 'N' };
        let ew = if longitude < 0.0 { 'W' } else { 'E' };
        if !matches!(
            geometry.body,
            crate::earth_geometry::SceneBody::Earth | crate::earth_geometry::SceneBody::Moon
        ) {
            return format!(
                "{name} {:4.1} {ns} {:5.1}",
                latitude.abs(),
                point.longitude / rad
            );
        }
        format!(
            "{name} {:4.1} {ns} {:5.1} {ew}",
            latitude.abs(),
            longitude.abs()
        )
    };
    let mut lines = vec![look, time, coordinate("obs", geometry.observer)];
    if geometry.body != crate::earth_geometry::SceneBody::Sun {
        lines.push(coordinate("sun", geometry.sun));
    }
    if perspective {
        let (distance, _, illumination) = geometry.label_view(dimensions, radius, altitude);
        let (_, fov, _) = view_geometry.label_view(dimensions, radius, false);
        let field = if fov > 1.0 {
            format!("fov {fov:.1} degrees")
        } else if fov * 60.0 > 1.0 {
            format!("fov {:.1} arc minutes", fov * 60.0)
        } else if fov * 3600.0 > 1.0 {
            format!("fov {:.1} arc seconds", fov * 3600.0)
        } else {
            format!("fov {:.1} milliarc seconds", fov * 3600000.0)
        };
        let caption = if altitude { "altitude" } else { "distance" };
        let dist = if distance < 1e6 {
            format!("{caption} {distance:.0} km")
        } else if distance < 1e9 {
            format!("{caption} {:.2} million km", distance / 1e6)
        } else {
            format!("{caption} {:.2} billion km", distance / 1e9)
        };
        lines.extend([field, dist]);
        if geometry.body != crate::earth_geometry::SceneBody::Sun {
            lines.push(format!("illumination {illumination:.1} %"));
        }
    }
    lines
}

/// Status of a view aimed at a coordinate or a spacecraft instead of a body.
pub fn xyz_lines(
    time: String,
    title: Option<&str>,
    fov: f64,
    distance: Option<f64>,
) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(title) = title.filter(|s| !s.is_empty()) {
        lines.push(title.replace("%%", "%"));
    }
    lines.push(time);
    let degrees = fov.to_degrees();
    lines.push(if degrees > 1.0 {
        format!("fov {degrees:.1} degrees")
    } else if degrees * 60. > 1. {
        format!("fov {:.1} arc minutes", degrees * 60.)
    } else if degrees * 3600. > 1. {
        format!("fov {:.1} arc seconds", degrees * 3600.)
    } else {
        format!("fov {:.1} milliarc seconds", degrees * 3600000.)
    });
    if let Some(km) = distance {
        lines.push(if km < 1e6 {
            format!("distance {km:.0} km")
        } else if km < 1e9 {
            format!("distance {:.2} million km", km / 1e6)
        } else {
            format!("distance {:.2} billion km", km / 1e9)
        });
    }
    lines
}
