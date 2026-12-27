//! Legacy geographic arcs and subpixel strokes for projected scenes.

use crate::math::multiply_add as madd;

use crate::{annotation::RgbaImage, math::Rounding};
use std::{
    f64::consts::{PI, TAU},
    io::{self, Read},
};

/// Stroke styling inherited by a projected arc file.
#[derive(Clone, Copy, Debug)]
pub struct ArcStyle {
    /// RGB stroke color.
    pub color: [u8; 3],
    /// Width in pixels after clamping to the legacy maximum.
    pub thickness: u32,
    /// Sample separation, radians.
    pub spacing: f64,
}

impl Default for ArcStyle {
    fn default() -> Self {
        Self {
            color: [255; 3],
            thickness: 1,
            spacing: 0.1_f64.to_radians(),
        }
    }
}

/// A great-circle segment for an Earth map.
#[derive(Clone, Copy, Debug)]
pub struct Arc {
    endpoints: [(f64, f64); 2],
    // Keep an omitted endpoint distinct from an explicit unit radius.
    radii: [Option<f64>; 2],
    style: ArcStyle,
}

/// Reads legacy positive integer prefixes and caps them at 128 pixels.
pub fn thickness(value: &str) -> Option<u32> {
    let value = value.trim_start();
    let digits = value.strip_prefix('+').unwrap_or(value);
    if !digits.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    let parsed = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0_u32, |n, b| (n * 10 + u32::from(b - b'0')).min(128));
    (parsed > 0).then_some(parsed)
}

/// Reads an RGB triple in braces or the native 0xRRGGBB syntax.
pub fn color(value: &str) -> Option<[u8; 3]> {
    if let Some(hex) = value.strip_prefix("0x").filter(|s| s.len() == 6) {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    let mut fields = value
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split(',')
        .map(|x| x.trim().parse::<u8>());
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some(Ok(r)), Some(Ok(g)), Some(Ok(b)), None) => Some([r, g, b]),
        _ => None,
    }
}

