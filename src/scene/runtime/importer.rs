//! Explicit, single-scene legacy migration. Neither shell files nor hooks run.
use super::{config_syntax::Token, *};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Component};

fn projection_name(p: Projection) -> &'static str {
    match p {
        Projection::Globe => "globe",
        Projection::Rectangular => "rectangular",
        Projection::Lambert => "lambert",
        Projection::Mercator => "mercator",
        Projection::Orthographic => "orthographic",
        Projection::Extended(style) => match style {
            MapStyle::Ancient => "ancient",
            MapStyle::Azimuthal => "azimuthal",
            MapStyle::EqualArea => "equal_area",
            MapStyle::Bonne => "bonne",
            MapStyle::Gnomonic => "gnomonic",
            MapStyle::Hemisphere => "hemisphere",
            MapStyle::Icosagnomonic => "icosagnomonic",
            MapStyle::Mollweide => "mollweide",
            MapStyle::Peters => "peters",
            MapStyle::Polyconic => "polyconic",
            MapStyle::Tsc => "tsc",
        },
    }
}

// Legacy options have already been validated and normalized in radians.
// Keep the usual degree representation whenever it round-trips exactly.
// Otherwise, choose an adjacent degree value only if it restores the exact
// legacy angle; never round arbitrary authored precision.
fn legacy_degrees(radians: f64) -> f64 {
    let degrees = radians.to_degrees();
    if degrees.to_radians().to_bits() == radians.to_bits() {
        return degrees;
    }
    [degrees.next_down(), degrees.next_up()]
        .into_iter()
        .find(|candidate| candidate.to_radians().to_bits() == radians.to_bits())
        .unwrap_or(degrees)
}

fn local_file(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let full = fs::canonicalize(path)
        .map_err(|e| invalid(format!("cannot resolve {}: {e}", path.display())))?;
    if !full.starts_with(root) || !fs::metadata(&full)?.is_file() {
        return Err(invalid(format!(
            "{} must be a regular file inside the scene directory",
            path.display()
        )));
    }
    Ok(full)
}

fn portable(root: &Path, input: Option<&Path>) -> io::Result<Option<String>> {
    input
        .map(|input| {
            let full = local_file(root, input)?;
            full.strip_prefix(root)
                .expect("checked containment")
                .components()
                .map(|component| match component {
                    Component::Normal(value) => {
                        value.to_str().ok_or_else(|| invalid("non-UTF-8 asset"))
                    }
                    _ => Err(invalid("nonportable asset path")),
                })
                .collect::<io::Result<Vec<_>>>()
                .map(|parts| parts.join("/"))
        })
        .transpose()
}

fn import_option(key: &str) -> bool {
    matches!(
        key,
        "-date"
            | "-geometry"
            | "-target"
            | "-projection"
            | "-proj_param"
            | "-center"
            | "-path_relative_to"
            | "-separation"
            | "-latitude"
            | "-longitude"
            | "-rotate"
            | "-range"
            | "-fov"
            | "-radius"
            | "-localtime"
            | "-north"
            | "-starfreq"
            | "-arc_spacing"
            | "-arc_thickness"
            | "-arc_file"
            | "-starmap"
            | "-glare"
            | "-grs_longitude"
            | "-base_magnitude"
            | "-log_magstep"
            | "-label_body"
            | "-label_string"
            | "-label"
            | "-label_altitude"
            | "-utclabel"
            | "-marker_file"
            | "-origin"
            | "-dynamic_origin"
            | "-labelpos"
            | "-date_format"
            | "-color"
            | "-font"
            | "-fontsize"
            | "--map-quality"
            | "-ephemeris_file"
    )
}

