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
            | "-ephemeris_file"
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
                Token::Setting("rayleigh_scale", value)
                    if section_body.is_some_and(|body| matches!(body, SceneBody::Jupiter | SceneBody::Saturn))
                    && value.parse::<f64>().is_ok_and(|v| v>0.) => Some("active Rayleigh on a flattened body has no authored equivalent; original draws an ellipsoid without scattering, use scale=0 if intended"),
                Token::Setting("rayleigh_file", value)
                    if (known_body || defaults) && !unquote(value).trim().is_empty() => None,
                Token::Setting("rayleigh_scale" | "rayleigh_limb_scale" | "rayleigh_emission_weight",value)
                    if (known_body || defaults) && value.parse::<f64>().is_ok_and(|v|(0.0..=10000.).contains(&v)) => None,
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
                    "grid" | "grid1" | "grid2" | "grid_color"
                    | "arc_file" | "marker_file", _,
                ) if defaults => Some(
                    "applies to secondary bodies; TOML cannot carry this inherited setting. Move it into the target section only if that was the intended scope",
                ),
                Token::Setting(key, value) if (active || defaults || (known_body && matches!(key, "map" | "night_map" | "cloud_map" | "bump_map" | "specular_map" | "cloud_ssec" | "bump_scale" | "bump_shade" | "cloud_gamma" | "cloud_threshold" | "shade" | "twilight" | "map_bounds" | "mapbounds"))) && !value.is_empty() => {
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
                            if known_body || (defaults && matches!(key, "cloud_map" | "bump_map")) =>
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
    palette: &crate::colors::Palette,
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
            let catalog = crate::satellite_layers::read_satellite_catalog(
                catalog, Rounding::Shipping, true,
            )?;
            let known = catalog.records.into_iter().map(|record| (record.id, record)).collect();
            let bad = |line, why: &str| invalid(format!("{}:{}: {why}", selector.display(), line));
            let defaults = crate::satellite_layers::OverlayStyle {
                arc: crate::arcs::ArcStyle::default(),
                caption_size: crate::satellite_layers::DEFAULT_CAPTION_SIZE,
                marker_color: [255, 0, 0],
            };
            let authored = crate::satellite_layers::read_selector(
                &selector, &known, palette, &defaults, true, false,
            )?;
            if let Some(problem) = authored.diagnostics.first() {
                return Err(bad(problem.line, if problem.field == "trail_output" { "trail_output cannot be imported; no reports are written" } else { &problem.message }));
            }
            let legacy = crate::satellite_layers::read_selector(
                &selector, &known, palette, &defaults, false, false,
            )?;
            if legacy.rows.len() != authored.rows.len() {
                return Err(invalid("legacy satellite rows do not match authored rows"));
            }
            for (row, old) in authored.rows.iter().zip(&legacy.rows) {
                if row.title != old.title {
                    return Err(bad(row.line, "empty title before a satellite ID changes semantics; remove it to preserve the legacy catalog title before importing"));
                }
                if let Some(image) = row.image.as_deref().filter(|v| *v != "none") {
                    assets::bundled_marker_asset(search, "images", Path::new(image))?;
                }
                if row.title.as_ref().is_some_and(|title| !title.is_empty()) {
                    assets::bundled_marker_asset(
                        search, "fonts",
                        row.font.as_deref().unwrap_or_else(|| Path::new("FreeMonoBold.ttf")),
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
            "usage from the scene folder: xplanet --import-legacy CONFIG.conf [--write NEW.scene.toml|NEW.json] -- -date YYYYMMDD.HHMMSS -geometry WIDTHxHEIGHT [RENDER_OPTIONS]",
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
    let default_ssec_true = maps.default_orbit.cloud_ssec == Some(true);
    let explicit_target_ssec = maps.cloud_ssec != default_ssec_true;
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
        let records = markers::read_authored_markers_located(
            io::BufReader::new(fs::File::open(&path)?),
            &palette,
            &markers::MarkerStyle::default(),
        )
        .map_err(|error| crate::records::locate_record_error(error, &path, "marker"))?;
        for row in records {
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
                assets::bundled_marker_asset(&opts.search, "fonts", font)?;
            }
        }
        marker_paths.push(portable(&root, Some(&path))?.expect("marker path supplied"));
    }
    let sat_paths = satellite_paths(&root, &opts.search, &maps.satellite_files, &palette)?;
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
    let inherited = &maps.default_orbit;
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
            if flattened && a.scale.unwrap_or(0.) > 0. {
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
        if flattened && primary.scale > 0. {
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
        style.day.is_some()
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
    if dest.is_some() {
        crate::output_file::write_new_atomically(&destination, |file| {
            file.write_all(output.as_bytes())
        })?;
    }
    if solid_fallback {
        if nested_target {
            eprintln!("Warning: the imported body has no day map; the nested body maps use an explicit solid-color fallback.");
        } else {
            eprintln!("Warning: the imported body has no day map; the scene uses maps.solid_rgb.");
        }
    }
    if default_air.scale > 0. {
        eprintln!("Note: original 1.6.2 ignores inherited Rayleigh scattering on Jupiter and Saturn; the imported scene represents those ellipsoid no-ops with scale=0.");
    }
    eprintln!(
        "Note: the imported scene has a fixed clock.utc for its parity check. Configurator Apply keeps that UTC. For live rendering, use --live or configure a custom live desktop scene."
    );
    out.write_all(output.as_bytes())
}