/// Parses tracks against the scene's named color table.
pub fn read_arcs_with_colors(
    reader: impl Read,
    style: ArcStyle,
    palette: &crate::colors::Palette,
) -> io::Result<Vec<Arc>> {
    read_arcs_bounded(
        reader,
        style,
        palette,
        crate::records::ANNOTATION_MAX_BYTES,
        false,
    )
    .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

#[cfg(feature = "png-codec")]
pub(crate) fn read_authored_ground_arcs(
    reader: impl Read,
    style: ArcStyle,
    palette: &crate::colors::Palette,
) -> io::Result<Vec<Arc>> {
    read_arcs_bounded(
        reader,
        style,
        palette,
        crate::records::ANNOTATION_MAX_BYTES,
        true,
    )
    .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

/// Read command-line sky arcs with the original smaller record buffer.
pub fn read_sky_arcs(
    reader: impl Read,
    style: ArcStyle,
    palette: &crate::colors::Palette,
) -> io::Result<Vec<Arc>> {
    read_arcs_bounded(reader, style, palette, 255, false)
        .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

/// Load a bounded authored sky segment list without silently dropping invalid records.
pub(crate) fn read_authored_sky_arcs(
    bytes: &[u8],
    palette: &crate::colors::Palette,
) -> io::Result<Vec<Arc>> {
    let style = ArcStyle {
        color: [128; 3],
        ..ArcStyle::default()
    };
    read_arcs_bounded(bytes, style, palette, 255, true)
        .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

fn read_arcs_bounded(
    reader: impl Read,
    style: ArcStyle,
    palette: &crate::colors::Palette,
    max: usize,
    strict: bool,
) -> io::Result<Vec<crate::records::Located<Arc>>> {
    const MAX_BYTES: u64 = 4 * 1024 * 1024;
    if !(0.001_f64.to_radians()..=TAU).contains(&style.spacing) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid default arc spacing",
        ));
    }
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "arc file exceeds 4 MiB",
        ));
    }
    if strict {
        crate::records::check_authored_rows(&bytes, max, "arc")?;
    }
    let mut arcs = Vec::new();
    for (i, line) in crate::records::annotation_rows(&bytes, "arc", max) {
        let current = std::cell::Cell::new("");
        let bad = || {
            let message = format!("unsupported arc at line {}", i + 1);
            if strict {
                crate::records::record_error("invalid_annotation", i + 1, current.get(), message)
            } else {
                io::Error::new(io::ErrorKind::InvalidData, message)
            }
        };
        let mut read = || -> io::Result<()> {
            let tokens = crate::records::tokens(line).ok_or_else(bad)?;
            if tokens.is_empty() {
                return Ok(());
            }
            let number = |v: &str, range: std::ops::RangeInclusive<f64>| {
                v.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && range.contains(n))
                    .ok_or_else(bad)
            };
            let mut coords = [0.0; 4];
            let mut count = 0;
            let fields = ["latitude1", "longitude1", "latitude2", "longitude2"];
            let mut style = style;
            let mut radii = [None, None];
            let mut radius_count = 0;
            let mut explicit_thickness = false;
            for token in tokens {
                current.set(fields.get(count).copied().unwrap_or("record"));
                let Some((key, value)) = token.split_once('=') else {
                    if count >= coords.len() {
                        return Err(bad());
                    }
                    let limit = if count % 2 == 0 { 90.0 } else { 360.0 };
                    coords[count] = number(token, -limit..=limit)?.to_radians();
                    count += 1;
                    continue;
                };
                current.set(key);
                match key {
                    "radius" if radius_count < 2 => {
                        radii[radius_count] = Some(number(value, 0.0..=1e6)?);
                        radius_count += 1;
                    }
                    "color" => style.color = palette.annotation_color(value, "arc", i + 1, bad)?,
                    "thickness" | "arc_thickness" => {
                        if strict && explicit_thickness {
                            return Err(bad());
                        }
                        explicit_thickness = true;
                        style.thickness = thickness(value).ok_or_else(bad)?;
                    }
                    "spacing" => style.spacing = number(value, 0.001..=360.0)?.to_radians(),
                    _ => return Err(bad()),
                }
            }
            if count != coords.len() {
                current.set(fields[count]);
                return Err(bad());
            }
            let endpoints = [(coords[0], coords[1]), (coords[2], coords[3])];
            arcs.push(crate::records::Located {
                line: i + 1,
                value: Arc {
                    endpoints,
                    radii,
                    style,
                },
            });
            Ok(())
        };
        if let Err(error) = read() {
            if strict && crate::colors::Palette::unknown_authored_color_line(&error).is_some() {
                return Err(crate::records::record_error(
                    "invalid_annotation_color",
                    i + 1,
                    "color",
                    error.to_string(),
                ));
            }
            if strict || crate::colors::Palette::unknown_authored_color_line(&error).is_some() {
                return Err(error);
            }
            eprintln!("Warning: {error}; skipping record.");
        }
    }
    Ok(arcs)
}

impl Arc {
    #[cfg(feature = "png-codec")]
    pub(crate) fn same_import_semantics(&self, other: &Self) -> bool {
        self.endpoints == other.endpoints
            && self.radii == other.radii
            && self.style.color == other.style.color
            && self.style.thickness == other.style.thickness
            && self.style.spacing == other.style.spacing
    }
    pub(crate) fn sky_stroke(
        self,
        project: impl Fn(f64, f64) -> Option<[f64; 3]>,
    ) -> Option<Stroke> {
        let [(lat0, lon0), (lat1, lon1)] = self.endpoints;
        let [x0, y0, z0] = project(lon0, lat0)?;
        let [x1, y1, z1] = project(lon1, lat1)?;
        if z0 <= 0. || z1 <= 0. {
            return None;
        }
        Some(Stroke {
            depth: 0.5 * (z0 + z1),
            from: [x1, y1],
            to: [x0, y0],
            style: self.style,
        })
    }