#[derive(Default)]
struct ExplicitSpiceImport {
    kernels: Vec<String>,
    annotations: Vec<String>,
}
fn parse_flags(args: &[String]) -> io::Result<(SceneTime, Vec<String>, ExplicitSpiceImport)> {
    if args.len() > 64 {
        return Err(invalid(
            "too many import options; remove extra arguments and retry",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    let mut date = None;
    let mut output = Vec::new();
    let mut spice = ExplicitSpiceImport::default();
    let mut switches = Vec::new();
    let mut args = args.iter().peekable();
    while let Some(spelling) = args.next() {
        let key = if spelling == "-body" {
            "-target"
        } else if spelling == "-gmtlabel" {
            "-utclabel"
        } else {
            spelling.as_str()
        };
        if matches!(key, "--spice-kernel" | "--spice-annotation") {
            if args.peek().is_none_or(|value| looks_like_option(value)) {
                problems.push(format!("{key}: missing explicit project-local path"));
                continue;
            }
            let value = args.next().expect("checked path");
            let list = if key == "--spice-kernel" {
                &mut spice.kernels
            } else {
                &mut spice.annotations
            };
            if list.len() >= 8 || list.contains(value) {
                problems.push(format!("{key}: requires up to eight distinct paths"));
            } else {
                list.push(value.clone());
            }
            continue;
        }
        if !import_option(key) {
            if spelling.starts_with('-') {
                let reason = if matches!(key, "-spice_file" | "-spice_ephemeris") {
                    "unsupported by the importer; select explicit --spice-kernel and --spice-annotation paths for [spice].kernels and layers.spice_annotations rather than relying on implicit .krn companions; planetary [spice].bodies are not inferred"
                } else if matches!(key, "-origin_file" | "-interpolate_origin_file") {
                    "legacy sequence/import is not a single-frame option; declare a project-relative camera.observer_track with observer_track_mode and observer_track_clamp explicitly"
                } else if arguments::is_legacy_switch(spelling) {
                    "unsupported by the importer; recreate this part in TOML or stay on Xplanet 1.6.2"
                } else {
                    "unknown import option; check its spelling and retry"
                };
                problems.push(format!("{spelling}: {reason}"));
                // An unfamiliar option may have a value. Never consume the next flag.
                if args.peek().is_some_and(|v| !looks_like_option(v)) {
                    args.next();
                }
            } else {
                problems.push(
                    "unexpected argument; use an option followed by its value and retry".to_owned(),
                );
            }
            continue;
        }
        let repeated = !seen.insert(key) && !matches!(key, "-arc_file" | "-marker_file");
        if repeated {
            let alias = if key == "-target" {
                " (-target and -body are aliases)"
            } else {
                ""
            };
            problems.push(format!(
                "{spelling}: repeated option{alias}; keep one occurrence and retry"
            ));
        }
        if matches!(key, "-label" | "-label_altitude" | "-utclabel") {
            if !repeated {
                switches.push(key.to_owned());
            }
            continue;
        }
        let takes_literal = matches!(key, "-date_format" | "-font" | "-label_string");
        if args.peek().is_none_or(|v| {
            if takes_literal {
                // With valueless label switches in the grammar, counting
                // remaining tokens no longer disambiguates a missing value.
                // Refuse an actual option spelling rather than silently
                // consuming a requested switch as the literal title/format.
                arguments::is_legacy_switch(v)
                    || matches!(
                        v.as_str(),
                        "--map-quality" | "--spice-kernel" | "--spice-annotation"
                    )
            } else if key == "-origin"
                && !arguments::is_legacy_switch(v)
                && v.strip_prefix('-')
                    .and_then(arguments::scene_body)
                    .is_some()
            {
                // The original accepts a leading minus for an opposite-body observer.
                false
            } else {
                looks_like_option(v)
            }
        }) {
            problems.push(format!(
                "{spelling}: missing value; supply a value and retry"
            ));
            continue;
        }
        let value = args.next().expect("checked value");
        if repeated {
            continue;
        }
        match key {
            "-date" => match value.parse() {
                Ok(instant) => date = Some(instant),
                Err(_) => {
                    problems.push("-date: invalid value; use YYYYMMDD.HHMMSS and retry".into())
                }
            },
            "-geometry" => {
                if let Err(error) = dimensions(value) {
                    problems.push(format!("-geometry: invalid value; {error}, then retry"));
                }
            }
            _ => {}
        }
        output.extend([spelling.clone(), value.clone()]);
    }
    for (required, syntax) in [("-geometry", "WIDTHxHEIGHT"), ("-date", "YYYYMMDD.HHMMSS")] {
        if !seen.contains(required) {
            problems.push(format!(
                "{required}: required option; add {required} {syntax} and retry"
            ));
        }
    }
    if spice.kernels.is_empty() != spice.annotations.is_empty() {
        problems.push(
            "SPICE annotation import requires both explicit --spice-kernel and --spice-annotation"
                .to_owned(),
        );
    }
    if !spice.kernels.is_empty() && !cfg!(feature = "cspice") {
        problems
            .push("SPICE annotation import requires a build with the cspice feature".to_owned());
    }
    if !problems.is_empty() {
        return Err(invalid(format!(
            "cannot import these legacy options:\n{}",
            problems.join("\n")
        )));
    }
    // Keep value pairs first so existing explicit-option checks still examine
    // option positions rather than option-shaped literal values.
    output.extend(switches);
    Ok((date.expect("date required and validated"), output, spice))
}

fn looks_like_option(value: &str) -> bool {
    value.starts_with("--")
        || value
            .as_bytes()
            .get(0..2)
            .is_some_and(|start| start[0] == b'-' && start[1].is_ascii_alphabetic())
}

fn config_setting_refusal(
    key: &str,
    active: bool,
    defaults: bool,
    section: Option<SceneBody>,
    body: Option<SceneBody>,
) -> &'static str {
    // Classify names against the same public catalogue as --dump-schema,
    // after the legacy lexer has normalized aliases and numbered keys.
    static KNOWN: std::sync::LazyLock<BTreeSet<String>> = std::sync::LazyLock::new(|| {
        let schema: Value = serde_json::from_str(include_str!("../../../docs/xplanet.schema.json"))
            .expect("shipped option catalogue is valid JSON");
        schema["groups"]["conf"]
            .as_array()
            .expect("shipped config catalogue")
            .iter()
            .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
            .collect()
    });
    let invalid_value = (section.is_some() || defaults)
        && matches!(
            key,
            "magnify" | "color" | "orbit_color" | "draw_orbit" | "orbit"
        )
        || (active || defaults)
            && match key {
                "satellite_file" => {
                    defaults || section.or(body).is_none_or(|v| v == SceneBody::Earth)
                }
                "map" | "night_map" | "cloud_map" | "bump_map" | "specular_map" => active,
                "shade" | "cloud_threshold" | "cloud_gamma" | "bump_shade" | "bump_scale"
                | "arc_file" | "marker_file" | "grid" | "grid1" | "grid2" | "grid_color"
                | "twilight" | "map_bounds" | "mapbounds" | "cloud_ssec" => true,
                _ => false,
            };
    if invalid_value {
        return match key {
            "twilight" => "invalid value; use degrees from 0 to 90 and retry",
            "grid" | "draw_orbit" | "cloud_ssec" => "invalid value; use true or false and retry",
            _ => "invalid value; check the setting's syntax and retry",
        };
    }
    if matches!(
        key,
        "rayleigh_file" | "rayleigh_scale" | "rayleigh_emission_weight" | "rayleigh_limb_scale"
    ) {
        return "invalid Rayleigh setting; use a project-local recipe and finite values from 0 to 10000";
    }
    if KNOWN.contains(key) {
        "not supported by the importer in this section; recreate it in TOML or stay on Xplanet 1.6.2"
    } else {
        "unknown setting; check its spelling, then retry or stay on Xplanet 1.6.2 if needed"
    }
}

fn check_config(text: &str, body: Option<SceneBody>) -> io::Result<()> {
    let mut active = false;
    let mut defaults = false;
    let mut known_body = false;
    let mut section_body = None;
    let mut problems = Vec::new();
    for (line, record) in config_syntax::config_lines(text) {
        let Some(record) = record else {
            problems.push(format!(
                "line {line}: malformed legacy record; fix its syntax and retry"
            ));
            continue;
        };
        for token in record {
            let key = match &token {
                Token::Setting(key, _) => Some(*key),
                _ => None,
            };
            let issue = match token {
                Token::Section(section) => {
                    defaults = config_syntax::default_section(section);
                    let chosen = scene_body(section);
                    section_body = chosen;
                    active = chosen.is_some() && body.is_none_or(|target| chosen == Some(target));
                    known_body = chosen.is_some();
                    (!defaults && chosen.is_none()).then_some(
                        "unrecognized section; use [default] or a known body name and retry",
                    )
                }
                Token::Setting("rayleigh_file", value)
                    if (known_body || defaults) && !unquote(value).trim().is_empty() =>
                {
                    None
                }
                Token::Setting(
                    "rayleigh_scale" | "rayleigh_limb_scale" | "rayleigh_emission_weight",
                    value,
                ) if (known_body || defaults)
                    && value
                        .parse::<f64>()
                        .is_ok_and(|v| (0.0..=10000.).contains(&v)) =>
                {
                    None
                }
                Token::Setting("magnify", value)
                    if (known_body || defaults)
                        && value
                            .parse::<f64>()
                            .is_ok_and(|v| (f64::MIN_POSITIVE..=100000.).contains(&v)) =>
                {
                    None
                }
                Token::Setting("color" | "orbit_color", value)
                    if (known_body || defaults) && !value.is_empty() =>
                {
                    None
                }
                Token::Setting("draw_orbit", "true" | "false") if known_body || defaults => None,
                Token::Setting("orbit", value)
                    if (known_body || defaults) && orbit_window(value).is_some() =>
                {
                    None
                }
                Token::Setting(
                    "marker_color" | "arc_color" | "text_color" | "marker_font",
                    value,
                ) if (known_body || defaults) && !unquote(value).trim().is_empty() => None,
                Token::Setting("marker_fontsize", value)
                    if (known_body || defaults)
                        && scene_integer(value).is_some_and(|v| (1..=256).contains(&v)) =>
                {
                    None
                }
                Token::Setting("arc_thickness", value)
                    if (known_body || defaults) && scene_thickness(value).is_some() =>
                {
                    None
                }
                Token::Setting("min_radius_for_markers", value)
                    if (known_body || defaults)
                        && value
                            .parse::<f64>()
                            .is_ok_and(|v| (0.0..=32768.).contains(&v)) =>
                {
                    None
                }
                Token::Setting("min_radius_for_label" | "max_radius_for_label", value)
                    if (known_body || defaults)
                        && value
                            .parse::<f64>()
                            .is_ok_and(|v| (0.0..=100000.).contains(&v)) =>
                {
                    None
                }
                // Both random selection modes are themselves refused by the
                // importer; true is the original stock eligibility default.
                Token::Setting("random_origin" | "random_target", "true") if defaults => None,
                Token::Setting(key, value)
                    if (active
                        || defaults
                        || (known_body
                            && matches!(
                                key,
                                "arc_file"
                                    | "marker_file"
                                    | "satellite_file"
                                    | "grid"
                                    | "grid1"
                                    | "grid2"
                                    | "grid_color"
                                    | "map"
                                    | "night_map"
                                    | "cloud_map"
                                    | "bump_map"
                                    | "specular_map"
                                    | "cloud_ssec"
                                    | "bump_scale"
                                    | "bump_shade"
                                    | "cloud_gamma"
                                    | "cloud_threshold"
                                    | "shade"
                                    | "twilight"
                                    | "map_bounds"
                                    | "mapbounds"
                            )))
                        && !value.is_empty() =>
                {
                    match key {
                        "shade" if scene_shade(value).is_some() => None,
                        "cloud_threshold" | "bump_shade" if scene_integer(value).is_some() => None,
                        "cloud_gamma"
                            if value
                                .parse::<f64>()
                                .is_ok_and(|v| (f64::MIN_POSITIVE..=100.0).contains(&v)) =>
                        {
                            None
                        }
                        "bump_scale"
                            if value
                                .parse::<f64>()
                                .is_ok_and(|v| (0.0..=100.0).contains(&v)) =>
                        {
                            None
                        }
                        "satellite_file"
                            if (defaults
                                || section_body
                                    .or(body)
                                    .is_none_or(|target| target == SceneBody::Earth))
                                && !unquote(value).trim().is_empty() =>
                        {
                            None
                        }
                        "arc_file" | "marker_file" if !unquote(value).trim().is_empty() => None,
                        "grid" | "cloud_ssec" if matches!(value, "true" | "false") => None,
                        "map_bounds" | "mapbounds"
                            if scene_map_bounds(value).is_some_and(|bounds| {
                                crate::raster::MapBounds::from_degrees(bounds, 1., [255; 3])
                                    .is_some()
                            }) =>
                        {
                            None
                        }
                        "grid1" if scene_integer(value).is_some_and(|v| (0..=90).contains(&v)) => {
                            None
                        }
                        "grid2" if scene_integer(value).is_some_and(|v| v >= 0) => None,
                        "grid_color" if scene_grid_color(value).is_some() => None,
                        "twilight"
                            if scene_integer(value).is_some_and(|v| (0..=90).contains(&v)) =>
                        {
                            None
                        }
                        "map" | "color" | "night_map" | "cloud_map" | "bump_map"
                        | "specular_map"
                            if known_body
                                || (defaults && matches!(key, "cloud_map" | "bump_map")) =>
                        {
                            None
                        }
                        _ => Some(key),
                    }
                }
                Token::Setting(key, _) => Some(key),
                Token::Name(_) if known_body => None,
                Token::Name(_) => {
                    Some("name outside a body section; move it under a body and retry")
                }
                Token::Unknown(_) => Some("unknown token; check the legacy syntax and retry"),
            };
            if let Some(issue) = issue {
                let issue = if let Some(key) = key {
                    let explanation = if issue == key {
                        config_setting_refusal(key, active, defaults, section_body, body)
                    } else {
                        issue
                    };
                    format!("{key}: {explanation}")
                } else {
                    issue.to_owned()
                };
                let section = section_body
                    .map(|body| format!(" [body: {}]", body.name().to_ascii_lowercase()))
                    .unwrap_or_default();
                problems.push(format!("line {line}: {issue}{section}"));
            }
            if problems.len() >= 24 {
                break;
            }
        }
        if problems.len() >= 24 {
            problems.push("stopped listing after 24 issues".into());
            break;
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(invalid(format!(
            "cannot import these legacy settings:\n{}",
            problems.join("\n")
        )))
    }
}

/// A migration may create a new destination-specific asset directory. The
/// scene file is the publication boundary. Remove only files created by this
/// run on failure; never recursively remove a directory or overwrite inputs.
struct CreatedImportAsset {
    path: PathBuf,
    id: [u64; 2],
    size: usize,
    digest: [u8; 32],
}
struct ImportAssets {
    directory: PathBuf,
    enabled: bool,
    created: bool,
    directory_id: Option<[u64; 2]>,
    committed: bool,
    total: usize,
    files: Vec<CreatedImportAsset>,
    sources: Vec<(PathBuf, usize, [u8; 32])>,
}
impl ImportAssets {
    fn new(destination: &Path, enabled: bool) -> Self {
        let mut directory = destination.as_os_str().to_owned();
        directory.push(".assets");
        Self {
            directory: directory.into(),
            enabled,
            created: false,
            directory_id: None,
            committed: false,
            total: 0,
            files: Vec::new(),
            sources: Vec::new(),
        }
    }
    fn capture(&mut self, path: &Path, limit: usize) -> io::Result<Vec<u8>> {
        use sha2::{Digest, Sha256};
        let bytes = import_bytes(path, limit)?;
        self.sources
            .push((path.to_owned(), limit, Sha256::digest(&bytes).into()));
        Ok(bytes)
    }
    fn check_sources(&self) -> io::Result<()> {
        use sha2::{Digest, Sha256};
        if self.created && directory_identity(&self.directory).ok() != self.directory_id {
            return Err(invalid("import asset directory changed before publication"));
        }
        for (path, limit, expected) in &self.sources {
            let actual: [u8; 32] = Sha256::digest(import_bytes(path, *limit)?).into();
            if &actual != expected {
                return Err(invalid(format!(
                    "legacy import input changed: {}",
                    path.display()
                )));
            }
        }
        Ok(())
    }
    fn write(&mut self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        if !self.enabled {
            return Err(invalid("annotation normalization creates new project-local assets; rerun with --write NEW.scene.toml (no files written)"));
        }
        self.total = self
            .total
            .checked_add(bytes.len())
            .filter(|n| *n <= 128 * 1024 * 1024)
            .ok_or_else(|| invalid("normalized import assets exceed 128 MiB"))?;
        if !self.created {
            fs::create_dir(&self.directory).map_err(|error| {
                invalid(format!(
                    "cannot reserve import asset directory {}: {error}",
                    self.directory.display()
                ))
            })?;
            self.created = true;
            self.directory_id = Some(directory_identity(&self.directory)?);
        }
        if directory_identity(&self.directory).ok() != self.directory_id {
            return Err(invalid("import asset directory became linked or changed"));
        }
        let path = self.directory.join(name);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let id = short_identity(&file)?;
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        // Windows can defer the final write timestamp until handle close.
        // Match the stable file identity, then read the finished or partial
        // bytes for rollback; do not unlink an externally replaced file.
        drop(file);
        use sha2::{Digest, Sha256};
        if short_identity(&xplanet_receipt_fs::open(&path)?)? != id {
            return Err(invalid("staged import asset changed before close"));
        }
        let captured = import_bytes(&path, bytes.len())?;
        let digest: [u8; 32] = Sha256::digest(&captured).into();
        self.files.push(CreatedImportAsset {
            path: path.clone(),
            id,
            size: captured.len(),
            digest,
        });
        result?;
        if captured != bytes {
            return Err(invalid("staged import asset changed after write"));
        }
        self.sources.push((path.clone(), bytes.len(), digest));
        Ok(path)
    }
}
impl Drop for ImportAssets {
    fn drop(&mut self) {
        use sha2::{Digest, Sha256};
        if !self.committed
            && self.created
            && self.directory_id.is_some()
            && directory_identity(&self.directory).ok() == self.directory_id
        {
            for asset in self.files.iter().rev() {
                let owns = xplanet_receipt_fs::open(&asset.path)
                    .and_then(|f| short_identity(&f))
                    .is_ok_and(|actual| actual == asset.id);
                if owns
                    && import_bytes(&asset.path, asset.size)
                        .is_ok_and(|bytes| <[u8; 32]>::from(Sha256::digest(bytes)) == asset.digest)
                {
                    let _ = fs::remove_file(&asset.path);
                }
            }
            if directory_identity(&self.directory).ok() == self.directory_id {
                let _ = fs::remove_dir(&self.directory);
            }
        }
    }
}
fn short_identity(file: &fs::File) -> io::Result<[u64; 2]> {
    let id = xplanet_receipt_fs::identity(file)?;
    Ok([id[0], id[1]])
}
fn directory_identity(path: &Path) -> io::Result<[u64; 2]> {
    if path.canonicalize()? != path || !path.is_dir() {
        return Err(invalid("import directory changed"));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // A directory handle requires FILE_FLAG_BACKUP_SEMANTICS.
        options.custom_flags(0x02000000);
    }
    short_identity(&options.open(path)?)
}
fn import_bytes(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    if path.canonicalize()? != path {
        return Err(invalid("import input became linked"));
    }
    let mut file = xplanet_receipt_fs::open(path)?;
    let identity = xplanet_receipt_fs::identity(&file)?;
    let mut bytes = Vec::new();
    (&mut file).take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit
        || identity != xplanet_receipt_fs::identity(&file)?
        || path.canonicalize()? != path
        || identity != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(path)?)?
    {
        return Err(invalid("import input oversized or changed while reading"));
    }
    Ok(bytes)
}

/// Deliberately bounded lexically recognized satellite migration. A valid
/// original scalar overwrites its predecessor; circles append. A blank
/// title before the sole ID means default catalog name, whereas a blank
/// title after it suppresses the label. Retain all other values exactly.
fn normalize_satellite_rows(bytes: &[u8]) -> io::Result<Option<Vec<u8>>> {
    crate::records::check_authored_rows(bytes, crate::records::ANNOTATION_MAX_BYTES, "satellite")?;
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    let mut normalized = String::new();
    let mut changed = false;
    for (i, line) in text.lines().enumerate() {
        let bad = |why: &str| invalid(format!("satellite line {}: {why}", i + 1));
        let words = crate::records::tokens(line).ok_or_else(|| bad("invalid selector syntax"))?;
        if words.is_empty() {
            normalized.push_str(line);
            normalized.push('\n');
            continue;
        }
        let mut fields = Vec::<Option<String>>::new();
        let mut keys = std::collections::BTreeMap::new();
        let mut title = None;
        let mut id = None;
        let mut row_changed = false;
        for word in words {
            if crate::orbit_elements::selector_id(word).is_some() {
                if id.replace(fields.len()).is_some() {
                    return Err(bad("multiple catalog IDs cannot be normalized"));
                }
                fields.push(Some(word.to_owned()));
            } else if let Some(value) = word
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| word.strip_prefix('{').and_then(|v| v.strip_suffix('}')))
            {
                if let Some((old, _)) = title.replace((fields.len(), value.is_empty())) {
                    fields[old] = None;
                    row_changed = true;
                }
                fields.push(Some(word.to_owned()));
            } else if let Some((key, value)) = word.split_once('=') {
                let canonical = match key {
                    "arc_thickness" | "thickness" => "thickness",
                    "image" | "font" | "fontsize" | "color" | "transparent" | "spacing"
                    | "trail" | "align" => key,
                    "circle" | "altcirc" => {
                        fields.push(Some(word.to_owned()));
                        continue;
                    }
                    "trail_output" => {
                        return Err(bad(
                            "trail_output cannot be imported; no reports are written",
                        ))
                    }
                    _ => return Err(bad("unknown satellite setting cannot be normalized")),
                };
                if value.is_empty() {
                    return Err(bad("empty satellite setting"));
                }
                if let Some(old) = keys.insert(canonical, fields.len()) {
                    fields[old] = None;
                    row_changed = true;
                }
                let mut field = word.to_owned();
                if canonical == "align" {
                    let raw = value
                        .strip_prefix('"')
                        .and_then(|v| v.strip_suffix('"'))
                        .unwrap_or(value);
                    let full = match raw.bytes().next().map(|b| b.to_ascii_lowercase()) {
                        Some(b'r') => "right",
                        Some(b'l') => "left",
                        Some(b'a') => "above",
                        Some(b'b') => "below",
                        Some(b'c') => "center",
                        _ => return Err(bad("invalid satellite alignment")),
                    };
                    if raw != full {
                        field = format!("align={full}");
                        row_changed = true;
                    }
                } else if canonical == "trail" {
                    let inner = value
                        .strip_prefix('{')
                        .and_then(|v| v.strip_suffix('}'))
                        .ok_or_else(|| bad("invalid satellite trail braces"))?;
                    let (kind, window) = inner
                        .split_once(',')
                        .ok_or_else(|| bad("invalid satellite trail window"))?;
                    let full = match kind.as_bytes().first().map(u8::to_ascii_lowercase) {
                        Some(b'g') => "ground",
                        Some(b'o') => "orbit",
                        _ => return Err(bad("invalid satellite trail type")),
                    };
                    if kind != full {
                        field = format!("trail={{{full},{window}}}");
                        row_changed = true;
                    }
                }
                fields.push(Some(field));
            } else {
                return Err(bad("ambiguous satellite token cannot be normalized"));
            }
        }
        let id = id.ok_or_else(|| bad("missing catalog ID"))?;
        if let Some((index, true)) = title.filter(|(index, empty)| *empty && *index < id) {
            fields[index] = None;
            row_changed = true;
        }
        if row_changed {
            normalized.push_str(&fields.into_iter().flatten().collect::<Vec<_>>().join(" "));
            changed = true;
        } else {
            normalized.push_str(line);
        }
        normalized.push('\n');
    }
    Ok(changed.then(|| normalized.into_bytes()))
}

fn explicit_import_path(root: &Path, name: &str, field: &str) -> io::Result<PathBuf> {
    let path = PathBuf::from(super::document::bundle_path(root, name, field)?);
    let real = path
        .canonicalize()
        .map_err(|error| invalid(format!("{field} {name}: {error}")))?;
    if real != path || !path.is_file() {
        return Err(invalid(format!(
            "{field} {name} requires a contained regular file without links"
        )));
    }
    Ok(path)
}

fn normalize_spice_rows(bytes: &[u8]) -> io::Result<Option<Vec<u8>>> {
    crate::records::check_authored_rows(bytes, super::spice_layers::MAX_ROW, "SPICE annotation")?;
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    let mut output = String::new();
    let mut changed = false;
    for (i, line) in text.lines().enumerate() {
        let bad = |why: &str| invalid(format!("SPICE annotation line {}: {why}", i + 1));
        let words = crate::records::tokens(line).ok_or_else(|| bad("invalid syntax"))?;
        if words.is_empty() {
            output.push_str(line);
            output.push('\n');
            continue;
        }
        let mut fields = Vec::<Option<String>>::new();
        let mut keys = std::collections::BTreeMap::new();
        let mut id = None;
        let mut title = None;
        let mut row_changed = false;
        for word in words {
            if word.parse::<i32>().is_ok() {
                if id.replace(fields.len()).is_some() {
                    return Err(bad("multiple NAIF IDs cannot be normalized"));
                }
                fields.push(Some(word.to_owned()));
                continue;
            }
            if let Some(text) = word
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| word.strip_prefix('{').and_then(|v| v.strip_suffix('}')))
            {
                if let Some((old, _)) = title.replace((fields.len(), text.is_empty())) {
                    fields[old] = None;
                    row_changed = true;
                }
                fields.push(Some(word.to_owned()));
                continue;
            }
            let Some((key, value)) = word.split_once('=') else {
                return Err(bad("ambiguous token cannot be normalized"));
            };
            let canonical = match key {
                "arc_thickness" | "thickness" => "thickness",
                "relative_to" | "trail" | "align" | "color" | "font" | "fontsize" | "image"
                | "symbolsize" | "transparent" => key,
                _ => return Err(bad("unknown or unqualified SPICE annotation key")),
            };
            if value.is_empty() {
                return Err(bad("empty SPICE setting"));
            }
            if let Some(old) = keys.insert(canonical, fields.len()) {
                if matches!(canonical, "relative_to" | "trail") {
                    return Err(bad(
                        "repeated SPICE reference body or trail geometry cannot be normalized",
                    ));
                }
                fields[old] = None;
                row_changed = true;
            }
            let mut field = word.to_owned();
            if canonical == "align" {
                let raw = unquote(value);
                let full = match raw.as_bytes().first().map(u8::to_ascii_lowercase) {
                    Some(b'r') => "right",
                    Some(b'l') => "left",
                    Some(b'a') => "above",
                    Some(b'b') => "below",
                    Some(b'c') => "center",
                    _ => return Err(bad("invalid SPICE alignment")),
                };
                if raw != full {
                    field = format!("align={full}");
                    row_changed = true;
                }
            }
            // Validate every original field independently, even if a later
            // value supersedes it: the original would reject invalid input
            // and the normalizer must never conceal it. The known signed ID
            // here is a lexical anchor only; actual IDs use selected kernels.
            super::spice_layers::parse(&format!("-32 {field}"), i + 1, true)
                .map_err(|error| bad(&error.to_string()))?;
            fields.push(Some(field));
        }
        let id = id.ok_or_else(|| bad("missing signed NAIF annotation ID"))?;
        if let Some((index, true)) = title.filter(|(index, empty)| *empty && *index < id) {
            fields[index] = None;
            row_changed = true;
        }
        if row_changed {
            output.push_str(&fields.into_iter().flatten().collect::<Vec<_>>().join(" "));
            changed = true;
        } else {
            output.push_str(line);
        }
        output.push('\n');
    }
    Ok(changed.then(|| output.into_bytes()))
}

