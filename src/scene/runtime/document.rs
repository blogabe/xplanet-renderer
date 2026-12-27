//! Portable declarative scene inputs over the compatibility renderer.

use super::{native_validation, *};
use serde::Deserialize;
use toml::{Table, Value};
use std::sync::Arc;

const DOCUMENT_LIMIT: usize = 1_048_576;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireScene {
    schema_version: u32,
    #[serde(default)]
    camera: Camera,
    clock: Option<Clock>,
    replay: Option<Replay>,
    maps: Option<Textures>,
    palette: Option<String>,
    system: Option<SystemSpec>,
    lighting: Option<BodyLighting>,
    #[serde(default)]
    layers: Layers,
    label: Option<StatusLabel>,
    ephemeris: Option<EphemerisSpec>,
    spice: Option<SpiceSpec>,
    output: Output,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Replay {
    chapters: Vec<ReplayChapter>,
    camera: Vec<ReplayCameraKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayChapter {
    utc: String,
    label: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayCameraKey {
    utc: String,
    latitude_deg: f64,
    longitude_deg: f64,
}

#[derive(Clone, Copy)]
pub(super) struct CameraKeyframe {
    unix_seconds: i64,
    latitude_deg: f64,
    longitude_deg: f64,
}

impl Replay {
    fn compile(self, geographic_camera: bool) -> io::Result<Arc<[CameraKeyframe]>> {
        const MAX_CUES: usize = 1000;
        if self.chapters.len() > MAX_CUES || self.camera.len() > MAX_CUES {
            return Err(invalid(
                "replay accepts at most 1000 chapters and 1000 camera keys",
            ));
        }
        let mut previous = None;
        // Chapters are presentation metadata. Validate alongside the camera
        // keys, but don't retain labels in the per-frame rendering model.
        for chapter in self.chapters {
            parse_replay_time(&chapter.utc, "replay.chapters.utc", &mut previous)?;
            if chapter.label.trim().is_empty()
                || chapter.label.len() > 128
                || chapter.label.chars().any(char::is_control)
            {
                return Err(invalid(
                    "replay.chapters.label must contain 1–128 bytes of nonblank text without controls",
                ));
            }
        }
        if !self.camera.is_empty() && !geographic_camera {
            return Err(invalid("replay.camera needs a body-fixed camera without camera.observer_body, NAIF camera fields, camera.observer_track, or camera.local_solar_time_hours"));
        }
        let mut previous = None;
        self.camera
            .into_iter()
            .map(|key| {
                let unix_seconds = parse_replay_time(&key.utc, "replay.camera.utc", &mut previous)?;
                if !(-90.0..=90.0).contains(&key.latitude_deg)
                    || !(-360.0..=360.0).contains(&key.longitude_deg)
                {
                    return Err(invalid("replay.camera requires finite latitude_deg in [-90, 90] and longitude_deg in [-360, 360]"));
                }
                Ok(CameraKeyframe {
                    unix_seconds,
                    latitude_deg: key.latitude_deg,
                    longitude_deg: key.longitude_deg % 360.0,
                })
            })
            .collect()
    }
}

fn parse_replay_time(utc: &str, field: &str, previous: &mut Option<i64>) -> io::Result<i64> {
    let instant = SceneTime::parse_iso_utc(utc)
        .ok()
        .filter(|instant| instant.to_iso_utc().is_ok_and(|canonical| canonical == utc))
        .ok_or_else(|| invalid(format!("{field} must be YYYY-MM-DDTHH:MM:SSZ in 1900–9999")))?
        .unix_seconds();
    if previous.is_some_and(|value| instant <= value) {
        return Err(invalid(format!(
            "{field} values must be strictly increasing"
        )));
    }
    *previous = Some(instant);
    Ok(instant)
}

pub(super) fn sample_replay_camera(
    keys: &[CameraKeyframe],
    instant: SceneTime,
) -> Option<Geographic> {
    let time = instant.unix_seconds();
    let i = keys.partition_point(|key| key.unix_seconds < time);
    let (latitude_deg, longitude_deg) = if let Some(key) = keys.get(i) {
        if i == 0 || key.unix_seconds == time {
            (key.latitude_deg, key.longitude_deg)
        } else {
            let left = &keys[i - 1];
            let t =
                (time - left.unix_seconds) as f64 / (key.unix_seconds - left.unix_seconds) as f64;
            // Work in degrees until the final conversion, as with static
            // authored coordinates. An exact 180-degree tie goes westward.
            let shortest =
                (key.longitude_deg - left.longitude_deg + 180.0).rem_euclid(360.0) - 180.0;
            (
                left.latitude_deg + t * (key.latitude_deg - left.latitude_deg),
                (left.longitude_deg + t * shortest) % 360.0,
            )
        }
    } else {
        let key = keys.last()?;
        (key.latitude_deg, key.longitude_deg)
    };
    Some(Geographic {
        latitude: latitude_deg.to_radians(),
        longitude: longitude_deg.to_radians(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EphemerisSpec {
    jpl_file: String,
}

fn compile_jpl(root: &Path, spec: EphemerisSpec) -> io::Result<super::typed_input::TypedInput> {
    let input = super::typed_input::TypedInput::select(root, &spec.jpl_file, "ephemeris.jpl_file")?;
    crate::jpl_ephemeris::JplEphemeris::open_authored(input.resolved())
        .map_err(|error| invalid(format!("ephemeris.jpl_file {:?}: {error}", spec.jpl_file)))?;
    input.recheck_selection()?;
    Ok(input)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpiceSpec {
    kernels: Vec<String>,
    #[serde(default)]
    bodies: Vec<String>,
}

fn compile_spice(
    root: &Path,
    spec: SpiceSpec,
    annotations: bool,
) -> io::Result<(Vec<super::typed_input::TypedInput>, Vec<i32>)> {
    if !cfg!(feature = "cspice") {
        return Err(invalid(
            "scene SPICE requires a build with the cspice feature",
        ));
    }
    if !(1..=8).contains(&spec.kernels.len())
        || spec.bodies.len() > 16
        || (!annotations && spec.bodies.is_empty())
    {
        return Err(invalid(
            "spice requires 1–8 kernel files and up to 16 body names (empty only with SPICE annotations or NAIF camera)",
        ));
    }
    let mut kernels: Vec<super::typed_input::TypedInput> = Vec::new();
    for value in spec.kernels {
        let input = super::typed_input::TypedInput::select(root, &value, "spice.kernels")?;
        if input
            .logical
            .extension()
            .is_none_or(|suffix| !suffix.eq_ignore_ascii_case("bsp"))
            || kernels
                .iter()
                .any(|existing| existing.resolved() == input.resolved())
        {
            return Err(invalid(
                "spice.kernels requires distinct regular .bsp files inside the project",
            ));
        }
        check_spk(input.resolved())?;
        input.recheck_selection()?;
        kernels.push(input);
    }
    let mut ids = Vec::new();
    for name in spec.bodies {
        let id = body_name(&name, "spice.bodies")?.naif_id();
        if ids.contains(&id) {
            return Err(invalid("spice.bodies contains a duplicate"));
        }
        ids.push(id);
    }
    Ok((kernels, ids))
}

pub(super) fn check_spk(path: &Path) -> io::Result<()> {
    let mut file = xplanet_receipt_fs::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > 128 * 1024 * 1024 {
        return Err(invalid(
            "SPICE kernel must be a regular file of at most 128 MiB",
        ));
    }
    let mut signature = [0; 8];
    file.read_exact(&mut signature)?;
    if signature != *b"DAF/SPK " {
        return Err(invalid(
            "expected a binary SPK kernel; meta-kernels and text are not supported",
        ));
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SystemSpec {
    defaults: BodyStyleSpec,
    bodies: std::collections::BTreeMap<String, BodyStyleSpec>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyStyleSpec {
    name: Option<String>,
    color_rgb: Option<[u8; 3]>,
    magnify: Option<f64>,
    draw_orbit: Option<bool>,
    orbit_window: Option<[f64; 3]>,
    orbit_color_rgb: Option<[u8; 3]>,
    maps: Option<BodyTextures>,
    lighting: Option<BodyLighting>,
    layers: Option<BodyGroundLayers>,
    annotation: Option<BodyAnnotation>,
}

impl BodyStyleSpec {
    fn compile(self, root: &Path, body: Option<SceneBody>, field: &str) -> io::Result<BodyMap> {
        if self
            .name
            .as_ref()
            .is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control))
        {
            return Err(invalid(
                "system body name must be at most 128 bytes with no controls",
            ));
        }
        if let Some([start, stop, step]) = self.orbit_window {
            if !(-10.0..=10.0).contains(&start)
                || !(start..=10.0).contains(&stop)
                || !(0.05..=360.0).contains(&step)
            {
                return Err(invalid(
                    "system orbit window must specify valid start, stop and step",
                ));
            }
        }
        let magnify = scalar(self.magnify, "system magnify", |v| {
            (f64::MIN_POSITIVE..=100000.).contains(&v)
        })?;
        let mut style = BodyMap {
            name: self.name,
            color: self.color_rgb,
            magnify,
            orbit: self.draw_orbit,
            orbit_window: self.orbit_window,
            orbit_color: self.orbit_color_rgb,
            ..BodyMap::default()
        };
        if let Some(maps) = self.maps {
            maps.compile(root, body, field, &mut style)?;
        }
        if let Some(lighting) = self.lighting {
            lighting.compile(root, field, &mut style)?;
        }
        if let Some(layers) = self.layers {
            style.marker_files =
                body_layer_paths(root, layers.markers, &format!("{field}.layers.markers"))?;
            style.arc_files = body_layer_paths(root, layers.arcs, &format!("{field}.layers.arcs"))?;
            if !layers.satellites.is_empty() && body.is_some_and(|body| body != SceneBody::Earth) {
                return Err(invalid(format!("{field}.layers.satellites requires Earth")));
            }
            if layers.satellites.len() > 16 {
                return Err(invalid(format!(
                    "{field}.layers.satellites allows at most 16 files"
                )));
            }
            style.satellites = layers
                .satellites
                .iter()
                .map(|value| {
                    bundle_path(root, value, &format!("{field}.layers.satellites"))
                        .map(PathBuf::from)
                })
                .collect::<io::Result<_>>()?;
            if let Some(grid) = layers.grid {
                if grid.major.is_some_and(|major| major > 90) {
                    return Err(invalid(format!(
                        "{field}.layers.grid.major must be from 0 through 90"
                    )));
                }
                style.grid_enabled = grid.enabled;
                style.grid_major = grid.major;
                style.grid_minor = grid.minor;
                style.grid_color = grid.color;
            }
        }
        if let Some(annotation) = self.annotation {
            annotation.compile(root, field, &mut style)?;
        }
        Ok(style)
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyAnnotation {
    marker_color_rgb: Option<[u8; 3]>,
    marker_font: Option<String>,
    marker_font_size: Option<u32>,
    arc_color_rgb: Option<[u8; 3]>,
    arc_thickness: Option<u32>,
    min_radius_for_markers_px: Option<f64>,
    body_label_min_radius_px: Option<f64>,
    body_label_max_radius_px: Option<f64>,
    body_label_color_rgb: Option<[u8; 3]>,
}

impl BodyAnnotation {
    fn compile(self, root: &Path, field: &str, style: &mut BodyMap) -> io::Result<()> {
        let owner = format!("{field}.annotation");
        if self
            .marker_font_size
            .is_some_and(|size| !(1..=256).contains(&size))
        {
            return Err(invalid(format!(
                "{owner}.marker_font_size must be 1 through 256"
            )));
        }
        if self
            .arc_thickness
            .is_some_and(|size| !(1..=128).contains(&size))
        {
            return Err(invalid(format!(
                "{owner}.arc_thickness must be 1 through 128"
            )));
        }
        style.marker_color = self.marker_color_rgb;
        style.marker_font = self
            .marker_font
            .map(|value| {
                let path =
                    PathBuf::from(bundle_path(root, &value, &format!("{owner}.marker_font"))?);
                super::assets::checked_body_asset(root, &path, false)
                    .map_err(|error| invalid(format!("{owner}.marker_font: {error}")))?;
                Ok::<_, io::Error>(PathBuf::from(value))
            })
            .transpose()?;
        style.marker_size = self.marker_font_size;
        style.arc_color = self.arc_color_rgb;
        style.orbit_thickness = self.arc_thickness;
        style.min_mark_radius = scalar(
            self.min_radius_for_markers_px,
            &format!("{owner}.min_radius_for_markers_px"),
            |v| (0.0..=32768.).contains(&v),
        )?;
        style.label_min = scalar(
            self.body_label_min_radius_px,
            &format!("{owner}.body_label_min_radius_px"),
            |v| (0.0..=100000.).contains(&v),
        )?;
        style.label_max = scalar(
            self.body_label_max_radius_px,
            &format!("{owner}.body_label_max_radius_px"),
            |v| (0.0..=100000.).contains(&v),
        )?;
        style.text_color = self.body_label_color_rgb;
        Ok(())
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyGroundLayers {
    markers: Vec<String>,
    arcs: Vec<String>,
    satellites: Vec<String>,
    grid: Option<BodyGridSpec>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyGridSpec {
    enabled: Option<bool>,
    major: Option<u32>,
    minor: Option<u32>,
    color: Option<[u8; 3]>,
}

fn body_layer_paths(root: &Path, paths: Vec<String>, field: &str) -> io::Result<Vec<PathBuf>> {
    if paths.len() > 16 {
        return Err(invalid(format!("{field} allows at most 16 files")));
    }
    paths
        .iter()
        .map(|value| {
            let path = PathBuf::from(bundle_path(root, value, field)?);
            super::assets::checked_body_asset(root, &path, true)
                .map_err(|error| invalid(format!("{field}: {error}")))?;
            Ok(path)
        })
        .collect()
}

fn compile_system(root: &Path, spec: SystemSpec) -> io::Result<BodySystemStyles> {
    let defaults = spec.defaults.compile(root, None, "system.defaults")?;
    if defaults.bounds_fallback_rgb.is_some() && defaults.bounds.is_none() {
        return Err(invalid(
            "system.defaults.maps.bounds_fallback_rgb requires system.defaults.maps.bounds_deg",
        ));
    }
    if defaults.name.is_some() {
        return Err(invalid("system defaults cannot name a body"));
    }
    let mut bodies = Vec::new();
    for (ident, style) in spec.bodies {
        let body = body_name(&ident, "system body identifier")?;
        if bodies.iter().any(|(existing, _)| *existing == body) {
            return Err(invalid("duplicate system body"));
        }
        bodies.push((
            body,
            style.compile(root, Some(body), &format!("system.bodies.{ident}"))?,
        ));
    }
    Ok(BodySystemStyles {
        default_magnify: defaults.magnify,
        default_color: defaults.color,
        default_orbit: defaults,
        bodies,
    })
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Camera {
    body: Option<String>,
    projection: ProjectionName,
    latitude_deg: Option<f64>,
    longitude_deg: Option<f64>,
    roll_deg: Option<f64>,
    range_body_radii: Option<f64>,
    field_of_view_deg: Option<f64>,
    radius_percent: Option<f64>,
    observer_body: Option<String>,
    observer_opposite_body: Option<String>,
    observer_orbital_plane: Option<OrbitalPlaneSide>,
    projection_latitude_deg: Option<f64>,
    center_px: Option<[i32; 2]>,
    path_relative_to: Option<String>,
    path_relative_naif_id: Option<i32>,
    path_relative_norad_id: Option<u32>,
    aim_along_path: Option<bool>,
    separation_body: Option<String>,
    separation_deg: Option<f64>,
    observer_norad_id: Option<u32>,
    aim_norad_id: Option<u32>,
    norad_catalog: Option<String>,
    observer_naif_id: Option<i32>,
    aim_naif_id: Option<i32>,
    observer_track: Option<String>,
    observer_track_mode: Option<TrackMode>,
    observer_track_clamp: Option<bool>,
    light_time: bool,
    local_solar_time_hours: Option<f64>,
    grs_longitude_deg: Option<f64>,
    north: AuthoredNorth,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OrbitalPlaneSide {
    Above,
    Below,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum TrackMode {
    #[default]
    Interpolated,
    Step,
    Latest,
}

#[derive(Clone, Copy, Default)]
pub(super) struct TrackPolicy {
    mode: TrackMode,
    clamp: bool,
}

#[derive(Clone, Copy)]
pub(super) struct TrackSample {
    pub(super) position: crate::origin_path::OriginPosition,
    pub(super) observer_epoch: SceneTime,
    pub(super) map_epoch: Option<SceneTime>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AuthoredNorth {
    #[default]
    Body,
    Terrestrial,
    Galactic,
    Orbit,
    Path,
    Separation,
}

impl AuthoredNorth {
    fn typed(self) -> North {
        match self {
            Self::Body => North::Body,
            Self::Terrestrial => North::Terrestrial,
            Self::Galactic => North::Galactic,
            Self::Orbit => North::Orbit,
            Self::Path => North::Path,
            Self::Separation => North::Separation,
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProjectionName {
    #[default]
    Globe,
    Ancient,
    Azimuthal,
    Bonne,
    EqualArea,
    Gnomonic,
    Hemisphere,
    Icosagnomonic,
    Lambert,
    Mercator,
    Mollweide,
    Orthographic,
    Peters,
    Polyconic,
    Rectangular,
    Tsc,
}

impl ProjectionName {
    fn typed(self) -> Projection {
        match self {
            Self::Globe => Projection::Globe,
            Self::Rectangular => Projection::Rectangular,
            Self::Lambert => Projection::Lambert,
            Self::Mercator => Projection::Mercator,
            Self::Orthographic => Projection::Orthographic,
            Self::Ancient => Projection::Extended(MapStyle::Ancient),
            Self::Azimuthal => Projection::Extended(MapStyle::Azimuthal),
            Self::Bonne => Projection::Extended(MapStyle::Bonne),
            Self::EqualArea => Projection::Extended(MapStyle::EqualArea),
            Self::Gnomonic => Projection::Extended(MapStyle::Gnomonic),
            Self::Hemisphere => Projection::Extended(MapStyle::Hemisphere),
            Self::Icosagnomonic => Projection::Extended(MapStyle::Icosagnomonic),
            Self::Mollweide => Projection::Extended(MapStyle::Mollweide),
            Self::Peters => Projection::Extended(MapStyle::Peters),
            Self::Polyconic => Projection::Extended(MapStyle::Polyconic),
            Self::Tsc => Projection::Extended(MapStyle::Tsc),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clock {
    utc: String,
    seed: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Textures {
    quality: Option<AuthoredMapQuality>,
    day: Option<String>,
    solid_rgb: Option<[u8; 3]>,
    night: Option<String>,
    cloud: Option<String>,
    cloud_ssec: Option<bool>,
    bounds_deg: Option<[f64; 4]>,
    bounds_fallback_rgb: Option<[u8; 3]>,
    bump: Option<String>,
    specular: Option<String>,
    cloud_threshold: Option<u8>,
    cloud_gamma: Option<f64>,
    bump_scale: Option<f64>,
    bump_shade: Option<u8>,
}

impl Textures {
    fn quality_only(&self) -> bool {
        self.quality.is_some()
            && self.day.is_none()
            && self.solid_rgb.is_none()
            && self.night.is_none()
            && self.cloud.is_none()
            && self.cloud_ssec.is_none()
            && self.bounds_deg.is_none()
            && self.bounds_fallback_rgb.is_none()
            && self.bump.is_none()
            && self.specular.is_none()
            && self.cloud_threshold.is_none()
            && self.cloud_gamma.is_none()
            && self.bump_scale.is_none()
            && self.bump_shade.is_none()
    }
    fn nested_placeholder(quality: Option<AuthoredMapQuality>) -> Self {
        Self {
            quality,
            day: None,
            solid_rgb: Some([255; 3]),
            night: None,
            cloud: None,
            cloud_ssec: None,
            bounds_deg: None,
            bounds_fallback_rgb: None,
            bump: None,
            specular: None,
            cloud_threshold: None,
            cloud_gamma: None,
            bump_scale: None,
            bump_shade: None,
        }
    }
}

/// Body scopes may override individual inherited properties. Day selection is
/// intentionally not inherited: the original keeps day, night and specular.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyTextures {
    day: Option<String>,
    no_default_map: Option<bool>,
    night: Option<String>,
    cloud: Option<String>,
    bump: Option<String>,
    specular: Option<String>,
    cloud_ssec: Option<bool>,
    bounds_deg: Option<[f64; 4]>,
    bounds_fallback_rgb: Option<[u8; 3]>,
    cloud_threshold: Option<u8>,
    cloud_gamma: Option<f64>,
    bump_scale: Option<f64>,
    bump_shade: Option<u8>,
}
impl BodyTextures {
    fn compile(
        self,
        root: &Path,
        body: Option<SceneBody>,
        owner: &str,
        style: &mut BodyMap,
    ) -> io::Result<()> {
        let field = |key| format!("{owner}.maps.{key}");
        if body.is_none()
            && (self.day.is_some()
                || self.no_default_map.is_some()
                || self.night.is_some()
                || self.specular.is_some())
        {
            return Err(invalid(format!(
                "{owner}.maps cannot inherit day, no_default_map, night, or specular"
            )));
        }
        if self.day.is_some() && self.no_default_map == Some(true) {
            return Err(invalid(format!(
                "{owner}.maps cannot select both day and no_default_map"
            )));
        }
        let path = |value: Option<String>, key| {
            value
                .map(|s| bundle_path(root, &s, &field(key)).map(PathBuf::from))
                .transpose()
        };
        style.day = path(self.day, "day")?;
        style.no_default_map = self.no_default_map.unwrap_or(false);
        style.night = path(self.night, "night")?;
        style.cloud = path(self.cloud, "cloud")?;
        style.bump = path(self.bump, "bump")?;
        style.specular = path(self.specular, "specular")?;
        style.cloud_ssec = self.cloud_ssec;
        style.bounds = self.bounds_deg;
        style.bounds_fallback_rgb = self.bounds_fallback_rgb;
        if style.bounds.is_some_and(|bounds| {
            crate::raster::MapBounds::from_degrees(
                bounds,
                body.map_or(1.0, SceneBody::flip),
                [255; 3],
            )
            .is_none()
        }) {
            return Err(invalid(format!(
                "{} has invalid regional bounds",
                field("bounds_deg")
            )));
        }
        style.cloud_threshold = self.cloud_threshold;
        style.cloud_gamma = scalar(self.cloud_gamma, &field("cloud_gamma"), |v| {
            (f64::MIN_POSITIVE..=100.0).contains(&v)
        })?;
        style.bump_scale = scalar(self.bump_scale, &field("bump_scale"), |v| {
            (0.0..=100.).contains(&v)
        })?;
        if self.bump_shade.is_some_and(|v| v > 100) {
            return Err(invalid(format!(
                "{} must be 0 through 100",
                field("bump_shade")
            )));
        }
        style.bump_shade = self.bump_shade.map(|v| f64::from(v) / 100.0);
        style.authored_appearance = true;
        style.authored_maps = true;
        Ok(())
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BodyLighting {
    twilight_deg: Option<u8>,
    night_shade_percent: Option<u8>,
    rayleigh: Option<RayleighSpec>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RayleighSpec {
    recipe: Option<String>,
    scale: Option<f64>,
    limb_scale: Option<f64>,
    emission_weight: Option<f64>,
}
impl BodyLighting {
    fn compile(self, root: &Path, owner: &str, style: &mut BodyMap) -> io::Result<()> {
        let overrides = Lighting {
            twilight_deg: self.twilight_deg,
            night_shade_percent: self.night_shade_percent,
        }
        .compile()?;
        style.twilight = overrides.twilight;
        style.shade = overrides.night_shade;
        if let Some(rayleigh) = self.rayleigh {
            style.atmosphere = AtmosphereOverrides {
                tables: rayleigh
                    .recipe
                    .map(|s| {
                        bundle_path(root, &s, &format!("{owner}.lighting.rayleigh.recipe"))
                            .map(PathBuf::from)
                    })
                    .transpose()?,
                scale: scalar(rayleigh.scale, "lighting.rayleigh.scale", |v| {
                    (0.0..=10000.).contains(&v)
                })?,
                limb_scale: scalar(rayleigh.limb_scale, "lighting.rayleigh.limb_scale", |v| {
                    (0.0..=10000.).contains(&v)
                })?,
                emission_weight: scalar(
                    rayleigh.emission_weight,
                    "lighting.rayleigh.emission_weight",
                    |v| (0.0..=10000.).contains(&v),
                )?,
            };
        }
        style.authored_appearance = true;
        style.authored_lighting = true;
        Ok(())
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AuthoredMapQuality {
    #[default]
    Legacy,
    Linear,
}

impl AuthoredMapQuality {
    fn typed(self) -> crate::raster::MapQuality {
        match self {
            Self::Legacy => crate::raster::MapQuality::Legacy,
            Self::Linear => crate::raster::MapQuality::Linear,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Lighting {
    twilight_deg: Option<u8>,
    night_shade_percent: Option<u8>,
}

impl Lighting {
    fn compile(self) -> io::Result<LightingOverrides> {
        if self.twilight_deg.is_some_and(|v| v > 90) {
            return Err(invalid(
                "lighting.twilight_deg must be an integer from 0 through 90",
            ));
        }
        if self.night_shade_percent.is_some_and(|v| v > 100) {
            return Err(invalid(
                "lighting.night_shade_percent must be an integer from 0 through 100",
            ));
        }
        Ok(LightingOverrides {
            twilight: self.twilight_deg.map(f64::from),
            night_shade: self.night_shade_percent.map(|v| f64::from(v) / 100.0),
            ..LightingOverrides::default()
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layers {
    markers: Vec<String>,
    optional_markers: Vec<String>,
    arcs: Vec<String>,
    sky_arcs: Vec<String>,
    sky_markers: Vec<String>,
    arc_spacing_deg: Option<f64>,
    arc_thickness: Option<u32>,
    spice_annotations: Vec<String>,
    satellites: Vec<String>,
    stars: Option<String>,
    star_frequency: Option<f64>,
    star_base_magnitude: Option<f64>,
    star_log_step: Option<f64>,
    sun_glare_ratio: Option<f64>,
    grid: Option<GridSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GridSpec {
    major: u32,
    minor: u32,
    color: [u8; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusLabel {
    font: String,
    offset: String,
    color_rgb: [u8; 3],
    size: Option<u32>,
    accent_size_offset: Option<i32>,
    date_format: Option<String>,
    title: Option<String>,
    body: Option<String>,
    #[serde(default)]
    altitude: bool,
    #[serde(default)]
    utc: bool,
}

impl StatusLabel {
    fn compile(self, root: &Path) -> io::Result<StatusOptions> {
        let at = offset(&self.offset)?;
        let local_font = PathBuf::from(bundle_path(root, &self.font, "label.font")?);
        let font = if self.font == "fonts/FreeMonoBold.ttf" {
            super::assets::installed_stock_fallback(root, &self.font).unwrap_or(local_font)
        } else {
            local_font
        };
        let size = self.size.unwrap_or(12);
        if !(1..=256).contains(&size) {
            return Err(invalid("label.size must be from 1 through 256"));
        }
        let accent_size = i64::from(size) + i64::from(self.accent_size_offset.unwrap_or(0));
        if !(1..=256).contains(&accent_size) {
            return Err(invalid(
                "label.size plus label.accent_size_offset must be from 1 through 256",
            ));
        }
        let mut options = StatusOptions {
            enabled: true,
            at,
            font,
            explicit_font: true,
            color: rgb(self.color_rgb),
            size,
            accent_size: Some(accent_size as u32),
            ..StatusOptions::default()
        };
        if let Some(format) = self.date_format {
            if format.len() > 510 || format.chars().any(char::is_control) {
                return Err(invalid(
                    "label.date_format requires at most 510 bytes and no controls",
                ));
            }
            options.format = format;
        }
        if let Some(title) = self.title {
            if title.len() > 510 || title.chars().any(char::is_control) {
                return Err(invalid(
                    "label.title requires at most 510 bytes and no controls",
                ));
            }
            options.title = Some(title);
        }
        options.body = self
            .body
            .as_deref()
            .map(|name| body_name(name, "label.body"))
            .transpose()?;
        options.altitude = self.altitude;
        options.utc = self.utc;
        Ok(options)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    width: u32,
    height: u32,
    #[serde(default)]
    transparent: bool,
    background_rgb: Option<[u8; 3]>,
    background_image: Option<String>,
}

/// A versioned portable scene. Construction parses and checks the document
/// without rendering, executing hooks, fetching data or creating output.
///
/// Relative assets are resolved beside the document, including when the
/// caller uses a different working directory. The document never chooses
/// an output destination.
pub struct SceneDocument {
    path: PathBuf,
    scene: AuthoredScene,
    clock: AuthoredClock,
}

// Authored inputs are compiled once, independently of the legacy command.
// The renderer still uses its existing compatibility drawing code.
pub(super) struct TrackCapture {
    pub(super) selection: xplanet_receipt_fs::ContainedSelection,
    pub(super) size: u64,
    pub(super) sha256: String,
}

pub(super) struct AuthoredScene {
    pub(super) root: PathBuf,
    pub(super) camera: SceneCamera,
    pub(super) center: Option<PlacementOffset>,
    pub(super) projection_parameter: Option<f64>,
    pub(super) path_relative_to: PathBody,
    pub(super) separation: Option<(SceneBody, f64)>,
    pub(super) camera_keys: Arc<[CameraKeyframe]>,
    pub(super) lighting: LightingOverrides,
    pub(super) assets: Arc<SceneAssets>,
    pub(super) map_quality: crate::raster::MapQuality,
    pub(super) dimensions: (u32, u32),
    pub(super) track: Option<(PathBuf, Arc<crate::origin_path::OriginFile>)>,
    pub(super) track_capture: Option<TrackCapture>,
    pub(super) track_policy: TrackPolicy,
    pub(super) jpl: Option<PathBuf>,
    pub(super) spice: (Vec<PathBuf>, Vec<i32>),
    pub(super) spice_annotations: Vec<PathBuf>,
    pub(super) light_time: bool,
    pub(super) star_map: Option<PathBuf>,
    pub(super) arc_spacing: f64,
    pub(super) arc_thickness: u32,
    pub(super) sky_markers: Vec<PathBuf>,
    pub(super) sky_arcs: Arc<[arcs::Arc]>,
    pub(super) missing_sky_arcs: Vec<PathBuf>,
    pub(super) star_frequency: Option<f64>,
    pub(super) star_exposure: stars::Exposure,
    pub(super) sun_glare_ratio: f64,
    pub(super) grs_longitude: Option<f64>,
    pub(super) status: StatusOptions,
    pub(super) background: Option<String>,
    pub(super) transparent: bool,
}

#[derive(Clone, Copy)]
enum AuthoredClock {
    Fixed { instant: SceneTime, seed: u32 },
    Live { loaded_at: SceneTime },
}

impl AuthoredClock {
    fn instant(self) -> SceneTime {
        match self {
            Self::Fixed { instant, .. } => instant,
            Self::Live { loaded_at } => loaded_at,
        }
    }

    fn seed(self, seed_time: SceneTime) -> u32 {
        match self {
            Self::Fixed { seed, .. } => seed,
            Self::Live { .. } => seed_time.unix_seconds() as u32,
        }
    }
}

/// Frame-local inputs resolved from a compiled scene at an explicit instant.
/// The compatibility adapter creates fresh drawing state from this plan.
pub(super) struct AuthoredFramePlan<'a> {
    pub(super) scene: &'a AuthoredScene,
    pub(super) path: &'a Path,
    pub(super) instant: SceneTime,
    pub(super) seed: u32,
    pub(super) camera: SceneCamera,
    pub(super) origin_sample: Option<TrackSample>,
}

impl SceneDocument {
    /// Load a UTF-8 TOML or JSON scene, bounded to one MiB.
    pub fn load(path: &Path) -> io::Result<Self> {
        Self::read(
            xplanet_receipt_fs::open_regular_data(path)
                .map_err(|error| scene_path_error(path, error))?,
            path,
        )
    }

    /// Load a scene with asset paths relative to a specific local project.
    /// The scene must resolve inside the project; the first argument remains
    /// the actual document path for diagnostics and output protection.
    pub fn load_in_project(path: &Path, root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let path = path
            .canonicalize()
            .map_err(|error| scene_path_error(path, error))?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err(invalid("the scene must be a file inside its project"));
        }
        let input = xplanet_receipt_fs::open_regular_data(&path)
            .map_err(|error| scene_path_error(&path, error))?;
        Self::read_project_anchored(input, path, &root)
    }

    /// Read an unsaved draft located within an existing local project.
    /// The filename chooses the format; the project root anchors assets.
    /// An existing anchor is checked but its contents are never opened.
    pub fn read_in_project(input: impl Read, path: &Path, root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let parent = path
            .parent()
            .ok_or_else(|| invalid("expected a scene filename and parent"))?;
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
        .canonicalize()?;
        if !root.is_dir() || !parent.is_dir() || !parent.starts_with(&root) {
            return Err(invalid("the draft scene parent must be inside its project"));
        }
        let name = path
            .file_name()
            .ok_or_else(|| invalid("expected a scene filename"))?;
        let path = parent.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_file() => {
                return Err(invalid(
                    "the draft scene anchor must be a regular non-symlink file",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Self::read_project_anchored(input, path, &root)
    }

    fn read_project_anchored(input: impl Read, path: PathBuf, root: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .ok_or_else(|| invalid("expected a scene filename"))?;
        let mut scene = Self::read(input, &root.join(name))?;
        scene.path = path;
        Ok(scene)
    }

    pub(crate) fn load_command_input(
        path: &Path,
        project: Option<&Path>,
        from_stdin: bool,
    ) -> io::Result<Self> {
        match (project, from_stdin) {
            (Some(root), true) => Self::read_in_project(io::stdin().lock(), path, root),
            (Some(root), false) => Self::load_in_project(path, root),
            (None, true) => Self::read(io::stdin().lock(), path),
            (None, false) => Self::load(path),
        }
    }

    /// Read a bounded scene from a stream, resolving assets beside `path`.
    /// The path chooses the format and need not exist.
    pub fn read(input: impl Read, path: &Path) -> io::Result<Self> {
        let mut source = String::new();
        input
            .take(DOCUMENT_LIMIT as u64 + 1)
            .read_to_string(&mut source)?;
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            Self::from_toml(&source, path)
        } else {
            Self::from_json(&source, path)
        }
    }

    /// Parse editor-provided JSON. The path is an asset anchor.
    pub fn from_json(source: &str, path: &Path) -> io::Result<Self> {
        check_document_size(source)?;
        let wire: WireScene = serde_json::from_str(source)
            .map_err(|error| invalid(format!("invalid scene JSON: {error}")))?;
        if wire.clock.is_none() {
            return Err(invalid("scene JSON requires clock.utc"));
        }
        Self::from_wire(wire, path)
    }

    /// Parse editable TOML using the same model as machine-facing JSON.
    pub fn from_toml(source: &str, path: &Path) -> io::Result<Self> {
        check_document_size(source)?;
        let mut table: Table = toml::from_str(source)
            .map_err(|error| invalid(format!("invalid scene TOML: {error}")))?;
        if let Some(target) = table.remove("target") {
            let target: TomlTarget = target
                .try_into()
                .map_err(|error| invalid(format!("invalid scene TOML target: {error}")))?;
            let body = body_name(&target.body, "target.body")?;
            let body = body.name().to_ascii_lowercase();
            let camera = toml_table(&mut table, "camera")?;
            if camera
                .insert("body".into(), Value::String(body.clone()))
                .is_some()
            {
                return Err(invalid("use target.body or camera.body, not both"));
            }
            if let Some(magnify) = target.magnify {
                let system = toml_table(&mut table, "system")?;
                let bodies = toml_table(system, "bodies")?;
                let body_key = bodies
                    .keys()
                    .find(|key| key.eq_ignore_ascii_case(&body))
                    .cloned()
                    .unwrap_or(body);
                let style = toml_table(bodies, &body_key)?;
                if style
                    .insert("magnify".into(), Value::Float(magnify))
                    .is_some()
                {
                    return Err(invalid("target magnification is specified twice"));
                }
            }
        }
        let wire: WireScene = Value::Table(table)
            .try_into()
            .map_err(|error| invalid(format!("invalid scene TOML: {error}")))?;
        Self::from_wire(wire, path)
    }

    fn from_wire(wire: WireScene, path: &Path) -> io::Result<Self> {
        if wire.schema_version != 1 {
            return Err(invalid(format!(
                "unsupported scene schema_version {}; this build supports 1",
                wire.schema_version
            )));
        }
        compile(wire, std::path::absolute(path)?)
    }

    /// Maximum byte length of an authored packed JPL DE file (1 GiB).
    pub const JPL_FILE_LIMIT: u64 = crate::jpl_ephemeris::JplEphemeris::AUTHORED_FILE_LIMIT;

    /// Local packed DE ephemeris used by this scene, if selected.
    pub fn jpl_path(&self) -> Option<&Path> {
        self.scene.jpl.as_deref()
    }

    /// Local binary kernels used by this scene, in load order.
    pub fn spice_kernel_paths(&self) -> &[PathBuf] {
        &self.scene.spice.0
    }

    /// The authored output size, before an optional display override.
    pub fn output_dimensions(&self) -> (u32, u32) {
        self.scene.dimensions
    }

    pub(crate) fn transparent_output(&self) -> bool {
        self.scene.transparent
    }

    /// Whether the scene carries an explicit, reproducible clock.
    pub fn has_fixed_clock(&self) -> bool {
        matches!(self.clock, AuthoredClock::Fixed { .. })
    }

    /// The authored UTC instant, or the time the live document was loaded.
    pub fn instant(&self) -> SceneTime {
        self.clock.instant()
    }

    /// Create an in-memory frame request at the document's time and seed.
    pub fn request(&self) -> io::Result<SceneRequest> {
        let instant = self.instant();
        self.frame_request(instant, instant, self.has_fixed_clock())
    }

    /// Create a frame request at a caller-selected UTC instant, retaining the
    /// document's assets, dimensions and fixed seed, and sampling its replay camera.
    pub fn request_at(&self, instant: SceneTime) -> io::Result<SceneRequest> {
        self.request_at_with_seed_time(instant, instant)
    }

    // A clockless replay fixes its star seed at the start of the sequence
    // while preparing camera and lighting at each requested instant.
    pub(crate) fn request_at_with_seed_time(
        &self,
        instant: SceneTime,
        seed_time: SceneTime,
    ) -> io::Result<SceneRequest> {
        self.frame_request(instant, seed_time, true)
    }

    fn frame_request(
        &self,
        instant: SceneTime,
        seed_time: SceneTime,
        apply_replay_camera: bool,
    ) -> io::Result<SceneRequest> {
        Ok(SceneRequest::authored(self.frame_plan(
            instant,
            seed_time,
            apply_replay_camera,
        )?))
    }

    fn frame_plan(
        &self,
        instant: SceneTime,
        seed_time: SceneTime,
        apply_replay_camera: bool,
    ) -> io::Result<AuthoredFramePlan<'_>> {
        let origin_sample = self
            .scene
            .track
            .as_ref()
            .map(|(_, track)| sample_authored_track(track, instant, self.scene.track_policy))
            .transpose()?;
        let mut camera = self.scene.camera;
        if apply_replay_camera {
            camera.coordinates = sample_replay_camera(&self.scene.camera_keys, instant)
                .unwrap_or(camera.coordinates);
        }
        Ok(AuthoredFramePlan {
            scene: &self.scene,
            path: &self.path,
            instant,
            seed: self.clock.seed(seed_time),
            camera,
            origin_sample,
        })
    }

    /// Resolve and hash the native file dependencies of this authored scene.
    pub fn dependency_inventory(&self) -> io::Result<super::DependencyInventory> {
        super::dependencies::collect(&self.scene, self.request()?)
    }

    /// Write the same read-only JSON diagnostic report as the CLI.
    /// Returns false if there are errors; warnings alone are nonfatal.
    pub fn validate(&self, out: impl Write) -> io::Result<bool> {
        native_validation::inspect_document(self.request(), &self.path, None, out)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TomlTarget {
    body: String,
    magnify: Option<f64>,
}

fn toml_table<'a>(parent: &'a mut Table, key: &str) -> io::Result<&'a mut Table> {
    parent
        .entry(key)
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| invalid(format!("{key} must be a TOML table")))
}

fn scene_path_error(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("scene {}: {error}", path.display()))
}

fn check_document_size(source: &str) -> io::Result<()> {
    if source.len() > DOCUMENT_LIMIT {
        return Err(invalid("scene document exceeds 1 MiB"));
    }
    Ok(())
}

fn parse_utc(utc: &str) -> io::Result<SceneTime> {
    SceneTime::parse_iso_utc(utc).map_err(|_| invalid("clock.utc must be YYYY-MM-DDTHH:MM:SSZ"))
}

fn body_name(value: &str, field: &str) -> io::Result<SceneBody> {
    SceneBody::all()
        .find(|body| body.name().eq_ignore_ascii_case(value))
        .ok_or_else(|| invalid(format!("{field} must name a supported celestial body")))
}

fn scalar(
    value: Option<f64>,
    field: &str,
    accepts: impl FnOnce(f64) -> bool,
) -> io::Result<Option<f64>> {
    if let Some(value) = value {
        if !value.is_finite() || !accepts(value) {
            return Err(invalid(format!("{field} is out of range")));
        }
    }
    Ok(value)
}

fn compile_camera(wire: Camera, has_track: bool) -> io::Result<SceneCamera> {
    let target = body_name(wire.body.as_deref().unwrap_or("earth"), "camera.body")?;
    let along_path = wire.aim_along_path.unwrap_or(false);
    if wire.observer_orbital_plane.is_some()
        && (target == SceneBody::Sun
            || wire.observer_body.is_some()
            || wire.observer_opposite_body.is_some()
            || wire.observer_naif_id.is_some()
            || wire.observer_norad_id.is_some()
            || wire.aim_naif_id.is_some()
            || wire.aim_norad_id.is_some()
            || along_path
            || wire.latitude_deg.is_some()
            || wire.longitude_deg.is_some()
            || wire.local_solar_time_hours.is_some()
            || wire.path_relative_to.is_some()
            || wire.path_relative_naif_id.is_some()
            || wire.path_relative_norad_id.is_some()
            || wire.separation_body.is_some()
            || wire.separation_deg.is_some()
            || has_track)
    {
        return Err(invalid("camera.observer_orbital_plane requires a non-Sun target, sole observer and no conflicting camera placement, indirect aim, path, separation or observer track"));
    }
    if wire.observer_orbital_plane.is_some()
        && matches!(wire.projection, ProjectionName::Globe)
        && wire.range_body_radii.is_some()
    {
        return Err(invalid(
            "camera.observer_orbital_plane does not support camera.range_body_radii in globe projection; omit the range or use a flat projection",
        ));
    }
    let local_time = scalar(
        wire.local_solar_time_hours,
        "camera.local_solar_time_hours",
        |v| (0.0..24.0).contains(&v),
    )?;
    if local_time.is_some() && target == SceneBody::Sun {
        return Err(invalid(
            "camera.local_solar_time_hours is not defined for the Sun",
        ));
    }
    if local_time.is_some() && (wire.longitude_deg.is_some() || wire.observer_body.is_some()) {
        return Err(invalid(
            "camera.local_solar_time_hours cannot be combined with camera.longitude_deg or camera.observer_body",
        ));
    }
    if wire.observer_opposite_body.is_some()
        && (wire.observer_body.is_some()
            || wire.observer_norad_id.is_some()
            || wire.observer_naif_id.is_some()
            || wire.aim_norad_id.is_some()
            || wire.aim_naif_id.is_some()
            || wire.latitude_deg.is_some()
            || wire.longitude_deg.is_some()
            || wire.local_solar_time_hours.is_some()
            || has_track)
    {
        return Err(invalid("camera.observer_opposite_body must be the sole observer and excludes indirect aim, geographic coordinates, local solar time, and observer_track"));
    }
    if along_path
        && (target != SceneBody::Earth
            || (wire.observer_body.is_none()
                && wire.observer_naif_id.is_none()
                && wire.observer_norad_id.is_none())
            || wire.observer_opposite_body.is_some()
            || wire.aim_naif_id.is_some()
            || wire.aim_norad_id.is_some()
            || wire.latitude_deg.is_some()
            || wire.longitude_deg.is_some()
            || wire.local_solar_time_hours.is_some()
            || wire.range_body_radii.is_some()
            || wire.radius_percent.is_some()
            || has_track
            || !matches!(wire.projection, ProjectionName::Globe)
            || matches!(wire.north, AuthoredNorth::Path | AuthoredNorth::Separation))
    {
        return Err(invalid("camera.aim_along_path requires an explicit observer, Earth/default anchor, globe, and no competing aim, placement, range, or path/separation north"));
    }
    if wire.observer_naif_id.is_some() && wire.observer_norad_id.is_some() {
        return Err(invalid(
            "choose either camera.observer_naif_id or camera.observer_norad_id",
        ));
    }
    if wire.aim_naif_id.is_some() && wire.aim_norad_id.is_some() {
        return Err(invalid(
            "choose either camera.aim_naif_id or camera.aim_norad_id",
        ));
    }
    let naif_camera = wire.observer_naif_id.is_some()
        || wire.aim_naif_id.is_some()
        || wire.path_relative_naif_id.is_some();
    let norad = wire.observer_norad_id.is_some()
        || wire.aim_norad_id.is_some()
        || wire.path_relative_norad_id.is_some();
    if norad != wire.norad_catalog.is_some() {
        return Err(invalid(
            "camera.norad_catalog is required exactly when a NORAD observer, aim or path reference is set",
        ));
    }
    if norad {
        if has_track
            || wire.latitude_deg.is_some()
            || wire.longitude_deg.is_some()
            || wire.range_body_radii.is_some()
            || wire.local_solar_time_hours.is_some()
        {
            return Err(invalid("NORAD camera excludes observer_track, geographic, local-solar-time, and range overrides"));
        }
        if wire.aim_norad_id.is_some() && !matches!(wire.projection, ProjectionName::Globe) {
            return Err(invalid("camera.aim_norad_id requires globe projection"));
        }
        if [
            wire.observer_norad_id,
            wire.aim_norad_id,
            wire.path_relative_norad_id,
        ]
        .into_iter()
        .flatten()
        .any(|id| id == 0 || id > 999_999_999)
        {
            return Err(invalid(
                "NORAD camera IDs must be positive decimal catalog IDs up to nine digits",
            ));
        }
        if wire.observer_norad_id.is_some() && wire.observer_body.is_some() {
            return Err(invalid(
                "choose either camera.observer_norad_id or camera.observer_body",
            ));
        }
        if wire.aim_norad_id.is_some() {
            if target != SceneBody::Earth
                || wire.radius_percent.is_some()
                || (wire.observer_body.is_none()
                    && wire.observer_norad_id.is_none()
                    && wire.observer_naif_id.is_none())
            {
                return Err(invalid("camera.aim_norad_id requires the Earth/default anchor, explicit observer, and field_of_view_deg instead of radius_percent"));
            }
            if wire.observer_norad_id == wire.aim_norad_id {
                return Err(invalid("NORAD camera observer and aim must differ"));
            }
        }
    }
    if naif_camera {
        if !cfg!(feature = "cspice") {
            return Err(invalid(
                "NAIF camera requires a build with the cspice feature",
            ));
        }
        if has_track
            || wire.latitude_deg.is_some()
            || wire.longitude_deg.is_some()
            || wire.local_solar_time_hours.is_some()
            || wire.range_body_radii.is_some()
        {
            return Err(invalid("NAIF camera excludes observer_track, latitude/longitude, local solar time, and range overrides"));
        }
        if wire.observer_naif_id.is_some() && wire.observer_body.is_some() {
            return Err(invalid(
                "choose either camera.observer_naif_id or camera.observer_body",
            ));
        }
        // A camera at the center it aims at has no viewing direction.
        // Independent providers can yield tiny numerical offsets for the
        // same physical center: they are not a meaningful camera baseline.
        if !along_path
            && wire.aim_naif_id.is_none()
            && wire.aim_norad_id.is_none()
            && wire.observer_naif_id.is_some_and(|id| {
                id == target.naif_id()
                    || (target == SceneBody::Mercury && id == 1)
                    || (target == SceneBody::Venus && id == 2)
            })
        {
            return Err(invalid("camera.observer_naif_id coincides with the target body's physical center; choose a different target or explicit aim"));
        }
        if wire.aim_naif_id.is_some() {
            if target != SceneBody::Earth
                || !matches!(wire.projection, ProjectionName::Globe)
                || wire.radius_percent.is_some()
            {
                return Err(invalid("camera.aim_naif_id requires globe projection, Earth/default target anchor, and field_of_view_deg instead of radius_percent"));
            }
            if wire.observer_body.is_none()
                && wire.observer_naif_id.is_none()
                && wire.observer_norad_id.is_none()
            {
                return Err(invalid(
                    "camera.aim_naif_id requires explicit observer_body or observer_naif_id",
                ));
            }
            if wire.aim_naif_id == wire.observer_naif_id {
                return Err(invalid(
                    "camera.aim_naif_id must differ from camera.observer_naif_id",
                ));
            }
        }
    }
    let origin = if let Some(id) = wire.observer_norad_id {
        Some(Observer::Norad(id))
    } else if let Some(id) = wire.observer_naif_id {
        Some(Observer::Naif(id))
    } else if let Some(observer) = wire.observer_opposite_body {
        let body = body_name(&observer, "camera.observer_opposite_body")?;
        if body == target {
            return Err(invalid(
                "camera.observer_opposite_body must differ from the target body",
            ));
        }
        Some(Observer::Opposite(body))
    } else if let Some(side) = wire.observer_orbital_plane {
        Some(Observer::OrbitalPlane {
            below: matches!(side, OrbitalPlaneSide::Below),
        })
    } else if let Some(observer) = wire.observer_body {
        if wire.latitude_deg.is_some() || wire.longitude_deg.is_some() {
            return Err(invalid(
                "choose either camera.observer_body or latitude/longitude",
            ));
        }
        Some(Observer::Body(body_name(
            &observer,
            "camera.observer_body",
        )?))
    } else {
        None
    };
    if wire.radius_percent.is_some() && wire.field_of_view_deg.is_some() {
        return Err(invalid(
            "choose either camera.radius_percent or camera.field_of_view_deg",
        ));
    }
    let defaults = SceneCamera::default();
    let projection = wire.projection.typed();
    let latitude = scalar(wire.latitude_deg, "camera.latitude_deg", |v| {
        (-90.0..=90.0).contains(&v)
    })?
    .map_or(defaults.coordinates.latitude, f64::to_radians);
    let longitude = scalar(wire.longitude_deg, "camera.longitude_deg", |v| {
        (-360.0..=360.0).contains(&v)
    })?
    .map_or(defaults.coordinates.longitude, |v| (v % 360.0).to_radians());
    let roll = scalar(wire.roll_deg, "camera.roll_deg", |_| true)?
        .map_or(defaults.roll, |v| (v % 360.0).to_radians());
    let range = scalar(wire.range_body_radii, "camera.range_body_radii", |v| {
        v > 1.0
    })?;
    let fov = scalar(wire.field_of_view_deg, "camera.field_of_view_deg", |v| {
        v > 0.0 && v < 180.0
    })?
    .map(f64::to_radians);
    let radius = scalar(wire.radius_percent, "camera.radius_percent", |v| {
        (f64::MIN_POSITIVE..=1000.0).contains(&v)
    })?;
    // A validated track supplies an offset from its reference body, not a direct view from its center.
    if !has_track && !along_path && wire.aim_naif_id.is_none() && wire.aim_norad_id.is_none() {
        SceneCamera::validate_direct_observer(target, origin)?;
    }
    if radius.is_some() && !SceneCamera::can_set_radius(projection) {
        return Err(invalid("-radius is not supported for this projection"));
    }
    Ok(SceneCamera {
        body: target,
        origin,
        north: if (along_path || wire.aim_naif_id.is_some() || wire.aim_norad_id.is_some())
            && matches!(wire.north, AuthoredNorth::Body | AuthoredNorth::Orbit)
        {
            North::Terrestrial
        } else {
            wire.north.typed()
        },
        local_time,
        projection,
        coordinates: Geographic {
            latitude,
            longitude,
        },
        radius: radius.map_or(defaults.radius, |value| value / 100.0),
        radius_explicit: radius.is_some(),
        range,
        roll,
        fov: fov.or_else(|| {
            (along_path || wire.aim_naif_id.is_some() || wire.aim_norad_id.is_some())
                .then(|| 45_f64.to_radians())
        }),
        aim_target: wire
            .aim_naif_id
            .map(AimTarget::Naif)
            .or_else(|| wire.aim_norad_id.map(AimTarget::Norad))
            .or_else(|| along_path.then_some(AimTarget::AlongPath)),
    })
}

fn rgb([red, green, blue]: [u8; 3]) -> String {
    format!("0x{red:02X}{green:02X}{blue:02X}")
}

pub(super) fn bundle_path(root: &Path, value: &str, field: &str) -> io::Result<String> {
    if !crate::records::portable_relative_path(value) {
        return Err(invalid(format!(
            "{field} must be a portable relative file path (use / between components)"
        )));
    }
    let path = root.join(value);
    let path = path
        .to_str()
        .ok_or_else(|| invalid(format!("{field} resolves to a non-UTF-8 path")))?;
    // The shared legacy config lexer cannot represent quote/newline
    // delimiters within a quoted value, including in the containing folder.
    if path.chars().any(|ch| ch.is_control() || ch == '"') {
        return Err(invalid(format!(
            "{field} resolves to a path with a quote or control character"
        )));
    }
    Ok(path.to_owned())
}

fn compile_assets(
    root: &Path,
    target: SceneBody,
    maps: Textures,
    layers: Layers,
    palette: Option<String>,
) -> io::Result<(SceneAssets, Option<String>)> {
    // Limit the total resolved path footprint as well as the JSON document.
    let mut resolved_bytes = 0usize;
    let mut asset_path = |value: &str, field| {
        let path = bundle_path(root, value, field)?;
        resolved_bytes = resolved_bytes.saturating_add(path.len());
        if resolved_bytes > DOCUMENT_LIMIT {
            return Err(invalid("resolved scene configuration exceeds 1 MiB"));
        }
        Ok(path)
    };
    let palette = palette
        .as_deref()
        .map(|p| asset_path(p, "palette").map(PathBuf::from))
        .transpose()?;
    if maps.bounds_fallback_rgb.is_some() && maps.bounds_deg.is_none() {
        return Err(invalid("maps.bounds_fallback_rgb requires maps.bounds_deg"));
    }
    if maps.bounds_deg.is_some() && maps.day.is_none() {
        return Err(invalid("maps.bounds_deg requires maps.day"));
    }
    if maps.cloud_ssec == Some(true) && (maps.day.is_none() || maps.cloud.is_none()) {
        return Err(invalid("maps.cloud_ssec requires maps.day and maps.cloud"));
    }
    let fallback = maps.bounds_fallback_rgb.unwrap_or([255; 3]);
    if maps.bounds_deg.is_some_and(|bounds| {
        crate::raster::MapBounds::from_degrees(bounds, target.flip(), fallback).is_none()
    }) {
        return Err(invalid("maps.bounds_deg must be [north, west, south, east] in degrees, with north > south, latitudes within +/-90, and a nonzero longitude span no larger than 360"));
    }
    let (day, fallback_color) = match (maps.day, maps.solid_rgb) {
        (Some(day), None) => (Some(PathBuf::from(asset_path(&day, "maps.day")?)), fallback),
        (None, Some(color)) => {
            if maps.night.is_some()
                || maps.cloud.is_some()
                || maps.bump.is_some()
                || maps.specular.is_some()
            {
                return Err(invalid("secondary maps require a day map"));
            }
            (None, color)
        }
        _ => return Err(invalid("choose one of maps.day or maps.solid_rgb")),
    };
    let mut optional = |path: Option<String>, field| {
        path.as_deref()
            .map(|p| asset_path(p, field).map(PathBuf::from))
            .transpose()
    };
    let surface = SurfaceAssets {
        day,
        night: optional(maps.night, "maps.night")?,
        cloud: optional(maps.cloud, "maps.cloud")?,
        bump: optional(maps.bump, "maps.bump")?,
        specular: optional(maps.specular, "maps.specular")?,
        fallback_color,
        bounds_deg: maps.bounds_deg,
        cloud_ssec: maps.cloud_ssec.unwrap_or(false),
    };

    if target != SceneBody::Earth && !layers.satellites.is_empty() {
        return Err(invalid("layers.satellites requires an Earth scene"));
    }
    let mut list = |paths: Vec<String>, field| {
        paths
            .iter()
            .map(|p| asset_path(p, field).map(PathBuf::from))
            .collect::<io::Result<Vec<_>>>()
    };
    let overlay_sources = LayerAssets {
        markers: list(layers.markers, "layers.markers")?,
        optional_markers: list(layers.optional_markers, "layers.optional_markers")?,
        arcs: list(layers.arcs, "layers.arcs")?,
        satellites: list(layers.satellites, "layers.satellites")?,
    };
    let stars = layers
        .stars
        .as_deref()
        .map(|p| asset_path(p, "layers.stars"))
        .transpose()?;
    let grid = layers
        .grid
        .map(|spec| {
            let grid = Grid {
                major: spec.major,
                minor: spec.minor,
                color: spec.color,
            };
            if grid.steps().is_none() {
                return Err(invalid("layers.grid.major must be from 0 through 90"));
            }
            Ok(grid)
        })
        .transpose()?;
    Ok((
        SceneAssets {
            camera_catalog: None,
            typed_inputs: Vec::new(),
            grid,
            system: None,
            atmospheres: Default::default(),
            palette,
            surface,
            layers: overlay_sources,
        },
        stars,
    ))
}

fn compile_sky_arcs(
    root: &Path,
    projection: Projection,
    paths: &[String],
    assets: &SceneAssets,
    style: ArcStyle,
) -> io::Result<(Arc<[arcs::Arc]>, Vec<super::typed_input::TypedInput>)> {
    if paths.is_empty() {
        return Ok((Arc::default(), Vec::new()));
    }
    if projection != Projection::Globe || paths.len() > 16 {
        return Err(invalid(
            "layers.sky_arcs requires a globe and at most 16 files",
        ));
    }
    let palette = load_scene_palette(&[root.to_owned()], Some(assets))?;
    // Windows canonical paths have a verbatim prefix. Anchor comparisons to
    // the canonical directory and append each portable component natively.
    let root = root.canonicalize()?;
    let mut remaining = 512 * 1024_u64;
    let mut strokes = Vec::new();
    let mut inputs = Vec::new();
    for value in paths {
        bundle_path(&root, value, "layers.sky_arcs")?;
        let mut path = root.clone();
        path.extend(value.split('/'));
        let located = |error| crate::records::locate_record_error(error, &path, "layers.sky_arcs");
        let mut input =
            super::typed_input::TypedInput::select_optional(&root, value, "layers.sky_arcs")
                .map_err(located)?;
        if !input.selection.present {
            eprintln!(
                "Warning: layers.sky_arcs {}: missing file; layer skipped",
                path.display()
            );
            inputs.push(input);
            continue;
        }
        let bytes = input.read_bytes(remaining).map_err(located)?;
        remaining -= bytes.len() as u64;
        strokes.extend(arcs::read_authored_sky_arcs(&bytes, style, &palette).map_err(located)?);
        input.remember_prepared(&bytes);
        inputs.push(input);
    }
    Ok((strokes.into(), inputs))
}

pub(super) fn sample_authored_track(
    track: &crate::origin_path::OriginFile,
    time: SceneTime,
    policy: TrackPolicy,
) -> io::Result<TrackSample> {
    let first = track
        .rows
        .first()
        .ok_or_else(|| invalid("observer track has no position"))?;
    let last = track
        .rows
        .last()
        .ok_or_else(|| invalid("observer track has no position"))?;
    let within = (first.time.julian_day()..=last.time.julian_day()).contains(&time.julian_day());
    if policy.mode != TrackMode::Latest && !policy.clamp && !within {
        return Err(invalid("scene time is outside the authored observer track"));
    }
    let (position, observer_epoch) = match policy.mode {
        TrackMode::Interpolated => (track.interpolate(time, Rounding::Shipping), time),
        TrackMode::Step => {
            let index = track
                .rows
                .partition_point(|row| row.time.julian_day() <= time.julian_day());
            let row = &track.rows[index.saturating_sub(1)];
            // Step uses the selected row's observer epoch; the requested frame
            // instant remains the map epoch, like the legacy stepped sequence.
            let position = row.position.map(|mut position| {
                // In the independent legacy stepped frame, a missing or
                // zero local-time column leaves the initial longitude active.
                // Never carry an earlier mutable row's local hour forward.
                position.hour = position.hour.filter(|hour| *hour > 0.0);
                position
            });
            (position, row.time)
        }
        TrackMode::Latest => (last.position, time),
    };
    Ok(TrackSample {
        position: position
            .ok_or_else(|| invalid("observer track has no position at the scene time"))?,
        observer_epoch,
        map_epoch: (policy.mode == TrackMode::Step).then_some(time),
    })
}

fn compile(mut wire: WireScene, path: PathBuf) -> io::Result<SceneDocument> {
    // Resolve the project boundary once, independently of the document's
    // diagnostic spelling (e.g. macOS /var versus /private/var). Assets
    // remain logical paths under that real root so internal links are tracked.
    let root = path
        .parent()
        .ok_or_else(|| invalid("scene document must name a file"))?
        .canonicalize()?;
    let root = root.as_path();
    let clock = match wire.clock {
        Some(clock) => {
            let instant = parse_utc(&clock.utc)?;
            AuthoredClock::Fixed {
                instant,
                seed: clock.seed.unwrap_or(instant.unix_seconds() as u32),
            }
        }
        None => AuthoredClock::Live {
            loaded_at: SceneTime::now().map_err(io::Error::other)?,
        },
    };
    let geographic_camera = wire.camera.observer_track.is_none()
        && wire.camera.observer_body.is_none()
        && wire.camera.observer_opposite_body.is_none()
        && wire.camera.observer_orbital_plane.is_none()
        && wire.camera.observer_norad_id.is_none()
        && wire.camera.aim_norad_id.is_none()
        && wire.camera.observer_naif_id.is_none()
        && wire.camera.aim_naif_id.is_none()
        && wire.camera.local_solar_time_hours.is_none()
        && wire.camera.separation_body.is_none();
    let camera_keys = wire.replay.unwrap_or_default().compile(geographic_camera)?;
    let track_policy = TrackPolicy {
        mode: wire.camera.observer_track_mode.unwrap_or_default(),
        clamp: wire.camera.observer_track_clamp.unwrap_or(false),
    };
    if wire.camera.observer_track.is_none()
        && (wire.camera.observer_track_mode.is_some() || wire.camera.observer_track_clamp.is_some())
    {
        return Err(invalid("camera.observer_track_mode and camera.observer_track_clamp require camera.observer_track"));
    }
    if track_policy.mode == TrackMode::Latest && wire.camera.observer_track_clamp.is_some() {
        return Err(invalid(
            "camera.observer_track_clamp does not apply to latest mode",
        ));
    }
    if track_policy.mode == TrackMode::Step && wire.camera.light_time {
        return Err(invalid(
            "camera.observer_track_mode=step does not support light_time",
        ));
    }
    let mut track_capture = None;
    let track = if let Some(track) = &wire.camera.observer_track {
        if !matches!(wire.camera.projection, ProjectionName::Globe)
            || wire.camera.latitude_deg.is_some()
            || wire.camera.longitude_deg.is_some()
            || wire.camera.range_body_radii.is_some()
            || wire.camera.local_solar_time_hours.is_some()
        {
            return Err(invalid(
                "camera.observer_track needs globe projection and supplies latitude, longitude and range",
            ));
        }
        let path = PathBuf::from(bundle_path(root, track, "camera.observer_track")?);
        let certified_root = root.canonicalize()?;
        let selection = xplanet_receipt_fs::select_contained(&certified_root, &path, false, true)
            .map_err(|error| invalid(format!("camera.observer_track: {error}")))?;
        let mut file = xplanet_receipt_fs::open(&selection.resolved)?;
        let identity = xplanet_receipt_fs::identity(&file)?;
        let mut bytes = Vec::new();
        (&mut file)
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(invalid("camera.observer_track exceeds 4 MiB"));
        }
        if xplanet_receipt_fs::select_contained(&certified_root, &path, false, true)? != selection
            || identity != xplanet_receipt_fs::identity(&file)?
            || identity
                != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(&selection.resolved)?)?
        {
            return Err(invalid("camera.observer_track changed while reading"));
        }
        let track = crate::origin_path::OriginFile::read_input(
            &bytes[..],
            match track_policy.mode {
                TrackMode::Interpolated | TrackMode::Step => {
                    crate::origin_path::OriginMode::Interpolated
                }
                TrackMode::Latest => crate::origin_path::OriginMode::Dynamic,
            },
        )?;
        use sha2::{Digest, Sha256};
        track_capture = Some(TrackCapture {
            selection,
            size: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        });
        let minimum = if track_policy.mode == TrackMode::Interpolated {
            2
        } else {
            1
        };
        if track.rows.len() < minimum || !track.problems.is_empty() {
            return Err(invalid(match track_policy.mode {
                TrackMode::Interpolated => {
                    "camera.observer_track needs at least two valid, ascending positions"
                }
                TrackMode::Step => "camera.observer_track step needs valid, ascending positions",
                TrackMode::Latest => {
                    "camera.observer_track latest needs at least one complete valid position"
                }
            }));
        }
        // Validate an authored fixed clock here. For clockless documents, the
        // caller's requested time may differ from the wall clock used at load.
        if let AuthoredClock::Fixed { instant, .. } = clock {
            sample_authored_track(&track, instant, track_policy)?;
        }
        Some((path, Arc::new(track)))
    } else {
        None
    };
    let projection = wire.camera.projection.typed();
    let center = wire
        .camera
        .center_px
        .map(|[x, y]| {
            if !matches!(
                projection,
                Projection::Globe | Projection::Orthographic | Projection::Extended(_)
            ) || projection == Projection::Extended(MapStyle::Peters)
            {
                return Err(invalid(
                    "camera.center_px is not supported by this projection",
                ));
            }
            if !(-32768..=32768).contains(&x) || !(-32768..=32768).contains(&y) {
                return Err(invalid(
                    "camera.center_px must contain integer coordinates within ±32768",
                ));
            }
            Ok(PlacementOffset {
                x,
                y,
                right: false,
                bottom: false,
            })
        })
        .transpose()?;
    let projection_parameter = scalar(
        wire.camera.projection_latitude_deg,
        "camera.projection_latitude_deg",
        |v| v.abs() < 90.0,
    )?
    .map(|latitude| {
        if !matches!(
            projection,
            Projection::Mercator | Projection::Extended(MapStyle::Gnomonic | MapStyle::Bonne)
        ) {
            return Err(invalid(
                "camera.projection_latitude_deg requires Mercator, Gnomonic, or Bonne projection",
            ));
        }
        if latitude == 0.0 && projection != Projection::Extended(MapStyle::Bonne) {
            return Err(invalid(
                "camera.projection_latitude_deg may be zero only for Bonne",
            ));
        }
        Ok(latitude.to_radians())
    })
    .transpose()?;
    let light_time = wire.camera.light_time;
    let camera_catalog = wire
        .camera
        .norad_catalog
        .as_deref()
        .map(|value| super::typed_input::TypedInput::select(root, value, "camera.norad_catalog"))
        .transpose()?;
    let path_reference = match (
        wire.camera.path_relative_to.as_deref(),
        wire.camera.path_relative_naif_id,
        wire.camera.path_relative_norad_id,
    ) {
        (None, None, None) => None,
        (Some(body), None, None) => Some(PathBody::Named(body_name(body, "camera.path_relative_to")?)),
        (None, Some(id), None) => Some(PathBody::Naif(id)),
        (None, None, Some(id)) => Some(PathBody::Norad(id)),
        _ => return Err(invalid("choose exactly one camera.path_relative_to, path_relative_naif_id, or path_relative_norad_id")),
    };
    let path_used = matches!(wire.camera.north, AuthoredNorth::Path)
        || wire.camera.aim_along_path.unwrap_or(false);
    if path_used != path_reference.is_some() {
        return Err(invalid("camera.path_relative_to or a typed path reference is required exactly when path north or along-path aim is selected"));
    }
    if path_used
        && ((wire.camera.observer_body.is_none()
            && wire.camera.observer_norad_id.is_none()
            && wire.camera.observer_naif_id.is_none())
            || wire.camera.observer_track.is_some()
            || wire.camera.aim_norad_id.is_some()
            || wire.camera.aim_naif_id.is_some()
            || wire.camera.separation_body.is_some()
            || wire.camera.separation_deg.is_some())
    {
        return Err(invalid("camera.path_relative_to or a typed path reference requires an explicit observer without a track, competing aim, or angular separation"));
    }
    if let Some(reference) = path_reference {
        let named = wire
            .camera
            .observer_body
            .as_deref()
            .map(|body| body_name(body, "camera.observer_body"))
            .transpose()?;
        let same = match reference {
            PathBody::Named(body) => {
                named == Some(body) || wire.camera.observer_naif_id == Some(body.naif_id())
            }
            PathBody::Naif(id) => {
                named.is_some_and(|body| body.naif_id() == id)
                    || wire.camera.observer_naif_id == Some(id)
            }
            PathBody::Norad(id) => wire.camera.observer_norad_id == Some(id),
        };
        if same {
            return Err(invalid("camera.path_relative_to or typed path reference must differ from the explicit observer"));
        }
    }
    let separation = match (
        wire.camera.separation_body.as_deref(),
        wire.camera.separation_deg,
    ) {
        (None, None) => None,
        (Some(body), Some(angle)) => {
            if !(-180.0..=180.0).contains(&angle)
                || wire.camera.aim_naif_id.is_some()
                || wire.camera.aim_norad_id.is_some()
                || wire.camera.observer_naif_id.is_some()
                || wire.camera.observer_norad_id.is_some()
                || wire.camera.observer_track.is_some()
                || wire.camera.aim_along_path.unwrap_or(false)
            {
                return Err(invalid("camera.separation_deg must be finite within ±180 and excludes indirect or numeric cameras and tracks"));
            }
            Some((
                body_name(body, "camera.separation_body")?,
                angle.to_radians(),
            ))
        }
        _ => {
            return Err(invalid(
                "camera.separation_body and camera.separation_deg must be supplied together",
            ))
        }
    };
    if matches!(wire.camera.north, AuthoredNorth::Separation) && separation.is_none() {
        return Err(invalid(
            "separation north requires camera.separation_body and camera.separation_deg",
        ));
    }
    let grs_longitude = scalar(
        wire.camera.grs_longitude_deg,
        "camera.grs_longitude_deg",
        |v| (-360.0..=360.0).contains(&v),
    )?
    .map(|v| v % 360.0);
    let camera = compile_camera(wire.camera, track.is_some())?;
    if separation.is_some_and(|(body, _)| body == camera.body) {
        return Err(invalid(
            "camera.separation_body must differ from camera.body",
        ));
    }
    let naif_camera = matches!(camera.origin, Some(Observer::Naif(_)))
        || matches!(camera.aim_target, Some(AimTarget::Naif(_)))
        || matches!(path_reference, Some(PathBody::Naif(_)));
    if naif_camera && wire.spice.is_none() {
        return Err(invalid("NAIF camera requires explicit [spice] kernels"));
    }
    let mut system = wire
        .system
        .map(|spec| compile_system(root, spec))
        .transpose()?;
    let mut target_style = system
        .as_ref()
        .and_then(|spec| {
            spec.bodies
                .iter()
                .find(|(body, _)| *body == camera.body)
                .map(|(_, style)| style.clone())
        })
        .unwrap_or_default();
    // Top-level maps/lighting remain the target shorthand. Nested target
    // fields are the same scope, not a second implicit override layer.
    let target_has_maps = target_style.authored_maps;
    let target_explicit_ssec = target_style.cloud_ssec;
    if wire.maps.as_ref().is_some_and(|maps| !maps.quality_only()) && target_has_maps {
        return Err(invalid(
            "use maps or system.bodies.<target>.maps, not both (maps.quality is scene-wide)",
        ));
    }
    if let Some(lighting) = wire.lighting {
        if target_style.authored_lighting {
            return Err(invalid(
                "use lighting or system.bodies.<target>.lighting, not both",
            ));
        }
        lighting.compile(root, "target", &mut target_style)?;
    }
    let default = system
        .as_ref()
        .map(|spec| spec.default_orbit.clone())
        .unwrap_or_default();
    target_style.inherit_appearance(&default);
    if let Some(spec) = &mut system {
        spec.bodies.retain(|(body, _)| *body != camera.body);
        spec.bodies.push((camera.body, target_style.clone()));
        for (body, style) in &spec.bodies {
            let mut effective = style.clone();
            effective.inherit_appearance(&default);
            if *body != camera.body && style.cloud_ssec == Some(true) && effective.cloud.is_none() {
                return Err(invalid(format!(
                    "system.bodies.{}.maps.cloud_ssec requires a cloud map",
                    body.name().to_ascii_lowercase()
                )));
            }
            if effective.bounds_fallback_rgb.is_some() && effective.bounds.is_none() {
                return Err(invalid(format!(
                    "system.bodies.{}.maps.bounds_fallback_rgb requires effective bounds_deg",
                    body.name().to_ascii_lowercase()
                )));
            }
        }
    }
    if target_style.atmosphere.tables.is_some()
        || target_style.atmosphere.scale.is_some()
        || target_style.atmosphere.limb_scale.is_some()
        || target_style.atmosphere.emission_weight.is_some()
    {
        let spec = system.get_or_insert_with(Default::default);
        spec.bodies.retain(|(body, _)| *body != camera.body);
        spec.bodies.push((camera.body, target_style.clone()));
    }
    let mut atmospheres = std::collections::BTreeMap::new();
    const BUDGET: u64 = 256 * 1024 * 1024;
    let (mut encoded, mut decoded) = (0u64, 0u64);
    for body in SceneBody::all() {
        let mut style = if body == camera.body {
            target_style.clone()
        } else {
            system
                .as_ref()
                .and_then(|spec| {
                    spec.bodies
                        .iter()
                        .find(|(b, _)| *b == body)
                        .map(|(_, style)| style.clone())
                })
                .unwrap_or_default()
        };
        style.inherit_appearance(&default);
        let atmosphere = style.atmosphere.effective();
        if atmosphere.scale == 0.0 {
            continue;
        }
        let owner = format!(
            "system.bodies.{}.lighting.rayleigh",
            body.name().to_ascii_lowercase()
        );
        if camera.projection != Projection::Globe {
            return Err(invalid(format!("{owner} requires globe projection")));
        }
        if matches!(body, SceneBody::Jupiter | SceneBody::Saturn) {
            return Err(invalid(format!(
                "{owner} is unsupported on flattened bodies; use scale=0"
            )));
        }
        let path = atmosphere.tables.ok_or_else(|| {
            invalid(format!(
                "{owner} requires an effective recipe when scale is positive"
            ))
        })?;
        if atmospheres.contains_key(&path) {
            continue;
        }
        if atmospheres.len() >= 8 {
            return Err(invalid(
                "Rayleigh scene exceeds eight distinct active recipes",
            ));
        }
        let prepared =
            crate::rayleigh::Tables::load_authored(root, &path, BUDGET - encoded, BUDGET - decoded)
                .map_err(|error| invalid(format!("{owner}.recipe {}: {error}", path.display())))?;
        encoded += prepared.encoded_bytes;
        decoded += prepared.decoded_bytes;
        atmospheres.insert(path, prepared);
    }
    let mut lighting = LightingOverrides {
        twilight: target_style.twilight,
        night_shade: target_style.shade,
        ..LightingOverrides::default()
    };
    let maps = match wire.maps {
        Some(maps) if target_has_maps => Textures::nested_placeholder(maps.quality),
        Some(maps) => maps,
        None if target_has_maps => Textures::nested_placeholder(None),
        None => {
            return Err(invalid(
                "choose one of maps.day or maps.solid_rgb, or a target body maps table",
            ))
        }
    };
    lighting.cloud_threshold = maps.cloud_threshold.or(target_style.cloud_threshold);
    lighting.cloud_gamma = scalar(
        maps.cloud_gamma.or(target_style.cloud_gamma),
        "maps.cloud_gamma",
        |v| (f64::MIN_POSITIVE..=100.0).contains(&v),
    )?;
    lighting.bump_scale = scalar(
        maps.bump_scale.or(target_style.bump_scale),
        "maps.bump_scale",
        |v| (0.0..=100.0).contains(&v),
    )?;
    if maps.bump_shade.is_some_and(|value| value > 100) {
        return Err(invalid(
            "maps.bump_shade must be an integer from 0 through 100",
        ));
    }
    lighting.bump_shade = maps
        .bump_shade
        .map(|value| f64::from(value) / 100.0)
        .or(target_style.bump_shade);
    let dimensions = checked_dimensions(wire.output.width, wire.output.height)?;
    let star_frequency = scalar(
        wire.layers.star_frequency,
        "layers.star_frequency",
        |value| (0.0..=1.0).contains(&value),
    )?;
    let mut star_exposure = stars::Exposure::default();
    if let Some(value) = scalar(
        wire.layers.star_base_magnitude,
        "layers.star_base_magnitude",
        |_| true,
    )? {
        star_exposure.base_magnitude = value;
    }
    if let Some(value) = scalar(wire.layers.star_log_step, "layers.star_log_step", |_| true)? {
        star_exposure.log_step = value;
    }
    let sun_glare_ratio = scalar(wire.layers.sun_glare_ratio, "layers.sun_glare_ratio", |v| {
        v >= 0.0
    })?
    .unwrap_or(28.0);
    let sky_arc_paths = std::mem::take(&mut wire.layers.sky_arcs);
    if !wire.layers.sky_markers.is_empty() && camera.projection != Projection::Globe {
        return Err(invalid("layers.sky_markers requires a globe"));
    }
    let sky_markers = body_layer_paths(
        root,
        std::mem::take(&mut wire.layers.sky_markers),
        "layers.sky_markers",
    )?;
    let arc_spacing = scalar(wire.layers.arc_spacing_deg, "layers.arc_spacing_deg", |v| {
        (0.001..=360.0).contains(&v)
    })?
    .unwrap_or(0.1)
    .to_radians();
    let arc_thickness = wire.layers.arc_thickness.unwrap_or(1);
    if !(1..=128).contains(&arc_thickness) {
        return Err(invalid(
            "layers.arc_thickness must be an integer from 1 through 128",
        ));
    }

    let annotation_names = std::mem::take(&mut wire.layers.spice_annotations);
    if !annotation_names.is_empty() && wire.spice.is_none() {
        return Err(invalid(
            "layers.spice_annotations requires explicit [spice] kernels",
        ));
    }
    if light_time
        && !annotation_names.is_empty()
        && !matches!(
            camera.projection,
            Projection::Globe | Projection::Rectangular
        )
    {
        return Err(invalid("layers.spice_annotations with camera.light_time currently requires rectangular or globe projection"));
    }
    let spice_annotations = super::spice_layers::compile_paths(root, &annotation_names)?;
    let explicit_ssec = maps.cloud_ssec;
    let explicit_bounds_color = maps.bounds_fallback_rgb;
    let explicit_bounds = maps.bounds_deg;
    let explicit_solid = maps.solid_rgb;
    let map_quality = maps.quality.unwrap_or_default().typed();
    let (mut assets, stars) = compile_assets(root, camera.body, maps, wire.layers, wire.palette)?;
    if assets.grid.is_some() && target_style.has_grid_override() {
        return Err(invalid(
            "use layers.grid or system.bodies.<target>.layers.grid, not both",
        ));
    }
    if assets.grid.is_none() {
        assets.grid = target_style.effective_grid(&default);
    }

    if camera.body == SceneBody::Earth {
        if !default.satellites.is_empty()
            && default.satellites.len()
                + assets
                    .layers
                    .satellites
                    .len()
                    .max(target_style.satellites.len())
                > 32
        {
            return Err(invalid(
                "inherited and Earth-local satellite selectors allow at most 32 files in total",
            ));
        }
        if !assets.layers.satellites.is_empty() && !target_style.satellites.is_empty() {
            return Err(invalid(
                "use layers.satellites or system.bodies.earth.layers.satellites, not both",
            ));
        }
        if assets.layers.satellites.is_empty() {
            assets
                .layers
                .satellites
                .extend(target_style.satellites.iter().cloned());
        }
        assets
            .layers
            .satellites
            .splice(..0, default.satellites.iter().cloned());
    }

    // Target-specific top-level lists are the existing shorthand. Defaults
    // are always prepended, never silently replaced or appended twice.
    for (field, top, nested, inherited) in [
        (
            "markers",
            &mut assets.layers.markers,
            &target_style.marker_files,
            &default.marker_files,
        ),
        (
            "arcs",
            &mut assets.layers.arcs,
            &target_style.arc_files,
            &default.arc_files,
        ),
    ] {
        if !top.is_empty() && !nested.is_empty() {
            return Err(invalid(format!(
                "use layers.{field} or system.bodies.<target>.layers.{field}, not both"
            )));
        }
        if top.is_empty() {
            top.extend(nested.iter().cloned());
        }
        top.splice(..0, inherited.iter().cloned());
    }

    let surface = &mut assets.surface;
    if target_has_maps {
        surface.day = target_style.day.clone();
        surface.night = target_style.night.clone();
        surface.specular = target_style.specular.clone();
        surface.fallback_color = target_style
            .bounds_fallback_rgb
            .or(target_style.color)
            .or(default.color)
            .unwrap_or([255; 3]);
    }
    surface.bump = surface.bump.take().or(target_style.bump.clone());
    surface.cloud = surface.cloud.take().or(target_style.cloud.clone());
    surface.bounds_deg = surface.bounds_deg.or(target_style.bounds);
    if !target_has_maps && explicit_bounds_color.is_none() && surface.bounds_deg.is_some() {
        surface.fallback_color = target_style
            .bounds_fallback_rgb
            .or_else(|| {
                if explicit_bounds.is_none() {
                    explicit_solid.or(target_style.color).or(default.color)
                } else {
                    None
                }
            })
            .unwrap_or(surface.fallback_color);
    }
    surface.cloud_ssec = explicit_ssec.or(target_style.cloud_ssec).unwrap_or(false);
    if target_explicit_ssec == Some(true)
        && (surface.cloud.is_none() || target_style.no_default_map)
    {
        return Err(invalid(
            "target maps.cloud_ssec requires a day map when a cloud map is selected",
        ));
    }
    let (sky_arcs, mut typed_inputs) = compile_sky_arcs(
        root,
        camera.projection,
        &sky_arc_paths,
        &assets,
        ArcStyle {
            color: [128; 3],
            thickness: arc_thickness,
            spacing: arc_spacing,
        },
    )?;
    let missing_sky_arcs = typed_inputs
        .iter()
        .filter(|input| !input.selection.present)
        .map(|input| input.logical.clone())
        .collect();
    let jpl_input = wire
        .ephemeris
        .map(|spec| compile_jpl(root, spec))
        .transpose()?;
    let jpl = jpl_input.as_ref().map(|input| input.resolved().to_owned());
    typed_inputs.extend(jpl_input);
    let (spice_inputs, spice_ids) = wire
        .spice
        .map(|spec| compile_spice(root, spec, !spice_annotations.is_empty() || naif_camera))
        .transpose()?
        .unwrap_or_default();
    let spice = (
        spice_inputs
            .iter()
            .map(|input| input.resolved().to_owned())
            .collect(),
        spice_ids,
    );
    typed_inputs.extend(spice_inputs);
    assets.typed_inputs = typed_inputs;
    assets.system = system;
    assets.atmospheres = atmospheres;
    assets.camera_catalog = camera_catalog;
    let background = match (wire.output.background_rgb, wire.output.background_image) {
        (None, None) => None,
        (Some(color), None) => Some(rgb(color)),
        (None, Some(image)) => Some(bundle_path(root, &image, "output.background_image")?),
        _ => {
            return Err(invalid(
                "choose either output.background_rgb or output.background_image",
            ));
        }
    };
    let scene = AuthoredScene {
        root: root.to_owned(),
        camera,
        center,
        projection_parameter,
        path_relative_to: path_reference.unwrap_or(PathBody::Named(SceneBody::Sun)),
        separation,
        camera_keys,
        lighting,
        assets: Arc::new(assets),
        map_quality,
        dimensions,
        track,
        track_capture,
        track_policy,
        jpl,
        spice,
        spice_annotations,
        light_time,
        star_map: stars.map(PathBuf::from),
        arc_spacing,
        arc_thickness,
        sky_markers,
        sky_arcs,
        missing_sky_arcs,
        star_frequency,
        star_exposure,
        sun_glare_ratio,
        grs_longitude,
        status: wire
            .label
            .map(|label| label.compile(root))
            .transpose()?
            .unwrap_or_default(),
        background,
        transparent: wire.output.transparent,
    };
    Ok(SceneDocument { path, scene, clock })
}

pub(crate) fn write_png(
    mut out: impl Write,
    frame: SceneFrame,
    transparent: bool,
) -> io::Result<()> {
    match (frame, transparent) {
        (SceneFrame::Rgba(rgba), true) => write_rgba8(&mut out, &rgba)?,
        (SceneFrame::Rgb(rgb), true) => write_rgba8(&mut out, &promote(rgb)?)?,
        (SceneFrame::Rgba(rgba), false) => write_rgb8(&mut out, &flatten(rgba)?)?,
        (SceneFrame::Rgb(rgb), false) => write_rgb8(&mut out, &rgb)?,
    }
    out.flush()
}

enum FrameClock {
    Scene,
    Live,
    At(SceneTime),
}

/// Shared argument and scene resolution for a desktop snapshot and warm session.
/// The request reloads the authored file so edits are visible without a restart.
pub(super) struct AuthoredFrame<'a> {
    pub(super) canvas: Option<(u32, u32)>,
    path: &'a Path,
    root: Option<&'a Path>,
    clock: FrameClock,
}

impl<'a> AuthoredFrame<'a> {
    pub(super) fn parse(args: &'a [String]) -> io::Result<Self> {
        let [canvas, mode, path, rest @ ..] = args else {
            return Err(invalid("expected WIDTHxHEIGHT|scene --scene FILE"));
        };
        if mode != "--scene" {
            return Err(invalid("expected --scene FILE"));
        }
        let (root, tail) = match rest {
            [flag, root, tail @ ..] if flag == "--project-root" => (Some(Path::new(root)), tail),
            _ => (None, rest),
        };
        let clock = match tail {
            [] => FrameClock::Scene,
            [flag] if flag == "--live" => FrameClock::Live,
            [flag, at] if flag == "--at" => {
                FrameClock::At(SceneTime::parse_iso_utc(at).map_err(io::Error::other)?)
            }
            _ => {
                return Err(invalid(
                    "expected [--project-root ROOT] [--live | --at UTC]",
                ));
            }
        };
        Ok(Self {
            canvas: display_canvas(canvas)?,
            path: Path::new(path),
            root,
            clock,
        })
    }

    pub(super) fn request(&self) -> io::Result<SceneRequest> {
        let scene = match self.root {
            Some(root) => SceneDocument::load_in_project(self.path, root)?,
            None => SceneDocument::load(self.path)?,
        };
        let at = match self.clock {
            FrameClock::Scene if scene.has_fixed_clock() => scene.instant(),
            FrameClock::Scene => {
                return Err(invalid(
                    "scene has no fixed clock.utc; use --live or --at UTC",
                ));
            }
            FrameClock::Live => SceneTime::now().map_err(io::Error::other)?,
            FrameClock::At(at) => at,
        };
        display_request(
            &scene,
            self.canvas,
            at,
            !matches!(self.clock, FrameClock::Live),
        )
    }
}

fn display_canvas(canvas: &str) -> io::Result<Option<(u32, u32)>> {
    if canvas == "scene" {
        Ok(None)
    } else {
        dimensions(canvas).map(Some)
    }
}

fn display_request(
    scene: &SceneDocument,
    canvas: Option<(u32, u32)>,
    at: SceneTime,
    apply_replay_camera: bool,
) -> io::Result<SceneRequest> {
    let mut request = scene.frame_request(at, at, apply_replay_camera)?;
    if let Some(canvas) = canvas {
        request.options.dimensions = canvas;
    }
    request.options.transparent = false;
    Ok(request)
}

/// Produce one opaque display frame from an authored scene, without legacy flags.
#[doc(hidden)]
pub fn run_scene_frame_pipe(args: &[String], out: impl Write) -> io::Result<bool> {
    // Keep this out of AuthoredFrame::parse: warm and exported frames must
    // never inherit a display-specific typography policy.
    let (args, label_scale) = match args {
        [prefix @ .., flag, value] if flag == "--display-label-scale" => {
            (prefix, DisplayLabelScale::parse(value)?)
        }
        _ => (args, DisplayLabelScale::default()),
    };
    let mut request = AuthoredFrame::parse(args)?.request()?;
    request.options.display_label_scale = label_scale;
    write_display_png(
        out,
        request.render_once_with_inputs(&super::warm::MapInputs::display())?,
    )
}

pub(crate) fn pipe_authored_document(
    scene: &SceneDocument,
    canvas: &str,
    at: SceneTime,
    apply_replay_camera: bool,
    out: impl Write,
) -> io::Result<bool> {
    write_display_png(
        out,
        display_request(scene, display_canvas(canvas)?, at, apply_replay_camera)?.render_once()?,
    )
}

fn write_display_png(out: impl Write, frame: SceneFrame) -> io::Result<bool> {
    let rgb = match frame {
        SceneFrame::Rgb(rgb) => rgb,
        SceneFrame::Rgba(rgba) => flatten(rgba)?,
    };
    let mut out = BufWriter::new(out);
    crate::png_codec::write_pipe_rgb8(&mut out, &rgb)?;
    out.flush()?;
    Ok(true)
}

// The launcher chooses the month. The renderer only accepts a regular PNG
// under maps/SET/, and substitutes it for the managed alias in validation,
// without following or writing the active link.
fn monthly_earth_map(root: &Path, candidate: &str) -> io::Result<(PathBuf, PathBuf)> {
    let root = root.canonicalize()?;
    let mut pieces = candidate.split('/');
    if !matches!(
        (pieces.next(), pieces.next(), pieces.next(), pieces.next()),
        (Some("maps"), Some(_), Some(filename), None) if filename.ends_with(".png")
    ) {
        return Err(invalid(
            "the proposed monthly Earth map must be maps/SET/FILE.png",
        ));
    }
    let candidate = PathBuf::from(bundle_path(&root, candidate, "monthly Earth map")?);
    if candidate.canonicalize()? != candidate || !candidate.is_file() {
        return Err(invalid(
            "the proposed monthly Earth map must be a regular file without symlinks",
        ));
    }
    Ok((root.join("images/earth.png"), candidate))
}

/// Decode a launcher-managed proposed texture without reading its active alias.
#[doc(hidden)]
pub fn validate_monthly_earth_map(root: &Path, candidate: &str) -> io::Result<bool> {
    let (_, path) = monthly_earth_map(root, candidate)?;
    super::read_surface(&path, None).map_err(|error| {
        invalid(format!(
            "could not decode proposed monthly Earth map {candidate}: {error}"
        ))
    })?;
    Ok(true)
}

/// Render the installed package's stock scene without consulting the cwd or HOME for input.
#[doc(hidden)]
pub fn run_stock_scene() -> io::Result<bool> {
    let scene_path = super::assets::installed_share()?.join("default.scene.toml");
    let scene = SceneDocument::load(&scene_path).map_err(|error| {
        io::Error::new(error.kind(), format!(
            "cannot load installed default scene {}: {error}; repair the Xplanet 2 installation or pass --scene",
            scene_path.display()
        ))
    })?;
    let dest = Path::new("xplanet.png");
    crate::output_file::write_new_atomically(dest, |file| {
        let request = scene.request()?;
        for warning in request.option_warnings() {
            eprintln!("Warning: {warning}");
        }
        write_png(
            BufWriter::new(file),
            request.render_once()?,
            scene.transparent_output(),
        )
    })
    .map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(
                error.kind(),
                "xplanet.png already exists; use --scene and --output to choose a destination",
            )
        } else {
            error
        }
    })?;
    println!("Wrote xplanet.png");
    Ok(true)
}

/// Run the isolated declarative command form without changing legacy dispatch.
#[doc(hidden)]
pub fn run_scene_command(args: &[String], validate: bool) -> io::Result<bool> {
    let Some((path, rest)) = args.split_first() else {
        return Err(invalid("expected --scene SCENE.toml|SCENE.json"));
    };
    let path = Path::new(path);
    let (project, rest) = match rest {
        [flag, root, tail @ ..] if flag == "--project-root" => (Some(root), tail),
        _ => (None, rest),
    };
    let from_stdin = rest.first().is_some_and(|flag| flag == "--stdin");
    let rest = if from_stdin { &rest[1..] } else { rest };
    let load = || SceneDocument::load_command_input(path, project.map(Path::new), from_stdin);
    if validate {
        let require_fixed = rest
            .first()
            .is_some_and(|flag| flag == "--require-fixed-clock");
        let rest = if require_fixed { &rest[1..] } else { rest };
        let monthly_map = match rest {
            [] => None,
            [flag, candidate] if flag == "--monthly-earth-map" && !from_stdin => {
                let root = project
                    .ok_or_else(|| invalid("--monthly-earth-map requires --project-root"))?;
                Some(monthly_earth_map(Path::new(root), candidate)?)
            }
            _ => return Err(invalid("unexpected scene validation option")),
        };
        let mut diagnostics_path = path.to_owned();
        let request = load().and_then(|scene| {
            if require_fixed && !scene.has_fixed_clock() {
                return Err(invalid("a frozen desktop scene requires clock.utc"));
            }
            diagnostics_path.clone_from(&scene.path);
            scene.request()
        });
        return native_validation::inspect_document(
            request,
            &diagnostics_path,
            monthly_map
                .as_ref()
                .map(|(alias, candidate)| (alias.as_path(), candidate.as_path())),
            io::stdout().lock(),
        );
    }
    let (replay, rest) = match rest {
        [flag, utc, start, tail @ ..] if flag == "--replay-frame" => {
            let parse = |value| {
                let instant = SceneTime::parse_iso_utc(value).map_err(io::Error::other)?;
                if SceneTime::from_unix_seconds(instant.unix_seconds()) != Ok(instant) {
                    return Err(invalid("replay needs normalized UTC seconds in 1900–9999"));
                }
                Ok(instant)
            };
            let (instant, seed_time) = (parse(utc)?, parse(start)?);
            if instant.unix_seconds() < seed_time.unix_seconds() {
                return Err(invalid("replay frame precedes its timeline start"));
            }
            (Some((instant, seed_time)), tail)
        }
        _ => (None, rest),
    };
    let [flag, dest] = rest else {
        return Err(invalid(
            "usage: xplanet --scene SCENE.toml|SCENE.json [--project-root ROOT] [--stdin] --output FILE.png",
        ));
    };
    if flag != "--output" || (dest != "-" && output_format(Path::new(dest))? != OutputFormat::Png) {
        return Err(invalid("expected --output FILE.png or --output -"));
    }
    if replay.is_some() && dest != "-" {
        return Err(invalid("--replay-frame requires --output -"));
    }
    if project.is_some() && from_stdin && dest != "-" {
        return Err(invalid(
            "a project editor draft can render only to standard output",
        ));
    }
    let scene = load()?;
    if dest != "-" {
        let dest = std::path::absolute(dest)?;
        if dest == scene.path
            || std::fs::canonicalize(&dest).is_ok_and(|dest| {
                std::fs::canonicalize(&scene.path).is_ok_and(|source| dest == source)
            })
        {
            return Err(invalid("PNG output cannot replace its scene document"));
        }
        if scene.jpl_path().is_some_and(|jpl| {
            dest == jpl || std::fs::canonicalize(&dest).is_ok_and(|dest| dest == jpl)
        }) {
            return Err(invalid("PNG output cannot replace its JPL ephemeris"));
        }
    }
    let request = match replay {
        Some((instant, start)) => scene.request_at_with_seed_time(instant, start)?,
        None => scene.request()?,
    };
    for warning in request.option_warnings() {
        eprintln!("Warning: {warning}");
    }
    let frame = request.render_once()?;
    if dest == "-" {
        write_png(
            BufWriter::new(io::stdout().lock()),
            frame,
            scene.transparent_output(),
        )?;
    } else {
        crate::output_file::write_atomically(Path::new(dest), |file| {
            write_png(BufWriter::new(file), frame, scene.transparent_output())
        })?;
    }
    Ok(true)
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn clockless_still_and_live_plan_keep_base_camera() -> io::Result<()> {
        let scene = SceneDocument::from_toml(
            r#"
schema_version = 1
[camera]
latitude_deg = 20
longitude_deg = 40
[maps]
solid_rgb = [83, 133, 167]
[output]
width = 96
height = 64
[[replay.camera]]
utc = "2000-01-01T00:00:00Z"
latitude_deg = 10
longitude_deg = 30
"#,
            Path::new("cues.toml"),
        )?;
        let at = scene.instant();
        let base = Geographic {
            latitude: 20.0_f64.to_radians(),
            longitude: 40.0_f64.to_radians(),
        };
        assert_eq!(scene.request()?.options.scene.camera.coordinates, base);
        assert_eq!(
            display_request(&scene, Some((48, 32)), at, false)?
                .options
                .scene
                .camera
                .coordinates,
            base
        );
        assert_eq!(
            scene.request_at(at)?.options.scene.camera.coordinates,
            Geographic {
                latitude: 10.0_f64.to_radians(),
                longitude: 30.0_f64.to_radians(),
            },
        );
        Ok(())
    }

    #[test]
    fn an_exact_half_turn_goes_westward() {
        let keys = [
            CameraKeyframe {
                unix_seconds: 0,
                latitude_deg: 0.0,
                longitude_deg: 0.0,
            },
            CameraKeyframe {
                unix_seconds: 100,
                latitude_deg: 20.0,
                longitude_deg: 180.0,
            },
        ];
        assert_eq!(
            sample_replay_camera(&keys, SceneTime::from_unix_seconds(50).unwrap()),
            Some(Geographic {
                latitude: 10.0_f64.to_radians(),
                longitude: -90.0_f64.to_radians(),
            })
        );
    }
}