    pub(crate) fn between(endpoints: [(f64, f64); 2], radii: [f64; 2], style: ArcStyle) -> Self {
        Self {
            endpoints,
            radii: radii.map(Some),
            style,
        }
    }

    /// The original renderer resolves omitted radii at each endpoint's
    /// planetographic latitude, then interpolates those two values along
    /// the great circle. Explicit endpoints are not changed.
    pub(crate) fn with_surface_radii(mut self, radius: impl Fn(f64) -> f64) -> Self {
        for (value, (latitude, _)) in self.radii.iter_mut().zip(self.endpoints) {
            if value.is_none() {
                *value = Some(radius(latitude));
            }
        }
        self
    }

    /// Draws arc segments that are visible, skipping screen-spanning jumps.
    pub fn draw_projected(
        self,
        frame: &mut RgbaImage,
        locate: impl Fn(f64, f64) -> Option<(f64, f64)>,
        wraps: bool,
        mode: Rounding,
    ) {
        self.segments(
            |lon, lat, _| locate(lon, lat).map(|(x, y)| [x, y, 0.0]),
            mode,
            |stroke| {
                stroke.draw(frame, wraps, mode);
                Some(())
            },
        );
    }

    pub(crate) fn segments(
        self,
        locate: impl Fn(f64, f64, f64) -> Option<[f64; 3]>,
        mode: Rounding,
        mut commit: impl FnMut(Stroke) -> Option<()>,
    ) -> Option<()> {
        let [(lat1, lon1), (lat2, lon2)] = self.endpoints;
        let [radius1, radius2] = self.radii.map(|value| value.unwrap_or(1.0));
        let (s1, c1) = pair(lat1);
        let (s2, c2) = pair(lat2);
        let delta = lon1 - lon2;
        let m = |a: f64, b: f64, c: f64| madd(mode, a, b, c);
        let cd = scalar_cos(delta);
        let distance = m(s1, s2, (c1 * c2) * cd).clamp(-1.0, 1.0).acos();
        let course = (delta.sin() * c2).atan2(m(c1, s2, -((s1 * c2) * cd))) % TAU;
        let (st, ct) = pair(course);
        let mut previous: Option<[f64; 3]> = None;
        let mut previous_length = 0.0;
        let mut d: f64 = 0.0;
        while d < distance {
            let (sd, cd) = pair(d);
            let lat = m(s1, cd, c1 * sd * ct).asin();
            let advance = ((st * sd) * c1).atan2(m(-s1, lat.sin(), cd));
            let lon = (lon1 - advance + PI) % TAU - PI;
            let radius = radius1 + (radius2 - radius1) * d / distance;
            let current = locate(lon, lat, radius);
            if let (Some(curr), Some(prev)) = (current, previous) {
                let (near, far) = if prev[2] > curr[2] {
                    (curr, prev)
                } else {
                    (prev, curr)
                };
                let (dx, dy) = (far[0] - near[0], far[1] - near[1]);
                let length = m(dy, dy, dx * dx);
                if length < 10.0 * previous_length {
                    commit(Stroke {
                        depth: curr[2],
                        from: [far[0], far[1]],
                        to: [near[0], near[1]],
                        style: self.style,
                    })?;
                }
                previous_length = length;
            }
            previous = current;
            d += self.style.spacing;
        }
        Some(())
    }
}