fn prepare_spice_import(
    root: &Path,
    opts: &mut Options,
    spec: &ExplicitSpiceImport,
    flags: &[String],
    staged: &mut ImportAssets,
) -> io::Result<Option<(Vec<String>, Vec<String>)>> {
    if spec.kernels.is_empty() {
        return Ok(None);
    }
    if flags
        .iter()
        .step_by(2)
        .any(|arg| matches!(arg.as_str(), "-font" | "-fontsize" | "-ephemeris_file"))
    {
        return Err(invalid("explicit SPICE annotation import does not infer a global font, fontsize, or JPL/planetary ephemeris override; set per-record styles and select one explicit kernel source"));
    }
    let mut kernels = Vec::new();
    let mut originals = Vec::new();
    for name in &spec.kernels {
        let path = explicit_import_path(root, name, "--spice-kernel")?;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("bsp"))
            || kernels.contains(&path)
        {
            return Err(invalid(
                "--spice-kernel requires distinct project-local .bsp files",
            ));
        }
        super::document::check_spk(&path)
            .map_err(|error| invalid(format!("--spice-kernel {name}: {error}")))?;
        // Bind actual selected bytes; these kernels are referenced, not copied.
        staged.capture(&path, 128 * 1024 * 1024)?;
        kernels.push(path);
    }
    let mut output = Vec::new();
    for (index, name) in spec.annotations.iter().enumerate() {
        let path = explicit_import_path(root, name, "--spice-annotation")?;
        if originals.contains(&path) {
            return Err(invalid(
                "--spice-annotation requires distinct project-local files",
            ));
        }
        let bytes = staged.capture(&path, super::spice_layers::MAX_FILE as usize)?;
        let normalized = normalize_spice_rows(&bytes)
            .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        let old = super::spice_layers::read_rows(&path, false)?;
        let selected = if let Some(bytes) = normalized {
            staged.write(&format!("spice-{index:04}"), &bytes)?
        } else {
            path.clone()
        };
        let new = super::spice_layers::read_rows(&selected, true)?;
        if old.len() != new.len()
            || !old
                .iter()
                .zip(&new)
                .all(|(a, b)| a.line == b.line && a.value == b.value)
        {
            return Err(invalid(format!(
                "{}: normalized SPICE records differ from legacy semantics",
                path.display()
            )));
        }
        for row in &new {
            if let Some(image) = row
                .value
                .image
                .as_deref()
                .filter(|path| !path.as_os_str().is_empty())
            {
                assets::bundled_marker_asset(&opts.search, "images", image)?;
            }
            if row.value.has_label() {
                assets::bundled_marker_asset(
                    &opts.search,
                    "fonts",
                    row.value
                        .font
                        .as_deref()
                        .unwrap_or_else(|| Path::new("FreeMonoBold.ttf")),
                )?;
            }
        }
        output.push(portable(root, Some(&selected))?.expect("selected SPICE annotation"));
        originals.push(path);
    }
    let paths = kernels
        .iter()
        .map(|path| portable(root, Some(path)).map(|p| p.expect("kernel supplied")))
        .collect::<io::Result<Vec<_>>>()?;
    opts.authored_spice = kernels;
    opts.import_spice_annotations = originals;
    Ok(Some((paths, output)))
}

