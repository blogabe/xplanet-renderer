//! Near-Earth satellite selectors, orbit lookup and display overlays.

#![allow(
    clippy::collapsible_match,
    reason = "Keep the existing satellite record control flow."
)]
#![allow(
    clippy::large_enum_variant,
    reason = "Keep existing allocation behavior; change representation separately."
)]

use crate::{
    annotation::Ring,
    arcs::{Arc, ArcStyle},
    clock::SceneTime,
    colors::Palette,
    earth_geometry::{self, BodyGeometry, Geographic},
    markers::{Align, Label, Marker, Position, Record},
    orbit_deep::DeepOrbit,
    orbit_elements::{read_omm, read_tle, selector_id, OrbitElements},
    orbit_near::{GroundPoint, NearOrbit},
    math::{multiply_add, Rounding},
    projection::{SphereRotation},
    records,
};
use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, PI},
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Write},
    path::PathBuf,
};

const RAD: f64 = PI / 180.0;
const MAX_LINES: usize = 8192;
const MAX_ARCS: usize = 100_000;

/// A ready-to-draw near-Earth layer at one scene instant.
#[derive(Default)]
pub struct SatelliteOverlays {
    /// Current satellite markers with their requested radius.
    pub markers: Vec<(Record, f64)>,
    pub(crate) marker_locations: Vec<(PathBuf, usize)>,
    /// Sampled trails and altitude circles.
    pub arcs: Vec<Arc>,
    /// For each row, the [start, after trail, after circles] indices in arcs
    /// and whether a current marker was propagated. Projected views paint
    /// these in original row order.
    pub paint_sections: Vec<([usize; 3], bool)>,
    trail_files: Vec<(PathBuf, String)>,
}

impl SatelliteOverlays {
    /// Append the selected standalone trail reports; a write failure does
    /// not invalidate or remove the main frame.
    pub fn append_trail_reports(&mut self) {
        for (path, report) in self.trail_files.drain(..) {
            let append = || {
                match fs::symlink_metadata(&path) {
                    Ok(info) if !info.is_file() => return Err(invalid_trail_path()),
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
                if !file.metadata()?.is_file() {
                    return Err(invalid_trail_path());
                }
                file.write_all(report.as_bytes())
            };
            if let Err(e) = append() {
                eprintln!(
                    "Warning: Can't write satellite trail output {}: {e}",
                    path.display()
                );
            }
        }
    }
}

fn invalid_trail_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected a regular file, not a link or device",
    )
}

/// The annotation selector and its independently resolved orbital catalog.
pub struct Source {
    /// Satellite selector file, read in declared scene order.
    pub selector: PathBuf,
    /// The chosen TLE or OMM companion, if one was found.
    pub catalog: Option<PathBuf>,
}

/// Resolves the satellite camera from the same catalogs used by the marks.
pub fn camera_origin(
    sources: &[Source],
    id: u32,
    date: SceneTime,
    earth: BodyGeometry,
    mode: Rounding,
) -> io::Result<BodyGeometry> {
    let catalog = load_catalogs(sources, mode, false)?;
    let invalid = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
    let row = catalog
        .get(&id)
        .ok_or_else(|| invalid(format!("No orbital record for NORAD {id}")))?;
    camera_from_elements(row, date, earth, mode)
}

pub(crate) fn camera_from_elements(
    row: &OrbitElements,
    date: SceneTime,
    earth: BodyGeometry,
    mode: Rounding,
) -> io::Result<BodyGeometry> {
    let id = row.id;
    let invalid = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
    let mut model = Propagator::new(row, mode)
        .ok_or_else(|| invalid(format!("Invalid model for NORAD {id}")))?;
    let p = model
        .ground_at(date.julian_day())
        .ok_or_else(|| invalid(format!("Cannot propagate NORAD {id} at render time")))?;
    earth
        .with_observer(p.longitude, p.latitude, p.radius)
        .ok_or_else(|| invalid(format!("Invalid viewpoint for NORAD {id}")))
}

