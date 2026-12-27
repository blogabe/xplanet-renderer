//! Read-only scene diagnostics for the renderer CLI.

use super::{
    config_syntax::{config_lines, default_section, read_config, Token},
    invalid, read_surface, read_surface_area, resolve, resolve_companion, scene_body, unquote,
    AimTarget, North, Observer, Options, PathBody, Purpose, SceneAssets, SceneBody, SceneRequest,
    LightingOverrides,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use crate::{
    image::resample::SampleSpace,
    orbit_elements::selector_id,
    raster::MapQuality,
    origin_path::{OriginFile, OriginMode},
    projection::Rounding,
    records::tokens,
};

struct Item {
    level: &'static str,
    code: &'static str,
    message: String,
    path: Option<PathBuf>,
    field: String,
    line: usize,
    record_field: Option<String>,
}
type Dimensions = (u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ImageProbe {
    Full,
    Ssec,
    Legacy(Dimensions),
    AreaSrgb(Dimensions),
    AreaData(Dimensions),
}

impl ImageProbe {
    fn companion(dimensions: Option<Dimensions>, quality: MapQuality, space: SampleSpace) -> Self {
        match (dimensions, quality, space) {
            (None, _, _) => Self::Full,
            (Some(size), MapQuality::Legacy, _) => Self::Legacy(size),
            (Some(size), MapQuality::Linear, SampleSpace::Srgb) => Self::AreaSrgb(size),
            (Some(size), MapQuality::Linear, SampleSpace::Data) => Self::AreaData(size),
        }
    }
}

#[derive(Default)]
struct Report {
    issues: Vec<Item>,
    failed: bool,
    missing: BTreeSet<(String, PathBuf, &'static str)>,
    seen_images: BTreeMap<(PathBuf, ImageProbe), Option<Dimensions>>,
}
impl Report {
    fn push(
        &mut self,
        level: &'static str,
        code: &'static str,
        message: impl Into<String>,
        path: Option<&Path>,
        field: &str,
        line: usize,
    ) {
        self.failed |= level == "error";
        self.issues.push(Item {
            level,
            code,
            message: message.into(),
            path: path.map(Path::to_owned),
            field: field.to_owned(),
            line,
            record_field: None,
        });
    }
    fn record_error(&mut self, error: &io::Error, path: &Path, field: &str) {
        if let Some(problem) = crate::records::record_problem(error) {
            self.push(
                "error",
                problem.code,
                problem.message.clone(),
                problem.path.as_deref().or(Some(path)),
                problem.layer.as_deref().unwrap_or(field),
                problem.line,
            );
            if !problem.field.is_empty() {
                self.issues.last_mut().expect("just pushed").record_field =
                    Some(problem.field.clone());
            }
        } else {
            self.push(
                "error",
                "invalid_annotation",
                error.to_string(),
                Some(path),
                field,
                0,
            );
        }
    }

    fn file(
        &mut self,
        dirs: &[PathBuf],
        group: &str,
        field: &str,
        name: &Path,
        level: &'static str,
    ) -> Option<PathBuf> {
        let path = resolve(dirs, group, name);
        if path.is_file() && File::open(&path).is_ok() {
            return Some(path);
        }
        if self
            .missing
            .insert((group.to_owned(), name.to_owned(), level))
        {
            self.push(
                level,
                "missing_file",
                "Cannot find a readable file in the scene search path.",
                Some(name),
                field,
                0,
            );
        }
        None
    }
    fn image(&mut self, dirs: &[PathBuf], field: &str, name: &Path, level: &'static str) {
        self.image_probe(dirs, field, name, level, ImageProbe::Full);
    }
    fn image_probe(
        &mut self,
        dirs: &[PathBuf],
        field: &str,
        name: &Path,
        level: &'static str,
        probe: ImageProbe,
    ) -> Option<Dimensions> {
        let path = self.file(dirs, "images", field, name, level)?;
        self.image_probe_path(path, field, probe)
    }
    fn authored_companion(&mut self, field: &str, path: &Path, probe: ImageProbe) {
        match super::assets::open_image(path) {
            Ok(_) => {
                self.image_probe_path(path.to_owned(), field, probe);
            }
            Err(error) => {
                let (level, code) = if error.kind() == io::ErrorKind::NotFound {
                    if probe == ImageProbe::Ssec {
                        ("error", "missing_file")
                    } else {
                        ("warning", "missing_file")
                    }
                } else {
                    ("error", "invalid_image")
                };
                self.push(level, code, error.to_string(), Some(path), field, 0);
            }
        }
    }
    fn image_probe_path(
        &mut self,
        path: PathBuf,
        field: &str,
        probe: ImageProbe,
    ) -> Option<Dimensions> {
        let key = (path.clone(), probe);
        if let Some(size) = self.seen_images.get(&key) {
            return *size;
        }
        let dimensions = match probe {
            ImageProbe::Full | ImageProbe::Ssec => read_surface(&path, None),
            ImageProbe::Legacy(size) => read_surface(&path, Some(size)),
            ImageProbe::AreaSrgb(size) => read_surface_area(&path, size, SampleSpace::Srgb),
            ImageProbe::AreaData(size) => read_surface_area(&path, size, SampleSpace::Data),
        }
        .ok()
        .map(|image| image.dimensions());
        let dimensions =
            if probe == ImageProbe::Ssec && dimensions.is_some_and(|size| size != (640, 350)) {
                self.push(
                    "error",
                    "invalid_ssec_image",
                    "maps.cloud_ssec requires a 640x350 SSEC image before resizing.",
                    Some(&path),
                    field,
                    0,
                );
                self.seen_images.insert(key, None);
                return None;
            } else {
                dimensions
            };
        if dimensions.is_none() {
            self.push(
                "error",
                "invalid_image",
                "The renderer could not decode this image.",
                Some(&path),
                field,
                0,
            );
        }
        self.seen_images.insert(key, dimensions);
        dimensions
    }
    fn print(&self, mut out: impl Write) -> io::Result<()> {
        write!(
            out,
            "{{\"schema_version\":1,\"valid\":{},\"diagnostics\":[",
            !self.failed
        )?;
        for (i, entry) in self.issues.iter().enumerate() {
            if i != 0 {
                write!(out, ",")?;
            }
            write!(out, "{{\"severity\":")?;
            string(&mut out, entry.level)?;
            write!(out, ",\"code\":")?;
            string(&mut out, entry.code)?;
            write!(out, ",\"message\":")?;
            string(&mut out, &entry.message)?;
            if let Some(path) = &entry.path {
                write!(out, ",\"path\":")?;
                string(&mut out, &path.to_string_lossy())?;
            }
            if entry.line != 0 {
                write!(out, ",\"line\":{}", entry.line)?;
            }
            if !entry.field.is_empty() {
                write!(out, ",\"field\":")?;
                string(&mut out, &entry.field)?;
            }
            if let Some(field) = &entry.record_field {
                write!(out, ",\"record_field\":")?;
                string(&mut out, field)?;
            }
            write!(out, "}}")?;
        }
        writeln!(out, "]}}")
    }
}
fn string(mut out: impl Write, text: &str) -> io::Result<()> {
    write!(out, "\"")?;
    for c in text.chars() {
        match c {
            '\\' | '"' => write!(out, "\\{c}")?,
            '\u{0}'..='\u{1f}' => write!(out, "\\u{:04x}", c as u32)?,
            _ => write!(out, "{c}")?,
        }
    }
    write!(out, "\"")
}

#[derive(Default)]
struct Args {
    epoch: Option<crate::clock::SceneTime>,
    roots: Vec<PathBuf>,
    config: PathBuf,
    declared_assets: Option<(SceneBody, LightingOverrides, std::sync::Arc<SceneAssets>)>,
    authored_options: Option<Options>,
    map_quality: MapQuality,
    background: Option<String>,
    files: Vec<(String, &'static str, PathBuf)>,
    orbits: Vec<(String, u32)>,
    hooks: bool,
    interpolate_origin: bool,
}
fn parse(args: &[String], report: &mut Report) -> io::Result<Args> {
    let options = Options::parse_for(args, Purpose::Validate, |message| {
        report.push("warning", "arguments", message, None, "", 0);
    })?
    .ok_or_else(|| invalid("expected scene arguments"))?;
    Ok(from_options(options))
}

fn from_options(options: Options) -> Args {
    let mut result = Args {
        authored_options: options
            .scene
            .declared_assets
            .as_ref()
            .map(|_| options.clone()),
        epoch: Some(options.scene.clock.date),
        roots: options.search,
        config: options.configured,
        declared_assets: options
            .scene
            .declared_assets
            .map(|assets| (options.scene.camera.body, options.scene.lighting, assets)),
        map_quality: options.map_quality,
        background: options.background,
        hooks: options.prev_command.is_some() || options.post_command.is_some(),
        interpolate_origin: options.interpolate_origin,
        ..Args::default()
    };
    let mut file = |field: &str, group, path: Option<PathBuf>| {
        if let Some(path) = path {
            result.files.push((field.to_owned(), group, path));
        }
    };
    if result.declared_assets.is_none() {
        for path in options.global_markers {
            file("-marker_file", "markers", Some(path));
        }
    }
    for path in options.global_arcs {
        file("-arc_file", "arcs", Some(path));
    }
    if options.status.explicit_font {
        file("-font", "fonts", Some(options.status.font));
    }
    file("-starmap", "stars", options.star_map);
    if result.declared_assets.is_none() {
        file("-jpl_file", "ephemeris", options.ephemeris);
    }
    file("-origin_file", "origin", options.origin_file);
    file("-dynamic_origin", "origin", options.dynamic_origin);
    file(
        "-create_scattering_tables",
        "scattering",
        options.generate_scattering,
    );
    for path in options.spice_files {
        let mut list = path.into_os_string();
        list.push(".krn");
        file("-spice_file", "spice", Some(PathBuf::from(list)));
    }
    for (field, orbit) in [
        (
            "-origin",
            match options.scene.camera.origin {
                Some(Observer::Norad(id)) => Some(id),
                _ => None,
            },
        ),
        (
            "-target",
            match options.scene.camera.aim_target {
                Some(AimTarget::Norad(id)) => Some(id),
                _ => None,
            },
        ),
        (
            "-path_relative_to",
            match options.path_relative_to {
                PathBody::Norad(id) => Some(id),
                _ => None,
            },
        ),
    ] {
        if let Some(id) = orbit.filter(|_| result.declared_assets.is_none()) {
            result.orbits.push((field.to_owned(), id));
        }
    }
    result
}

fn declared_configuration(
    report: &mut Report,
    opts: &Args,
    palette: &crate::colors::Palette,
) -> BTreeSet<PathBuf> {
    let (body, lighting, assets) = opts.declared_assets.as_ref().expect("authored scene");
    let options = opts.authored_options.as_ref().expect("authored options");
    let roots = &opts.roots;
    let quality = opts.map_quality;
    let body = body.name().to_ascii_lowercase();
    let mut maps = match super::Maps::parse(
        super::AssetSource::Declared(assets),
        roots,
        palette,
        options.scene.camera.body,
        12,
    ) {
        Ok(maps) => maps,
        Err(error) => {
            report.push(
                "error",
                "invalid_scene",
                error.to_string(),
                None,
                "system",
                0,
            );
            return assets
                .earth_satellite_stems(options.scene.camera.body)
                .into_iter()
                .collect();
        }
    };
    let surface = &maps.assets.surface;
    // Probe typed companion assets at the day-map dimensions, just as the
    // rendering pipeline does. Grayscale PNGs can then stream a reduction
    // without allocating their potentially inadmissible full-size RGB data.
    let dimensions = surface.day.as_deref().and_then(|day| {
        report.image_probe(
            roots,
            &format!("{body}.map"),
            day,
            "error",
            ImageProbe::Full,
        )
    });
    for (field, path, space) in [
        ("bump_map", &surface.bump, SampleSpace::Data),
        ("cloud_map", &surface.cloud, SampleSpace::Data),
        (
            "night_map",
            if lighting.ignores_night_map() {
                &None
            } else {
                &surface.night
            },
            SampleSpace::Srgb,
        ),
        ("specular_map", &surface.specular, SampleSpace::Data),
    ] {
        if let Some(path) = path {
            report.authored_companion(
                &format!("{body}.{field}"),
                path,
                if field == "cloud_map" && surface.cloud_ssec {
                    ImageProbe::Ssec
                } else {
                    ImageProbe::companion(dimensions, quality, space)
                },
            );
        }
    }
    for (body, style) in &maps.body_maps {
        if options.scene.camera.projection != super::Projection::Globe && !style.authored_appearance
        {
            continue;
        }
        // Validate all explicit maps even when the body is currently out of frame.
        let owner = format!("system.bodies.{}", body.name().to_ascii_lowercase());
        let dimensions = match super::assets::selected_body_day(&roots[0], *body, style) {
            Ok(Some(path)) => {
                report.image_probe_path(path, &format!("{owner}.maps.day"), ImageProbe::Full)
            }
            Ok(None) => None,
            Err(error) => {
                report.push(
                    "error",
                    "invalid_image",
                    error.to_string(),
                    super::assets::body_day_path(&roots[0], *body, style).as_deref(),
                    &format!("{owner}.maps.day"),
                    0,
                );
                None
            }
        };
        for (field, path, space) in [
            ("night", &style.night, SampleSpace::Srgb),
            ("cloud", &style.cloud, SampleSpace::Data),
            ("bump", &style.bump, SampleSpace::Data),
            ("specular", &style.specular, SampleSpace::Data),
        ] {
            if let Some(path) = path {
                if field == "cloud" && style.cloud_ssec == Some(true) {
                    report.authored_companion(
                        &format!("{owner}.maps.{field}"),
                        path,
                        ImageProbe::Ssec,
                    );
                } else {
                    report.authored_companion(
                        &format!("{owner}.maps.{field}"),
                        path,
                        ImageProbe::companion(dimensions, quality, space),
                    );
                }
            }
        }
    }
    if let Err(error) = super::scene_render::apply_target_marker_label_defaults(options, &mut maps)
        .and_then(|_| super::scene_render::validate_authored_annotation_styles(options, &maps))
    {
        report.push(
            "error",
            "invalid_body_annotation",
            error.to_string(),
            None,
            "system.annotation",
            0,
        );
    }

    maps.arc_style.spacing = options.arc_spacing;
    let primary_layers = &maps.assets.layers;
    inspect_ground_layers(
        report,
        options,
        palette,
        &maps.marker_style,
        maps.arc_style,
        &body,
        &primary_layers.arcs,
        &primary_layers.markers,
        &primary_layers.optional_markers,
        None,
    );
    inspect_ground_layers(
        report,
        options,
        palette,
        &super::scene_render::global_marker_style(options, palette),
        maps.arc_style,
        "layers.sky_markers",
        &[],
        &options.global_markers,
        &[],
        None,
    );
    for (which, style) in &maps.body_maps {
        let owner = format!("system.bodies.{}.layers", which.name().to_ascii_lowercase());
        let (local, arc_style) =
            match super::scene_render::companion_ground_styles(options, &maps, style) {
                Ok(styles) => styles,
                Err(error) => {
                    report.push(
                        "error",
                        "invalid_body_annotation",
                        error.to_string(),
                        None,
                        &owner,
                        0,
                    );
                    continue;
                }
            };
        inspect_ground_layers(
            report,
            options,
            palette,
            &local,
            arc_style,
            &owner,
            &style.arc_files,
            &style.marker_files,
            &[],
            Some(*which),
        );
    }
    assets
        .earth_satellite_stems(options.scene.camera.body)
        .into_iter()
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn inspect_ground_layers(
    report: &mut Report,
    options: &super::Options,
    palette: &crate::colors::Palette,
    marker_style: &crate::markers::MarkerStyle,
    arc_style: crate::arcs::ArcStyle,
    owner: &str,
    arcs: &[PathBuf],
    markers: &[PathBuf],
    optional: &[PathBuf],
    companion: Option<SceneBody>,
) {
    let mut named = super::scene_render::NamedMarkerPreflight::default();
    for (field, layer, paths) in [
        ("arc_file", "arc", arcs),
        ("marker_file", "marker", markers),
        ("optional_marker_file", "optional marker", optional),
    ] {
        for path in paths {
            let field = if owner == "layers.sky_markers" {
                owner.to_owned()
            } else {
                format!("{owner}.{field}")
            };
            let opened = match super::assets::open_authored_overlay(path) {
                Ok(Some(file)) => Ok(file),
                Ok(None) => {
                    report.push(
                        "warning",
                        "missing_file",
                        format!("The {layer} file is not present; layer skipped."),
                        Some(path),
                        &field,
                        0,
                    );
                    continue;
                }
                Err(error) => Err(error),
            };
            let check = opened.map(BufReader::new).and_then(|reader| {
                if layer != "arc" {
                    crate::markers::read_authored_markers_located(reader, palette, marker_style)
                        .and_then(|records| {
                            for mut record in records {
                                if owner == "layers.sky_markers" {
                                    super::assets::checked_body_asset(
                                        &options.search[0],
                                        path,
                                        true,
                                    )?;
                                    super::scene_render::refuse_sky_named(&record, path, &field)?;
                                } else {
                                    named.resolve_host(
                                        &mut record,
                                        options,
                                        path,
                                        &field,
                                        companion,
                                    )?;
                                }
                                if let Some(message) =
                                    super::scene_render::marker_language_warning(&record.value)
                                {
                                    report.push(
                                        "warning",
                                        "unsupported_marker_language",
                                        message,
                                        Some(path),
                                        &field,
                                        record.line,
                                    );
                                    report.issues.last_mut().expect("just pushed").record_field =
                                        Some("lang".into());
                                }
                                let line = record.line;
                                super::scene_render::prepare_located_marker_with_warning(
                                    record,
                                    options,
                                    path,
                                    &field,
                                    &mut |message| {
                                        report.push(
                                            "warning",
                                            "optional_icon",
                                            message,
                                            Some(path),
                                            &field,
                                            line,
                                        );
                                        report
                                            .issues
                                            .last_mut()
                                            .expect("just pushed")
                                            .record_field = Some("image".into());
                                    },
                                )?;
                            }
                            Ok(())
                        })
                } else {
                    crate::arcs::read_authored_ground_arcs(reader, arc_style, palette).map(|_| ())
                }
            });
            if let Err(error) = check {
                report.record_error(&error, path, &field);
            }
        }
    }
}

fn configuration(
    report: &mut Report,
    opts: &Args,
    palette: Option<&crate::colors::Palette>,
) -> BTreeSet<PathBuf> {
    if let (Some(_), Some(palette)) = (&opts.declared_assets, palette) {
        return declared_configuration(report, opts, palette);
    }
    let mut catalog = BTreeSet::new();
    let configured = &opts.config;
    let path = resolve(&opts.roots, "config", configured);
    let content = match read_config(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            report.push(
                "error",
                "config",
                format!("Can't load configuration file {}", configured.display()),
                Some(configured),
                "",
                0,
            );
            return catalog;
        }
        Err(error) => {
            report.push(
                "error",
                "config",
                format!("Cannot read scene configuration: {error}"),
                Some(&path),
                "",
                0,
            );
            return catalog;
        }
    };
    let mut body = "default".to_owned();
    let mut fields: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for (line, entries) in config_lines(&content) {
        let Some(entries) = entries else {
            report.push(
                "warning",
                "config",
                "Invalid scene configuration record.",
                Some(&path),
                "",
                line,
            );
            continue;
        };
        for token in entries {
            match token {
                Token::Section(name) if default_section(name) => body = "default".into(),
                Token::Section(name) => {
                    if let Some(body_name) = scene_body(name) {
                        body = body_name.name().to_ascii_lowercase();
                    } else {
                        report.push(
                            "warning",
                            "config",
                            format!("Unknown body '{name}'"),
                            Some(&path),
                            "",
                            line,
                        );
                    }
                }
                Token::Setting(key, value) => fields
                    .entry((body.clone(), key.to_owned()))
                    .or_default()
                    .push(unquote(value).to_owned()),
                Token::Name(_) | Token::Unknown(_) => {}
            }
        }
    }
    for ((body, key), values) in &fields {
        let field = format!("{body}.{key}");
        for value in values {
            let name = Path::new(value);
            match key.as_str() {
                "map" if value != "none" => report.image(&opts.roots, &field, name, "error"),
                "night_map"
                    if fields
                        .get(&(body.clone(), "shade".into()))
                        .and_then(|v| v.last())
                        .is_some_and(|v| v == "100") => {}
                "night_map" | "bump_map" | "cloud_map" | "specular_map" if !value.is_empty() => {
                    report.image(&opts.roots, &field, name, "warning")
                }
                "arc_file" | "marker_file" | "marker_font" | "rayleigh_file" => {
                    let group = match key.as_str() {
                        "arc_file" => "arcs",
                        "marker_file" => "markers",
                        "marker_font" => "fonts",
                        _ => "scattering",
                    };
                    report.file(&opts.roots, group, &field, name, "error");
                }
                "satellite_file" if body == "earth" => {
                    catalog.insert(PathBuf::from(value));
                }
                _ => {}
            }
        }
    }
    catalog
}

/// Emits a single legacy-schema report. Never renders, writes output, or invokes hooks.
pub(super) fn run(args: &[String], out: impl Write) -> io::Result<bool> {
    let mut report = Report::default();
    let options = match parse(args, &mut report) {
        Ok(options) => options,
        Err(error) => {
            report.push("error", "arguments", error.to_string(), None, "", 0);
            report.print(out)?;
            return Ok(false);
        }
    };
    inspect(options, report, out)
}

pub(super) fn inspect_document(
    request: io::Result<SceneRequest>,
    path: &Path,
    monthly_map: Option<(&Path, &Path)>,
    out: impl Write,
) -> io::Result<bool> {
    let mut report = Report::default();
    let mut request = match request {
        Ok(request) => request,
        Err(error) => {
            if crate::records::record_problem(&error).is_some() {
                report.record_error(&error, path, "layers.sky_arcs");
                report.print(out)?;
                return Ok(false);
            }
            report.push(
                "error",
                "scene_document",
                error.to_string(),
                Some(path),
                "",
                0,
            );
            report.print(out)?;
            return Ok(false);
        }
    };
    #[cfg(not(feature = "freetype-text"))]
    if request.options.status.enabled {
        report.push(
            "error",
            "status_label_freetype",
            "status label rendering requires the freetype-text build feature",
            Some(path),
            "label.font",
            0,
        );
    }
    for missing in &request.missing_sky_arcs {
        report.push(
            "warning",
            "missing_file",
            "The sky arc file is not present; layer skipped.",
            Some(missing),
            "layers.sky_arcs",
            0,
        );
    }
    for warning in request.warnings {
        report.push("warning", "arguments", warning, Some(path), "", 0);
    }
    if let Some((alias, candidate)) = monthly_map {
        let mut checked_as_day = false;
        if let Some(assets) = &mut request.options.scene.declared_assets {
            let surface = &mut Arc::make_mut(assets).surface;
            checked_as_day = surface.day.as_deref() == Some(alias);
            for map in [
                &mut surface.day,
                &mut surface.night,
                &mut surface.bump,
                &mut surface.cloud,
                &mut surface.specular,
            ] {
                if map.as_deref() == Some(alias) {
                    *map = Some(candidate.to_owned());
                }
            }
        }
        if !checked_as_day {
            report.image(&[], "maps.monthly_set", candidate, "error");
        }
    }
    let has_naif_camera = matches!(request.options.scene.camera.origin, Some(Observer::Naif(_)))
        || matches!(
            request.options.scene.camera.aim_target,
            Some(AimTarget::Naif(_))
        )
        || matches!(request.options.path_relative_to, PathBody::Naif(_));
    let has_norad_camera = matches!(
        request.options.scene.camera.origin,
        Some(Observer::Norad(_))
    ) || matches!(
        request.options.scene.camera.aim_target,
        Some(AimTarget::Norad(_))
    ) || matches!(request.options.path_relative_to, PathBody::Norad(_));
    if has_norad_camera
        || request.options.ephemeris.is_some()
        || !request.options.authored_spice_annotations.is_empty()
        || has_naif_camera
        || matches!(
            request.options.scene.camera.north,
            North::Path | North::Separation
        )
        || matches!(
            request.options.scene.camera.aim_target,
            Some(AimTarget::AlongPath)
        )
        || request.options.separation.is_some()
        || matches!(
            request.options.scene.camera.origin,
            Some(Observer::OrbitalPlane { .. })
        )
        || !request.options.spice_ids.is_empty()
    {
        let geometry = super::scene_render::authored_geometry_warnings(&request.options);
        if let Err(error) = geometry {
            let text = error.to_string();
            if crate::records::record_problem(&error).is_some() {
                report.record_error(&error, path, "layers.spice_annotations");
            } else if has_norad_camera
                && (text.contains("camera.observer_norad_id")
                    || text.contains("camera.aim_norad_id")
                    || text.contains("camera.path_relative_norad_id")
                    || text.contains("camera.norad_catalog"))
            {
                let field = if text.contains("camera.observer_norad_id") {
                    "camera.observer_norad_id"
                } else if text.contains("camera.aim_norad_id") {
                    "camera.aim_norad_id"
                } else if text.contains("camera.path_relative_norad_id") {
                    "camera.path_relative_norad_id"
                } else {
                    "camera.norad_catalog"
                };
                let catalog = request
                    .options
                    .scene
                    .declared_assets
                    .as_ref()
                    .and_then(|assets| {
                        assets
                            .camera_catalog
                            .as_ref()
                            .map(|input| input.logical.as_path())
                    });
                report.push(
                    "error",
                    "norad_camera",
                    text,
                    catalog.or(Some(path)),
                    field,
                    0,
                );
            } else if text.contains("camera.observer_naif_id")
                || text.contains("camera.aim_naif_id")
                || text.contains("camera.path_relative_naif_id")
            {
                let field = if text.contains("camera.observer_naif_id") {
                    "camera.observer_naif_id"
                } else if text.contains("camera.path_relative_naif_id") {
                    "camera.path_relative_naif_id"
                } else {
                    "camera.aim_naif_id"
                };
                report.push("error", "spice_camera", text, Some(path), field, 0);
            } else if let Some(provider) =
                crate::astro::ephemeris::source::ProviderFault::of(&error)
            {
                use crate::astro::ephemeris::source::ProviderFault;
                let (code, field) = match provider {
                    ProviderFault::Jpl => ("jpl_ephemeris", "ephemeris.jpl_file"),
                    ProviderFault::SpiceKernel => ("spice_ephemeris", "spice.kernels"),
                    ProviderFault::SpiceBody => ("spice_ephemeris", "spice.bodies"),
                };
                let declared = request
                    .options
                    .scene
                    .declared_assets
                    .as_ref()
                    .and_then(|assets| {
                        let mut paths = assets
                            .selected_typed_inputs()
                            .filter(|input| input.role == field);
                        let first = paths.next()?;
                        paths.next().is_none().then_some(first.logical.as_path())
                    });
                report.push("error", code, text, declared.or(Some(path)), field, 0);
            } else if has_naif_camera && request.options.authored_spice_annotations.is_empty() {
                report.push("error", "spice_camera", text, Some(path), "camera", 0);
            } else if !request.options.authored_spice_annotations.is_empty() {
                report.record_error(&error, path, "layers.spice_annotations");
            } else {
                report.push("error", "ephemeris_geometry", text, Some(path), "camera", 0);
            }
        } else {
            for warning in geometry.expect("successful geometry report") {
                report.push(
                    "warning",
                    warning.code,
                    warning.message,
                    warning.path.as_deref().or(Some(path)),
                    warning
                        .layer
                        .as_deref()
                        .unwrap_or("layers.spice_annotations"),
                    warning.line,
                );
                if !warning.field.is_empty() {
                    report
                        .issues
                        .last_mut()
                        .expect("warning pushed")
                        .record_field = Some(warning.field);
                }
            }
            if let Some(jpl_path) = request.options.ephemeris.as_deref() {
                if let Ok(de) = crate::jpl_ephemeris::JplEphemeris::open_authored(jpl_path) {
                    let (start, end) = de.range();
                    report.push("info", "jpl_source", format!("Native packed DE{} selected (JD {start} through {end}); explicitly selected SPICE bodies retain precedence", de.version()), request.options.scene.declared_assets.as_ref().and_then(|assets|assets.selected_typed_inputs().find(|input|input.role=="ephemeris.jpl_file").map(|input|input.logical.as_path())).or(Some(jpl_path)), "ephemeris.jpl_file", 0);
                }
            }
        }
    } else {
        match super::observation::scene_ephemeris(&request.options) {
            Ok(source) => {
                if let Err(error) =
                    super::observation::check_pluto_epochs(&request.options, &source)
                {
                    report.push(
                        "error",
                        "ephemeris_range",
                        error.to_string(),
                        Some(path),
                        "clock.utc",
                        0,
                    );
                }
            }
            Err(error) => {
                report.push(
                    "error",
                    "spice",
                    error.to_string(),
                    Some(path),
                    "spice.kernels",
                    0,
                );
            }
        }
    }
    inspect(from_options(request.options), report, out)
}

fn inspect(options: Args, mut report: Report, out: impl Write) -> io::Result<bool> {
    let scene_palette = if let Some((_, _, assets)) = &options.declared_assets {
        match super::assets::load_scene_palette(&options.roots, Some(assets)) {
            Ok(palette) => Some(palette),
            Err(error) => {
                report.push(
                    "error",
                    "invalid_scene_palette",
                    error.to_string(),
                    assets.palette.as_deref(),
                    "palette",
                    0,
                );
                report.print(out)?;
                return Ok(false);
            }
        }
    } else {
        None
    };
    let markers = configuration(&mut report, &options, scene_palette.as_ref());
    // Authored catalog resolution is first-record-wins in declaration order,
    // not the sorted legacy configuration diagnostic set.
    let markers: Vec<_> = if let Some((body, _, assets)) = &options.declared_assets {
        assets.earth_satellite_stems(*body)
    } else {
        markers.into_iter().collect()
    };
    let mut known = BTreeMap::new();
    const FIELD: &str = "earth.satellite_file";
    for marker in &markers {
        let Some(path) = resolve_companion(&options.roots, "satellites", marker) else {
            report.push(
                if options.declared_assets.is_some() {
                    "warning"
                } else {
                    "error"
                },
                "resource",
                format!(
                    "Cannot find TLE or OMM orbital elements for {}.",
                    marker.display()
                ),
                Some(marker),
                "",
                0,
            );
            continue;
        };
        let omm = path.extension().is_some_and(|x| x == "csv");
        report.push(
            "info",
            "satellite_orbit_source",
            format!(
                "Using {} orbital elements for {}.",
                if omm { "OMM CSV" } else { "TLE" },
                marker.display()
            ),
            Some(&path),
            FIELD,
            0,
        );
        let records = crate::satellite_layers::read_satellite_catalog(
            &path,
            Rounding::Shipping,
            options.declared_assets.is_some(),
        );
        match records {
            Ok(catalog) => {
                for row in catalog.records {
                    known.entry(row.id).or_insert(row);
                }
                for item in catalog.diagnostics {
                    report.push(
                        "warning",
                        "resource",
                        item.message,
                        Some(&path),
                        "",
                        item.line,
                    );
                }
            }
            Err(e) => report.push(
                if options.declared_assets.is_some() && e.kind() == io::ErrorKind::NotFound {
                    "warning"
                } else {
                    "error"
                },
                "resource",
                e.to_string(),
                Some(&path),
                "",
                0,
            ),
        }
    }
    #[cfg(feature = "freetype-text")]
    let mut checked_satellite_fonts = BTreeSet::new();
    let mut segments = 0;
    for marker in &markers {
        let Some(path) = report.file(
            &options.roots,
            "satellites",
            FIELD,
            marker,
            if options.declared_assets.is_some() {
                "warning"
            } else {
                "error"
            },
        ) else {
            continue;
        };
        if options.declared_assets.is_some() {
            let Some(palette) = scene_palette.as_ref() else {
                continue;
            };
            let defaults = crate::satellite_layers::OverlayStyle {
                arc: crate::arcs::ArcStyle::default(),
                caption_size: crate::satellite_layers::DEFAULT_CAPTION_SIZE,
                marker_color: crate::markers::MarkerStyle::default().color,
            };
            let parsed = crate::satellite_layers::read_selector(
                &path, &known, palette, &defaults, true, false,
            );
            match parsed {
                Err(error) => report.push(
                    "error",
                    "invalid_satellite",
                    error.to_string(),
                    Some(&path),
                    FIELD,
                    0,
                ),
                Ok(parsed) => {
                    for issue in parsed.diagnostics {
                        let field = if issue.field.is_empty() {
                            FIELD.to_owned()
                        } else {
                            format!("{FIELD}.{}", issue.field)
                        };
                        report.push(
                            if issue.error { "error" } else { "warning" },
                            issue.code,
                            issue.message,
                            Some(&path),
                            &field,
                            issue.line,
                        );
                    }
                    for row in parsed.rows {
                        if let Some(epoch) = options.epoch {
                            if let Err(error) = crate::satellite_layers::validate_epoch(
                                &row,
                                &known,
                                epoch,
                                Rounding::Shipping,
                                &mut segments,
                            ) {
                                report.push(
                                    if error.kind() == io::ErrorKind::InvalidInput {
                                        "error"
                                    } else {
                                        "warning"
                                    },
                                    "satellite_propagation",
                                    error.to_string(),
                                    Some(&path),
                                    FIELD,
                                    row.line,
                                );
                            }
                        }
                        if let Some(image) = row.image.as_deref().filter(|name| *name != "none") {
                            match super::scene_render::read_authored_overlay_icon(
                                &options.roots,
                                Path::new(image),
                                false,
                            ) {
                                Ok((_, Some(message))) => report.push(
                                    "warning",
                                    "optional_icon",
                                    message,
                                    Some(&path),
                                    "earth.satellite_file.image",
                                    row.line,
                                ),
                                Ok((_, None)) => (),
                                Err(error) => report.push(
                                    "error",
                                    "invalid_satellite",
                                    format!("satellite image {image}: {error}"),
                                    Some(&path),
                                    "earth.satellite_file.image",
                                    row.line,
                                ),
                            }
                        }
                        if let Some(name) = row.font.as_deref() {
                            #[cfg(feature = "freetype-text")]
                            let check = super::assets::authored_marker_font(&options.roots, name)
                                .and_then(|font| {
                                    if checked_satellite_fonts.insert(font.clone()) {
                                        crate::text::TextRun::load(&font, 12, "A")?;
                                    }
                                    Ok(())
                                });
                            #[cfg(not(feature = "freetype-text"))]
                            let check =
                                super::assets::bundled_marker_asset(&options.roots, "fonts", name)
                                    .map(|_| ());
                            if let Err(error) = check {
                                report.push(
                                    "error",
                                    "invalid_satellite",
                                    format!("satellite font {}: {error}", name.display()),
                                    Some(&path),
                                    "earth.satellite_file.font",
                                    row.line,
                                );
                            }
                        }
                    }
                }
            }
            continue;
        }
        let f = BufReader::new(File::open(&path)?);
        let mut content = String::new();
        f.take(1024 * 1024 + 1).read_to_string(&mut content)?;
        if content.len() > 1024 * 1024 {
            report.push(
                "error",
                "resource",
                "Satellite marker file exceeds 1 MiB.",
                Some(&path),
                FIELD,
                0,
            );
            continue;
        }
        for (num, row) in content.lines().enumerate() {
            let Some(terms) = tokens(row) else {
                continue;
            };
            if terms.is_empty() {
                continue;
            }
            let mut has_id = false;
            for token in terms {
                if let Some(id) = selector_id(token.trim()) {
                    has_id = true;
                    if !known.contains_key(&id) {
                        report.push(
                            "error",
                            "unknown_satellite",
                            format!("No configured orbit records contain catalog ID {id}."),
                            Some(&path),
                            FIELD,
                            num + 1,
                        );
                    }
                } else if let Some((key, value)) = token.split_once('=') {
                    let name = Path::new(unquote(value.trim()));
                    if key == "image" && name != Path::new("none") {
                        report.image(&options.roots, "earth.satellite_file.image", name, "error");
                    } else if key == "font" {
                        report.file(
                            &options.roots,
                            "fonts",
                            "earth.satellite_file.font",
                            name,
                            "error",
                        );
                    }
                }
            }
            if !has_id {
                report.push(
                    "error",
                    "invalid_satellite",
                    "Satellite marker row does not specify a valid catalog ID.",
                    Some(&path),
                    FIELD,
                    num + 1,
                );
            }
        }
    }
    if let Some(name) = &options.background {
        let legacy_palette;
        let palette = if let Some(palette) = &scene_palette {
            palette
        } else {
            legacy_palette = super::assets::load_palette(&options.roots)?;
            &legacy_palette
        };
        if palette.parse(name).is_none() {
            report.image(&options.roots, "-background", Path::new(name), "error");
        }
    }
    for (field, group, name) in &options.files {
        if *group == "images" {
            report.image(&options.roots, field, name, "error");
        } else if let Some(path) = report.file(&options.roots, group, field, name, "error") {
            if *group == "ephemeris" && crate::jpl_ephemeris::JplEphemeris::open(&path).is_err() {
                report.push(
                    "error",
                    "resource",
                    format!("Can't initialize ephemeris from {}", path.display()),
                    Some(&path),
                    "",
                    0,
                );
            } else if *group == "origin" {
                let mode = if field == "-dynamic_origin" {
                    OriginMode::Dynamic
                } else if options.interpolate_origin {
                    OriginMode::Interpolated
                } else {
                    OriginMode::Stepped
                };
                match OriginFile::read(&path, mode) {
                    Ok(file) => {
                        for problem in file.problems {
                            report.push(
                                "warning",
                                "resource",
                                format!("{}:{}: {}", path.display(), problem.line, problem.reason),
                                Some(&path),
                                "",
                                problem.line,
                            );
                        }
                        if file.rows.is_empty() {
                            report.push(
                                "error",
                                "resource",
                                format!("No usable records in origin file {}", path.display()),
                                Some(&path),
                                "",
                                0,
                            );
                        }
                    }
                    Err(e) => report.push("error", "resource", e.to_string(), Some(&path), "", 0),
                }
            }
        }
    }
    for (field, id) in &options.orbits {
        if !known.contains_key(id) {
            report.push(
                "error",
                "unknown_satellite",
                format!("No configured orbit records contain catalog ID {id}."),
                None,
                field,
                0,
            );
        }
    }
    if options.hooks {
        report.push(
            "warning",
            "skipped_hook",
            "Pre/post-render commands were not run.",
            None,
            "",
            0,
        );
    }
    report.print(out)?;
    Ok(!report.failed)
}
