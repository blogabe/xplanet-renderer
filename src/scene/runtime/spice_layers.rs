//! Scene annotations driven by the optional native ephemeris provider.
use xplanet_native_math::LegacyFma;

use super::{Options, PreparedMarker, invalid, markers, number, prepare_marker, resolve, unquote};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};
use crate::{
    annotation::Ring,
    arcs::{ArcStyle, color, thickness},
    earth_geometry::{self, BodyGeometry, Geographic, SceneBody, SceneEphemeris},
    projection::Rounding,
    records::{Located, check_authored_rows, locate_record_error, record_error, tokens},
};

pub(super) struct Spot {
    pub position: Option<[f64; 3]>,
    pub reference: BodyGeometry,
    pub mark: PreparedMarker,
}

pub(super) struct TrailSegment {
    pub owner: usize,
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub reference: BodyGeometry,
    pub style: ArcStyle,
}

#[derive(Default)]
pub(super) struct Layer {
    pub points: Vec<Spot>,
    pub segments: Vec<TrailSegment>,
    pub warnings: Vec<crate::records::RecordProblem>,
}

pub(super) const MAX_FILE: u64 = 1024 * 1024;
pub(super) const MAX_ROW: usize = 510;
const MAX_POINTS: usize = 8192;
const MAX_SEGMENTS: usize = 65536;

fn problem(strict: bool, line: usize, field: &str, message: impl Into<String>) -> io::Error {
    if strict {
        record_error("invalid_annotation", line, field, message)
    } else {
        invalid(message.into())
    }
}

fn located_error(error: io::Error, file: &Path) -> io::Error {
    locate_record_error(error, file, "layers.spice_annotations")
}

/// Authored annotations never use the legacy search chain or discover
/// companion .krn files. Each selected file is explicit and project-local.
pub(super) fn compile_paths(root: &Path, names: &[String]) -> io::Result<Vec<PathBuf>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    if !cfg!(feature = "cspice") {
        return Err(invalid(
            "scene SPICE requires a build with the cspice feature",
        ));
    }
    if names.len() > 8 {
        return Err(invalid(
            "layers.spice_annotations accepts at most eight files",
        ));
    }
    let root = root.canonicalize()?;
    let mut paths = Vec::new();
    for name in names {
        let path = PathBuf::from(super::document::bundle_path(
            &root,
            name,
            "layers.spice_annotations",
        )?);
        if paths.contains(&path)
            || path
                .canonicalize()
                .map_err(|error| invalid(format!("layers.spice_annotations {name}: {error}")))?
                != path
            || !path.is_file()
        {
            return Err(invalid("layers.spice_annotations requires distinct regular project-local files without symlinks"));
        }
        paths.push(path);
    }
    // Static grammar validation doesn't load a kernel or depend on an epoch.
    for path in &paths {
        read_rows(path, true)?;
    }
    Ok(paths)
}

/// Parse bounded annotation input without an ephemeris or render epoch.
/// Compatibility recovery retains the previous warnings and skips bad rows;
/// strict preparation is available for future authored adapters.
pub(super) fn read_rows(file: &Path, strict: bool) -> io::Result<Vec<Located<Row>>> {
    let parse_file = || -> io::Result<Vec<Located<Row>>> {
        let mut bytes = Vec::new();
        if strict {
            if file.canonicalize()? != file {
                return Err(problem(true, 0, "file", "linked SPICE annotation input"));
            }
            let mut input = xplanet_receipt_fs::open(file)?;
            let identity = xplanet_receipt_fs::identity(&input)?;
            (&mut input).take(MAX_FILE + 1).read_to_end(&mut bytes)?;
            if file.canonicalize()? != file
                || identity != xplanet_receipt_fs::identity(&input)?
                || identity != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(file)?)?
            {
                return Err(problem(
                    true,
                    0,
                    "file",
                    "SPICE annotation input changed while reading",
                ));
            }
        } else {
            File::open(file)?
                .take(MAX_FILE + 1)
                .read_to_end(&mut bytes)?;
        }
        if bytes.len() as u64 > MAX_FILE {
            return Err(problem(
                strict,
                0,
                "file",
                "SPICE annotation file exceeds 1 MiB",
            ));
        }
        if strict {
            check_authored_rows(&bytes, MAX_ROW, "SPICE annotation")?;
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let mut rows = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if line.len() > MAX_ROW {
                eprintln!(
                    "Warning: {}:{}: skipping long SPICE annotation",
                    file.display(),
                    i + 1
                );
                continue;
            }
            match parse(line, i + 1, strict) {
                Ok(value) => {
                    if strict && rows.len() >= MAX_POINTS {
                        return Err(problem(
                            true,
                            i + 1,
                            "id",
                            "SPICE annotation layer exceeds drawing limits",
                        ));
                    }
                    rows.push(Located { line: i + 1, value });
                }
                Err(error) if strict => return Err(error),
                Err(error) => eprintln!("Warning: {}:{}: {error}", file.display(), i + 1),
            }
        }
        Ok(rows)
    };
    parse_file().map_err(|e| if strict { located_error(e, file) } else { e })
}