pub(crate) fn read_satellite_catalog(
    path: &std::path::Path,
    mode: Rounding,
    authored: bool,
) -> io::Result<crate::orbit_elements::OrbitCatalog> {
    #[cfg(feature = "png-codec")]
    let file = if authored {
        xplanet_receipt_fs::open_regular_data(path)?
    } else {
        File::open(path)?
    };
    #[cfg(not(feature = "png-codec"))]
    let file = {
        let _ = authored;
        File::open(path)?
    };
    let reader = BufReader::new(file);
    if path.extension().and_then(|v| v.to_str()) == Some("csv") {
        read_omm(reader, mode)
    } else {
        read_tle(reader)
    }
}

fn load_catalogs(
    sources: &[Source],
    mode: Rounding,
    authored: bool,
) -> io::Result<BTreeMap<u32, OrbitElements>> {
    let mut catalog = BTreeMap::new();
    for source in sources {
        let Some(path) = &source.catalog else {
            eprintln!(
                "Warning: Can't load TLE or OMM companion for {}",
                source.selector.display()
            );
            continue;
        };
        let rows = read_satellite_catalog(path, mode, authored);
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => {
                if authored && error.kind() != io::ErrorKind::NotFound {
                    return Err(io::Error::new(
                        error.kind(),
                        format!("{}: {error}", path.display()),
                    ));
                }
                eprintln!(
                    "Warning: Can't read satellite catalog {}: {error}",
                    path.display()
                );
                continue;
            }
        };
        for diagnostic in rows.diagnostics {
            eprintln!(
                "Warning: {}:{}: {}",
                path.display(),
                diagnostic.line,
                diagnostic.message
            );
        }
        if rows.records.is_empty() {
            eprintln!("Warning: No usable orbital records in {}", path.display());
        }
        for row in rows.records {
            catalog.entry(row.id).or_insert(row);
        }
    }
    Ok(catalog)
}

/// Default caption size when no authored label style is available.
pub(crate) const DEFAULT_CAPTION_SIZE: u32 = 12;

pub(crate) fn caption_size(value: &str) -> Option<u32> {
    value.parse::<u32>().ok().filter(|n| (1..=256).contains(n))
}

pub(crate) struct OverlayStyle {
    pub arc: ArcStyle,
    pub caption_size: u32,
    pub marker_color: [u8; 3],
}

/// Reads matching catalogs next to the selector files and samples a scene.
/// TLE takes precedence over OMM at each stem. A propagation session
/// preserves the legacy deep-space corrections across one trail.
pub fn load(
    selectors: &[Source],
    date: SceneTime,
    earth: BodyGeometry,
    palette: &Palette,
    default_style: ArcStyle,
    mode: Rounding,
    standalone: bool,
) -> io::Result<SatelliteOverlays> {
    load_styled(
        selectors,
        date,
        earth,
        palette,
        OverlayStyle {
            arc: default_style,
            caption_size: DEFAULT_CAPTION_SIZE,
            marker_color: [255, 0, 0],
        },
        mode,
        standalone,
        None,
    )
}

/// Located parse diagnostics shared by authored validation and rendering.
#[derive(Debug)]
pub(crate) struct SelectorDiagnostic {
    pub(crate) line: usize,
    pub(crate) code: &'static str,
    pub(crate) field: String,
    pub(crate) message: String,
    pub(crate) error: bool,
}

pub(crate) struct SelectorRow {
    pub(crate) line: usize,
    id: u32,
    pub(crate) title: Option<String>,
    pub(crate) image: Option<String>,
    pub(crate) font: Option<PathBuf>,
    font_size: u32,
    alignment: Align,
    trail: Trail,
    trail_output: Option<PathBuf>,
    circles: Vec<f64>,
    key: Option<[u8; 3]>,
    style: ArcStyle,
}

