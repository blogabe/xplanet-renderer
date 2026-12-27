//! Legacy body configuration, inheritance, and effective map settings.

use super::*;

#[derive(Clone, Default)]
pub(super) struct BodyMap {
    pub(super) name: Option<String>,
    pub(super) day: Option<PathBuf>,
    pub(super) no_default_map: bool,
    pub(super) night: Option<PathBuf>,
    pub(super) bump: Option<PathBuf>,
    pub(super) specular: Option<PathBuf>,
    pub(super) cloud: Option<PathBuf>,
    pub(super) cloud_ssec: Option<bool>,
    pub(super) bounds: Option<[f64; 4]>,
    pub(super) bounds_fallback_rgb: Option<[u8; 3]>,
    pub(super) atmosphere: AtmosphereOverrides,
    pub(super) authored_appearance: bool,
    pub(super) authored_maps: bool,
    pub(super) authored_lighting: bool,
    pub(super) bump_scale: Option<f64>,
    pub(super) bump_shade: Option<f64>,
    pub(super) cloud_gamma: Option<f64>,
    pub(super) cloud_threshold: Option<u8>,
    pub(super) marker_files: Vec<PathBuf>,
    pub(super) arc_files: Vec<PathBuf>,
    pub(super) satellites: Vec<PathBuf>,
    pub(super) marker_color: Option<[u8; 3]>,
    pub(super) marker_font: Option<PathBuf>,
    pub(super) marker_size: Option<u32>,
    pub(super) arc_color: Option<[u8; 3]>,
    pub(super) min_mark_radius: Option<f64>,
    pub(super) grid_enabled: Option<bool>,
    pub(super) grid_major: Option<u32>,
    pub(super) grid_minor: Option<u32>,
    pub(super) grid_color: Option<[u8; 3]>,
    pub(super) label_min: Option<f64>,
    pub(super) label_max: Option<f64>,
    pub(super) text_color: Option<[u8; 3]>,
    pub(super) color: Option<[u8; 3]>,
    pub(super) shade: Option<f64>,
    pub(super) twilight: Option<f64>,
    pub(super) magnify: Option<f64>,
    pub(super) orbit: Option<bool>,
    pub(super) orbit_window: Option<[f64; 3]>,
    pub(super) orbit_color: Option<[u8; 3]>,
    pub(super) orbit_thickness: Option<u32>,
}

impl BodyMap {
    pub(super) fn has_grid_override(&self) -> bool {
        self.grid_enabled.is_some()
            || self.grid_major.is_some()
            || self.grid_minor.is_some()
            || self.grid_color.is_some()
    }

    pub(super) fn effective_grid(&self, defaults: &Self) -> Option<Grid> {
        let stock = Grid::default();
        self.grid_enabled
            .or(defaults.grid_enabled)
            .unwrap_or(false)
            .then(|| Grid {
                major: self
                    .grid_major
                    .or(defaults.grid_major)
                    .unwrap_or(stock.major),
                minor: self
                    .grid_minor
                    .or(defaults.grid_minor)
                    .unwrap_or(stock.minor),
                color: self
                    .grid_color
                    .or(defaults.grid_color)
                    .unwrap_or(stock.color),
            })
    }

    pub(super) fn inherit_appearance(&mut self, default: &Self) {
        if self.bump.is_none() {
            self.bump = default.bump.clone();
        }
        if self.cloud.is_none() {
            self.cloud = default.cloud.clone();
        }
        macro_rules! inherit { ($($field:ident),*) => { $(self.$field = self.$field.or(default.$field);)* }; }
        inherit!(
            cloud_ssec,
            bounds,
            bounds_fallback_rgb,
            bump_scale,
            bump_shade,
            cloud_gamma,
            cloud_threshold,
            shade,
            twilight
        );
        self.atmosphere.inherit(&default.atmosphere);
        self.authored_appearance |= default.authored_appearance;
    }
}

pub(super) fn orbit_window(value: &str) -> Option<[f64; 3]> {
    let mut parts = value
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split(',')
        .map(str::trim);
    let start = number("orbit start", parts.next()?, -10.0..=10.0).ok()?;
    let stop = number("orbit stop", parts.next()?, start..=10.0).ok()?;
    let step = number("orbit step", parts.next()?, 0.05..=360.0).ok()?;
    parts.next().is_none().then_some([start, stop, step])
}

pub(super) fn orbit_track(
    body: &BodyMap,
    default: &BodyMap,
    thickness: u32,
) -> Option<crate::globe::OrbitTrack> {
    body.orbit.or(default.orbit).unwrap_or(false).then(|| {
        let [start, stop, step] = body
            .orbit_window
            .or(default.orbit_window)
            .unwrap_or([-0.5, 0.5, 2.0]);
        crate::globe::OrbitTrack {
            start,
            stop,
            step,
            style: ArcStyle {
                color: body.orbit_color.or(default.orbit_color).unwrap_or([255; 3]),
                thickness,
                ..ArcStyle::default()
            },
        }
    })
}

pub(super) struct Maps {
    pub(super) assets: SceneAssets,
    pub(super) lighting: SceneLighting,
    pub(super) name: Option<String>,
    pub(super) magnify: f64,
    pub(super) default_magnify: f64,
    pub(super) map_bounds: Option<[f64; 4]>,
    pub(super) satellite_files: Vec<crate::satellite_layers::Source>,
    pub(super) arc_style: ArcStyle,
    pub(super) min_marker_radius: f64,
    pub(super) label_default: (f64, f64, [u8; 3]),
    pub(super) label_target: (Option<f64>, Option<f64>, Option<[u8; 3]>),
    pub(super) marker_style: markers::MarkerStyle,
    pub(super) inherited_marker_style: markers::MarkerStyle,
    pub(super) inherited_arc: (ArcStyle, f64),
    pub(super) inherited_grid: (bool, Grid),
    pub(super) grid: Option<Grid>,
    pub(super) cloud_ssec: bool,
    pub(super) point_color: Option<[u8; 3]>,
    pub(super) default_orbit: BodyMap,
    pub(super) target_orbit: BodyMap,
    pub(super) body_maps: Vec<(SceneBody, BodyMap)>,
}