struct Samples {
    position: Option<[f64; 3]>,
    reference: Option<BodyGeometry>,
    name: String,
    segments: Vec<([f64; 3], [f64; 3])>,
    warnings: Vec<(&'static str, String)>,
}

/// Reference geometry, current position, and every selected trail point are
/// prepared before drawing. The drawing convention remains the original
/// fixed reference-center trail geometry. Strict grammar and invalid
/// provider failures remain fatal; optional coverage gaps do not join
/// across unavailable samples and receive physical row warnings.
fn sample_row(
    located: &Located<Row>,
    opts: &Options,
    source: &SceneEphemeris,
    observer: BodyGeometry,
    strict: bool,
) -> io::Result<Samples> {
    let row = &located.value;
    let err = |field: &str, message: String| problem(strict, located.line, field, message);
    if strict && !cfg!(feature = "cspice") {
        return Err(err(
            "id",
            "SPICE requires a build with the cspice feature".into(),
        ));
    }
    if strict && !source.has_spice() {
        return Err(err(
            "id",
            "no CSPICE kernels were selected for SPICE annotations".into(),
        ));
    }
    let body_name = source
        .naif_name(row.id)
        .ok_or_else(|| err("id", "unknown NAIF annotation ID".into()))?;
    let name = if row.label_suppressed {
        String::new()
    } else if row.name.is_empty() {
        body_name
    } else {
        row.name.clone()
    };
    let refbody = SceneBody::all()
        .find(|b| b.naif_id() == row.relative)
        .ok_or_else(|| {
            err(
                "relative_to",
                "SPICE annotations require a supported reference body".into(),
            )
        })?;
    let epoch = opts.scene.clock.map_date.unwrap_or(opts.scene.clock.date);
    let at_reference = |epoch| {
        earth_geometry::body_scene_with_ephemeris(
            refbody,
            epoch,
            Geographic {
                latitude: 0.,
                longitude: 0.,
            },
            Rounding::Shipping,
            source,
        )
        .ok_or_else(|| err("relative_to", "invalid reference body".into()))
    };
    let mut warnings = Vec::new();
    let reference = if strict {
        source.optional_annotation_geometry(|| at_reference(epoch).ok())?
    } else {
        Some(at_reference(epoch)?)
    };
    let Some(reference) = reference else {
        warnings.push((
            "relative_to",
            format!(
                "SPICE reference body {} has no geometry at the selected epoch; annotation omitted",
                row.relative
            ),
        ));
        return Ok(Samples {
            position: None,
            reference: None,
            name,
            segments: Vec::new(),
            warnings,
        });
    };
    let reference_center = reference.target_position();
    let camera = observer.observer_position();
    let at = |day: f64| -> io::Result<[f64; 3]> {
        let relative = source.naif_au(row.id, day, row.relative)?;
        let world = std::array::from_fn(|i| reference_center[i] + relative[i]);
        if strict && !world.iter().all(|v| v.is_finite()) {
            return Err(invalid("non-finite SPICE annotation position"));
        }
        if !opts.light_time {
            return Ok(world);
        }
        let [x, y, z] = std::array::from_fn(|i| world[i] - camera[i]);
        let dist = z.legacy_fma(z, x.legacy_fma(x, y * y)).sqrt();
        let delayed =
            source.naif_au_delayed(row.id, day, row.relative, dist * 149597870.66 / 299792.458)?;
        let world = std::array::from_fn(|i| reference_center[i] + delayed[i]);
        if strict && !world.iter().all(|v| v.is_finite()) {
            return Err(invalid("non-finite delayed SPICE annotation position"));
        }
        Ok(world)
    };
    let location = |day: f64, field: &str, cause: io::Error| {
        if strict {
            err(
                field,
                format!(
                    "SPICE NAIF {} relative to {} at Julian day {day:.8}: {cause}",
                    row.id, row.relative
                ),
            )
        } else {
            cause
        }
    };
    let coverage_gap = |cause: &io::Error| cause.to_string() == "SPICE(SPKINSUFFDATA)";
    let jd = opts.scene.clock.date.julian_day();
    let position = match at(jd) {
        Ok(point) => Some(point),
        Err(cause) if strict && coverage_gap(&cause) => {
            warnings.push(("id",format!("SPICE NAIF {} relative to {} has no data at Julian day {jd:.8}: {cause}; marker omitted",row.id,row.relative)));
            None
        }
        Err(cause) => return Err(location(jd, "id", cause)),
    };
    let mut segments = Vec::new();
    if let Some([start, end, step]) = row.trail {
        let mut missing = 0usize;
        let mut first_gap = None;
        let mut sample = |offset: f64| -> io::Result<Option<[f64; 3]>> {
            if strict {
                let time = opts
                    .scene
                    .clock
                    .date
                    .advance(offset * 86400.)
                    .map_err(|error| {
                        err(
                            "trail",
                            format!("invalid SPICE trail epoch at offset {offset}: {error}"),
                        )
                    })?;
                if source
                    .optional_annotation_geometry(|| at_reference(time).ok())?
                    .is_none()
                {
                    missing += 1;
                    first_gap.get_or_insert_with(|| {
                        format!("reference body {} at offset {offset} days", row.relative)
                    });
                    return Ok(None);
                }
            }
            match at(jd + offset) {
                Ok(point) => Ok(Some(point)),
                Err(cause) if strict && coverage_gap(&cause) => {
                    missing += 1;
                    first_gap.get_or_insert_with(|| {
                        format!(
                            "NAIF {} relative to {} at offset {offset} days: {cause}",
                            row.id, row.relative
                        )
                    });
                    Ok(None)
                }
                Err(cause) if strict => Err(location(jd + offset, "trail", cause)),
                Err(_) => Ok(None),
            }
        };
        let mut prior = sample(start)?;
        let mut offset = start + step;
        for _ in 0..=8192 {
            if offset > end {
                break;
            }
            let next = sample(offset)?;
            if let (Some(from), Some(to)) = (prior, next) {
                segments.push((from, to));
            }
            prior = next;
            offset += step;
        }
        if let Some(first) = first_gap {
            warnings.push(("trail",format!("SPICE trajectory omitted {missing} unavailable sample(s); first gap: {first}; no segment bridges a gap")));
        }
    }
    Ok(Samples {
        position,
        reference: Some(reference),
        name,
        segments,
        warnings,
    })
}

impl Layer {
    pub(super) fn load(
        opts: &Options,
        source: &SceneEphemeris,
        observer: BodyGeometry,
    ) -> io::Result<Self> {
        if !opts.authored_spice_annotations.is_empty() {
            return Self::load_paths(
                opts.authored_spice_annotations.iter().cloned(),
                opts,
                source,
                observer,
                true,
            );
        }
        // Import-only comparison uses the legacy row grammar and an explicit
        // kernel selection. No companion files or search fallback are read.
        if !opts.import_spice_annotations.is_empty() {
            return Self::load_paths(
                opts.import_spice_annotations.iter().cloned(),
                opts,
                source,
                observer,
                false,
            );
        }
        Self::load_paths(
            opts.spice_files
                .iter()
                .map(|file| resolve(&opts.search, "spice", file)),
            opts,
            source,
            observer,
            false,
        )
    }