impl SelectorRow {
    #[cfg(feature = "png-codec")]
    pub(crate) fn same_import_semantics(&self, other: &Self) -> bool {
        self.line == other.line
            && self.id == other.id
            && self.title == other.title
            && self.image == other.image
            && self.font == other.font
            && self.font_size == other.font_size
            && self.alignment == other.alignment
            && self.trail == other.trail
            && self.trail_output == other.trail_output
            && self.circles == other.circles
            && self.key == other.key
            && self.style.color == other.style.color
            && self.style.thickness == other.style.thickness
            && self.style.spacing == other.style.spacing
    }
}

#[derive(Default)]
pub(crate) struct SelectorReport {
    pub(crate) rows: Vec<SelectorRow>,
    pub(crate) diagnostics: Vec<SelectorDiagnostic>,
}

/// Authored selectors and catalogs must remain within their project.
#[cfg(feature = "png-codec")]
pub(crate) fn authored_satellite_file(
    root: &std::path::Path,
    path: &std::path::Path,
) -> io::Result<PathBuf> {
    let boundary = root.canonicalize()?;
    let real = match path.canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            for ancestor in path.ancestors().take_while(|p| *p != root) {
                match ancestor.symlink_metadata() {
                    Ok(meta) if meta.is_symlink() => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "Unresolved satellite file link",
                        ))
                    }
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => (),
                }
            }
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    if !real.starts_with(&boundary) || !real.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Satellite file must be regular and inside its project",
        ));
    }
    Ok(real)
}

#[cfg(feature = "png-codec")]
pub(crate) fn check_authored_source(root: &std::path::Path, source: &Source) -> io::Result<()> {
    let invalid = |msg: &str| io::Error::new(io::ErrorKind::InvalidData, msg);
    for path in std::iter::once(&source.selector).chain(source.catalog.iter()) {
        if let Err(error) = authored_satellite_file(root, path) {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(invalid(&format!("{}: {error}", path.display())));
            }
        }
    }
    // A present but invalid higher-priority companion must not be
    // mistaken for ordinary producer absence.
    for suffix in [".tle", ".omm.csv"] {
        let mut name = source.selector.as_os_str().to_owned();
        name.push(suffix);
        let candidate = PathBuf::from(name);
        if source.catalog.as_ref() == Some(&candidate) {
            break;
        }
        if candidate.symlink_metadata().is_ok() {
            return Err(invalid(&format!(
                "{}: invalid satellite companion",
                candidate.display()
            )));
        }
    }
    Ok(())
}

