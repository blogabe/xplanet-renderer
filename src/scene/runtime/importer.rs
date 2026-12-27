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
            | "-latitude"
            | "-longitude"
            | "-rotate"
            | "-range"
            | "-fov"
            | "-radius"
            | "-localtime"
            | "-north"
            | "-starfreq"
            | "-origin"
            | "-labelpos"
            | "-date_format"
            | "-color"
            | "-font"
            | "-fontsize"
            | "--map-quality"
    )
}

fn parse_flags(args: &[String]) -> io::Result<(SceneTime, Vec<String>)> {
    if args.len() > 64 {
        return Err(invalid(
            "too many import options; remove extra arguments and retry",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    let mut date = None;
    let mut output = Vec::new();
    let mut args = args.iter().peekable();
    while let Some(spelling) = args.next() {
        let key = if spelling == "-body" {
            "-target"
        } else {
            spelling.as_str()
        };
        if !import_option(key) {
            if spelling.starts_with('-') {
                let reason = if matches!(key, "-spice_file" | "-spice_ephemeris") {
                    "unsupported by the importer; move explicit local .bsp kernels into [spice].kernels, select [spice].bodies, and list annotation files in layers.spice_annotations rather than relying on implicit .krn companions"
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
        let repeated = !seen.insert(key);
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
        let takes_literal = matches!(key, "-date_format" | "-font");
        let remaining = args.len();
        if args.peek().is_none_or(|v| {
            if takes_literal {
                // Keep accepting an option-shaped literal if consuming it leaves
                // a complete sequence of value pairs, as the old importer did.
                arguments::is_legacy_switch(v) && remaining.is_multiple_of(2)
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
    if !problems.is_empty() {
        return Err(invalid(format!(
            "cannot import these legacy options:\n{}",
            problems.join("\n")
        )));
    }
    Ok((date.expect("date required and validated"), output))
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
                "satellite_file" => section.or(body).is_none_or(|v| v == SceneBody::Earth),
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
        return "no XP2 TOML equivalent; stay on Xplanet 1.6.2 to use this setting";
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
                    "shade" | "twilight" | "grid" | "grid1" | "grid2" | "grid_color"
                    | "arc_file" | "marker_file", _,
                ) if defaults => Some(
                    "applies to secondary bodies; TOML cannot carry this inherited setting. Move it into the target section only if that was the intended scope",
                ),
                Token::Setting(key, value) if (active || defaults) && !value.is_empty() => {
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
                            if body
                                .or(section_body)
                                .is_none_or(|target| target == SceneBody::Earth)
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
                            if active =>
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

fn satellite_paths(
    root: &Path,
    search: &[PathBuf],
    sources: &[crate::satellite_layers::Source],
) -> io::Result<Vec<String>> {
    sources
        .iter()
        .map(|source| {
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
            let catalog_reader = BufReader::new(File::open(catalog)?);
            let catalog = if catalog.extension().is_some_and(|ext| ext == "csv") {
                crate::orbit_elements::read_omm(catalog_reader, crate::math::Rounding::Shipping)?
            } else {
                crate::orbit_elements::read_tle(catalog_reader)?
            };
            let identifiers: BTreeSet<_> = catalog.records.iter().map(|record| record.id).collect();
            const MAX_SELECTOR: u64 = 4 * 1024 * 1024;
            let mut data = Vec::new();
            File::open(&selector)?
                .take(MAX_SELECTOR + 1)
                .read_to_end(&mut data)?;
            if data.len() as u64 > MAX_SELECTOR || identifiers.is_empty() {
                return Err(invalid(
                    "satellite selector exceeds 4 MiB or its catalog has no valid record",
                ));
            }
            let rows = std::str::from_utf8(&data).map_err(io::Error::other)?;
            for (i, line) in rows.lines().enumerate() {
                let bad = |why| invalid(format!("{}:{}: {why}", selector.display(), i + 1));
                if i >= 8192 || line.len() > crate::records::ANNOTATION_MAX_BYTES {
                    return Err(bad("satellite selector exceeds row limits"));
                }
                let fields = crate::records::tokens(line)
                    .ok_or_else(|| bad("invalid satellite selector record"))?;
                let (mut fields, mut titled, mut font) = (fields.into_iter(), true, None);
                let Some(first) = fields.next() else { continue };
                if !crate::orbit_elements::selector_id(first)
                    .is_some_and(|id| identifiers.contains(&id))
                {
                    return Err(bad("expected one satellite ID from the adjacent catalog"));
                }
                for field in fields {
                    if let Some(title) = field.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                        titled = !title.is_empty();
                        continue;
                    }
                    let (key, value) = field
                        .split_once('=')
                        .ok_or_else(|| bad("unsupported satellite selector token"))?;
                    let value = value
                        .strip_prefix('"')
                        .and_then(|v| v.strip_suffix('"'))
                        .unwrap_or(value);
                    match key {
                        "image" if value != "none" => {
                            assets::bundled_marker_asset(search, "images", Path::new(value))?;
                        }
                        "font" => font = Some(Path::new(value)),
                        "image" | "fontsize" | "color" | "transparent" | "thickness"
                        | "spacing" | "trail" | "altcirc" | "align" => {}
                        "trail_output" => {
                            return Err(bad(
                                "trail_output cannot be imported; no reports are written",
                            ))
                        }
                        _ => return Err(bad("unsupported satellite selector setting")),
                    }
                }
                if titled {
                    assets::bundled_marker_asset(
                        search,
                        "fonts",
                        font.unwrap_or_else(|| Path::new("FreeMonoBold.ttf")),
                    )?;
                }
            }
            portable(root, Some(&selector)).map(|p| p.expect("satellite selector supplied"))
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
        "usage from the scene folder: xplanet --import-legacy CONFIG.conf [--write NEW.scene.toml|NEW.json] -- -date YYYYMMDD.HHMMSS -geometry WIDTHxHEIGHT [RENDER_OPTIONS]"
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
        let (instant, flags) = parse_flags(render_args)?;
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
        Ok((legacy, instant, flags))
    })();
    // A failed command does not prevent a safe lexical check of the input.
    // Without a valid request there is no selected-body context; do not guess it.
    let target = request
        .as_ref()
        .ok()
        .map(|(v, _, _)| v.options.scene.camera.body);
    let config_check = check_config(&text, target);
    let (mut legacy, instant, flags) = match (request, config_check) {
        (Ok(request), Ok(())) => request,
        (Err(options), Err(config)) => return Err(invalid(format!("{options}\n{config}"))),
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    let seed = instant.unix_seconds() as u32;
    let opts = &mut legacy.options;
    opts.search = vec![root.clone()];
    opts.config = source;
    let camera = opts.scene.camera;
    if matches!(camera.origin, Some(Observer::Naif(_)))
        || matches!(camera.aim_target, Some(AimTarget::Naif(_)))
    {
        return Err(invalid("NAIF camera migration requires explicit [spice].kernels and camera.observer_naif_id or camera.aim_naif_id; implicit .krn companions are not imported"));
    }
    if opts.canvas.is_some()
        || opts.projection_parameter.is_some()
        || opts.target_choice.is_some()
        || opts.origin_choice.is_some()
        || opts.random_projection
        || camera.aim_target.is_some()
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
    // The compatibility renderer applies [default] map bounds and SSEC
    // to secondary bodies. A single rendered-frame comparison cannot
    // detect a missing setting on an offscreen body. Refuse such loss
    // before writing anything, independently of the import camera.
    let inherited_bounds: Vec<_> = maps
        .body_maps
        .iter()
        .filter(|(_, style)| style.bounds.is_some() && !style.no_default_map)
        .map(|(body, _)| body.name().to_ascii_lowercase())
        .collect();
    let inherited_ssec_clouds: Vec<_> = maps
        .body_maps
        .iter()
        .filter(|(_, style)| style.cloud_ssec == Some(true) && style.cloud.is_some())
        .map(|(body, _)| body.name().to_ascii_lowercase())
        .collect();
    if !inherited_bounds.is_empty() || !inherited_ssec_clouds.is_empty() {
        let mut problems = Vec::new();
        if !inherited_bounds.is_empty() {
            problems.push(format!(
                "[default] mapbounds applies to secondary bodies: {}. TOML cannot carry their regional bounds; if intended only for the target, move the setting into its body section",
                inherited_bounds.join(", ")
            ));
        }
        if !inherited_ssec_clouds.is_empty() {
            problems.push(format!(
                "[default] cloud_ssec applies to secondary cloud maps: {}. TOML cannot carry their SSEC setting",
                inherited_ssec_clouds.join(", ")
            ));
        }
        return Err(invalid(format!(
            "cannot import without losing secondary-body map settings:\n{}",
            problems.join("\n")
        )));
    }
    let mut defaults = false;
    let mut target_section = false;
    let mut default_ssec_true = false;
    let mut explicit_target_ssec = false;
    for (_, entries) in config_syntax::config_lines(&text) {
        for entry in entries.into_iter().flatten() {
            match entry {
                Token::Section(section) => {
                    defaults = config_syntax::default_section(section);
                    target_section = scene_body(section) == Some(camera.body);
                }
                Token::Setting("cloud_ssec", value) if defaults => {
                    default_ssec_true = value == "true";
                }
                Token::Setting("cloud_ssec", _) if target_section => {
                    explicit_target_ssec = true;
                }
                _ => {}
            }
        }
    }
    if default_ssec_true {
        eprintln!("Note: inherited [default] cloud_ssec is unused for secondary bodies with no cloud maps.");
    }
    let arc_paths = maps
        .assets
        .layers
        .arcs
        .iter()
        .map(|path| portable(&root, Some(path)).map(|p| p.expect("arc path supplied")))
        .collect::<io::Result<Vec<_>>>()?;
    let mut marker_paths = Vec::new();
    for path in &maps.assets.layers.markers {
        let path = local_file(&root, path)?;
        let records =
            markers::read_markers_with_colors(io::BufReader::new(fs::File::open(&path)?), &palette)
                .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        for record in records {
            if !record.marker.image.as_os_str().is_empty() {
                assets::bundled_marker_asset(&opts.search, "images", &record.marker.image)?;
            }
            if let Some(label) = record.label {
                let font = label
                    .font
                    .as_deref()
                    .unwrap_or_else(|| Path::new("FreeMonoBold.ttf"));
                assets::bundled_marker_asset(&opts.search, "fonts", font)?;
            }
        }
        marker_paths.push(portable(&root, Some(&path))?.expect("marker path supplied"));
    }
    let sat_paths = satellite_paths(&root, &opts.search, &maps.satellite_files)?;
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
            eprintln!("Note: inherited [default] cloud_ssec=true has no target cloud map; omitting the unused flag.");
        } else {
            maps_doc["cloud_ssec"] = json!(true);
        }
    }
    if maps.lighting.cloud.threshold != 90 {
        maps_doc["cloud_threshold"] = json!(maps.lighting.cloud.threshold);
    }
    if maps.lighting.cloud.gamma != 1.0 {
        maps_doc["cloud_gamma"] = json!(maps.lighting.cloud.gamma);
    }
    if maps.lighting.bump.scale != 1.0 {
        maps_doc["bump_scale"] = json!(maps.lighting.bump.scale);
    }
    if maps.lighting.bump.shade >= 0.0 {
        maps_doc["bump_shade"] = json!((maps.lighting.bump.shade * 100.0).round() as u8);
    }
    let solid_fallback = day.is_none();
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
        _ => return Err(invalid("the selected north mode cannot be imported")),
    };
    let observer_body = match camera.origin {
        Some(Observer::Body(body)) => Some(body.name().to_ascii_lowercase()),
        None => None,
        _ => return Err(invalid("only a named celestial observer can be imported")),
    };
    let mut cam = json!({
        "body": camera.body.name().to_ascii_lowercase(),
        "projection": projection_name(camera.projection),
        "roll_deg": camera.roll.to_degrees(),
        "range_body_radii": camera.range,
        "field_of_view_deg": camera.fov.map(f64::to_degrees),
        "radius_percent": camera.radius_explicit.then_some(camera.radius * 100.0),
        "north": north,
    });
    if let Some(observer) = observer_body {
        cam["observer_body"] = json!(observer);
    } else {
        cam["latitude_deg"] = json!(camera.coordinates.latitude.to_degrees());
        if let Some(hour) = camera.local_time {
            cam["local_solar_time_hours"] = json!(hour);
        } else {
            cam["longitude_deg"] = json!(camera.coordinates.longitude.to_degrees());
        }
    }
    let body_style = |style: &BodyMap| {
        json!({
            "name": style.name, "color_rgb": style.color, "magnify": style.magnify,
            "draw_orbit": style.orbit, "orbit_window": style.orbit_window, "orbit_color_rgb": style.orbit_color,
        })
    };
    let mut bodies = serde_json::Map::new();
    for (body, style) in &maps.body_maps {
        if style.name.is_some()
            || style.color.is_some()
            || style.magnify.is_some()
            || style.orbit.is_some()
            || style.orbit_window.is_some()
            || style.orbit_color.is_some()
        {
            bodies.insert(body.name().to_ascii_lowercase(), body_style(style));
        }
    }
    let mut target_style = body_style(&maps.target_orbit);
    target_style["name"] = json!(maps.name);
    target_style["magnify"] = json!((maps.magnify != maps.default_magnify).then_some(maps.magnify));
    if target_style
        .as_object()
        .is_some_and(|style| style.values().any(|v| !v.is_null()))
    {
        bodies.insert(camera.body.name().to_ascii_lowercase(), target_style);
    }
    let system = if !bodies.is_empty()
        || maps.default_magnify != 1.0
        || maps.point_color.is_some()
        || maps.default_orbit.orbit.is_some()
        || maps.default_orbit.orbit_window.is_some()
        || maps.default_orbit.orbit_color.is_some()
    {
        let mut defaults = body_style(&maps.default_orbit);
        defaults["magnify"] = json!(maps.default_magnify);
        defaults["color_rgb"] = json!(maps.point_color);
        Some(json!({"defaults": defaults, "bodies": bodies}))
    } else {
        None
    };
    let mut document: Value = json!({
        "schema_version": 1,
        "camera": cam,
        "clock": {"utc": instant.to_iso_utc().map_err(io::Error::other)?, "seed": seed},
        "maps": maps_doc,
        "palette": portable(&root, has_palette.then_some(palette_path.as_path()))?,
        "lighting": {"twilight_deg": maps.lighting.twilight as u8,
                     "night_shade_percent": (maps.lighting.cloud.shade * 100.0).round() as u8},
        "layers": {
            "star_frequency": opts.star_frequency,
            "arcs": arc_paths,
            "markers": marker_paths,
            "satellites": sat_paths,
            "grid": maps.grid.map(|g| json!({"major": g.major, "minor": g.minor, "color": g.color})),
        },
        "output": {"width": opts.dimensions.0, "height": opts.dimensions.1},
    });
    if let Some(system) = system {
        document["system"] = system;
    }
    if flags.iter().step_by(2).any(|arg| arg == "-fontsize")
        && (!maps.assets.layers.markers.is_empty() || !maps.satellite_files.is_empty())
    {
        return Err(invalid("-fontsize: legacy global size also affects marker and satellite labels; TOML status size is not an equivalent. Set explicit sizes on overlay records before migrating"));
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
    let a = display_frame(render_legacy_config(opts, &text)?)?;
    let b = display_frame(candidate.request()?.render()?)?;
    if a.dimensions() != b.dimensions() || a.rgb_bytes() != b.rgb_bytes() {
        return Err(invalid(
            "import changed decoded pixels at the selected time; no scene written",
        ));
    }
    if dest.is_some() {
        crate::output_file::write_new_atomically(&destination, |file| {
            file.write_all(output.as_bytes())
        })?;
    }
    if solid_fallback {
        eprintln!("Warning: the imported body has no day map; the scene uses maps.solid_rgb.");
    }
    eprintln!("Note: the imported scene has a fixed clock.utc for its parity check. Configurator Apply keeps that UTC. For live rendering, use --live or configure a custom live desktop scene.");
    out.write_all(output.as_bytes())
}
