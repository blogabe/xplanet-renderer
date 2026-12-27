//! The supported legacy marker syntax and geographic or pixel placement.

use std::{
    io::{self, BufRead, Read},
    path::PathBuf,
};

/// The three coordinate systems supported by icon-only scenes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    /// Latitude north and longitude east, in radians.
    Surface {
        /// Latitude north.
        latitude: f64,
        /// Longitude east.
        longitude: f64,
    },
    /// The planetographic direction of another named body's center.
    /// Resolution requires the host body and frame ephemeris.
    Body {
        /// Named celestial body.
        body: crate::earth_geometry::SceneBody,
        /// Optional explicit coordinates, for the same-body compatibility form.
        coordinates: [Option<f64>; 2],
        /// Number of coordinate columns preceding the legacy position setting.
        preceding: usize,
    },
    /// Pixel x/y, with negative indices relative to the far edges if enabled.
    Pixel {
        /// Horizontal location.
        x: f64,
        /// Vertical location.
        y: f64,
        /// Offset negative coordinates by the canvas dimension.
        relative: bool,
    },
}

/// Optional row-level placement controls, distinct from body-level visibility.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkerControls {
    /// Explicit radial distance in that body's equatorial radii.
    pub radius: Option<f64>,
    /// Minimum projected body radius as a fraction of canvas height.
    pub min_radius: Option<f64>,
    /// Maximum projected body radius as a fraction of canvas height.
    pub max_radius: Option<f64>,
    /// Original locale request, not applied by this renderer.
    pub language: Option<String>,
}

impl MarkerControls {
    /// Original marker visibility limits are inclusive; sky markers have no body.
    pub fn visible_at_body_radius(&self, pixels: f64, height: u32) -> bool {
        pixels <= 0.0
            || (self
                .min_radius
                .is_none_or(|minimum| pixels >= minimum * f64::from(height))
                && self
                    .max_radius
                    .is_none_or(|maximum| pixels <= maximum * f64::from(height)))
    }
}

/// A parsed marker. Image names are resolved by the scene, not by this parser.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// Screen or geographic coordinates.
    pub position: Position,
    /// Image file to draw.
    pub image: PathBuf,
    /// Optional exact RGB transparency key.
    pub chroma_key: Option<[u8; 3]>,
    /// Per-row radius, limiting projected size, and locale request.
    pub controls: MarkerControls,
}

impl Marker {
    /// Resolve a marker to the nearest pixel if the projection shows it.
    pub fn pixel_center(
        &self,
        width: u32,
        height: u32,
        locate: impl FnOnce(f64, f64) -> Option<(f64, f64)>,
    ) -> Option<(i32, i32)> {
        let (x, y) = match self.position {
            Position::Surface {
                latitude,
                longitude,
            } => locate(longitude, latitude)?,
            Position::Body { .. } => return None, // resolved by the scene before projection
            Position::Pixel { x, y, relative } => (
                x + if relative && x < 0.0 {
                    f64::from(width)
                } else {
                    0.0
                },
                y + if relative && y < 0.0 {
                    f64::from(height)
                } else {
                    0.0
                },
            ),
        };
        let nearest = |value: f64| {
            let rounded = (value + 0.5).floor();
            (f64::from(i32::MIN)..=f64::from(i32::MAX))
                .contains(&rounded)
                .then_some(rounded as i32)
        };
        Some((nearest(x)?, nearest(y)?))
    }
}

/// Fixed text alignment around a marker anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Choose an alignment to minimize overlap.
    #[default]
    Auto,
    /// Begin just right of the anchor.
    Right,
    /// End just left of the anchor.
    Left,
    /// Center horizontally and place above the anchor.
    Above,
    /// Center horizontally and place below the anchor.
    Below,
    /// Center at the anchor.
    Center,
}

impl Align {
    /// Computes the center-left offset for the given text and icon boxes.
    pub fn offset(self, (w, h): (i64, i64), (icon_w, icon_h): (i64, i64)) -> (i64, i64) {
        match self {
            Self::Auto | Self::Right => (icon_w / 2 + 2, 0),
            Self::Left => (-(icon_w / 2 + w + 2), 0),
            Self::Above => (-w / 2, -(icon_h + h) / 2 - 2),
            Self::Below => (-w / 2, (icon_h + h) / 2 + 2),
            Self::Center => (-w / 2, 0),
        }
    }
}