/// The original copies all scalar defaults when leaving a [default] section
/// (also at EOF), but appends the cumulative default lists and keeps each
/// body's name, day, night, and specular maps. Replay late copies before
/// the existing effective-property parser. Normal default-first scenes
/// continue to take their existing path.
type ConfigRow<'a> = (usize, Option<Vec<super::config_syntax::Token<'a>>>);
fn ordered_config<'a>(config: &'a str) -> io::Result<Vec<ConfigRow<'a>>> {
    use super::config_syntax::{config_lines, default_section, Token};
    let raw = config_lines(config).collect::<Vec<_>>();
    let mut seen_body = false;
    let mut late_default = false;
    for (_, row) in &raw {
        for token in row.iter().flatten() {
            if let Token::Section(section) = token {
                if default_section(section) {
                    late_default |= seen_body;
                } else {
                    seen_body = true;
                }
            }
        }
    }
    if !late_default {
        return Ok(raw);
    }

    let bodies = SceneBody::all().collect::<Vec<_>>();
    let mut effective = vec![Vec::new(); bodies.len()];
    let mut default_fields = Vec::new();
    let mut default_lists = Vec::new();
    let mut current: Option<usize> = None;
    let list_field = |token: Token<'_>| {
        matches!(
            token,
            Token::Setting("arc_file" | "marker_file" | "satellite_file", _)
        )
    };
    let retained = |token: Token<'_>| {
        list_field(token)
            || matches!(
                token,
                Token::Name(_) | Token::Setting("map" | "night_map" | "specular_map", _)
            )
    };
    // Bound the replication of cumulative list values across repeated
    // transitions in an untrusted, possibly pathological file.
    let mut list_copies = 0usize;
    let mut copy_defaults = |effective: &mut Vec<Vec<(usize, Token<'a>)>>,
                             defaults: &[(usize, Token<'a>)]|
     -> io::Result<()> {
        list_copies = list_copies.saturating_add(effective.len().saturating_mul(defaults.len()));
        if list_copies > 131_072 {
            return Err(invalid(
                "ordered configuration inheritance exceeds drawing limits",
            ));
        }
        for fields in effective {
            fields.retain(|(_, field)| retained(*field));
            fields.extend(defaults.iter().map(|(line, field)| (*line, *field)));
        }
        Ok(())
    };
    for (line, row) in raw {
        for token in
            row.ok_or_else(|| invalid(format!("unsupported scene configuration at line {line}")))?
        {
            if let Token::Section(section) = token {
                if default_section(section) {
                    current = None;
                } else {
                    if current.is_none() {
                        copy_defaults(&mut effective, &default_lists)?;
                    }
                    let body = scene_body(section).ok_or_else(|| {
                        invalid(format!("unsupported scene configuration at line {line}"))
                    })?;
                    current = bodies.iter().position(|b| *b == body);
                }
            } else if let Some(index) = current {
                effective[index].push((line, token));
            } else if list_field(token) {
                default_lists.push((line, token));
            } else {
                default_fields.push((line, token));
            }
        }
    }
    if current.is_none() {
        copy_defaults(&mut effective, &default_lists)?;
    }
    let mut result = vec![(1, Some(vec![Token::Section("default")]))];
    result.extend(
        default_fields
            .into_iter()
            .map(|(line, token)| (line, Some(vec![token]))),
    );
    for (body, fields) in bodies.into_iter().zip(effective) {
        result.push((1, Some(vec![Token::Section(body.name())])));
        result.extend(
            fields
                .into_iter()
                .map(|(line, token)| (line, Some(vec![token]))),
        );
    }
    Ok(result)
}

impl Maps {
    pub(super) fn parse(
        source: AssetSource<'_>,
        root: &[PathBuf],
        palette: &Palette,
        body: SceneBody,
        marker_font_size: u32,
    ) -> io::Result<Self> {
        let mut name = None;
        let mut solid = false;
        let mut cloud_ssec = false;
        let mut fallback_color = [255; 3];
        let mut default_magnify = 1.;
        let mut magnify = None;
        let mut map_bounds = None;
        let mut default_bounds = None;
        let mut inherited_texture = BodyMap::default();
        let (mut day, mut night, mut cloud, mut bump, mut specular) =
            (None, None, None, None, None);
        let lighting_defaults = SceneLighting::default();
        let (mut scale, mut bump_shade, mut gamma, mut threshold, mut shade, mut twilight) = (
            lighting_defaults.bump.scale,
            lighting_defaults.bump.shade,
            lighting_defaults.cloud.gamma,
            lighting_defaults.cloud.threshold,
            lighting_defaults.cloud.shade,
            lighting_defaults.twilight,
        );
        let mut selected = false;
        let mut defaults = false;
        let mut point_color = None;
        let mut solar_color = lighting_defaults.solar_color;
        let mut rayleigh_path = lighting_defaults.atmosphere.tables;
        let (mut rayleigh_scale, mut rayleigh_limb, mut rayleigh_emission) = (
            lighting_defaults.atmosphere.scale,
            lighting_defaults.atmosphere.limb_scale,
            lighting_defaults.atmosphere.emission_weight,
        );
        let mut default_orbit = BodyMap::default();
        let mut target_orbit = BodyMap::default();
        let mut body_maps: Vec<_> = SceneBody::all()
            .filter(|b| *b != body)
            .map(|b| (b, BodyMap::default()))
            .collect();
        let mut moon_index: Option<usize> = None;
        let mut marker_files = Vec::new();
        let mut arc_files = Vec::new();
        let mut inherited_marker_files = Vec::new();
        let mut inherited_arc_files = Vec::new();
        let mut satellite_files = Vec::new();
        let mut inherited_satellites = Vec::new();
        let mut arc_style = ArcStyle::default();
        let mut grid = Grid::default();
        let mut grid_enabled = false;
        let mut min_marker_radius = 40.0;
        let mut label_default = (0.01, 3.0, [255, 0, 0]);
        let mut label_target = (None, None, None);
        let mut marker_style = markers::MarkerStyle {
            font_size: marker_font_size,
            ..markers::MarkerStyle::default()
        };
        let mut inherited_marker_style = marker_style.clone();
        let mut inherited_arc = (arc_style, min_marker_radius);
        let mut inherited_grid = (grid_enabled, grid);
        use super::config_syntax::{default_section, Token};
        let (config, declared) = match source {
            AssetSource::LegacyConfig(text) => (text, None),
            AssetSource::Declared(assets) => ("", Some(assets)),
        };
        for (line, entries) in ordered_config(config)? {
            let i = line - 1;
            let bad = || invalid(format!("unsupported scene configuration at line {line}"));
            let warn_value = |field| {
                eprintln!(
                    "Warning: scene configuration line {line}: invalid {field} value; keeping the previous value."
                );
            };
            for entry in entries.ok_or_else(bad)? {
                let (key, value) = match entry {
                    Token::Section(section) => {
                        defaults = default_section(section);
                        selected = !defaults && scene_body(section) == Some(body);
                        moon_index = if defaults || selected {
                            None
                        } else {
                            let other = scene_body(section).ok_or_else(bad)?;
                            body_maps.iter().position(|(b, _)| *b == other)
                        };
                        continue;
                    }
                    Token::Name(text) => {
                        if selected {
                            name = Some(text.to_owned());
                        } else if let Some(index) = moon_index {
                            body_maps[index].1.name = Some(text.to_owned());
                        }
                        continue;
                    }
                    Token::Setting(key, value) => (key, value),
                    Token::Unknown(entry) => {
                        eprintln!("Warning: unknown configuration token at line {line}: {entry}");
                        continue;
                    }
                };
                // The native renderer retains the previous value after a malformed
                // numeric literal. The explicit validator remains separate.
                let bad_literal = match key {
                    "grid1" | "grid2" | "cloud_threshold" | "bump_shade" | "marker_fontsize" => {
                        scene_integer(value).is_none()
                            || (key == "marker_fontsize"
                                && scene_integer(value).is_some_and(|n| n <= 0))
                    }
                    "twilight" => !scene_integer(value).is_some_and(|n| (0..=90).contains(&n)),
                    "magnify" | "cloud_gamma" => {
                        !value.parse::<f64>().is_ok_and(|n| n.is_finite() && n > 0.0)
                    }
                    "bump_scale"
                    | "min_radius_for_label"
                    | "max_radius_for_label"
                    | "min_radius_for_markers"
                    | "rayleigh_scale"
                    | "rayleigh_limb_scale"
                    | "rayleigh_emission_weight" => !value.parse::<f64>().is_ok_and(f64::is_finite),
                    _ => false,
                };
                if bad_literal {
                    warn_value(key);
                    continue;
                }
                if let Some(index) = moon_index {
                    let style = &mut body_maps[index].1;
                    match key {
                        "min_radius_for_label" => {
                            style.label_min = Some(number(key, value, 0.0..=100000.)?)
                        }
                        "max_radius_for_label" => {
                            style.label_max = Some(number(key, value, 0.0..=100000.)?)
                        }
                        "text_color" => {
                            style.text_color = Some(palette.parse(value).ok_or_else(bad)?)
                        }

                        "map" if value == "none" => {
                            style.day = None;
                            style.no_default_map = true;
                        }
                        "map" if !value.is_empty() => {
                            style.day = Some(resolve(root, "images", Path::new(unquote(value))));
                            style.no_default_map = false;
                        }
                        "rayleigh_file" => {
                            style.atmosphere.tables =
                                Some(resolve(root, "scattering", Path::new(unquote(value))))
                        }
                        "rayleigh_scale" => {
                            style.atmosphere.scale = Some(number(key, value, 0.0..=10000.0)?)
                        }
                        "rayleigh_limb_scale" => {
                            style.atmosphere.limb_scale = Some(number(key, value, 0.0..=10000.0)?)
                        }
                        "rayleigh_emission_weight" => {
                            style.atmosphere.emission_weight =
                                Some(number(key, value, 0.0..=10000.0)?)
                        }
                        "night_map" => {
                            style.night = Some(resolve(root, "images", Path::new(unquote(value))))
                        }
                        "bump_map" => {
                            style.bump = Some(resolve(root, "images", Path::new(unquote(value))))
                        }
                        "specular_map" => {
                            style.specular =
                                Some(resolve(root, "images", Path::new(unquote(value))))
                        }
                        "cloud_map" => {
                            style.cloud = Some(resolve(root, "images", Path::new(unquote(value))))
                        }
                        "cloud_ssec" => style.cloud_ssec = Some(scene_true(value)),
                        "bump_scale" => style.bump_scale = Some(number(key, value, 0.0..=100.)?),
                        "bump_shade" => {
                            style.bump_shade = Some(
                                f64::from(scene_integer(value).ok_or_else(bad)?.clamp(0, 100))
                                    / 100.,
                            )
                        }
                        "cloud_gamma" => {
                            style.cloud_gamma = Some(number(key, value, f64::MIN_POSITIVE..=100.)?)
                        }
                        "cloud_threshold" => {
                            style.cloud_threshold =
                                Some(scene_integer(value).ok_or_else(bad)?.clamp(0, 255) as u8)
                        }
                        "map_bounds" | "mapbounds" => {
                            if let Some(bounds) = scene_map_bounds(value) {
                                style.bounds = Some(bounds);
                            } else {
                                warn_value("map_bounds");
                            }
                        }
                        "marker_file" => style.marker_files.push(resolve(
                            root,
                            "markers",
                            Path::new(unquote(value)),
                        )),
                        "arc_file" => {
                            style
                                .arc_files
                                .push(resolve(root, "arcs", Path::new(unquote(value))))
                        }
                        "satellite_file" => style.satellites.push(PathBuf::from(unquote(value))),
                        "marker_color" => {
                            style.marker_color = Some(palette.parse(value).ok_or_else(bad)?)
                        }
                        "marker_font" => style.marker_font = Some(PathBuf::from(unquote(value))),
                        "marker_fontsize" => {
                            style.marker_size = Some(
                                scene_integer(value)
                                    .and_then(|n| u32::try_from(n).ok())
                                    .filter(|n| (1..=256).contains(n))
                                    .ok_or_else(bad)?,
                            )
                        }
                        "arc_color" => {
                            style.arc_color = Some(palette.parse(value).ok_or_else(bad)?)
                        }
                        "min_radius_for_markers" => {
                            style.min_mark_radius = Some(number(key, value, 0.0..=32768.)?)
                        }
                        "color" => style.color = Some(palette.parse(value).ok_or_else(bad)?),
                        "shade" => {
                            if let Some(value) = scene_shade(value) {
                                style.shade = Some(value);
                            } else {
                                warn_value("shade");
                            }
                        }
                        "twilight" => style.twilight = Some(number(key, value, 0.0..=90.0)?),
                        "magnify" => {
                            style.magnify = Some(number(key, value, f64::MIN_POSITIVE..=100000.)?)
                        }
                        "draw_orbit" if !value.is_empty() => style.orbit = Some(scene_true(value)),
                        "orbit" => style.orbit_window = Some(orbit_window(value).ok_or_else(bad)?),
                        "orbit_color" => {
                            style.orbit_color = Some(palette.parse(value).ok_or_else(bad)?)
                        }
                        "arc_thickness" => {
                            if let Some(value) = scene_thickness(value) {
                                style.orbit_thickness = Some(value);
                            } else {
                                warn_value("thickness");
                            }
                        }
                        "random_origin" | "random_target" => {}
                        "grid" => style.grid_enabled = Some(scene_true(value)),
                        "grid1" => {
                            style.grid_major = Some(
                                scene_integer(value)
                                    .filter(|n| (0..=90).contains(n))
                                    .ok_or_else(bad)? as u32,
                            )
                        }
                        "grid2" => {
                            style.grid_minor =
                                Some(scene_integer(value).filter(|n| *n >= 0).ok_or_else(bad)?
                                    as u32)
                        }
                        "grid_color" => {
                            if let Some(color) = scene_grid_color(value) {
                                style.grid_color = Some(color);
                            } else {
                                eprintln!(
                                    "Warning: Need three values for grid_color at line {}",
                                    i + 1
                                );
                            }
                        }
                        _ => eprintln!(
                            "Warning: unknown configuration keyword at line {}: {key}",
                            i + 1
                        ),
                    }
                    continue;
                }
                if !selected && !defaults {
                    return Err(bad());
                }
                if value.is_empty() {
                    warn_value(key);
                    continue;
                }
                let path = || resolve(root, "images", Path::new(unquote(value)));
                match key {
                    "map" if selected => {
                        solid = value == "none";
                        day = (!solid).then(path);
                    }
                    "map" => {
                        // The legacy property assignment deliberately excludes the day map.
                        eprintln!("Warning: image or map in [default] is ignored; set it in a body section.");
                    }
                    "map_bounds" | "mapbounds" => {
                        if defaults {
                            eprintln!("Warning: map_bounds specified in [default]; consider setting it in a body section.");
                        }
                        if let Some(bounds) = scene_map_bounds(value) {
                            if defaults {
                                default_bounds = Some(bounds);
                            } else {
                                map_bounds = Some(bounds);
                            }
                        } else {
                            warn_value("map_bounds");
                        }
                    }
                    "color" if defaults => {
                        let color = palette.parse(value).ok_or_else(bad)?;
                        point_color = Some(color);
                        fallback_color = color;
                        if body == SceneBody::Sun {
                            solar_color = color;
                        }
                    }
                    "color" if body == SceneBody::Sun => {
                        solar_color = palette.parse(value).ok_or_else(bad)?;
                        fallback_color = solar_color;
                        target_orbit.color = Some(solar_color);
                    }
                    "color" => {
                        fallback_color = palette.parse(value).ok_or_else(bad)?;
                        target_orbit.color = Some(fallback_color);
                    }
                    "min_radius_for_label" => {
                        let n = number(key, value, 0.0..=100000.)?;
                        if defaults {
                            label_default.0 = n;
                            default_orbit.label_min = Some(n);
                        } else {
                            label_target.0 = Some(n);
                            target_orbit.label_min = Some(n);
                        }
                    }
                    "max_radius_for_label" => {
                        let n = number(key, value, 0.0..=100000.)?;
                        if defaults {
                            label_default.1 = n;
                            default_orbit.label_max = Some(n);
                        } else {
                            label_target.1 = Some(n);
                            target_orbit.label_max = Some(n);
                        }
                    }
                    "text_color" => {
                        let color = palette.parse(value).ok_or_else(bad)?;
                        if defaults {
                            label_default.2 = color;
                            default_orbit.text_color = Some(color);
                        } else {
                            label_target.2 = Some(color);
                            target_orbit.text_color = Some(color);
                        }
                    }
                    "magnify" => {
                        let value = number(key, value, f64::MIN_POSITIVE..=100000.)?;
                        if defaults {
                            default_magnify = value;
                        } else {
                            magnify = Some(value);
                        }
                    }
                    "draw_orbit" | "orbit" | "orbit_color" => {
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        match key {
                            "draw_orbit" => style.orbit = Some(scene_true(value)),
                            "orbit" => {
                                style.orbit_window = Some(orbit_window(value).ok_or_else(bad)?)
                            }
                            _ => style.orbit_color = Some(palette.parse(value).ok_or_else(bad)?),
                        }
                    }
                    "random_origin" | "random_target" => {}
                    "cloud_ssec" => cloud_ssec = scene_true(value),
                    "rayleigh_file" => {
                        rayleigh_path =
                            Some(resolve(root, "scattering", Path::new(unquote(value))));
                        if defaults {
                            default_orbit.atmosphere.tables = rayleigh_path.clone();
                        }
                    }
                    "rayleigh_scale" => {
                        rayleigh_scale = number(key, value, 0.0..=10000.0)?;
                        if defaults {
                            default_orbit.atmosphere.scale = Some(rayleigh_scale);
                        }
                    }
                    "rayleigh_limb_scale" => {
                        rayleigh_limb = number(key, value, 0.0..=10000.0)?;
                        if defaults {
                            default_orbit.atmosphere.limb_scale = Some(rayleigh_limb);
                        }
                    }
                    "rayleigh_emission_weight" => {
                        rayleigh_emission = number(key, value, 0.0..=10000.0)?;
                        if defaults {
                            default_orbit.atmosphere.emission_weight = Some(rayleigh_emission);
                        }
                    }
                    "night_map" if defaults => {
                        eprintln!(
                            "Warning: night_map in [default] is ignored; set it in a body section."
                        );
                    }
                    "night_map" => night = Some(path()),
                    "marker_file" => {
                        let file = resolve(root, "markers", Path::new(unquote(value)));
                        if defaults {
                            inherited_marker_files.push(file.clone());
                        }
                        marker_files.push(file);
                    }
                    "grid" => {
                        grid_enabled = scene_true(value);
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.grid_enabled = Some(grid_enabled);
                    }
                    "grid1" => {
                        grid.major = scene_integer(value)
                            .and_then(|n| n.try_into().ok())
                            .ok_or_else(bad)?;
                        if grid.major > 90 {
                            return Err(bad());
                        }
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.grid_major = Some(grid.major);
                    }
                    "grid2" => {
                        grid.minor = scene_integer(value)
                            .and_then(|d| d.try_into().ok())
                            .ok_or_else(bad)?;
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.grid_minor = Some(grid.minor);
                    }
                    "grid_color" => {
                        if let Some(color) = scene_grid_color(value) {
                            grid.color = color;
                            let style = if defaults {
                                &mut default_orbit
                            } else {
                                &mut target_orbit
                            };
                            style.grid_color = Some(grid.color);
                        } else {
                            eprintln!(
                                "Warning: Need three values for grid_color at line {}",
                                i + 1
                            );
                        }
                    }
                    "arc_file" => {
                        let file = resolve(root, "arcs", Path::new(unquote(value)));
                        if defaults {
                            inherited_arc_files.push(file.clone());
                        }
                        arc_files.push(file);
                    }
                    "satellite_file" => {
                        if defaults {
                            inherited_satellites.push(PathBuf::from(unquote(value)));
                            default_orbit.satellites.push(PathBuf::from(unquote(value)));
                        }
                        if body != SceneBody::Earth {
                            continue;
                        }
                        satellite_files.push(PathBuf::from(unquote(value)));
                    }
                    "arc_color" => {
                        arc_style.color = palette.parse(value).ok_or_else(bad)?;
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.arc_color = Some(arc_style.color);
                    }
                    "arc_thickness" => {
                        if let Some(value) = scene_thickness(value) {
                            arc_style.thickness = value;
                            let style = if defaults {
                                &mut default_orbit
                            } else {
                                &mut target_orbit
                            };
                            style.orbit_thickness = Some(value);
                        } else {
                            warn_value("thickness");
                        }
                    }
                    "marker_color" => {
                        marker_style.color = palette.parse(value).ok_or_else(bad)?;
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.marker_color = Some(marker_style.color);
                    }
                    "marker_font" => {
                        marker_style.font = Some(PathBuf::from(unquote(value)));
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.marker_font = marker_style.font.clone();
                    }
                    "marker_fontsize" => {
                        marker_style.font_size = scene_integer(value)
                            .and_then(|n| u32::try_from(n).ok())
                            .filter(|v| (1..=256).contains(v))
                            .ok_or_else(bad)?;
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.marker_size = Some(marker_style.font_size);
                    }
                    "min_radius_for_markers" => {
                        min_marker_radius = number(key, value, 0.0..=32768.0)?;
                        let style = if defaults {
                            &mut default_orbit
                        } else {
                            &mut target_orbit
                        };
                        style.min_mark_radius = Some(min_marker_radius);
                    }
                    "cloud_map" | "bump_map" => {
                        if defaults {
                            eprintln!("Warning: {key} specified in [default]; consider setting it in a body section.");
                        }
                        if key == "cloud_map" {
                            cloud = Some(path());
                        } else {
                            bump = Some(path());
                        }
                    }
                    "specular_map" if defaults => {}
                    "specular_map" => specular = Some(path()),
                    "cloud_gamma" => gamma = number(key, value, f64::MIN_POSITIVE..=100.0)?,
                    "cloud_threshold" => {
                        threshold = scene_integer(value).ok_or_else(bad)?.clamp(0, 255) as u8
                    }
                    "bump_scale" => scale = number(key, value, 0.0..=100.0)?,
                    "bump_shade" => {
                        bump_shade =
                            f64::from(scene_integer(value).ok_or_else(bad)?.clamp(0, 100)) / 100.0;
                    }
                    "shade" => {
                        if let Some(value) = scene_shade(value) {
                            shade = value;
                        } else {
                            warn_value("shade");
                        }
                    }
                    "twilight" => {
                        twilight = f64::from(
                            scene_integer(value)
                                .filter(|n| (0..=90).contains(n))
                                .ok_or_else(bad)?,
                        );
                    }
                    _ => eprintln!(
                        "Warning: unknown configuration keyword at line {}: {key}",
                        i + 1
                    ),
                }
                if defaults {
                    inherited_marker_style = marker_style.clone();
                    inherited_arc = (arc_style, min_marker_radius);
                    inherited_grid = (grid_enabled, grid);
                    inherited_texture.bump = bump.clone();
                    inherited_texture.cloud = cloud.clone();
                    inherited_texture.cloud_ssec = Some(cloud_ssec);
                    inherited_texture.bump_scale = Some(scale);
                    inherited_texture.bump_shade = Some(bump_shade);
                    inherited_texture.cloud_gamma = Some(gamma);
                    inherited_texture.cloud_threshold = Some(threshold);
                    inherited_texture.shade = Some(shade);
                    inherited_texture.twilight = Some(twilight);
                }
            }
        }
        default_orbit.inherit_appearance(&inherited_texture);
        default_orbit.bounds = default_bounds;
        for (which, style) in &mut body_maps {
            if *which == SceneBody::Earth {
                style
                    .satellites
                    .splice(..0, inherited_satellites.iter().cloned());
            }
            // Legacy defaults are added first; a body file extends the list.
            style
                .marker_files
                .splice(..0, inherited_marker_files.iter().cloned());
            style
                .arc_files
                .splice(..0, inherited_arc_files.iter().cloned());
            style.bounds = style.bounds.or(default_bounds);
            if style.bump.is_none() {
                style.bump = inherited_texture.bump.clone();
            }
            if style.cloud.is_none() {
                style.cloud = inherited_texture.cloud.clone();
            }
            style.cloud_ssec = style.cloud_ssec.or(inherited_texture.cloud_ssec);
            style.bump_scale = style.bump_scale.or(inherited_texture.bump_scale);
            style.bump_shade = style.bump_shade.or(inherited_texture.bump_shade);
            style.cloud_gamma = style.cloud_gamma.or(inherited_texture.cloud_gamma);
            style.cloud_threshold = style.cloud_threshold.or(inherited_texture.cloud_threshold);
            style.shade = style.shade.or(inherited_texture.shade);
            style.twilight = style.twilight.or(inherited_texture.twilight);
            style.atmosphere.inherit(&default_orbit.atmosphere);
        }
        let assets = if let Some(assets) = declared {
            // A solid Sun uses the surface color for its point/bloom as the
            // legacy per-body color setting does.
            if body == SceneBody::Sun {
                solar_color = assets.surface.fallback_color;
            }
            if let Some(styles) = &assets.system {
                default_magnify = styles.default_magnify.unwrap_or(default_magnify);
                default_orbit = styles.default_orbit.clone();
                for (_, existing) in &mut body_maps {
                    existing.inherit_appearance(&default_orbit);
                }
                point_color = styles.default_color.or(point_color);
                for (which, style) in &styles.bodies {
                    if *which == body {
                        magnify = style.magnify.or(magnify);
                        name = style.name.clone();
                        target_orbit = style.clone();
                    } else if let Some((_, existing)) =
                        body_maps.iter_mut().find(|(b, _)| b == which)
                    {
                        *existing = style.clone();
                        existing.inherit_appearance(&default_orbit);
                    }
                }
            }
            if body == SceneBody::Sun
                && (target_orbit.authored_maps || assets.surface.day.is_some())
            {
                if let Some(color) = target_orbit.color.or(point_color) {
                    solar_color = color;
                }
            }
            for (which, style) in &mut body_maps {
                if *which == SceneBody::Earth {
                    style
                        .satellites
                        .splice(..0, default_orbit.satellites.iter().cloned());
                }
                style
                    .marker_files
                    .splice(..0, default_orbit.marker_files.iter().cloned());
                style
                    .arc_files
                    .splice(..0, default_orbit.arc_files.iter().cloned());
                for path in style.marker_files.iter().chain(&style.arc_files) {
                    super::assets::checked_body_asset(&root[0], path, true).map_err(|error| {
                        invalid(format!("system.bodies.{}.layers: {error}", which.name()))
                    })?;
                }
            }
            for path in target_orbit
                .marker_files
                .iter()
                .chain(&target_orbit.arc_files)
                .chain(&default_orbit.marker_files)
                .chain(&default_orbit.arc_files)
            {
                super::assets::checked_body_asset(&root[0], path, true)
                    .map_err(|error| invalid(format!("target body layers: {error}")))?;
            }
            // The body settings replace original inherited scalars; old
            // authored documents still receive unchanged default styles.
            if let Some(color) = default_orbit.marker_color {
                inherited_marker_style.color = color;
            }
            if let Some(font) = &default_orbit.marker_font {
                inherited_marker_style.font = Some(font.clone());
            }
            if let Some(size) = default_orbit.marker_size {
                inherited_marker_style.font_size = size;
            }
            if let Some(color) = default_orbit.arc_color {
                inherited_arc.0.color = color;
            }
            if let Some(width) = default_orbit.orbit_thickness {
                inherited_arc.0.thickness = width;
            }
            if let Some(minimum) = default_orbit.min_mark_radius {
                inherited_arc.1 = minimum;
            }
            marker_style = inherited_marker_style.clone();
            if let Some(color) = target_orbit.marker_color {
                marker_style.color = color;
            }
            if let Some(font) = &target_orbit.marker_font {
                marker_style.font = Some(font.clone());
            }
            if let Some(size) = target_orbit.marker_size {
                marker_style.font_size = size;
            }
            arc_style = inherited_arc.0;
            if let Some(color) = target_orbit.arc_color {
                arc_style.color = color;
            }
            if let Some(width) = target_orbit.orbit_thickness {
                arc_style.thickness = width;
            }
            min_marker_radius = target_orbit.min_mark_radius.unwrap_or(inherited_arc.1);
            label_default = (
                default_orbit.label_min.unwrap_or(label_default.0),
                default_orbit.label_max.unwrap_or(label_default.1),
                default_orbit.text_color.unwrap_or(label_default.2),
            );
            label_target = (
                target_orbit.label_min,
                target_orbit.label_max,
                target_orbit.text_color,
            );
            let atmosphere = target_orbit.atmosphere.effective();
            rayleigh_path = atmosphere.tables;
            rayleigh_scale = atmosphere.scale;
            rayleigh_limb = atmosphere.limb_scale;
            rayleigh_emission = atmosphere.emission_weight;
            map_bounds = assets.surface.bounds_deg;
            cloud_ssec = assets.surface.cloud_ssec;
            grid_enabled = assets.grid.is_some();
            grid = assets.grid.unwrap_or_default();
            let stock = Grid::default();
            inherited_grid = (
                default_orbit.grid_enabled.unwrap_or(false),
                Grid {
                    major: default_orbit.grid_major.unwrap_or(stock.major),
                    minor: default_orbit.grid_minor.unwrap_or(stock.minor),
                    color: default_orbit.grid_color.unwrap_or(stock.color),
                },
            );
            let mut effective = assets.clone();
            if target_orbit.authored_maps {
                effective.surface.day =
                    super::assets::selected_body_day(&root[0], body, &target_orbit)?;
                if target_orbit.cloud_ssec == Some(true)
                    && effective.surface.cloud.is_some()
                    && effective.surface.day.is_none()
                    && !target_orbit.no_default_map
                {
                    return Err(invalid(format!(
                        "{} maps.cloud_ssec requires a day map",
                        body.name()
                    )));
                }
            }
            // Every newly declared appearance selection must remain within the
            // project. Keep the existing top-level managed Earth-map exception.
            for (which, style) in &body_maps {
                if !style.authored_appearance {
                    continue;
                }
                if let Some(path) = &style.day {
                    super::assets::checked_body_asset(&root[0], path, false).map_err(|error| {
                        invalid(format!(
                            "system.bodies.{}.maps.day: {error}",
                            which.name().to_ascii_lowercase()
                        ))
                    })?;
                }
                for (field, path) in [
                    ("night", &style.night),
                    ("cloud", &style.cloud),
                    ("bump", &style.bump),
                    ("specular", &style.specular),
                ] {
                    if let Some(path) = path {
                        super::assets::checked_body_asset(
                            &root[0],
                            path,
                            !(field == "cloud" && style.cloud_ssec == Some(true)),
                        )
                        .map_err(|error| {
                            invalid(format!(
                                "system.bodies.{}.maps.{field}: {error}",
                                which.name().to_ascii_lowercase()
                            ))
                        })?;
                    }
                }
            }
            if target_orbit.authored_maps || default_orbit.authored_maps {
                for (field, path) in [
                    ("night", &target_orbit.night),
                    ("cloud", &target_orbit.cloud),
                    ("bump", &target_orbit.bump),
                    ("specular", &target_orbit.specular),
                ] {
                    if let Some(path) = path {
                        super::assets::checked_body_asset(
                            &root[0],
                            path,
                            !(field == "cloud" && effective.surface.cloud_ssec),
                        )
                        .map_err(|error| invalid(format!("target.maps.{field}: {error}")))?;
                    }
                }
            }
            effective
        } else {
            let day = if solid {
                None
            } else {
                day.or_else(|| {
                    let path = resolve(
                        root,
                        "images",
                        Path::new(&format!("{}.jpg", body.name().to_ascii_lowercase())),
                    );
                    path.is_file().then_some(path)
                })
            };
            SceneAssets {
                camera_catalog: None,
                typed_inputs: Vec::new(),
                palette: None,
                surface: SurfaceAssets {
                    day,
                    night,
                    bump,
                    specular,
                    cloud,
                    fallback_color,
                    bounds_deg: map_bounds.or(default_bounds),
                    cloud_ssec,
                },
                layers: LayerAssets {
                    markers: marker_files,
                    optional_markers: Vec::new(),
                    arcs: arc_files,
                    satellites: satellite_files,
                },
                grid: grid_enabled.then_some(grid),
                system: None,
                atmospheres: Default::default(),
            }
        };
        let satellite_files = resolve_satellite_sources(root, &assets.layers.satellites);
        Ok(Self {
            name,
            assets,
            magnify: magnify.unwrap_or(default_magnify),
            default_magnify,
            map_bounds: map_bounds.or(default_bounds),
            satellite_files,
            arc_style,
            min_marker_radius,
            label_default,
            label_target,
            marker_style,
            inherited_marker_style,
            inherited_arc,
            inherited_grid,
            grid: grid_enabled.then_some(grid),
            cloud_ssec,
            lighting: SceneLighting {
                bump: BumpSettings {
                    scale,
                    shade: bump_shade,
                },
                cloud: CloudSettings {
                    gamma,
                    threshold,
                    shade,
                },
                twilight,
                solar_color,
                atmosphere: AtmosphereInputs {
                    tables: rayleigh_path,
                    scale: rayleigh_scale,
                    limb_scale: rayleigh_limb,
                    emission_weight: rayleigh_emission,
                },
            },
            point_color,
            default_orbit,
            target_orbit,
            body_maps,
        })
    }
}

pub(super) fn scene_grid_color(value: &str) -> Option<[u8; 3]> {
    let mut rgb = unquote(value).split(',').map(|s| s.trim().parse::<u8>());
    match (rgb.next(), rgb.next(), rgb.next(), rgb.next()) {
        (Some(Ok(r)), Some(Ok(g)), Some(Ok(b)), None) => Some([r, g, b]),
        _ => None,
    }
}

pub(super) fn scene_map_bounds(value: &str) -> Option<[f64; 4]> {
    let values = value
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split(',')
        .map(|v| v.trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [north, west, south, east]: [f64; 4] = values.try_into().ok()?;
    ([north, west, south, east].into_iter().all(f64::is_finite)
        && north > south
        && north <= 90.
        && south >= -90.
        && west != east)
        .then_some([north, west, south, east])
}

pub(super) fn scene_header(token: &str) -> Option<&str> {
    token.strip_prefix('[')?.strip_suffix(']')
}

pub(super) fn scene_name(token: &str) -> Option<&str> {
    token
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| token.strip_prefix('{').and_then(|t| t.strip_suffix('}')))
}

pub(super) fn scene_true(token: &str) -> bool {
    token.starts_with(['t', 'T'])
}

pub(super) fn scene_integer(token: &str) -> Option<i32> {
    let token = token.trim();
    let base = match token.split_once('.') {
        Some((base, decimals)) if !decimals.is_empty() && decimals.bytes().all(|b| b == b'0') => {
            base
        }
        Some(_) => return None,
        None => token,
    };
    base.parse().ok()
}

pub(super) fn scene_shade(value: &str) -> Option<f64> {
    let value: f64 = value.parse().ok()?;
    (value.is_finite() && value.fract() == 0.).then(|| value.clamp(0., 100.) / 100.)
}

pub(super) fn scene_thickness(value: &str) -> Option<u32> {
    // Unlike per-arc records, configuration thickness requires a complete integer.
    let value = scene_integer(value)?;
    (value > 0).then_some(value.min(128) as u32)
}

pub(super) fn scene_key(key: &str) -> &str {
    match key {
        "image" => "map",
        "thickness" => "arc_thickness",
        "min_radius" => "min_radius_for_markers",
        "marker_color" | "marker_font" | "marker_fontsize" | "arc_color" | "arc_thickness" => key,
        _ if key.starts_with("marker_") => "marker_file",
        _ if key.starts_with("arc_") => "arc_file",
        _ if key.starts_with("satellite_") => "satellite_file",
        _ => key,
    }
}

pub(super) fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
}

// Installed renderers use bin/xplanet beside ../share/xplanet. Keep package
// defaults behind explicit search directories and the current directory.

#[test]
fn legacy_late_default_copies_scalars_appends_lists_and_retains_maps() -> io::Result<()> {
    let conf = r#"
[default]
marker_color={0,255,0}
marker_file=first
marker_fontsize=18
shade=80
[earth]
{Named Earth}
map=day
night_map=night
specular_map=spec
marker_color={0,0,255}
marker_file=local
marker_fontsize=7
shade=5
[default]
marker_file=second
[moon]
marker_file=moon-local
"#;
    let maps = Maps::parse(
        AssetSource::LegacyConfig(conf),
        &[],
        &Palette::default(),
        SceneBody::Earth,
        24,
    )?;
    assert_eq!(maps.name.as_deref(), Some("Named Earth"));
    assert_eq!(maps.marker_style.font_size, 18);
    assert_eq!(maps.marker_style.color, [0, 255, 0]);
    assert_eq!(maps.lighting.cloud.shade, 0.8);
    let stem = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        maps.assets
            .layers
            .markers
            .iter()
            .map(stem)
            .collect::<Vec<_>>(),
        ["first", "local", "first", "second"]
    );
    assert_eq!(
        maps.assets.surface.day.as_ref().map(stem).as_deref(),
        Some("day")
    );
    assert_eq!(
        maps.assets.surface.night.as_ref().map(stem).as_deref(),
        Some("night")
    );
    assert_eq!(
        maps.assets.surface.specular.as_ref().map(stem).as_deref(),
        Some("spec")
    );
    let moon = maps
        .body_maps
        .iter()
        .find(|(body, _)| *body == SceneBody::Moon)
        .unwrap();
    assert_eq!(
        moon.1.marker_files.iter().map(stem).collect::<Vec<_>>(),
        ["first", "first", "second", "moon-local"]
    );
    assert!(moon.1.marker_size.is_none()); // scalar inherited through final default style
    Ok(())
}

#[test]
fn legacy_global_font_size_is_fallback_not_body_override() -> io::Result<()> {
    let parse = |text| {
        Maps::parse(
            AssetSource::LegacyConfig(text),
            &[],
            &Palette::default(),
            SceneBody::Earth,
            24,
        )
    };
    assert_eq!(parse("[earth]\n")?.marker_style.font_size, 24);
    assert_eq!(
        parse("[default]\nmarker_fontsize=18\n[earth]\n")?
            .marker_style
            .font_size,
        18
    );
    assert_eq!(
        parse("[default]\nmarker_fontsize=18\n[earth]\nmarker_fontsize=7\n")?
            .marker_style
            .font_size,
        7
    );
    assert_eq!(
        parse("[earth]\nmarker_fontsize=7\n[default]\n")?
            .marker_style
            .font_size,
        24
    );
    Ok(())
}