pub(crate) fn read_selector(
    path: &std::path::Path,
    catalog: &BTreeMap<u32, OrbitElements>,
    palette: &Palette,
    defaults: &OverlayStyle,
    authored: bool,
    standalone: bool,
) -> io::Result<SelectorReport> {
    let invalid = |msg: &str| io::Error::new(io::ErrorKind::InvalidData, msg);
    let mut input = Vec::new();
    if !authored && !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "not a regular file",
        ));
    }
    #[cfg(feature = "png-codec")]
    let file = if authored {
        xplanet_receipt_fs::open_regular_data(path)?
    } else {
        File::open(path)?
    };
    #[cfg(not(feature = "png-codec"))]
    let file = File::open(path)?;
    file.take(4 * 1024 * 1024 + 1).read_to_end(&mut input)?;
    if input.len() > 4 * 1024 * 1024 {
        return Err(invalid("Satellite selector exceeds 4 MiB"));
    }
    let mut report = SelectorReport::default();
    for (i, bytes) in input.split_inclusive(|byte| *byte == b'\n').enumerate() {
        let line_num = i + 1;
        if i >= MAX_LINES {
            return Err(invalid("Satellite selector line limit exceeded"));
        }
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let text = std::str::from_utf8(bytes);
        let mut warn = |code, field: &str, msg: String, error| {
            report.diagnostics.push(SelectorDiagnostic {
                line: line_num,
                code,
                field: field.to_owned(),
                message: msg,
                error,
            });
        };
        if bytes.len() > records::ANNOTATION_MAX_BYTES {
            warn(
                "invalid_satellite",
                "",
                "Overlong satellite selector record".into(),
                authored,
            );
            continue;
        }
        let Ok(line) = text else {
            warn(
                "invalid_satellite",
                "",
                "Invalid UTF-8 in satellite selector".into(),
                authored,
            );
            continue;
        };
        let Some(fields) = records::tokens(line) else {
            warn(
                "invalid_satellite",
                "",
                "Invalid satellite selector row syntax".into(),
                authored,
            );
            continue;
        };
        if fields.is_empty() {
            continue;
        }
        let mut style = ArcStyle {
            color: defaults.marker_color,
            ..defaults.arc
        };
        let mut selected = None;
        let mut title = None::<String>;
        let mut image = None::<String>;
        let mut font = None::<PathBuf>;
        let mut font_size = defaults.caption_size;
        let mut alignment = Align::Right;
        let mut trail = Trail::default();
        let mut trail_output = None;
        let mut circles = Vec::new();
        let mut key = None;
        let mut missing = None;
        let mut id_count = 0;
        let mut explicit_title = false;
        let mut explicit_thickness = false;
        let mut current_field = String::new();
        let read = || -> io::Result<()> {
            let problem = invalid;
            for field in fields {
                current_field.clear();
                if let Some(id) = selector_id(field) {
                    id_count += 1;
                    if authored && id_count > 1 {
                        return Err(problem("Multiple catalog IDs in satellite selector"));
                    }
                    let Some(item) = catalog.get(&id) else {
                        missing = Some(id);
                        continue;
                    };
                    selected = Some(id);
                    if !authored && title.as_ref().is_none_or(String::is_empty) {
                        title = Some(item.name.clone());
                    }
                } else if let Some(n) = field
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| field.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
                {
                    current_field.push_str("title");
                    if authored && explicit_title {
                        return Err(problem("Multiple satellite titles"));
                    }
                    explicit_title = true;
                    title = Some(n.to_owned());
                } else if let Some((k, v)) = field.split_once('=') {
                    current_field.push_str(k);
                    let raw = v
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(v);
                    match k {
                        "image" => {
                            if authored && !records::portable_relative_path(raw) {
                                return Err(problem("Invalid satellite image path"));
                            }
                            image = Some(raw.to_owned());
                        }
                        "font" => {
                            if authored && !records::portable_relative_path(raw) {
                                return Err(problem("Invalid satellite font path"));
                            }
                            font = Some(raw.into());
                        }
                        "fontsize" => {
                            font_size = caption_size(raw)
                                .ok_or_else(|| problem("Invalid satellite fontsize"))?
                        }
                        "color" => {
                            style.color = palette.parse(raw).ok_or_else(|| {
                                problem("Invalid satellite color; named colors need a palette")
                            })?
                        }
                        "transparent" => {
                            key = Some(
                                crate::arcs::color(raw)
                                    .ok_or_else(|| problem("Invalid satellite transparency key"))?,
                            )
                        }
                        "thickness" | "arc_thickness" => {
                            if authored && explicit_thickness {
                                return Err(problem("Multiple satellite thickness settings"));
                            }
                            explicit_thickness = true;
                            style.thickness = crate::arcs::thickness(raw)
                                .ok_or_else(|| problem("Invalid satellite thickness"))?
                        }
                        "spacing" => {
                            style.spacing = finite(raw)
                                .filter(|d| (0.001..=360.0).contains(d))
                                .ok_or_else(|| problem("Invalid satellite arc spacing"))?
                                * RAD
                        }
                        "trail" => {
                            trail = Trail::parse(raw)
                                .ok_or_else(|| problem("Invalid satellite trail window"))?
                        }
                        "altcirc" | "circle" => circles.push(
                            (90.0
                                - finite(raw)
                                    .ok_or_else(|| problem("Invalid altitude circle"))?
                                    .abs()
                                    .min(90.0))
                                * RAD,
                        ),
                        "align" => {
                            alignment = match raw.bytes().next().map(|x| x.to_ascii_lowercase()) {
                                Some(b'r') => Align::Right,
                                Some(b'l') => Align::Left,
                                Some(b'a') => Align::Above,
                                Some(b'b') => Align::Below,
                                Some(b'c') => Align::Center,
                                _ => return Err(problem("Invalid satellite alignment")),
                            }
                        }
                        "trail_output" if authored => {
                            if raw.is_empty() {
                                return Err(problem("Invalid satellite trail_output"));
                            }
                            warn(
                                "unsupported_satellite_field",
                                k,
                                "Satellite trail_output is not applied in authored scenes".into(),
                                false,
                            );
                        }
                        "trail_output" if !raw.is_empty() && standalone => {
                            trail_output = Some(PathBuf::from(raw))
                        }
                        _ if authored => {
                            if k.is_empty()
                                || raw.is_empty()
                                || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            {
                                return Err(problem("Malformed satellite setting"));
                            }
                            warn(
                                "unknown_satellite_field",
                                k,
                                format!("Unknown satellite setting {k}; ignored"),
                                false,
                            );
                        }
                        _ => {}
                    }
                } else if authored {
                    return Err(problem("Unexpected satellite selector token"));
                }
            }
            Ok(())
        };
        if let Err(error) = read() {
            warn(
                "invalid_satellite",
                &current_field,
                error.to_string(),
                authored,
            );
            continue;
        }
        let Some(id) = selected else {
            let message = missing.map_or_else(
                || "Satellite row has no valid catalog ID".into(),
                |id| format!("No configured orbit records contain catalog ID {id}."),
            );
            warn(
                if missing.is_some() {
                    "unknown_satellite"
                } else {
                    "invalid_satellite"
                },
                "",
                message,
                authored && missing.is_none(),
            );
            continue;
        };
        if authored && !explicit_title {
            title = catalog.get(&id).map(|item| item.name.clone());
        }
        report.rows.push(SelectorRow {
            line: line_num,
            id,
            title,
            image,
            font,
            font_size,
            alignment,
            trail,
            trail_output,
            circles,
            key,
            style,
        });
    }
    Ok(report)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Keep the existing render context plus an explicit authored policy; geometry is unchanged."
)]
pub(crate) fn load_styled(
    selectors: &[Source],
    date: SceneTime,
    earth: BodyGeometry,
    palette: &Palette,
    defaults: OverlayStyle,
    mode: Rounding,
    standalone: bool,
    authored_root: Option<&std::path::Path>,
) -> io::Result<SatelliteOverlays> {
    let authored = authored_root.is_some();
    let invalid = |msg: &str| io::Error::new(io::ErrorKind::InvalidData, msg);
    #[cfg(feature = "png-codec")]
    if let Some(root) = authored_root {
        for source in selectors {
            check_authored_source(root, source)?;
        }
    }
    let catalog = load_catalogs(selectors, mode, authored)?;
    let mut result = SatelliteOverlays::default();
    let tick = date.unix_seconds();
    for source in selectors {
        let p = &source.selector;
        let report = match read_selector(p, &catalog, palette, &defaults, authored, standalone) {
            Ok(report) => report,
            Err(error) if !authored || error.kind() == io::ErrorKind::NotFound => {
                if error.to_string().contains("line limit") {
                    return Err(error);
                }
                eprintln!(
                    "Warning: Can't read satellite file {}: {error}",
                    p.display()
                );
                continue;
            }
            Err(error) => return Err(invalid(&format!("{}: {error}", p.display()))),
        };
        for diag in &report.diagnostics {
            let message = format!(
                "{}:{}: [{}] {}",
                p.display(),
                diag.line,
                diag.code,
                diag.message
            );
            if diag.error {
                return Err(invalid(&message));
            }
            eprintln!("Warning: {message}");
        }
        for row in report.rows {
            let SelectorRow {
                line,
                id,
                title,
                image,
                font,
                font_size,
                alignment,
                trail,
                mut trail_output,
                circles,
                key,
                style,
            } = row;
            let element = &catalog[&id];
            let mut session = match PropagationSession::new(element, tick, trail, mode) {
                Ok(session) => session,
                Err(error) => {
                    let error = invalid(&format!("{}:{line}: {error}", p.display()));
                    eprintln!("Warning: {error}; skipping record.");
                    continue;
                }
            };
            let start = session.start;
            let end = session.end;
            let convert = |point, time| {
                frame_point(point, time, trail.ground, earth, mode).ok_or_else(|| {
                    propagation_error(id, time, "Cannot project satellite trail sample")
                })
            };
            let mut last = match session.start().and_then(|point| convert(point, start)) {
                Ok(point) => point,
                Err(error) => {
                    let error = invalid(&format!("{}:{line}: {error}", p.display()));
                    eprintln!("Warning: {}:{line}: Cannot propagate satellite at trail start; skipping record. ({error})", p.display());
                    continue;
                }
            };
            if start == end {
                // With no active trail the documented effect is no report.
                trail_output = None;
            }
            let mut report = trail_output.as_ref().map(|_| {
                format!(
                    "BEGIN {}\t{}\n{:>12}{:>12}{:>12}{:>12}{:>30}\n",
                    element.name, element.id, "lat", "lon", "alt", "UNIX time", "UTC "
                )
            });
            let arc_start = result.arcs.len();
            if start < end {
                while let Some((t, point)) = session.next_trail() {
                    let point = match point.and_then(|point| convert(point, t)) {
                        Ok(point) => point,
                        Err(error) => {
                            if authored {
                                eprintln!("Warning: {}:{line}: {error}; retaining available trail samples.", p.display());
                            }
                            break;
                        }
                    };
                    if let Some(report) = report.as_mut() {
                        let _ = write!(
                            report,
                            "{:>12.3}{:>12.3}{:>12.3}{:>12}{:>30}",
                            point.latitude / RAD,
                            point.longitude / RAD,
                            6378.14 * (point.radius - 1.0),
                            t,
                            crate::clock::trail_utc(t)
                        );
                    }
                    let surface = |mut p: GroundPoint| {
                        if trail.ground {
                            p.radius = 1.0;
                        }
                        p
                    };
                    add_arc(&mut result.arcs, surface(last), surface(point), style)?;
                    last = point;
                }
            }
            if let (Some(path), Some(mut report)) = (trail_output, report) {
                let _ = writeln!(report, "END   {}\t{}", element.name, element.id);
                result.trail_files.push((path, report));
            }
            let now = match session.current() {
                Ok(point) => point,
                Err(error) => {
                    let error = invalid(&format!("{}:{line}: {error}", p.display()));
                    eprintln!("Warning: {error}; skipping current marker and altitude circles.");
                    let after_trail = result.arcs.len();
                    result
                        .paint_sections
                        .push(([arc_start, after_trail, after_trail], false));
                    continue;
                }
            };
            let radius = if trail.ground { 1.0 } else { now.radius };
            let label = title.filter(|s| !s.is_empty()).map(|text| Label {
                text,
                timezone: None,
                align: alignment,
                font,
                font_size,
                color: style.color,
                opacity: 1.0,
                outlined: true,
            });
            let symbol = image.is_none().then_some(Ring {
                radius: 2,
                color: style.color,
                outlined: true,
            });
            result.marker_locations.push((p.to_owned(), line));
            result.markers.push((
                Record {
                    marker: Marker {
                        position: Position::Surface {
                            latitude: now.latitude,
                            longitude: now.longitude,
                        },
                        image: image
                            .filter(|s| s != "none")
                            .map(PathBuf::from)
                            .unwrap_or_default(),
                        chroma_key: key,
                        controls: Default::default(),
                    },
                    symbol,
                    label,
                },
                radius,
            ));
            let after_trail = result.arcs.len();
            for a in circles {
                let separation = a - (a.sin() / radius).asin();
                if separation > 0.0 {
                    altitude_circle(&mut result.arcs, now, separation, style, mode)?;
                }
            }
            result
                .paint_sections
                .push(([arc_start, after_trail, result.arcs.len()], true));
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Trail {
    ground: bool,
    start: i64,
    end: i64,
    step: i64,
}
impl Default for Trail {
    fn default() -> Self {
        Self {
            ground: false,
            start: 0,
            end: 0,
            step: 1,
        }
    }
}
impl Trail {
    fn parse(raw: &str) -> Option<Self> {
        let mut fields = raw
            .strip_prefix('{')?
            .strip_suffix('}')?
            .split(',')
            .map(str::trim);
        let ground = match fields.next()?.bytes().next()?.to_ascii_lowercase() {
            b'g' => true,
            b'o' => false,
            _ => return None,
        };
        let start = fields.next()?.parse::<i64>().ok()?;
        let end = fields.next()?.parse::<i64>().ok()?;
        let step = fields.next()?.parse::<i64>().ok()?;
        (fields.next().is_none()
            && (-1_000_000..=1_000_000).contains(&start)
            && (start..=1_000_000).contains(&end)
            && (1..=1_000_000).contains(&step))
        .then_some(Self {
            ground,
            start,
            end,
            step,
        })
    }
}
fn add_arc(arcs: &mut Vec<Arc>, a: GroundPoint, b: GroundPoint, style: ArcStyle) -> io::Result<()> {
    if arcs.len() >= MAX_ARCS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Satellite trail segment limit exceeded",
        ));
    }
    arcs.push(Arc::between(
        [(a.latitude, a.longitude), (b.latitude, b.longitude)],
        [a.radius, b.radius],
        style,
    ));
    Ok(())
}
fn altitude_circle(
    arcs: &mut Vec<Arc>,
    center: GroundPoint,
    r: f64,
    mut style: ArcStyle,
    mode: Rounding,
) -> io::Result<()> {
    let rotation = SphereRotation::new(0.0, center.latitude, -center.longitude, mode);
    let (d, x) = r.sin_cos();
    style.spacing *= RAD;
    for sign in [1.0, -1.0] {
        let point = |y: f64| {
            let z = multiply_add(mode, -y, y, multiply_add(mode, -x, x, 1.0));
            let z = if z.abs() < 1e-5 { 0.0 } else { z };
            let (lon, lat) = rotation.rotate(
                rotation.to_surface,
                y.atan2(x),
                FRAC_PI_2 - (sign * z.sqrt()).acos(),
            );
            GroundPoint {
                latitude: lat,
                longitude: lon,
                radius: 1.0,
            }
        };
        let mut p = point(d);
        let mut t = 1.0;
        while t >= -1.0 {
            let q = point((FRAC_PI_2 * t).sin() * d);
            add_arc(arcs, p, q, style)?;
            p = q;
            t -= 0.1;
        }
    }
    Ok(())
}
/// One model and the complete ordered sample schedule. In particular, the
/// initial trail sample is always performed, even for an empty trail, before
/// the current marker sample; SDP4's correction cache depends on that order.
struct PropagationSession {
    model: Propagator,
    id: u32,
    tick: i64,
    start: i64,
    end: i64,
    step: i64,
    next: i64,
}