/// Text fields from a legacy marker.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// UTF-8 text to render.
    pub text: String,
    /// The optional timezone used when formatting a timestamp label.
    pub timezone: Option<String>,
    /// Selected placement relative to the marker.
    pub align: Align,
    /// Optional face path.
    pub font: Option<PathBuf>,
    /// Requested font size, pixels.
    pub font_size: u32,
    /// RGB foreground.
    pub color: [u8; 3],
    /// Label opacity, 0.0 to 1.0.
    pub opacity: f64,
    /// Draw the four black passes around the text.
    pub outlined: bool,
}

/// A marker record with an image, accompanying text, or text alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Anchor plus optional icon path. The empty path explicitly means no icon.
    pub marker: Marker,
    /// A ring symbol if no image directive was supplied.
    pub symbol: Option<crate::annotation::Ring>,
    /// Optional text label.
    pub label: Option<Label>,
}

/// Reads only ordinary image icons, rejecting labels and symbol requests.
pub fn read_icons(reader: impl BufRead) -> io::Result<Vec<Marker>> {
    read_markers(reader)?
        .into_iter()
        .map(|record| {
            if record.label.is_some() || record.symbol.is_some() {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "text and symbols are unsupported in icon-only mode",
                ))
            } else {
                Ok(record.marker)
            }
        })
        .collect()
}

/// Reads bounded legacy marker file records, including explicit text and image
/// icons and legacy integer-prefix symbol sizes.
pub fn read_markers(reader: impl BufRead) -> io::Result<Vec<Record>> {
    read_markers_with_colors(reader, &crate::colors::Palette::default())
}

/// Default label and symbol style inherited from the configured body.
#[derive(Clone)]
pub struct MarkerStyle {
    /// RGB color for markers without a row-specific color.
    pub color: [u8; 3],
    /// Per-body font path.
    pub font: Option<PathBuf>,
    /// Default point size.
    pub font_size: u32,
    /// Resolved size for authored rows that opt into accent text.
    pub accent_font_size: Option<u32>,
}
impl Default for MarkerStyle {
    fn default() -> Self {
        Self {
            color: [255, 0, 0],
            font: None,
            font_size: 12,
            accent_font_size: None,
        }
    }
}