/// Normalize only demonstrably order-independent last-value marker/arc
/// scalars. Arc radii are positional and marker geometry/locale options
/// cannot be collapsed. The old and new typed records must still agree.
fn normalize_ground_rows(bytes: &[u8], marker: bool) -> io::Result<Option<Vec<u8>>> {
    let kind = if marker { "marker" } else { "arc" };
    crate::records::check_authored_rows(bytes, crate::records::ANNOTATION_MAX_BYTES, kind)?;
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    let mut changed = false;
    let mut output = String::new();
    for (i, line) in text.lines().enumerate() {
        let bad = |why: &str| invalid(format!("{kind} line {}: {why}", i + 1));
        let words = crate::records::tokens(line).ok_or_else(|| bad("invalid annotation syntax"))?;
        let mut fields = Vec::<Option<String>>::new();
        let mut keys = std::collections::BTreeMap::new();
        let mut title = None;
        let mut radius_count = 0;
        let mut sticky_false = false;
        let mut row_changed = false;
        for word in words {
            if marker
                && (word
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .is_some()
                    || word
                        .strip_prefix('{')
                        .and_then(|v| v.strip_suffix('}'))
                        .is_some())
            {
                if let Some(old) = title.replace(fields.len()) {
                    fields[old] = None;
                    row_changed = true;
                }
                fields.push(Some(word.to_owned()));
                continue;
            }
            let Some((key, value)) = word.split_once('=') else {
                // Coordinates are preserved verbatim in their original order;
                // validated by both typed decoders, never rewritten.
                fields.push(Some(word.to_owned()));
                continue;
            };
            let canonical = if marker {
                match key {
                    "min_radius_for_markers" | "min_radius" => "min_radius",
                    "radius" | "max_radius" | "position" | "lang" | "timezone" | "image"
                    | "font" | "fontsize" | "color" | "transparent" | "align" | "symbolsize"
                    | "opacity" | "outlined" => key,
                    _ => return Err(bad("unsupported marker setting cannot be normalized")),
                }
            } else {
                match key {
                    "radius" => {
                        radius_count += 1;
                        if radius_count > 2 {
                            return Err(bad(
                                "more than two arc radius endpoints cannot be normalized",
                            ));
                        }
                        fields.push(Some(word.to_owned()));
                        continue;
                    }
                    "arc_thickness" | "thickness" => "thickness",
                    "color" | "spacing" => key,
                    _ => return Err(bad("unsupported arc setting cannot be normalized")),
                }
            };
            if value.is_empty() {
                return Err(bad("empty annotation setting"));
            }
            if let Some(old) = keys.insert(canonical, fields.len()) {
                if marker
                    && matches!(
                        canonical,
                        "radius" | "min_radius" | "max_radius" | "position" | "lang" | "timezone"
                    )
                {
                    return Err(bad(
                        "repeated marker geometry or locale setting cannot be normalized",
                    ));
                }
                fields[old] = None;
                row_changed = true;
            }
            let mut field = word.to_owned();
            if marker {
                match canonical {
                    "align" => {
                        let full = match value.as_bytes().first().map(u8::to_ascii_lowercase) {
                            Some(b'r') => "right",
                            Some(b'l') => "left",
                            Some(b'a') => "above",
                            Some(b'b') => "below",
                            Some(b'c') => "center",
                            _ => return Err(bad("invalid marker alignment")),
                        };
                        if value != full {
                            field = format!("align={full}");
                            row_changed = true;
                        }
                    }
                    "position" => {
                        let full = if value.starts_with("pi") {
                            "pixel"
                        } else if value.starts_with("abs") {
                            "absolute"
                        } else {
                            value
                        };
                        if value != full {
                            field = format!("position={full}");
                            row_changed = true;
                        }
                    }
                    "outlined" => {
                        match value.as_bytes().first().map(u8::to_ascii_lowercase) {
                            Some(b'f') => sticky_false = true,
                            Some(b't') => {}
                            _ => return Err(bad("invalid marker outlined setting")),
                        }
                        let full = if sticky_false { "false" } else { "true" };
                        if value != full {
                            field = format!("outlined={full}");
                            row_changed = true;
                        }
                    }
                    _ => {}
                }
            }
            fields.push(Some(field));
        }
        if row_changed {
            output.push_str(&fields.into_iter().flatten().collect::<Vec<_>>().join(" "));
            changed = true;
        } else {
            output.push_str(line);
        }
        output.push('\n');
    }
    Ok(changed.then(|| output.into_bytes()))
}

fn satellite_paths(
    root: &Path,
    search: &[PathBuf],
    sources: &[crate::satellite_layers::Source],
    palette: &crate::colors::Palette,
    staging: &mut ImportAssets,
) -> io::Result<Vec<String>> {
    sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let selector = local_file(root, &source.selector)?;
            let catalog = source.catalog.as_deref().ok_or_else(|| {
                invalid(format!(
                    "satellite selector {} requires a local TLE or OMM companion",
                    source.selector.display()
                ))
            })?;
            let chosen = local_file(root, catalog)?;
            let sibling = resolve_companion(&[], "", &selector).ok_or_else(|| {
                invalid(format!(
                    "satellite catalog must be beside {}",
                    selector.display()
                ))
            })?;
            if chosen != local_file(root, &sibling)? {
                return Err(invalid(format!(
                    "satellite catalog must be beside {}",
                    selector.display()
                )));
            }
            let companion = staging.capture(&chosen, 16 * 1024 * 1024)?;
            let catalog = if chosen.extension().is_some_and(|ext| ext == "csv") {
                crate::orbit_elements::read_omm(
                    std::io::Cursor::new(&companion),
                    Rounding::Shipping,
                )?
            } else {
                crate::orbit_elements::read_tle(std::io::Cursor::new(&companion))?
            };
            let known = catalog
                .records
                .into_iter()
                .map(|record| (record.id, record))
                .collect();
            let bad = |line, why: &str| invalid(format!("{}:{}: {why}", selector.display(), line));
            let defaults = crate::satellite_layers::OverlayStyle {
                arc: crate::arcs::ArcStyle::default(),
                caption_size: crate::satellite_layers::DEFAULT_CAPTION_SIZE,
                marker_color: [255, 0, 0],
            };
            let initial = staging.capture(&selector, 4 * 1024 * 1024)?;
            let normalized = normalize_satellite_rows(&initial)
                .map_err(|error| invalid(format!("{}: {error}", selector.display())))?;
            let legacy = crate::satellite_layers::read_selector(
                &selector, &known, palette, &defaults, false, false,
            )?;
            if let Some(problem) = legacy.diagnostics.first() {
                return Err(bad(problem.line, &problem.message));
            }
            let selected = if let Some(bytes) = normalized {
                let name = format!("satellite-{index:04}");
                let suffix = if chosen.extension().is_some_and(|ext| ext == "csv") {
                    ".omm.csv"
                } else {
                    ".tle"
                };
                let selected = staging.write(&name, &bytes)?;
                staging.write(&format!("{name}{suffix}"), &companion)?;
                selected
            } else {
                selector.clone()
            };
            let authored = crate::satellite_layers::read_selector(
                &selected, &known, palette, &defaults, true, false,
            )?;
            if let Some(problem) = authored.diagnostics.first() {
                return Err(bad(problem.line, &problem.message));
            }
            if legacy.rows.len() != authored.rows.len() {
                return Err(invalid("legacy satellite rows do not match authored rows"));
            }
            for (row, old) in authored.rows.iter().zip(&legacy.rows) {
                if !row.same_import_semantics(old) {
                    return Err(bad(
                        row.line,
                        "normalized satellite row does not match legacy decoded semantics",
                    ));
                }
                if let Some(image) = row.image.as_deref().filter(|v| *v != "none") {
                    assets::bundled_marker_asset(search, "images", Path::new(image))?;
                }
                if row.title.as_ref().is_some_and(|title| !title.is_empty()) {
                    assets::bundled_marker_asset(
                        search,
                        "fonts",
                        row.font
                            .as_deref()
                            .unwrap_or_else(|| Path::new("FreeMonoBold.ttf")),
                    )?;
                }
            }
            portable(root, Some(&selected)).map(|p| p.expect("satellite selector supplied"))
        })
        .collect()
}

// The JSON tool format represents missing options as null. TOML has no null.
fn omit_absent_fields(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, v| !v.is_null());
            fields.values_mut().for_each(omit_absent_fields);
        }
        Value::Array(values) => values.iter_mut().for_each(omit_absent_fields),
        _ => {}
    }
}

fn display_frame(frame: SceneFrame) -> io::Result<RgbImage> {
    match frame {
        SceneFrame::Rgb(rgb) => Ok(rgb),
        SceneFrame::Rgba(rgba) => flatten(rgba),
    }
}