fn propagation_error(id: u32, epoch: i64, reason: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "{reason} for NORAD {id} at {} (Unix {epoch})",
            crate::clock::trail_utc(epoch).trim_end()
        ),
    )
}

impl PropagationSession {
    fn new(element: &OrbitElements, tick: i64, trail: Trail, mode: Rounding) -> io::Result<Self> {
        let start = tick + 60 * trail.start;
        let end = tick + 60 * trail.end;
        let step = 60 * trail.step;
        let model = Propagator::new(element, mode)
            .ok_or_else(|| propagation_error(element.id, tick, "Invalid satellite model"))?;
        Ok(Self {
            model,
            id: element.id,
            tick,
            start,
            end,
            step,
            next: start + step,
        })
    }
    fn at(&mut self, time: i64, reason: &str) -> io::Result<GroundPoint> {
        sample(&mut self.model, time).ok_or_else(|| propagation_error(self.id, time, reason))
    }
    fn start(&mut self) -> io::Result<GroundPoint> {
        self.at(self.start, "Cannot propagate satellite at trail start")
    }
    fn next_trail(&mut self) -> Option<(i64, io::Result<GroundPoint>)> {
        if self.next > self.end {
            return None;
        }
        let t = self.next;
        self.next += self.step;
        Some((t, self.at(t, "Cannot propagate satellite trail sample")))
    }
    fn current(&mut self) -> io::Result<GroundPoint> {
        self.at(self.tick, "Cannot propagate satellite at render time")
    }
}