/// Reads marker records using a specific scene color table.
pub fn read_markers_with_colors(
    reader: impl BufRead,
    palette: &crate::colors::Palette,
) -> io::Result<Vec<Record>> {
    read_marker_rows(reader, palette, &MarkerStyle::default(), false, false)
        .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

/// Reads markers while respecting their configured default symbol and font styles.
pub fn read_markers_with_style(
    reader: impl BufRead,
    palette: &crate::colors::Palette,
    style: &MarkerStyle,
) -> io::Result<Vec<Record>> {
    read_marker_rows(reader, palette, style, true, false)
        .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

#[cfg(feature = "png-codec")]
pub(crate) fn read_legacy_markers_located(
    reader: impl BufRead,
    palette: &crate::colors::Palette,
    style: &MarkerStyle,
) -> io::Result<Vec<crate::records::Located<Record>>> {
    read_marker_rows(reader, palette, style, true, false)
}

#[cfg(feature = "png-codec")]
#[cfg(test)]
pub(crate) fn read_authored_markers(
    reader: impl BufRead,
    palette: &crate::colors::Palette,
    style: &MarkerStyle,
) -> io::Result<Vec<Record>> {
    read_authored_markers_located(reader, palette, style)
        .map(|rows| rows.into_iter().map(|r| r.value).collect())
}

#[cfg(feature = "png-codec")]
pub(crate) fn read_authored_markers_located(
    reader: impl BufRead,
    palette: &crate::colors::Palette,
    style: &MarkerStyle,
) -> io::Result<Vec<crate::records::Located<Record>>> {
    read_marker_rows(reader, palette, style, false, true)
}

fn read_marker_rows(
    reader: impl BufRead,
    palette: &crate::colors::Palette,
    style: &MarkerStyle,
    recover: bool,
    located: bool,
) -> io::Result<Vec<crate::records::Located<Record>>> {
    const MAX_FILE: u64 = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    reader.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "marker file exceeds 4 MiB",
        ));
    }
    if located {
        crate::records::check_authored_rows(
            &bytes,
            crate::records::ANNOTATION_MAX_BYTES,
            "marker",
        )?;
    } else if !recover {
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        if text
            .split('\n')
            .any(|line| line.len() > crate::records::ANNOTATION_MAX_BYTES)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "overlong marker record",
            ));
        }
    }
    let mut list = Vec::new();
    for (i, line) in
        crate::records::annotation_rows(&bytes, "marker", crate::records::ANNOTATION_MAX_BYTES)
    {
        let current = std::cell::Cell::new("");
        let bad = || {
            let message = format!("unsupported marker at line {}", i + 1);
            if located {
                crate::records::record_error("invalid_annotation", i + 1, current.get(), message)
            } else {
                io::Error::new(io::ErrorKind::InvalidData, message)
            }
        };
        let mut read = || -> io::Result<()> {
            let fields = crate::records::tokens(line).ok_or_else(bad)?;
            if fields.is_empty() {
                return Ok(());
            }
            let number = |field: &str| {
                field
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(bad)
            };
            let mut coords = [0.0; 2];
            let mut count = 0;
            let fields_names = ["first_coordinate", "second_coordinate"];
            let (mut position, mut image, mut key, mut text) = (None, None, None, None);
            let mut named = None;
            let mut controls = MarkerControls::default();
            let mut align = None;
            let mut timezone = None;
            let mut symbol_size = 2;
            let (mut font, mut color, mut opacity, mut outlined) =
                (style.font.clone(), style.color, 1.0, true);
            let mut font_size = None;
            let mut accent = false;
            let mut seen = std::collections::HashSet::new();
            for field in fields {
                current.set("record");
                if let Some(label) = field
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| field.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
                {
                    current.set("title");
                    if text.replace(label).is_some() && !recover {
                        return Err(bad());
                    }
                    continue;
                }
                let Some((name, value)) = field.split_once('=') else {
                    current.set(fields_names.get(count).copied().unwrap_or("record"));
                    if count >= coords.len() {
                        return Err(bad());
                    }
                    coords[count] = number(if count == 0 {
                        field.trim_end_matches(',')
                    } else {
                        field
                    })?;
                    count += 1;
                    continue;
                };
                current.set(name);
                let canonical = if name == "min_radius_for_markers" {
                    "min_radius"
                } else {
                    name
                };
                if !seen.insert(canonical)
                    && (!recover
                        || !matches!(
                            canonical,
                            "image"
                                | "font"
                                | "fontsize"
                                | "color"
                                | "transparent"
                                | "align"
                                | "symbolsize"
                                | "opacity"
                                | "outlined"
                        ))
                {
                    return Err(bad());
                }
                let path_value = value
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(value);
                match name {
                    "position"
                        if matches!(value, "pixel" | "absolute")
                            || (recover
                                && (value.starts_with("pi") || value.starts_with("abs"))) =>
                    {
                        position = Some(value == "pixel" || (recover && value.starts_with("pi")));
                    }
                    "position" => {
                        let body = crate::earth_geometry::SceneBody::all()
                            .find(|body| body.name().eq_ignore_ascii_case(value))
                            .ok_or_else(|| {
                                if located {
                                    crate::records::record_error("invalid_annotation", i+1, "position",
                                        format!("Unknown named marker body {value:?}; use a full catalogue body name, not a random, NAIF, or pseudo-body selector"))
                                } else { bad() }
                            })?;
                        named = Some((body, count));
                    }
                    "radius" | "min_radius" | "min_radius_for_markers" | "max_radius" => {
                        let amount = number(value)?;
                        if !(0.0..=1e6).contains(&amount) {
                            return Err(bad());
                        }
                        match canonical {
                            "radius" => controls.radius = Some(amount),
                            "min_radius" => controls.min_radius = Some(amount),
                            "max_radius" => controls.max_radius = Some(amount),
                            _ => unreachable!(),
                        }
                    }
                    "lang"
                        if !path_value.is_empty()
                            && path_value.len() <= 128
                            && path_value
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"_.@-".contains(&b)) =>
                    {
                        controls.language = Some(path_value.to_owned())
                    }
                    "image" if value == "none" => image = Some(PathBuf::new()),
                    "image" if !value.is_empty() => {
                        let p = PathBuf::from(path_value);
                        if !p.extension().is_some_and(|ext| {
                            [
                                "png", "jpg", "jpeg", "tif", "tiff", "gif", "pbm", "pgm", "ppm",
                                "pnm",
                            ]
                            .into_iter()
                            .any(|format| ext.eq_ignore_ascii_case(format))
                        }) {
                            return Err(bad());
                        }
                        image = Some(p);
                    }
                    "transparent" => key = Some(crate::arcs::color(value).ok_or_else(bad)?),
                    "align" => {
                        align = Some(if recover {
                            match value.as_bytes().first().map(u8::to_ascii_lowercase) {
                                Some(b'r') => Align::Right,
                                Some(b'l') => Align::Left,
                                Some(b'a') => Align::Above,
                                Some(b'b') => Align::Below,
                                Some(b'c') => Align::Center,
                                _ => return Err(bad()),
                            }
                        } else {
                            match value.to_ascii_lowercase().as_str() {
                                "right" => Align::Right,
                                "left" => Align::Left,
                                "above" => Align::Above,
                                "below" => Align::Below,
                                "center" => Align::Center,
                                _ => return Err(bad()),
                            }
                        })
                    }
                    "color" => color = palette.annotation_color(value, "marker", i + 1, bad)?,
                    "symbolsize" => {
                        // The renderer reads an integer prefix from this field.
                        let positive = value.strip_prefix('+').unwrap_or(value);
                        let digits = positive.bytes().take_while(u8::is_ascii_digit).count();
                        symbol_size = if let Some(negative) = value.strip_prefix('-') {
                            if !negative.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                                return Err(bad());
                            }
                            2
                        } else {
                            positive[..digits]
                                .parse::<u32>()
                                .ok()
                                .filter(|n| *n <= 1024)
                                .ok_or_else(bad)?
                        };
                    }
                    "fontrole" if !recover && value == "accent" => accent = true,
                    "fontsize" => {
                        font_size = Some(
                            value
                                .parse::<u32>()
                                .ok()
                                .filter(|n| (1..=256).contains(n))
                                .ok_or_else(bad)?,
                        );
                    }
                    "timezone" if !path_value.is_empty() => timezone = Some(path_value.to_owned()),
                    "font" => font = Some(PathBuf::from(path_value)),
                    "opacity" => {
                        opacity = f64::from(value.parse::<i32>().map_err(|_| bad())?.clamp(0, 100))
                            / 100.0
                    }
                    "outlined" if recover => {
                        match value.as_bytes().first().map(u8::to_ascii_lowercase) {
                            Some(b'f') => outlined = false,
                            Some(b't') => {}
                            _ => return Err(bad()),
                        }
                    }
                    "outlined" if matches!(value, "false" | "true") => outlined = value == "true",
                    _ => return Err(bad()),
                }
            }
            if (named.is_none() && count != coords.len())
                || (named.is_some() && located && count == 1)
            {
                current.set(fields_names[count]);
                return Err(bad());
            }
            if located
                && controls
                    .min_radius
                    .zip(controls.max_radius)
                    .is_some_and(|(lo, hi)| lo > hi)
            {
                current.set("max_radius");
                return Err(bad());
            }
            let [a, b] = coords;
            current.set("position");
            let position = match (position, named) {
                (None, Some((body, preceding))) => {
                    if count > 0 && !(-90.0..=90.0).contains(&a)
                        || count > 1 && !(-360.0..=360.0).contains(&b)
                    {
                        return Err(bad());
                    }
                    Position::Body {
                        body,
                        coordinates: [
                            (count > 0).then(|| a.to_radians()),
                            (count > 1).then(|| b.to_radians()),
                        ],
                        preceding,
                    }
                }
                (Some(relative), None) => Position::Pixel {
                    x: b,
                    y: a,
                    relative,
                },
                (None, None) if (-90.0..=90.0).contains(&a) && (-360.0..=360.0).contains(&b) => {
                    Position::Surface {
                        latitude: a.to_radians(),
                        longitude: b.to_radians(),
                    }
                }
                _ => return Err(bad()),
            };
            let symbol = image.is_none().then_some(crate::annotation::Ring {
                radius: symbol_size,
                color,
                outlined,
            });
            let image = image.unwrap_or_default();
            let label = if let Some(text) = text.filter(|s| !s.is_empty()) {
                Some(Label {
                    text: text.to_owned(),
                    timezone,
                    align: align.unwrap_or_default(),
                    font,
                    font_size: font_size.unwrap_or(if accent {
                        style.accent_font_size.unwrap_or(style.font_size)
                    } else {
                        style.font_size
                    }),
                    color,
                    opacity,
                    outlined,
                })
            } else if image.as_os_str().is_empty() && symbol.is_none() {
                current.set("image");
                return Err(bad());
            } else {
                None
            };
            list.push(crate::records::Located {
                line: i + 1,
                value: Record {
                    marker: Marker {
                        position,
                        image,
                        chroma_key: key,
                        controls,
                    },
                    symbol,
                    label,
                },
            });
            Ok(())
        };
        if let Err(error) = read() {
            if located && crate::colors::Palette::unknown_authored_color_line(&error).is_some() {
                return Err(crate::records::record_error(
                    "invalid_annotation_color",
                    i + 1,
                    "color",
                    error.to_string(),
                ));
            }
            if !recover || crate::colors::Palette::unknown_authored_color_line(&error).is_some() {
                return Err(error);
            }
            eprintln!("Warning: {error}; skipping record.");
        }
    }
    Ok(list)
}