/// Draw a straight stroke between two already projected pixel coordinates.
pub fn draw_pixel_segment(
    frame: &mut RgbaImage,
    from: [f64; 2],
    to: [f64; 2],
    style: ArcStyle,
    mode: Rounding,
) {
    if from.into_iter().chain(to).all(f64::is_finite) {
        Stroke {
            from,
            to,
            style,
            depth: 0.,
        }
        .draw(frame, false, mode);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Stroke {
    pub(crate) depth: f64,
    pub(crate) from: [f64; 2],
    pub(crate) to: [f64; 2],
    pub(crate) style: ArcStyle,
}

impl Stroke {
    pub(crate) fn draw(self, frame: &mut RgbaImage, wraps: bool, mode: Rounding) {
        let width = f64::from(frame.dimensions().0);
        let ([x0, y0], [x1, y1]) = (self.from, self.to);
        self.style.draw_line(frame, self.from, self.to, mode);
        if wraps {
            let (left0, left1) = (x0 - width, x1 - width);
            self.style.draw_line(frame, [left0, y0], [left1, y1], mode);
            self.style.draw_line(
                frame,
                [left0 + 2.0 * width, y0],
                [left1 + 2.0 * width, y1],
                mode,
            );
        }
    }
}

impl ArcStyle {
    pub(crate) fn draw_line(
        self,
        frame: &mut RgbaImage,
        [x0, y0]: [f64; 2],
        [x1, y1]: [f64; 2],
        mode: Rounding,
    ) {
        let (w, h) = frame.dimensions();
        let (w, h) = (f64::from(w), f64::from(h));
        if (x0 < 0.0 && x1 < 0.0)
            || (x0 >= w && x1 >= w)
            || (y0 < 0.0 && y1 < 0.0)
            || (y0 >= h && y1 >= h)
        {
            return;
        }
        let m = |a: f64, b: f64, c: f64| madd(mode, a, b, c);
        let mut brush = |x, y, sx, sy| {
            let mut i = 0.0;
            let half = 0.5 * f64::from(self.thickness.clamp(1, 128) - 1);
            while i <= half {
                frame.blend_subpixel(m(i, sx, x), m(i, sy, y), self.color, mode);
                if i > 0.0 {
                    frame.blend_subpixel(m(-i, sx, x), m(-i, sy, y), self.color, mode);
                }
                i += 0.25;
            }
        };
        if x0 == x1 {
            let mut y = y0.min(y1);
            while y < y0.max(y1) {
                brush(x0, y, 1.0, 0.0);
                y += 1.0;
            }
        } else if y0 == y1 {
            let mut x = x0.min(x1);
            while x < x0.max(x1) {
                brush(x, y0, 0.0, 1.0);
                x += 1.0;
            }
        } else {
            let (dx, dy) = (x1 - x0, y1 - y0);
            let slope = dy / dx;
            let hyp = m(dy, dy, dx * dx).sqrt();
            let (sx, sy) = (dy / hyp, -dx / hyp);
            if slope.abs() < 1.0 {
                let (mut x, mut y, mut stop) = if x0 > x1 { (x1, y1, x0) } else { (x0, y0, x1) };
                if x < 0.0 {
                    y = m(-slope, x, y);
                    x = 0.0;
                }
                if stop >= w {
                    stop = w - 1.0;
                }
                while x < stop {
                    brush(x, y, sx, sy);
                    x += 1.0;
                    y += slope;
                }
            } else {
                let (mut x, mut y, mut stop) = if y0 > y1 { (x1, y1, y0) } else { (x0, y0, y1) };
                if y < 0.0 {
                    x -= y / slope;
                    y = 0.0;
                }
                if stop >= h {
                    stop = h - 1.0;
                }
                while y < stop {
                    brush(x, y, sx, sy);
                    y += 1.0;
                    x += 1.0 / slope;
                }
            }
        }
    }
}

#[inline(never)]
fn pair(angle: f64) -> (f64, f64) {
    angle.sin_cos()
}

#[inline(never)]
fn scalar_cos(angle: f64) -> f64 {
    angle.cos()
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;

    #[test]
    fn omitted_surface_radii_are_resolved_at_endpoints_only() {
        let arc = Arc {
            endpoints: [(0.25, 0.5), (-0.75, 1.0)],
            radii: [None, Some(0.0)],
            style: ArcStyle::default(),
        };
        let resolved = arc.with_surface_radii(|latitude| {
            assert_eq!(latitude, 0.25);
            0.95
        });
        assert_eq!(resolved.radii, [Some(0.95), Some(0.0)]);
        let explicit = Arc::between(arc.endpoints, [1.0, 1.2], arc.style)
            .with_surface_radii(|_| panic!("explicit radii must not be resolved"));
        assert_eq!(explicit.radii, [Some(1.0), Some(1.2)]);
    }
}