    /// The caller selects paths and recovery policy. Strict failures prevent
    /// any layer from being returned; this does not enable authored SPICE fields.
    pub(super) fn load_paths(
        files: impl IntoIterator<Item = PathBuf>,
        opts: &Options,
        source: &SceneEphemeris,
        observer: BodyGeometry,
        strict: bool,
    ) -> io::Result<Self> {
        let mut layer = Self::default();
        let mut rows_seen = 0;
        for file in files {
            for row in read_rows(&file, strict)? {
                let line = row.line;
                rows_seen += 1;
                match layer.add(&file, row, opts, source, observer, strict) {
                    Ok(()) => {}
                    Err(error) if strict => return Err(located_error(error, &file)),
                    Err(error) => eprintln!("Warning: {}:{line}: {error}", file.display()),
                }
                if layer.segments.len() > MAX_SEGMENTS
                    || layer.points.len() > MAX_POINTS
                    || (strict && rows_seen > MAX_POINTS)
                {
                    let error = problem(
                        strict,
                        line,
                        "trail",
                        "SPICE annotation layer exceeds drawing limits",
                    );
                    return Err(if strict {
                        located_error(error, &file)
                    } else {
                        error
                    });
                }
            }
        }
        Ok(layer)
    }

    fn add(
        &mut self,
        file: &Path,
        located: Located<Row>,
        opts: &Options,
        source: &SceneEphemeris,
        observer: BodyGeometry,
        strict: bool,
    ) -> io::Result<()> {
        let Samples {
            position,
            reference,
            name,
            segments,
            warnings,
        } = sample_row(&located, opts, source, observer, strict)?;
        let row = located.value;
        let marker = markers::Marker {
            position: markers::Position::Pixel {
                x: 0.,
                y: 0.,
                relative: false,
            },
            image: row.image.clone().unwrap_or_default(),
            chroma_key: row.chroma,
            controls: Default::default(),
        };
        let rec = markers::Record {
            marker,
            symbol: row.image.is_none().then_some(Ring {
                radius: row.symbol,
                color: row.rgb,
                outlined: true,
            }),
            label: (!name.is_empty()).then_some(markers::Label {
                text: name,
                timezone: None,
                align: row.align,
                font: row.font,
                font_size: row.font_size.unwrap_or(opts.status.size),
                color: row.rgb,
                opacity: 1.,
                outlined: true,
            }),
        };
        let mark = if strict {
            super::scene_render::prepare_located_spice_marker(
                Located {
                    line: located.line,
                    value: rec,
                },
                opts,
                file,
            )?
        } else {
            prepare_marker(rec, opts, true)?
        };
        for (field, message) in warnings {
            let warning = crate::records::RecordProblem {
                path: Some(file.to_owned()),
                layer: Some("layers.spice_annotations".into()),
                line: located.line,
                field: field.into(),
                code: "spice_annotation_coverage",
                message,
            };
            eprintln!("Warning: {warning}");
            self.warnings.push(warning);
        }
        let Some(reference) = reference else {
            return Ok(());
        };
        let owner = self.points.len();
        self.points.push(Spot {
            position,
            reference,
            mark,
        });
        let style = ArcStyle {
            color: row.rgb,
            thickness: row.thickness,
            ..ArcStyle::default()
        };
        self.segments
            .extend(segments.into_iter().map(|(from, to)| TrailSegment {
                owner,
                from,
                to,
                reference,
                style,
            }));
        Ok(())
    }
}

#[derive(PartialEq)]
pub(super) struct Row {
    id: i32,
    relative: i32,
    name: String,
    label_suppressed: bool,
    rgb: [u8; 3],
    align: markers::Align,
    symbol: u32,
    pub(super) font: Option<PathBuf>,
    font_size: Option<u32>,
    pub(super) image: Option<PathBuf>,
    chroma: Option<[u8; 3]>,
    trail: Option<[f64; 3]>,
    thickness: u32,
}

impl Row {
    /// An empty title after the ID suppresses the label, as in 1.6.2.
    /// Omitted or empty titles before the ID use its resolved NAIF name.
    pub(super) fn has_label(&self) -> bool {
        !self.label_suppressed
    }
}

pub(super) fn parse(line: &str, line_number: usize, strict: bool) -> io::Result<Row> {
    let err = |field: &str, message: &str| problem(strict, line_number, field, message);
    let mut seen = std::collections::BTreeSet::new();
    let mut label_seen = false;
    let mut row = Row {
        id: 0,
        relative: 10,
        name: String::new(),
        label_suppressed: false,
        rgb: [255, 0, 0],
        align: markers::Align::Auto,
        symbol: 2,
        font: None,
        font_size: None,
        image: None,
        chroma: None,
        trail: None,
        thickness: 1,
    };
    let mut id = None;
    for word in tokens(line).ok_or_else(|| err("record", "invalid SPICE annotation syntax"))? {
        if let Some(title) = word
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| word.strip_prefix('{').and_then(|v| v.strip_suffix('}')))
        {
            if strict && label_seen {
                return Err(err("title", "duplicate SPICE annotation label"));
            }
            label_seen = true;
            row.name = title.to_owned();
            row.label_suppressed = id.is_some() && title.is_empty();
            continue;
        }
        if let Some((key, val)) = word.split_once('=') {
            let val = unquote(val);
            let canonical = key.to_ascii_lowercase();
            let canonical = if canonical == "arc_thickness" {
                "thickness".to_owned()
            } else {
                canonical
            };
            if strict && !seen.insert(canonical) {
                return Err(err(key, "duplicate SPICE annotation field"));
            }
            match key.to_ascii_lowercase().as_str() {
                "relative_to" => {
                    row.relative = val
                        .parse()
                        .map_err(|_| err("relative_to", "invalid SPICE reference ID"))?
                }
                "align" => {
                    if strict
                        && !matches!(
                            val.to_ascii_lowercase().as_str(),
                            "r" | "right"
                                | "l"
                                | "left"
                                | "a"
                                | "above"
                                | "b"
                                | "below"
                                | "c"
                                | "center"
                        )
                    {
                        return Err(err("align", "invalid SPICE alignment"));
                    }
                    row.align = match val.chars().next().map(|c| c.to_ascii_lowercase()) {
                        Some('r') => markers::Align::Right,
                        Some('l') => markers::Align::Left,
                        Some('a') => markers::Align::Above,
                        Some('b') => markers::Align::Below,
                        Some('c') => markers::Align::Center,
                        _ => return Err(err("align", "invalid SPICE alignment")),
                    }
                }
                "color" => {
                    row.rgb = color(val).ok_or_else(|| err("color", "invalid SPICE RGB color"))?
                }
                "font" => {
                    if strict && (val.is_empty() || val.chars().any(char::is_control)) {
                        return Err(err("font", "empty SPICE font path"));
                    }
                    row.font = Some(PathBuf::from(val));
                }
                "fontsize" => {
                    row.font_size = val.parse().ok().filter(|n| (1..=256).contains(n));
                    if strict && row.font_size.is_none() {
                        return Err(err("fontsize", "invalid SPICE fontsize"));
                    }
                }
                "image" => {
                    if strict && (val.is_empty() || val.chars().any(char::is_control)) {
                        return Err(err("image", "empty SPICE image path"));
                    }
                    row.image = Some(if val == "none" {
                        PathBuf::new()
                    } else {
                        PathBuf::from(val)
                    })
                }
                "symbolsize" => {
                    let parsed = val.parse::<u32>();
                    if strict && !parsed.as_ref().is_ok_and(|n| *n <= 1024) {
                        return Err(err("symbolsize", "invalid SPICE symbolsize"));
                    }
                    row.symbol = parsed.unwrap_or(2).min(1024);
                }
                "thickness" | "arc_thickness" => {
                    if strict && !val.parse::<u32>().is_ok_and(|n| (1..=128).contains(&n)) {
                        return Err(err("thickness", "invalid SPICE thickness"));
                    }
                    row.thickness =
                        thickness(val).ok_or_else(|| err("thickness", "invalid SPICE thickness"))?
                }
                "transparent" => {
                    row.chroma = Some(
                        color(val)
                            .ok_or_else(|| err("transparent", "invalid RGB transparency key"))?,
                    )
                }
                "trail" => {
                    if strict {
                        let inner = val
                            .strip_prefix('{')
                            .and_then(|v| v.strip_suffix('}'))
                            .unwrap_or(val);
                        if inner.contains(['{', '}']) {
                            return Err(err("trail", "invalid SPICE trail braces"));
                        }
                    }
                    let fields = val
                        .trim_start_matches('{')
                        .trim_end_matches('}')
                        .split(',')
                        .collect::<Vec<_>>();
                    if fields.len() != 3 {
                        return Err(err("trail", "expected start,end,interval for SPICE trail"));
                    }
                    let trail_problem = |cause: io::Error| {
                        if strict {
                            problem(true, line_number, "trail", cause.to_string())
                        } else {
                            cause
                        }
                    };
                    let a = number("SPICE trail start", fields[0].trim(), -36525.0..=36525.0)
                        .map_err(trail_problem)?;
                    let b = number("SPICE trail end", fields[1].trim(), a..=36525.0)
                        .map_err(trail_problem)?;
                    let step = number("SPICE trail interval", fields[2].trim(), 0.0001..=36525.0)
                        .map_err(trail_problem)?;
                    if (b - a) / step > 8192. {
                        return Err(err("trail", "too many samples for SPICE trail"));
                    }
                    row.trail = Some([a, b, step]);
                }
                _ => return Err(err(key, "unsupported SPICE annotation field")),
            }
        } else if id.is_none() {
            id = word.parse().ok();
            if strict && id.is_none() {
                return Err(err("id", "invalid NAIF annotation ID"));
            }
        } else {
            return Err(err("record", "unexpected SPICE annotation field"));
        }
    }
    row.id = id.ok_or_else(|| err("id", "missing NAIF ID in SPICE annotation"))?;
    if strict && !SceneBody::all().any(|b| b.naif_id() == row.relative) {
        return Err(err(
            "relative_to",
            "SPICE annotations require a supported reference body",
        ));
    }
    Ok(row)
}

#[cfg(test)]
mod tests;