/// Check the same ordered propagation samples used by the renderer, but
/// without painting or writing trail output. Bound aggregate trail work too.
#[cfg(feature = "png-codec")]
pub(crate) fn validate_epoch(
    row: &SelectorRow,
    catalog: &BTreeMap<u32, OrbitElements>,
    date: SceneTime,
    mode: Rounding,
    segments: &mut usize,
) -> io::Result<()> {
    let element = catalog.get(&row.id).ok_or_else(|| {
        propagation_error(row.id, date.unix_seconds(), "No satellite orbital record")
    })?;
    let mut session = PropagationSession::new(element, date.unix_seconds(), row.trail, mode)?;
    session.start()?;
    while let Some((epoch, point)) = session.next_trail() {
        point?;
        *segments += 1;
        if *segments > MAX_ARCS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "Satellite trail segment limit exceeded for NORAD {} at {epoch}",
                    row.id
                ),
            ));
        }
    }
    session.current()?;
    Ok(())
}

fn sample(model: &mut Propagator, seconds: i64) -> Option<GroundPoint> {
    model.ground_at(SceneTime::from_unix_seconds(seconds).ok()?.julian_day())
}
fn frame_point(
    p: GroundPoint,
    seconds: i64,
    ground: bool,
    earth: BodyGeometry,
    mode: Rounding,
) -> Option<GroundPoint> {
    if ground {
        return Some(p);
    }
    let origin = earth_geometry::scene_at(
        SceneTime::from_unix_seconds(seconds).ok()?,
        Geographic {
            latitude: 0.0,
            longitude: 0.0,
        },
        mode,
    )?;
    let here = origin.surface_point(p.longitude, p.latitude, p.radius);
    let target = std::array::from_fn(|i| (here[i] - origin.center[i]) + earth.center[i]);
    let geo = earth.world_to_geographic(target);
    let d: [f64; 3] = std::array::from_fn(|i| target[i] - earth.center[i]);
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let radius = m(d[2], d[2], m(d[0], d[0], d[1] * d[1])).sqrt() / earth.radius_au;
    Some(GroundPoint {
        latitude: geo.latitude,
        longitude: geo.longitude,
        radius,
    })
}
fn finite(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

enum Propagator {
    Near(NearOrbit),
    Deep(DeepOrbit),
}
impl Propagator {
    fn new(e: &OrbitElements, mode: Rounding) -> Option<Self> {
        NearOrbit::new(e, mode)
            .map(Self::Near)
            .or_else(|| DeepOrbit::new(e, mode).map(Self::Deep))
    }
    fn ground_at(&mut self, jd: f64) -> Option<GroundPoint> {
        match self {
            Self::Near(o) => o.ground_at(jd),
            Self::Deep(o) => o.ground_at(jd),
        }
    }
}