#[doc(hidden)]
pub fn run_import_command(args: &[String], mut out: impl Write) -> io::Result<()> {
    let usage = || {
        invalid(
            "usage from the scene folder: xplanet --import-legacy CONFIG.conf [--write NEW.scene.toml|NEW.json] -- -date YYYYMMDD.HHMMSS -geometry WIDTHxHEIGHT [RENDER_OPTIONS] [--spice-kernel FILE --spice-annotation FILE]",
        )
    };
    let (config, rest) = args.split_first().ok_or_else(usage)?;
    let (dest, render_args) = match rest {
        [separator, tail @ ..] if separator == "--" => (None, tail),
        [flag, name, separator, tail @ ..] if flag == "--write" && separator == "--" => {
            (Some(Path::new(name)), tail)
        }
        _ => return Err(usage()),
    };
    let root = fs::canonicalize(std::env::current_dir()?)?;
    let config = Path::new(config);
    if config
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("conf"))
    {
        return Err(invalid(
            "import accepts only a .conf, not xp.def or a shell file",
        ));
    }
    let source = local_file(&root, config)?;
    let mut destination = root.join("candidate.scene.toml");
    if let Some(dest) = dest {
        if !matches!(
            dest.components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        ) || dest.extension().is_none_or(|ext| {
            !ext.eq_ignore_ascii_case("json") && !ext.eq_ignore_ascii_case("toml")
        }) {
            return Err(invalid(
                "--write requires a new .toml or .json filename in the scene directory",
            ));
        }
        destination = root.join(dest);
        match fs::symlink_metadata(&destination) {
            Ok(_) => return Err(invalid("destination already exists; no file written")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let text = config_syntax::read_config(&source)?;
    let request = (|| {
        let (instant, flags, spice_import) = parse_flags(render_args)?;
        let legacy = SceneRequest::from_legacy_args(&flags, instant, instant.unix_seconds() as u32)
            .map_err(|error| {
                invalid(format!(
                    "invalid legacy option value: {error}; fix the option and retry"
                ))
            })?;
        if !legacy.option_warnings().is_empty() {
            return Err(invalid(format!(
                "cannot import renderer fallbacks; fix the option values and retry: {}",
                legacy.option_warnings().join("; ")
            )));
        }
        Ok((legacy, instant, flags, spice_import))
    })();
    // A failed command does not prevent a safe lexical check of the input.
    // Without a valid request there is no selected-body context; do not guess it.
    let target = request
        .as_ref()
        .ok()
        .map(|(v, _, _, _)| v.options.scene.camera.body);
    let config_check = check_config(&text, target);
    let (mut legacy, instant, flags, spice_import) = match (request, config_check) {
        (Ok(request), Ok(())) => request,
        (Err(options), Err(config)) => return Err(invalid(format!("{options}\n{config}"))),
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    let seed = instant.unix_seconds() as u32;
    let opts = &mut legacy.options;
    opts.search = vec![root.clone()];
    opts.config = source;
    let camera = opts.scene.camera;
    if matches!(camera.origin, Some(Observer::Norad(_)))
        || matches!(camera.aim_target, Some(AimTarget::Norad(_)))
    {
        return Err(invalid("NORAD camera migration requires explicit camera.norad_catalog and observer_norad_id or aim_norad_id; implicit legacy catalog selection is not imported"));
    }
    if matches!(camera.origin, Some(Observer::Naif(_)))
        || matches!(camera.aim_target, Some(AimTarget::Naif(_)))
    {
        return Err(invalid("NAIF camera migration requires explicit [spice].kernels and camera.observer_naif_id or camera.aim_naif_id; implicit .krn companions are not imported"));
    }
    if opts.canvas.is_some()
        || opts.target_choice.is_some()
        || opts.origin_choice.is_some()
        || opts.random_projection
        || (camera.aim_target.is_some() && !matches!(camera.aim_target, Some(AimTarget::AlongPath)))
    {
        return Err(invalid(
            "the selected canvas, camera or projection parameter cannot be imported; recreate it in TOML or stay on Xplanet 1.6.2",
        ));
    }
    let palette_path = root.join("rgb.txt");
    let has_palette = match fs::symlink_metadata(&palette_path) {
        Ok(_) => {
            local_file(&root, &palette_path)?;
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if has_palette && fs::metadata(&palette_path)?.len() > 128 * 1024 {
        return Err(invalid("local palette exceeds 128 KiB"));
    }
    let palette = load_palette(&opts.search)?;
    let maps = Maps::parse(
        AssetSource::LegacyConfig(&text),
        &opts.search,
        &palette,
        camera.body,
        opts.status.size,
    )?;
    let default_ssec_true = maps.default_orbit.cloud_ssec == Some(true);
    let explicit_target_ssec = maps.cloud_ssec != default_ssec_true;
    // Ordered legacy replay already resolved every body's effective lists (including
    // late default copies). Factor out only an actual common prefix. Any other
    // order must remain explicit per body rather than inventing inheritance.
    let common = |primary: &[PathBuf], layer: fn(&BodyMap) -> &[PathBuf]| {
        primary
            .iter()
            .enumerate()
            .take_while(|(index, path)| {
                maps.body_maps
                    .iter()
                    .all(|(_, style)| layer(style).get(*index) == Some(*path))
            })
            .count()
    };
    let inherited_markers = common(&maps.assets.layers.markers, |style| &style.marker_files);
    let inherited_arcs = common(&maps.assets.layers.arcs, |style| &style.arc_files);
    // Normalize each distinct selected source once, preserving the original
    // order in target and companion lists (including shared default prefixes).
    let distinct = |primary: &[PathBuf], layer: fn(&BodyMap) -> &[PathBuf]| {
        let mut paths = Vec::new();
        for path in primary
            .iter()
            .chain(maps.body_maps.iter().flat_map(|(_, style)| layer(style)))
        {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        paths
    };
    let mut staged = ImportAssets::new(&destination, dest.is_some());
    let imported_spice = prepare_spice_import(&root, opts, &spice_import, &flags, &mut staged)?;

    let mut sky_arc_paths = Vec::new();
    let sky_style = ArcStyle {
        color: [128; 3],
        thickness: opts.arc_thickness,
        spacing: opts.arc_spacing,
    };
    for (index, requested) in opts.global_arcs.iter().enumerate() {
        let path = local_file(&root, &resolve(&opts.search, "arcs", requested))?;
        let original = staged.capture(&path, 512 * 1024)?;
        let normalized = normalize_ground_rows(&original, false)?;
        let selected = normalized.as_deref().unwrap_or(&original);
        let old = crate::arcs::read_sky_arcs(&original[..], sky_style, &palette)?;
        let new = crate::arcs::read_authored_sky_arcs(selected, sky_style, &palette)?;
        if old.len() != new.len()
            || !old
                .iter()
                .zip(&new)
                .all(|(a, b)| a.same_import_semantics(b))
        {
            return Err(invalid(format!(
                "{}: normalized sky arc differs from legacy semantics",
                path.display()
            )));
        }
        let selected = if let Some(bytes) = normalized {
            staged.write(&format!("sky-arc-{index:04}"), &bytes)?
        } else {
            path
        };
        sky_arc_paths.push(portable(&root, Some(&selected))?.expect("sky arc path supplied"));
    }
    let mut arc_selection = std::collections::BTreeMap::new();
    for (index, original_path) in distinct(&maps.assets.layers.arcs, |style| &style.arc_files)
        .iter()
        .enumerate()
    {
        let path = original_path;
        let path = local_file(&root, path)?;
        let original = staged.capture(&path, 4 * 1024 * 1024)?;
        let normalized = normalize_ground_rows(&original, false)
            .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        let selected = normalized.as_deref().unwrap_or(&original);
        let mut styles = Vec::new();
        if maps.assets.layers.arcs.contains(original_path) {
            styles.push(maps.arc_style);
        }
        for (_, owner) in &maps.body_maps {
            if owner.arc_files.contains(original_path) {
                styles.push(super::scene_render::companion_ground_styles(opts, &maps, owner)?.1);
            }
        }
        for style in styles {
            let old = crate::arcs::read_arcs_with_colors(&original[..], style, &palette)?;
            let new = crate::arcs::read_authored_ground_arcs(selected, style, &palette)?;
            if old.len() != new.len()
                || !old
                    .iter()
                    .zip(&new)
                    .all(|(a, b)| a.same_import_semantics(b))
            {
                return Err(invalid(format!(
                    "{}: normalized arc records differ from legacy semantics",
                    path.display()
                )));
            }
        }
        let selected = if let Some(bytes) = normalized {
            staged.write(&format!("arc-{index:04}"), &bytes)?
        } else {
            path
        };
        arc_selection.insert(
            original_path.clone(),
            portable(&root, Some(&selected))?.expect("arc path supplied"),
        );
    }
    let mut sky_marker_paths = Vec::new();
    let sky_style = super::scene_render::global_marker_style(opts, &palette);
    for (index, requested) in opts.global_markers.iter().enumerate() {
        let path = local_file(&root, &resolve(&opts.search, "markers", requested))?;
        let original = staged.capture(&path, 4 * 1024 * 1024)?;
        let normalized = normalize_ground_rows(&original, true)?;
        let selected = normalized.as_deref().unwrap_or(&original);
        let old = markers::read_legacy_markers_located(
            io::BufReader::new(&original[..]),
            &palette,
            &sky_style,
        )?;
        let rows = markers::read_authored_markers_located(
            io::BufReader::new(selected),
            &palette,
            &sky_style,
        )
        .map_err(|error| crate::records::locate_record_error(error, &path, "layers.sky_markers"))?;
        if old.len() != rows.len()
            || !old
                .iter()
                .zip(&rows)
                .all(|(a, b)| a.line == b.line && a.value == b.value)
        {
            return Err(invalid(format!(
                "{}: normalized sky markers differ from legacy semantics",
                path.display()
            )));
        }
        for row in rows {
            super::scene_render::refuse_sky_named(&row, &path, "layers.sky_markers")?;
            let record = row.value;
            if record.marker.controls.language.is_some()
                && record
                    .label
                    .as_ref()
                    .is_some_and(|label| label.timezone.is_some() && label.text.contains('%'))
            {
                return Err(invalid(format!(
                    "{}:{}: marker lang cannot be applied to timestamp labels",
                    path.display(),
                    row.line
                )));
            }
            if !record.marker.image.as_os_str().is_empty() {
                assets::bundled_marker_asset(&opts.search, "images", &record.marker.image)?;
            }
            if let Some(label) = record.label {
                assets::bundled_marker_asset(
                    &opts.search,
                    "fonts",
                    label
                        .font
                        .as_deref()
                        .unwrap_or_else(|| Path::new("FreeMonoBold.ttf")),
                )?;
            }
        }
        let selected = if let Some(bytes) = normalized {
            staged.write(&format!("sky-marker-{index:04}"), &bytes)?
        } else {
            path
        };
        sky_marker_paths.push(portable(&root, Some(&selected))?.expect("sky marker path supplied"));
    }
    let mut marker_selection = std::collections::BTreeMap::new();
    for (index, original_path) in distinct(&maps.assets.layers.markers, |style| &style.marker_files)
        .iter()
        .enumerate()
    {
        let path = original_path;
        let path = local_file(&root, path)?;
        let original = staged.capture(&path, 4 * 1024 * 1024)?;
        let normalized = normalize_ground_rows(&original, true)
            .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        let selected = normalized.as_deref().unwrap_or(&original);
        let mut styles = Vec::new();
        if maps.assets.layers.markers.contains(original_path) {
            styles.push((false, maps.marker_style.clone()));
        }
        for (_, owner) in &maps.body_maps {
            if owner.marker_files.contains(original_path) {
                styles.push((
                    true,
                    super::scene_render::companion_ground_styles(opts, &maps, owner)?.0,
                ));
            }
        }
        for (companion, style) in styles {
            let old = markers::read_legacy_markers_located(
                io::BufReader::new(&original[..]),
                &palette,
                &style,
            )?;
            let records = markers::read_authored_markers_located(
                io::BufReader::new(selected),
                &palette,
                &style,
            )
            .map_err(|error| crate::records::locate_record_error(error, &path, "marker"))?;
            if old.len() != records.len()
                || !old
                    .iter()
                    .zip(&records)
                    .all(|(a, b)| a.line == b.line && a.value == b.value)
            {
                return Err(invalid(format!(
                    "{}: normalized marker records differ from legacy semantics",
                    path.display()
                )));
            }
            for row in records {
                if companion && camera.projection != Projection::Globe {
                    super::scene_render::refuse_unqualified_companion_named(
                        &row,
                        &path,
                        "companion marker",
                    )?;
                }
                let record = row.value;
                if record.marker.controls.language.is_some()
                    && record
                        .label
                        .as_ref()
                        .is_some_and(|label| label.timezone.is_some() && label.text.contains('%'))
                {
                    return Err(invalid(format!("{}:{}: marker lang cannot be applied to timestamp labels; normalize the locale-dependent label before import", path.display(), row.line)));
                }
                if !record.marker.image.as_os_str().is_empty() {
                    assets::bundled_marker_asset(&opts.search, "images", &record.marker.image)?;
                }
                if let Some(label) = record.label {
                    let font = label
                        .font
                        .as_deref()
                        .unwrap_or_else(|| Path::new("FreeMonoBold.ttf"));
                    if font.is_absolute() && style.font.as_deref() == Some(font) {
                        local_file(&root, font)?;
                    } else {
                        assets::bundled_marker_asset(&opts.search, "fonts", font)?;
                    }
                }
            }
        }
        let selected = if let Some(bytes) = normalized {
            staged.write(&format!("marker-{index:04}"), &bytes)?
        } else {
            path
        };
        marker_selection.insert(
            original_path.clone(),
            portable(&root, Some(&selected))?.expect("marker path supplied"),
        );
    }
    let mut marker_paths = maps
        .assets
        .layers
        .markers
        .iter()
        .map(|path| {
            marker_selection
                .get(path)
                .cloned()
                .ok_or_else(|| invalid("missing normalized marker selection"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let mut arc_paths = maps
        .assets
        .layers
        .arcs
        .iter()
        .map(|path| {
            arc_selection
                .get(path)
                .cloned()
                .ok_or_else(|| invalid("missing normalized arc selection"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let default_markers = marker_paths.drain(..inherited_markers).collect::<Vec<_>>();
    let default_arcs = arc_paths.drain(..inherited_arcs).collect::<Vec<_>>();
    let earth_satellite_files = if camera.body == SceneBody::Earth {
        super::assets::resolve_satellite_sources(&opts.search, &maps.assets.layers.satellites)
    } else {
        let stems = maps
            .body_maps
            .iter()
            .find(|(body, _)| *body == SceneBody::Earth)
            .map(|(_, style)| style.satellites.as_slice())
            .unwrap_or_default();
        super::assets::resolve_satellite_sources(&opts.search, stems)
    };
    let mut sat_paths = satellite_paths(
        &root,
        &opts.search,
        &earth_satellite_files,
        &palette,
        &mut staged,
    )?;
    let default_satellites = sat_paths
        .drain(..maps.default_orbit.satellites.len().min(sat_paths.len()))
        .collect::<Vec<_>>();
    let companion_satellites = if camera.body != SceneBody::Earth {
        std::mem::take(&mut sat_paths)
    } else {
        Vec::new()
    };
    let surf = &maps.assets.surface;
    let day = if let Some(path) = surf.day.as_deref() {
        let managed_day = root.join("images/earth.png");
        // Retain the managed alias, rather than freezing today's monthly map.
        // Validate its target at import; the renderer checks containment on use.
        if std::path::absolute(path)? == managed_day {
            local_file(&root, path)?;
            Some("images/earth.png".to_owned())
        } else {
            portable(&root, Some(path))?
        }
    } else {
        None
    };
    let mut maps_doc = json!({
        "night": portable(&root, surf.night.as_deref())?,
        "cloud": portable(&root, surf.cloud.as_deref())?,
        "bump": portable(&root, surf.bump.as_deref())?,
        "specular": portable(&root, surf.specular.as_deref())?,
    });
    if flags.iter().step_by(2).any(|arg| arg == "--map-quality") {
        maps_doc["quality"] = json!(match opts.map_quality {
            crate::raster::MapQuality::Legacy => "legacy",
            crate::raster::MapQuality::Linear => "linear",
        });
    }
    if let Some(bounds) = maps.map_bounds {
        maps_doc["bounds_deg"] = json!(bounds);
        if surf.fallback_color != [255; 3] {
            maps_doc["bounds_fallback_rgb"] = json!(surf.fallback_color);
        }
    }
    if maps.cloud_ssec {
        if default_ssec_true && !explicit_target_ssec && surf.cloud.is_none() {
            eprintln!("Note: inherited [default] cloud_ssec=true has no target cloud map; preserving it in system.defaults.maps only.");
        } else {
            maps_doc["cloud_ssec"] = json!(true);
        }
    }
    if default_ssec_true && !maps.cloud_ssec {
        maps_doc["cloud_ssec"] = json!(false);
    }
    if maps.lighting.cloud.threshold != 90
        || maps.default_orbit.cloud_threshold.is_some_and(|v| v != 90)
    {
        maps_doc["cloud_threshold"] = json!(maps.lighting.cloud.threshold);
    }
    if maps.lighting.cloud.gamma != 1.0 || maps.default_orbit.cloud_gamma.is_some_and(|v| v != 1.) {
        maps_doc["cloud_gamma"] = json!(maps.lighting.cloud.gamma);
    }
    if maps.lighting.bump.scale != 1.0 || maps.default_orbit.bump_scale.is_some_and(|v| v != 1.) {
        maps_doc["bump_scale"] = json!(maps.lighting.bump.scale);
    }
    if maps.lighting.bump.shade >= 0.0 {
        maps_doc["bump_shade"] = json!((maps.lighting.bump.shade * 100.0).round() as u8);
    }
    let solid_fallback = day.is_none();
    let nested_target = solid_fallback
        && (maps.map_bounds.is_some()
            || surf.cloud.is_some()
            || surf.bump.is_some()
            || surf.night.is_some()
            || surf.specular.is_some());
    if let Some(path) = day {
        maps_doc["day"] = json!(path);
    } else {
        maps_doc["solid_rgb"] = json!(surf.fallback_color);
    }
    let north = match camera.north {
        North::Body => "body",
        North::Terrestrial => "terrestrial",
        North::Galactic => "galactic",
        North::Orbit => "orbit",
        North::Path => "path",
        North::Separation => "separation",
    };
    let observer_body = match camera.origin {
        Some(Observer::Body(body)) => Some(("observer_body", body.name().to_ascii_lowercase())),
        Some(Observer::Opposite(body)) => {
            Some(("observer_opposite_body", body.name().to_ascii_lowercase()))
        }
        Some(Observer::OrbitalPlane { below }) => Some((
            "observer_orbital_plane",
            if below {
                "below".to_owned()
            } else {
                "above".to_owned()
            },
        )),
        None => None,
        _ => {
            return Err(invalid(
                "only a named or orbital-plane celestial observer can be imported",
            ))
        }
    };
    let mut cam = json!({
        "body": camera.body.name().to_ascii_lowercase(),
        "projection": projection_name(camera.projection),
        "roll_deg": legacy_degrees(camera.roll),
        "range_body_radii": camera.range,
        "field_of_view_deg": camera.fov.map(legacy_degrees),
        "radius_percent": camera.radius_explicit.then_some(camera.radius * 100.0),
        "north": north,
    });
    if let Some((key, observer)) = observer_body {
        cam[key] = json!(observer);
    } else if opts.dynamic_origin.is_none() {
        cam["latitude_deg"] = json!(legacy_degrees(camera.coordinates.latitude));
        if let Some(hour) = camera.local_time {
            cam["local_solar_time_hours"] = json!(hour);
        } else {
            cam["longitude_deg"] = json!(legacy_degrees(camera.coordinates.longitude));
        }
    }
    if let Some(ref dynamic) = opts.dynamic_origin {
        let path = resolve(&opts.search, "origin", dynamic);
        cam["observer_track"] = json!(portable(&root, Some(&path))?);
        cam["observer_track_mode"] = json!("latest");
    }
    if let Some(center) = opts.center {
        cam["center_px"] = json!([center.x, center.y]);
    }
    if let Some(latitude) = opts.projection_parameter {
        cam["projection_latitude_deg"] = json!(legacy_degrees(latitude));
    }
    if matches!(camera.aim_target, Some(AimTarget::AlongPath)) {
        cam["aim_along_path"] = json!(true);
    }
    if matches!(camera.north, North::Path)
        || matches!(camera.aim_target, Some(AimTarget::AlongPath))
    {
        let PathBody::Named(body) = opts.path_relative_to else {
            return Err(invalid(
                "numeric path-relative observers require an explicit authored scene",
            ));
        };
        cam["path_relative_to"] = json!(body.name().to_ascii_lowercase());
    } else if flags.iter().any(|flag| flag == "-path_relative_to") {
        return Err(invalid("-path_relative_to requires path north or aim"));
    }
    if let Some((body, angle)) = opts.separation {
        cam["separation_body"] = json!(body.name().to_ascii_lowercase());
        cam["separation_deg"] = json!(legacy_degrees(angle));
    }
    let body_style = |style: &BodyMap| {
        json!({
            "name": style.name, "color_rgb": style.color, "magnify": style.magnify,
            "draw_orbit": style.orbit, "orbit_window": style.orbit_window, "orbit_color_rgb": style.orbit_color,
        })
    };
    let inherited = &maps.default_orbit;
    let inherited_grid = maps.inherited_grid;
    let stock_grid = Grid::default();
    let default_grid_doc = json!({
        "enabled": inherited_grid.0.then_some(true),
        "major": (inherited_grid.1.major != stock_grid.major).then_some(inherited_grid.1.major),
        "minor": (inherited_grid.1.minor != stock_grid.minor).then_some(inherited_grid.1.minor),
        "color": (inherited_grid.1.color != stock_grid.color).then_some(inherited_grid.1.color),
    });
    let grid_doc = |style: &BodyMap| {
        json!({
            "enabled": style.grid_enabled.filter(|v| *v != inherited_grid.0),
            "major": style.grid_major.filter(|v| *v != inherited_grid.1.major),
            "minor": style.grid_minor.filter(|v| *v != inherited_grid.1.minor),
            "color": style.grid_color.filter(|v| *v != inherited_grid.1.color),
        })
    };
    let has_grid = |value: &Value| value.as_object().unwrap().values().any(|v| !v.is_null());
    let target_grid_doc = grid_doc(&maps.target_orbit);
    let scoped_target_grid =
        has_grid(&default_grid_doc) || (maps.grid.is_none() && has_grid(&target_grid_doc));

    let annotation_style = |style: &BodyMap, defaults: bool| -> io::Result<Value> {
        let font = if defaults || style.marker_font != inherited.marker_font {
            style
                .marker_font
                .as_ref()
                .map(|font| {
                    let real = if font.is_absolute() {
                        local_file(&root, font)?
                    } else {
                        assets::bundled_marker_asset(&opts.search, "fonts", font)?
                    };
                    portable(&root, Some(&real))
                })
                .transpose()?
                .flatten()
        } else {
            None
        };
        let mut result = json!({
            "marker_color_rgb":style.marker_color.filter(|v|defaults||Some(*v)!=inherited.marker_color),
            "marker_font":font,
            "marker_font_size":style.marker_size.filter(|v|defaults||Some(*v)!=inherited.marker_size),
            "arc_color_rgb":style.arc_color.filter(|v|defaults||Some(*v)!=inherited.arc_color),
            "arc_thickness":style.orbit_thickness.filter(|v|defaults||Some(*v)!=inherited.orbit_thickness),
            "min_radius_for_markers_px":style.min_mark_radius.filter(|v|defaults||Some(*v)!=inherited.min_mark_radius),
            "body_label_min_radius_px":style.label_min.filter(|v|defaults||Some(*v)!=inherited.label_min),
            "body_label_max_radius_px":style.label_max.filter(|v|defaults||Some(*v)!=inherited.label_max),
            "body_label_color_rgb":style.text_color.filter(|v|defaults||Some(*v)!=inherited.text_color),
        });
        result.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        Ok(result)
    };

    let map_style = |style: &BodyMap, defaults: bool| -> io::Result<Value> {
        let day = portable(&root, style.day.as_deref())?;
        let same = |value: Option<f64>, original: Option<f64>, base: f64| {
            value.filter(|v| {
                if defaults {
                    *v != base
                } else {
                    Some(*v) != original && (*v != base || original.is_some())
                }
            })
        };
        let mut result = json!({
            "day": day,
            "no_default_map": style.no_default_map.then_some(true),
            "night": portable(&root, style.night.as_deref())?,
            "specular": portable(&root, style.specular.as_deref())?,
            "cloud": portable(&root, if defaults || style.cloud != inherited.cloud { style.cloud.as_deref() } else { None })?,
            "bump": portable(&root, if defaults || style.bump != inherited.bump { style.bump.as_deref() } else { None })?,
            "bounds_deg": style.bounds.filter(|v| defaults || Some(*v) != inherited.bounds),
            "cloud_ssec": style.cloud_ssec.filter(|v| if defaults { *v } else { Some(*v) != inherited.cloud_ssec && (*v || inherited.cloud_ssec.is_some()) }),
            "cloud_threshold": style.cloud_threshold.filter(|v| if defaults { *v != 90 } else { Some(*v) != inherited.cloud_threshold && (*v != 90 || inherited.cloud_threshold.is_some()) }),
            "cloud_gamma": same(style.cloud_gamma, inherited.cloud_gamma, 1.),
            "bump_scale": same(style.bump_scale, inherited.bump_scale, 1.),
            "bump_shade": same(style.bump_shade, inherited.bump_shade, -1.).filter(|v| *v >= 0.).map(|v| (v * 100.).round() as u8),
        });
        result
            .as_object_mut()
            .unwrap()
            .retain(|_, value| !value.is_null());
        Ok(result)
    };
    let rayleigh_doc = |tables: Option<&Path>,
                        scale: Option<f64>,
                        limb_scale: Option<f64>,
                        emission_weight: Option<f64>|
     -> io::Result<Value> {
        let mut value = json!({
            "recipe":portable(&root,tables)?,
            "scale":scale,
            "limb_scale":limb_scale,
            "emission_weight":emission_weight,
        });
        value.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        Ok(value)
    };
    let flat_projection = camera.projection != Projection::Globe;
    let lighting_style = |style: &BodyMap, defaults: bool, flattened: bool| -> io::Result<Value> {
        let mut lighting = json!({
            "twilight_deg": style.twilight.filter(|v| if defaults { *v != 6. } else { Some(*v) != inherited.twilight && (*v != 6. || inherited.twilight.is_some()) }).map(|v| v as u8),
            "night_shade_percent": style.shade.filter(|v| if defaults { *v != 0.3 } else { Some(*v) != inherited.shade && (*v != 0.3 || inherited.shade.is_some()) }).map(|v| (v * 100.).round() as u8),
        });
        let a = &style.atmosphere;
        let d = &inherited.atmosphere;
        let rayleigh = rayleigh_doc(
            if defaults || a.tables != d.tables {
                a.tables.as_deref()
            } else {
                None
            },
            if (flat_projection || flattened) && a.scale.unwrap_or(0.) > 0. {
                Some(0.)
            } else {
                a.scale.filter(|v| defaults || Some(*v) != d.scale)
            },
            a.limb_scale
                .filter(|v| defaults || Some(*v) != d.limb_scale),
            a.emission_weight
                .filter(|v| defaults || Some(*v) != d.emission_weight),
        )?;
        if !rayleigh.as_object().unwrap().is_empty() {
            lighting["rayleigh"] = rayleigh;
        }
        Ok(lighting)
    };
    let attach = |style: &mut Value, key: &str, value: Value| {
        if value
            .as_object()
            .is_some_and(|fields| fields.values().any(|v| !v.is_null()))
        {
            style[key] = value;
        }
    };
    let mut bodies = serde_json::Map::new();
    for (body, style) in &maps.body_maps {
        let mut value = body_style(style);
        attach(&mut value, "annotation", annotation_style(style, false)?);
        let marker_files = style
            .marker_files
            .iter()
            .skip(inherited_markers)
            .map(|path| {
                marker_selection
                    .get(path)
                    .cloned()
                    .ok_or_else(|| invalid("missing normalized companion marker selection"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let arc_files = style
            .arc_files
            .iter()
            .skip(inherited_arcs)
            .map(|path| {
                arc_selection
                    .get(path)
                    .cloned()
                    .ok_or_else(|| invalid("missing normalized companion arc selection"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        if !marker_files.is_empty() || !arc_files.is_empty() {
            value["layers"] = json!({"markers": marker_files, "arcs": arc_files});
        }
        if *body == SceneBody::Earth && !companion_satellites.is_empty() {
            if value.get("layers").is_none() {
                value["layers"] = json!({});
            }
            value["layers"]["satellites"] = json!(companion_satellites);
        }
        let local_grid = grid_doc(style);
        if has_grid(&local_grid) {
            if value.get("layers").is_none() {
                value["layers"] = json!({});
            }
            value["layers"]["grid"] = local_grid;
        }

        attach(
            &mut value,
            "maps",
            map_style(style, false).map_err(|error| {
                invalid(format!(
                    "[body: {}] map settings: {error}",
                    body.name().to_ascii_lowercase()
                ))
            })?,
        );
        attach(
            &mut value,
            "lighting",
            lighting_style(
                style,
                false,
                matches!(body, SceneBody::Jupiter | SceneBody::Saturn),
            )?,
        );
        if value
            .as_object()
            .is_some_and(|style| style.values().any(|v| !v.is_null()))
        {
            bodies.insert(body.name().to_ascii_lowercase(), value);
        }
    }
    let mut target_style = body_style(&maps.target_orbit);
    attach(
        &mut target_style,
        "annotation",
        annotation_style(&maps.target_orbit, false)?,
    );
    if scoped_target_grid && has_grid(&target_grid_doc) {
        target_style["layers"] = json!({"grid": target_grid_doc});
    }
    target_style["name"] = json!(maps.name);
    target_style["magnify"] = json!((maps.magnify != maps.default_magnify).then_some(maps.magnify));
    let mut quality_only = None;
    if nested_target {
        maps_doc.as_object_mut().unwrap().remove("solid_rgb");
        quality_only = maps_doc
            .as_object_mut()
            .unwrap()
            .remove("quality")
            .map(|quality| json!({"quality": quality}));
        maps_doc["no_default_map"] = json!(true);
        target_style["color_rgb"] = json!(surf.fallback_color);
        target_style["maps"] = maps_doc.clone();
    }
    if target_style
        .as_object()
        .is_some_and(|style| style.values().any(|v| !v.is_null()))
    {
        bodies.insert(camera.body.name().to_ascii_lowercase(), target_style);
    }
    let mut defaults = body_style(inherited);
    attach(
        &mut defaults,
        "annotation",
        annotation_style(inherited, true)?,
    );
    if !default_markers.is_empty() || !default_arcs.is_empty() {
        defaults["layers"] = json!({"markers": default_markers, "arcs": default_arcs});
    }
    if !default_satellites.is_empty() {
        if defaults.get("layers").is_none() {
            defaults["layers"] = json!({});
        }
        defaults["layers"]["satellites"] = json!(default_satellites);
    }
    if has_grid(&default_grid_doc) {
        if defaults.get("layers").is_none() {
            defaults["layers"] = json!({});
        }
        defaults["layers"]["grid"] = default_grid_doc;
    }
    defaults["magnify"] = json!((maps.default_magnify != 1.0).then_some(maps.default_magnify));
    defaults["color_rgb"] = json!(maps.point_color);
    attach(&mut defaults, "maps", map_style(inherited, true)?);
    attach(
        &mut defaults,
        "lighting",
        lighting_style(inherited, true, false)?,
    );
    let system = (!bodies.is_empty()
        || defaults.as_object().unwrap().values().any(|v| !v.is_null()))
    .then(|| json!({"defaults": defaults, "bodies": bodies}));
    let primary = &maps.lighting.atmosphere;
    let default_air = inherited.atmosphere.effective();
    let flattened = matches!(camera.body, SceneBody::Jupiter | SceneBody::Saturn);
    let primary_air = rayleigh_doc(
        if primary.tables != default_air.tables {
            primary.tables.as_deref()
        } else {
            None
        },
        if (flat_projection || flattened) && primary.scale > 0. {
            Some(0.)
        } else {
            (primary.scale != default_air.scale).then_some(primary.scale)
        },
        (primary.limb_scale != default_air.limb_scale).then_some(primary.limb_scale),
        (primary.emission_weight != default_air.emission_weight).then_some(primary.emission_weight),
    )?;
    let mut primary_lighting = json!({
        "twilight_deg":maps.lighting.twilight as u8,
        "night_shade_percent":(maps.lighting.cloud.shade*100.).round() as u8,
    });
    if !primary_air.as_object().unwrap().is_empty() {
        primary_lighting["rayleigh"] = primary_air;
    }
    let mut document: Value = json!({
        "schema_version": 1,
        "camera": cam,
        "clock": {"utc": instant.to_iso_utc().map_err(io::Error::other)?, "seed": seed},
        "maps": if nested_target { quality_only } else { Some(maps_doc) },
        "palette": portable(&root, has_palette.then_some(palette_path.as_path()))?,
        "lighting": primary_lighting,
        "layers": {
            "star_frequency": opts.star_frequency,
            "arcs": arc_paths,
            "markers": marker_paths,
            "satellites": sat_paths,
            "grid": maps.grid.filter(|_| !scoped_target_grid).map(|g| json!({"major": g.major, "minor": g.minor, "color": g.color})),
        },
        "output": {"width": opts.dimensions.0, "height": opts.dimensions.1},
    });
    if flags.iter().step_by(2).any(|arg| arg == "-arc_spacing") {
        document["layers"]["arc_spacing_deg"] = json!(legacy_degrees(opts.arc_spacing));
    }
    if flags.iter().step_by(2).any(|arg| arg == "-arc_thickness") {
        document["layers"]["arc_thickness"] = json!(opts.arc_thickness);
    }
    if !sky_marker_paths.is_empty() {
        document["layers"]["sky_markers"] = json!(sky_marker_paths);
    }
    if !sky_arc_paths.is_empty() {
        document["layers"]["sky_arcs"] = json!(sky_arc_paths);
    }
    for (flag, field, value) in [
        ("-glare", "sun_glare_ratio", opts.glare),
        (
            "-base_magnitude",
            "star_base_magnitude",
            opts.star_exposure.base_magnitude,
        ),
        ("-log_magstep", "star_log_step", opts.star_exposure.log_step),
    ] {
        if flags.iter().step_by(2).any(|arg| arg == flag) {
            document["layers"][field] = json!(value);
        }
    }
    if let Some(grs) = opts.grs_longitude {
        document["camera"]["grs_longitude_deg"] = json!(grs);
    }
    if let Some(stars) = opts.star_map.as_deref() {
        let path = resolve(&opts.search, "stars", stars);
        document["layers"]["stars"] = json!(portable(&root, Some(&path))?);
    }
    if let Some(system) = system {
        document["system"] = system;
    }
    if let Some((kernels, annotations)) = imported_spice {
        document["spice"] = json!({"kernels":kernels,"bodies":[]});
        document["layers"]["spice_annotations"] = json!(annotations);
    }
    if flags.iter().step_by(2).any(|arg| arg == "-fontsize")
        && (!maps.assets.layers.markers.is_empty()
            || !maps.satellite_files.is_empty()
            || maps
                .body_maps
                .iter()
                .any(|(_, style)| !style.marker_files.is_empty()))
    {
        return Err(invalid("-fontsize: legacy global size also affects marker and satellite labels; TOML status size is not an equivalent. Set explicit sizes on overlay records before migrating"));
    }
    if let Some(path) = opts.ephemeris.as_ref() {
        let path = resolve(&opts.search, "ephemeris", path);
        let real = path.canonicalize()?;
        if std::path::absolute(&path)? != real {
            return Err(invalid(
                "-ephemeris_file must refer to a real project-local file without links or parent traversal",
            ));
        }
        let relative = portable(&root, Some(&real))?;
        document["ephemeris"] = json!({"jpl_file": relative});
    }
    if opts.status.enabled {
        let status = &opts.status;
        let font = assets::bundled_marker_asset(&opts.search, "fonts", &status.font)?;
        let color = palette
            .parse(&status.color)
            .ok_or_else(|| invalid("unknown status label color; no scene written"))?;
        let placement = format!(
            "{}{}{}{}",
            if status.at.right { '-' } else { '+' },
            status.at.x.unsigned_abs(),
            if status.at.bottom { '-' } else { '+' },
            status.at.y.unsigned_abs()
        );
        document["label"] = json!({
            "font": portable(&root, Some(&font))?,
            "offset": placement,
            "color_rgb": color,
            "size": status.size,
            "date_format": status.format,
        });
        if let Some(title) = &status.title {
            document["label"]["title"] = json!(title);
        }
        if let Some(body) = status.body {
            document["label"]["body"] = json!(body.name());
        }
        if status.altitude {
            document["label"]["altitude"] = json!(true);
        }
        if status.utc {
            document["label"]["utc"] = json!(true);
        }
    } else {
        let label_options = ["-date_format", "-color", "-font", "-fontsize"]
            .into_iter()
            .filter(|key| flags.iter().step_by(2).any(|arg| arg == key))
            .collect::<Vec<_>>();
        if !label_options.is_empty() {
            return Err(invalid(format!(
                "{}: label settings need -labelpos to enable the status label",
                label_options.join(", ")
            )));
        }
    }
    let json = destination
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    let output = if json {
        serde_json::to_string_pretty(&document).map_err(io::Error::other)? + "\n"
    } else {
        let camera = document["camera"].as_object_mut().expect("authored camera");
        let body = camera.remove("body").expect("authored target");
        let mut target = json!({"body": body});
        if let Some(style) = document
            .get_mut("system")
            .and_then(|system| system.get_mut("bodies"))
            .and_then(|bodies| {
                bodies.get_mut(target["body"].as_str().expect("authored target name"))
            })
            .and_then(Value::as_object_mut)
        {
            if let Some(magnify) = style.remove("magnify").filter(|v| !v.is_null()) {
                target["magnify"] = magnify;
            }
        }
        document["target"] = target;
        omit_absent_fields(&mut document);
        let table = toml::Table::try_from(document).map_err(io::Error::other)?;
        "# Xplanet 2 scene. Paths are relative to this file.\n".to_owned()
            + &toml::to_string_pretty(&table).map_err(io::Error::other)?
    };
    let candidate = SceneDocument::read(output.as_bytes(), &destination)?;
    if maps.body_maps.iter().any(|(_, style)| {
        style.marker_font.is_some()
            || style.label_min.is_some()
            || style.label_max.is_some()
            || style.text_color.is_some()
            || !style.marker_files.is_empty()
            || !style.arc_files.is_empty()
            || !style.satellites.is_empty()
            || style.day.is_some()
            || style.cloud.is_some()
            || style.bump.is_some()
            || style.bounds.is_some()
            || style.night.is_some()
            || style.specular.is_some()
    }) {
        let mut diagnostics = Vec::new();
        if !candidate.validate(&mut diagnostics)? {
            return Err(invalid(format!(
                "imported secondary appearance failed native validation: {}",
                String::from_utf8_lossy(&diagnostics)
            )));
        }
    }
    let a = display_frame(render_legacy_config(opts, &text)?)?;
    let b = display_frame(candidate.request()?.render()?)?;
    if a.dimensions() != b.dimensions() || a.rgb_bytes() != b.rgb_bytes() {
        return Err(invalid(
            "import changed decoded pixels at the selected time; no scene written",
        ));
    }
    staged.check_sources()?;
    if dest.is_some() {
        crate::output_file::write_new_atomically(&destination, |file| {
            file.write_all(output.as_bytes())
        })?;
        staged.committed = true;
    }
    if solid_fallback {
        if nested_target {
            eprintln!("Warning: the imported body has no day map; the nested body maps use an explicit solid-color fallback.");
        } else {
            eprintln!("Warning: the imported body has no day map; the scene uses maps.solid_rgb.");
        }
    }
    let any_active_air = default_air.scale > 0.
        || primary.scale > 0.
        || maps
            .body_maps
            .iter()
            .any(|(_, style)| style.atmosphere.effective().scale > 0.);
    if flat_projection && any_active_air {
        eprintln!("Note: original 1.6.2 ignores Rayleigh scattering on projected flat maps; the imported scene represents those no-ops with scale=0.");
    } else if default_air.scale > 0.
        || flattened && primary.scale > 0.
        || maps.body_maps.iter().any(|(body, style)| {
            matches!(body, SceneBody::Jupiter | SceneBody::Saturn)
                && style.atmosphere.effective().scale > 0.
        })
    {
        eprintln!("Note: original 1.6.2 ignores Rayleigh scattering on flattened Jupiter and Saturn, including explicit and inherited settings; the imported scene represents those ellipsoid no-ops with scale=0.");
    }
    eprintln!(
        "Note: the imported scene has a fixed clock.utc for its parity check. Configurator Apply keeps that UTC. For live rendering, use --live or configure a custom live desktop scene."
    );
    out.write_all(output.as_bytes())
}

#[cfg(test)]
mod normalization_transaction_tests {
    use super::*;
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "xp-import-transaction-{tag}-{}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn changed_input_refuses_and_rolls_back_only_owned_assets() {
        let d = Scratch::new("source");
        let source = d.0.join("source");
        fs::write(&source, b"abc").unwrap();
        let destination = d.0.join("new.scene.toml");
        let mut stage = ImportAssets::new(&destination, true);
        stage.capture(&source, 16).unwrap();
        let asset = stage.write("marker-0000", b"123").unwrap();
        stage.check_sources().unwrap();
        fs::write(&source, b"def").unwrap();
        assert!(stage.check_sources().is_err());
        let directory = asset.parent().unwrap().to_owned();
        drop(stage);
        assert!(!directory.exists());
        assert_eq!(fs::read(&source).unwrap(), b"def");
        assert!(!destination.exists());
    }
    #[test]
    fn rollback_preserves_changed_asset_and_replaced_directory() {
        let d = Scratch::new("replacement");
        let destination = d.0.join("new.scene.toml");
        let mut stage = ImportAssets::new(&destination, true);
        let asset = stage.write("arc-0000", b"123").unwrap();
        fs::write(&asset, b"456").unwrap();
        assert!(stage.check_sources().is_err());
        drop(stage);
        assert_eq!(fs::read(&asset).unwrap(), b"456");
        let destination = d.0.join("other.scene.toml");
        let mut stage = ImportAssets::new(&destination, true);
        let asset = stage.write("arc-0000", b"123").unwrap();
        let directory = asset.parent().unwrap().to_owned();
        let moved = d.0.join("moved");
        fs::rename(&directory, &moved).unwrap();
        fs::create_dir(&directory).unwrap();
        fs::write(&asset, b"external").unwrap();
        assert!(stage.check_sources().is_err());
        drop(stage);
        assert_eq!(fs::read(&asset).unwrap(), b"external");
        assert_eq!(fs::read(moved.join("arc-0000")).unwrap(), b"123");
    }
}
