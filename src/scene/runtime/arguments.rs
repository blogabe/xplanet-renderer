//! Legacy argument grammar and command options.

use super::*;
use crate::raster::MapQuality;

// Original long options, including retired desktop-only switches so
// a formerly ambiguous prefix does not silently become a different option.
const LEGACY_SWITCHES: &[&str] = &[
    "-arc_file",
    "-arc_spacing",
    "-arc_thickness",
    "-background",
    "-base_magnitude",
    "-body",
    "-center",
    "-color",
    "-config",
    "-create_scattering_tables",
    "-date",
    "-date_format",
    "-dynamic_origin",
    "-ephemeris_file",
    "-font",
    "-fontsize",
    "-fork",
    "-fov",
    "-help",
    "-geometry",
    "-glare",
    "-gmtlabel",
    "-grs_longitude",
    "-hibernate",
    "-idlewait",
    "-interpolate_origin_file",
    "-jdate",
    "-label",
    "-labelpos",
    "-label_altitude",
    "-label_body",
    "-label_string",
    "-latitude",
    "-light_time",
    "-localtime",
    "-log_magstep",
    "-longitude",
    "-make_cloud_maps",
    "-marker_file",
    "-markerbounds",
    "-north",
    "-num_times",
    "-origin",
    "-origin_file",
    "-output",
    "-output_map",
    "-output_start_index",
    "-pango",
    "-path_relative_to",
    "-post_command",
    "-prev_command",
    "-print_ephemeris",
    "-projection",
    "-proj_param",
    "-quality",
    "-radius",
    "-random",
    "-range",
    "-rotate",
    "-wallpaper_backend",
    "-save_desktop_file",
    "-searchdir",
    "-separation",
    "-spice_ephemeris",
    "-spice_file",
    "-starfreq",
    "-starmap",
    "-target",
    "-tt",
    "-timewarp",
    "-tmpdir",
    "-transparency",
    "-transpng",
    "-utclabel",
    "-validate",
    "-verbosity",
    "-version",
    "-vroot",
    "-wa",
    "-wait",
    "-window",
    "-window-id",
    "-window_title",
    "-XID",
    "-xscreensaver",
    "-XYZ_file",
];

pub(super) fn is_legacy_switch(key: &str) -> bool {
    LEGACY_SWITCHES.contains(&option_key(key))
}

pub(super) fn option_key(key: &str) -> &str {
    // New switches require a full spelling and cannot change the meaning
    // or ambiguity of any legacy option prefix.
    if key == "--map-quality" {
        return key;
    }
    let key = if key.starts_with("--") {
        &key[1..]
    } else {
        key
    };
    if LEGACY_SWITCHES.contains(&key) {
        return key;
    }
    if key.len() <= 1 || !key.starts_with('-') {
        return key;
    }
    let mut matching = LEGACY_SWITCHES
        .iter()
        .copied()
        .filter(|s| s.starts_with(key));
    match (matching.next(), matching.next()) {
        (Some(one), None) => one,
        _ => key,
    }
}

pub(super) fn projection_name(value: &str) -> &str {
    const PROJECTIONS: &[(&str, &str)] = &[
        ("an", "ancient"),
        ("az", "azimuthal"),
        ("b", "bonne"),
        ("e", "equal_area"),
        ("g", "gnomonic"),
        ("h", "hemisphere"),
        ("i", "icosagnomonic"),
        ("l", "lambert"),
        ("me", "mercator"),
        ("mo", "mollweide"),
        ("o", "orthographic"),
        ("pe", "peters"),
        ("po", "polyconic"),
        ("ra", "random"),
        ("re", "rectangular"),
        ("t", "tsc"),
    ];
    let lower = value.to_ascii_lowercase();
    PROJECTIONS
        .iter()
        .find_map(|(p, n)| lower.starts_with(p).then_some(*n))
        .unwrap_or(value)
}

pub(super) const NO_PANGO: &str =
    "Sorry, this binary was built without Pango support. The -pango option will be ignored.";

const HELP: &str = "Xplanet Rust renderer development compatibility build
File: xplanet -geometry WIDTHxHEIGHT -output NEW.png [scene options]
Pipe: xplanet --frame-pipe WIDTHxHEIGHT [scene options | --scene FILE [--project-root ROOT] [--live]]
Timeline: xplanet --timeline START_UTC END_UTC STEP_SECONDS --plan
          xplanet --timeline --help
Check: xplanet -validate [scene options]
Scene: xplanet --scene SCENE.toml|SCENE.json [--stdin] --output FILE.png
Scene check: xplanet --validate --scene SCENE.toml|SCENE.json [--stdin]
Import: xplanet --import-legacy CONFIG.conf [--write NEW.scene.toml|NEW.json] -- [scene options]
        Explicit SPICE import (CSPICE build): --spice-kernel FILE --spice-annotation FILE
Data: xplanet -print_ephemeris [-date DATE | -jdate JD] [-ephemeris_file FILE]
Scene options: -date YYYYMMDD[.HHMMSS] -config FILE [-searchdir DIR]
               [-projection NAME] [-latitude DEG]
               [-longitude DEG | -localtime HOURS] [-target BODY]
               [-origin BODY | noradID] [-range RADII] [-rotate DEG]
               [-radius PERCENT | -fov DEG] [-glare RATIO] [-quality N]
               [-proj_param LATITUDE] (Mercator, Gnomonic or Bonne)
               [-starfreq FRACTION] [-background COLOR_OR_FILE]
               [--map-quality legacy|linear] (default: legacy)
File: [-num_times COUNT] [-output_start_index INDEX] [-wait SECONDS] [-timewarp RATE]
Use a positive count to stop; zero continues until interrupted.
The pipe always renders one frame, and only accepts -timewarp 0.
Marker images support PNG and the enabled JPEG/TIFF codecs; labels use FreeType.
-transpng NEW.png includes the alpha channel.
Unsupported inputs are rejected.";

pub(super) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

// Integer milliscale keeps display-only geometry deterministic. Authored
// scenes, exports, and warm workers continue to use the identity scale.
#[derive(Clone, Copy)]
pub(super) struct DisplayLabelScale(u32);

impl Default for DisplayLabelScale {
    fn default() -> Self {
        Self(1000)
    }
}

impl DisplayLabelScale {
    pub(super) fn parse(value: &str) -> io::Result<Self> {
        let parsed = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
            value
                .parse::<u32>()
                .ok()
                .filter(|n| (125..=8000).contains(n))
        } else {
            None
        };
        parsed.map(Self).ok_or_else(|| {
            invalid("--display-label-scale must be an integer from 125 through 8000")
        })
    }

    pub(super) fn font(self, pixels: u32) -> u32 {
        if self.0 == 1000 {
            return pixels;
        }
        ((u64::from(pixels) * u64::from(self.0) + 500) / 1000).clamp(1, 256) as u32
    }

    pub(super) fn pixel_coordinate(self, pixels: f64) -> f64 {
        pixels * (f64::from(self.0) / 1000.0)
    }

    #[cfg(feature = "freetype-text")]
    pub(super) fn offset(self, pixels: i32) -> i64 {
        let magnitude = (i64::from(pixels).abs() * i64::from(self.0) + 500) / 1000;
        magnitude * i64::from(pixels.signum())
    }
}

#[cfg(all(test, feature = "freetype-text"))]
#[test]
fn display_label_milliscale_is_bounded_and_rounds_signed_offsets_symmetrically() {
    let actual = DisplayLabelScale::parse("1500").unwrap();
    assert_eq!(actual.font(12), 18);
    assert_eq!(actual.offset(3), 5);
    assert_eq!(actual.offset(-3), -5);
    assert_eq!(actual.offset(0), 0);
    assert_eq!(DisplayLabelScale::parse("125").unwrap().font(1), 1);
    assert_eq!(DisplayLabelScale::parse("8000").unwrap().font(256), 256);
    for bad in ["", "+1000", "0", "124", "8001", "1.5", "99999999999999"] {
        assert!(DisplayLabelScale::parse(bad).is_err());
    }
}

#[derive(Clone)]
pub(super) struct StatusOptions {
    pub(super) enabled: bool,
    pub(super) at: PlacementOffset,
    pub(super) utc: bool,
    pub(super) altitude: bool,
    pub(super) font: PathBuf,
    pub(super) explicit_font: bool,
    pub(super) size: u32,
    pub(super) accent_size: Option<u32>,
    pub(super) format: String,
    pub(super) color: String,
    pub(super) title: Option<String>,
    pub(super) body: Option<SceneBody>,
}

impl Default for StatusOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            at: PlacementOffset {
                x: -15,
                y: 15,
                right: true,
                bottom: false,
            },
            utc: false,
            altitude: false,
            font: PathBuf::from("FreeMonoBold.ttf"),
            explicit_font: false,
            size: 12,
            accent_size: None,
            format: "%a %b %e %T %Y %Z".into(),
            color: "Red".into(),
            title: None,
            body: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum PathBody {
    Named(SceneBody),
    Naif(i32),
    Norad(u32),
}

pub(super) fn norad_selector(value: &str) -> Option<u32> {
    value
        .get(..5)
        .filter(|head| head.eq_ignore_ascii_case("norad"))?;
    crate::orbit_elements::selector_id(value.get(5..)?)
}

impl PathBody {
    pub(super) fn parse(value: &str) -> Option<Self> {
        naif_selector(value)
            .map(Self::Naif)
            .or_else(|| norad_selector(value).map(Self::Norad))
            .or_else(|| scene_body(value).map(Self::Named))
    }
    pub(super) fn observer(value: Option<Observer>) -> io::Result<Self> {
        match value {
            Some(Observer::Body(body) | Observer::Opposite(body)) => Ok(Self::Named(body)),
            Some(Observer::Naif(id)) => Ok(Self::Naif(id)),
            Some(Observer::Norad(id)) => Ok(Self::Norad(id)),
            None => Ok(Self::Named(SceneBody::Sun)),
            _ => Err(invalid("an orbital-plane origin is not a path reference")),
        }
    }
}

pub(super) fn naif_selector(value: &str) -> Option<i32> {
    value.get(..4).filter(|p| p.eq_ignore_ascii_case("naif"))?;
    value.get(4..)?.parse().ok()
}

pub(super) fn scene_body(name: &str) -> Option<SceneBody> {
    if let Some(body) = SceneBody::all().find(|body| body.name().eq_ignore_ascii_case(name)) {
        return Some(body);
    }
    // These are the unambiguous prefixes documented by the old body parser
    // (e.g. "mi" could be Mimas or Miranda, but "mim" is Mimas).
    const PREFIXES: &[(&str, &str)] = &[
        ("ar", "ariel"),
        ("ca", "callisto"),
        ("ch", "charon"),
        ("dei", "deimos"),
        ("di", "dione"),
        ("ea", "earth"),
        ("en", "enceladus"),
        ("eu", "europa"),
        ("g", "ganymede"),
        ("h", "hyperion"),
        ("ia", "iapetus"),
        ("io", "io"),
        ("j", "jupiter"),
        ("mar", "mars"),
        ("me", "mercury"),
        ("mim", "mimas"),
        ("mir", "miranda"),
        ("mo", "moon"),
        ("nep", "neptune"),
        ("ner", "nereid"),
        ("o", "oberon"),
        ("phob", "phobos"),
        ("phoe", "phoebe"),
        ("pl", "pluto"),
        ("rh", "rhea"),
        ("sa", "saturn"),
        ("su", "sun"),
        ("te", "tethys"),
        ("titani", "titania"),
        ("titan", "titan"),
        ("tr", "triton"),
        ("ur", "uranus"),
        ("um", "umbriel"),
        ("v", "venus"),
    ];
    let lower = name.to_ascii_lowercase();
    let target = PREFIXES
        .iter()
        .find_map(|(prefix, full)| lower.starts_with(prefix).then_some(full))?;
    SceneBody::all().find(|body| body.name().eq_ignore_ascii_case(target))
}

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Any,
    Major,
    System,
}

pub(super) fn choice(s: &str, allow_system: bool) -> Option<Choice> {
    let name = s.to_ascii_lowercase();
    if name.starts_with("ra") {
        Some(Choice::Any)
    } else if name.starts_with("maj") {
        Some(Choice::Major)
    } else if allow_system && name.starts_with("sy") {
        Some(Choice::System)
    } else {
        None
    }
}

pub(super) fn choice_body(
    mode: Choice,
    enabled: &[bool; 34],
    target: Option<SceneBody>,
    rng: &mut stars::LegacyRandom,
) -> io::Result<SceneBody> {
    // This order is the original body.h enum, not the display/catalogue order.
    let bodies: Vec<_> = RANDOM_BODY_NAMES
        .split_whitespace()
        .map(|name| scene_body(name).expect("catalogue entry"))
        .collect();
    let primary = |body| {
        let p = earth_geometry::BodyGeometry::system_primary(body);
        if p == body {
            SceneBody::Sun
        } else {
            p
        }
    };
    let eligible = |i: usize| {
        let body = bodies[i];
        enabled[i]
            && Some(body) != target
            && match mode {
                Choice::Any => true,
                Choice::Major => primary(body) == SceneBody::Sun,
                Choice::System => target.is_some_and(|t| {
                    body == primary(t) || primary(body) == t || primary(body) == primary(t)
                }),
            }
    };
    if !(0..bodies.len()).any(eligible) {
        return Err(invalid("no eligible body for the random camera selector"));
    }
    for _ in 0..16384 {
        let i = rng.word() as usize % bodies.len();
        if eligible(i) {
            return Ok(bodies[i]);
        }
    }
    Err(invalid("random camera selection exceeded its draw limit"))
}

pub(super) fn random_permissions(config: &str) -> ([bool; 34], [bool; 34]) {
    let mut defaults = [true; 2];
    let mut values = [[true; 2]; 34];
    let mut section = None;
    let mut copy_defaults = true;
    for line in config.lines() {
        if let Some(tokens) = crate::records::tokens(line) {
            for token in tokens {
                if let Some(name) = scene_header(token) {
                    if name.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("def")) {
                        section = None;
                        copy_defaults = true;
                    } else if let Some(i) = RANDOM_BODY_NAMES
                        .split_whitespace()
                        .position(|v| v.eq_ignore_ascii_case(name))
                    {
                        if copy_defaults {
                            values.fill(defaults);
                            copy_defaults = false;
                        }
                        section = Some(i);
                    }
                    continue;
                }
                if let Some((key, value)) = token.split_once('=') {
                    let i = match key.trim() {
                        "random_target" => 0,
                        "random_origin" => 1,
                        _ => continue,
                    };
                    let enabled = value.trim().starts_with(['t', 'T']);
                    if let Some(index) = section {
                        values[index][i] = enabled;
                    } else {
                        defaults[i] = enabled;
                    }
                }
            }
        }
    }
    if copy_defaults {
        values.fill(defaults);
    }
    (values.map(|v| v[0]), values.map(|v| v[1]))
}

const RANDOM_BODY_NAMES: &str = "sun mercury venus earth moon mars phobos deimos jupiter io europa ganymede callisto saturn mimas enceladus tethys dione rhea titan hyperion iapetus phoebe uranus miranda ariel umbriel titania oberon neptune triton nereid pluto charon";

pub(super) fn choose_projection(random: &mut stars::LegacyRandom) -> Projection {
    use MapStyle::*;
    use Projection::Extended as E;
    const ORDER: [Projection; 15] = [
        E(Ancient),
        E(Azimuthal),
        E(Bonne),
        E(EqualArea),
        E(Gnomonic),
        E(Hemisphere),
        E(Icosagnomonic),
        Projection::Lambert,
        Projection::Mercator,
        E(Mollweide),
        Projection::Orthographic,
        E(Peters),
        E(Polyconic),
        Projection::Rectangular,
        E(Tsc),
    ];
    let index = random.word() as usize % ORDER.len();
    ORDER.into_iter().nth(index).expect("catalogue index")
}

#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Command,
    Validate,
    Embed { date: SceneTime, seed: u32 },
}

#[derive(Clone)]
pub(super) struct Options {
    pub(super) scene: SceneModel,
    pub(super) configured: PathBuf,
    pub(super) pipe: bool,
    pub(super) dimensions: (u32, u32),
    pub(super) canvas: Option<((u32, u32), PlacementOffset)>,
    pub(super) background: Option<String>,
    pub(super) star_frequency: f64,
    pub(super) star_exposure: stars::Exposure,
    pub(super) arc_spacing: f64,
    pub(super) arc_thickness: u32,
    pub(super) terrestrial_clock: bool,
    pub(super) random: std::cell::RefCell<stars::LegacyRandom>,
    pub(super) random_observer: bool,
    pub(super) target_choice: Option<Choice>,
    pub(super) origin_choice: Option<(Choice, bool)>,
    pub(super) random_projection: bool,
    pub(super) config: PathBuf,
    pub(super) ephemeris: Option<PathBuf>,
    pub(super) spice_files: Vec<PathBuf>,
    pub(super) authored_spice: Vec<PathBuf>,
    pub(super) authored_spice_annotations: Vec<PathBuf>,
    pub(super) import_spice_annotations: Vec<PathBuf>,
    pub(super) spice_ids: Vec<i32>,
    pub(super) search: Vec<PathBuf>,
    pub(super) center: Option<PlacementOffset>,
    pub(super) dynamic_origin: Option<PathBuf>,
    pub(super) origin_file: Option<PathBuf>,
    pub(super) authored_track: Option<std::sync::Arc<crate::origin_path::OriginFile>>,
    pub(super) authored_track_policy: super::document::TrackPolicy,
    pub(super) interpolate_origin: bool,
    pub(super) origin_position: Option<crate::origin_path::OriginPosition>,
    pub(super) light_time: bool,
    // Legacy repeated frames retain the preceding camera position, unlike authored requests.
    pub(super) previous_norad_light_origin: [f64; 3],

    pub(super) previous_naif_light_origin: [f64; 3],
    pub(super) print_ephemeris: bool,
    pub(super) generate_scattering: Option<PathBuf>,
    pub(super) make_cloud_maps: bool,
    pub(super) tmpdir: Option<PathBuf>,
    pub(super) status: StatusOptions,
    pub(super) display_label_scale: DisplayLabelScale,
    pub(super) star_map: Option<PathBuf>,
    pub(super) global_markers: Vec<PathBuf>,
    pub(super) global_arcs: Vec<PathBuf>,
    pub(super) authored_sky_arcs: std::sync::Arc<[arcs::Arc]>,
    pub(super) output: Option<PathBuf>,
    pub(super) repetitions: i32,
    pub(super) start_index: i32,
    pub(super) prev_command: Option<String>,
    pub(super) post_command: Option<String>,
    pub(super) marker_bounds: Option<PathBuf>,
    pub(super) wait_seconds: u32,
    pub(super) timewarp: f64,
    pub(super) live_clock: bool,
    pub(super) image_quality: i32,
    pub(super) map_quality: MapQuality,
    pub(super) illuminated_map: Option<PathBuf>,
    pub(super) transparent: bool,
    pub(super) path_relative_to: PathBody,
    pub(super) separation: Option<(SceneBody, f64)>,
    pub(super) glare: f64,
    pub(super) grs_longitude: Option<f64>,
    pub(super) projection_parameter: Option<f64>,
}

pub(super) fn dimensions(value: &str) -> io::Result<(u32, u32)> {
    let parse = || {
        let (w, h) = value.split_once('x')?;
        if [w, h]
            .iter()
            .any(|s| !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        Some((w, h))
    };
    let (w, h) = parse().ok_or_else(invalid_dimensions)?;
    checked_dimensions(w, h)
}

pub(super) fn checked_dimensions(w: u32, h: u32) -> io::Result<(u32, u32)> {
    crate::geometry::valid_frame_dimensions(w, h)
        .then_some((w, h))
        .ok_or_else(invalid_dimensions)
}

fn invalid_dimensions() -> io::Error {
    invalid("expected WIDTHxHEIGHT within 32768 per side and the 33,177,600 pixel limit")
}

#[derive(Clone, Copy, Default)]
pub(super) struct PlacementOffset {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) right: bool,
    pub(super) bottom: bool,
}

pub(super) fn offset(value: &str) -> io::Result<PlacementOffset> {
    let bad = || invalid("expected two signed offsets within ±32768");
    if !value.starts_with(['+', '-']) {
        return Err(bad());
    }
    let split = value[1..].find(['+', '-']).map(|n| n + 1).ok_or_else(bad)?;
    let (x, y) = value.split_at(split);
    let parse = |s: &str| {
        s.parse::<i32>()
            .ok()
            .filter(|n| (-32768..=32768).contains(n))
            .ok_or_else(bad)
    };
    Ok(PlacementOffset {
        x: parse(x)?,
        y: parse(y)?,
        right: x.starts_with('-'),
        bottom: y.starts_with('-'),
    })
}

pub(super) fn geometry(value: &str) -> io::Result<((u32, u32), PlacementOffset)> {
    let value = value.strip_prefix('=').unwrap_or(value);
    if let Some(i) = value.find(['+', '-']) {
        Ok((dimensions(&value[..i])?, offset(&value[i..])?))
    } else {
        Ok((dimensions(value)?, PlacementOffset::default()))
    }
}

pub(super) fn number(
    key: &str,
    value: &str,
    range: std::ops::RangeInclusive<f64>,
) -> io::Result<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && range.contains(n))
        .ok_or_else(|| invalid(format!("invalid {key}: {value}")))
}

impl Options {
    pub(super) fn parse(args: &[String]) -> io::Result<Option<Self>> {
        Self::parse_for(args, Purpose::Command, |message| {
            eprintln!("Warning: {message}")
        })
    }

    pub(super) fn parse_for(
        args: &[String],
        purpose: Purpose,
        mut warn: impl FnMut(&str),
    ) -> io::Result<Option<Self>> {
        let validation = matches!(purpose, Purpose::Validate);
        let embedded_seed = match purpose {
            Purpose::Embed { seed, .. } => Some(seed),
            _ => None,
        };
        let pipe = args.first().is_some_and(|s| s == "--frame-pipe");
        if pipe && !matches!(purpose, Purpose::Command) {
            return Err(invalid(
                "--frame-pipe is a command mode, not a scene option",
            ));
        }
        let full = if pipe {
            Some(dimensions(
                args.get(1).ok_or_else(|| invalid("missing canvas"))?,
            )?)
        } else {
            None
        };
        let mut selected_geometry = None;
        let mut background = None;
        let (mut config, mut date, mut output) = (None, None, None);
        let mut search = Vec::new();
        let defaults = SceneCamera::default();
        let mut origin = defaults.origin;
        let mut center = None;
        let mut dynamic_origin = None;
        let mut origin_file = None;
        let mut interpolate_origin = false;
        let mut light_time = false;
        let mut print_ephemeris = false;
        let mut generate_scattering = None;
        let mut make_cloud_maps = false;
        let mut tmpdir = None;
        let (mut projection, mut latitude, mut longitude, mut radius) = (
            defaults.projection,
            defaults.coordinates.latitude,
            defaults.coordinates.longitude,
            defaults.radius,
        );
        let mut glare = 28.0;
        let mut radius_explicit = defaults.radius_explicit;
        let mut path_relative_to = PathBody::Named(SceneBody::Sun);
        let mut separation = None;
        let mut grs_longitude = None;
        let mut range = defaults.range;
        let mut roll = defaults.roll;
        let mut fov = defaults.fov;
        let mut local_time = defaults.local_time;
        let mut image_quality = 80;
        let mut map_quality = MapQuality::Legacy;
        let mut north = defaults.north;
        let mut illuminated_map = None;
        let mut ephemeris = None;
        let mut spice_files = Vec::new();
        let mut spice_ids = Vec::new();
        let mut repetitions = 0i32;
        let mut start_index = 0i32;
        let mut prev_command = None;
        let mut post_command = None;
        let mut marker_bounds = None;
        let mut wait_seconds = 300u32;
        let mut timewarp = None;
        let mut body = defaults.body;
        let mut aim_target = defaults.aim_target;
        let mut status = StatusOptions::default();
        let mut transparent = false;
        let mut star_frequency = 0.001;
        let mut star_exposure = stars::Exposure::default();
        let mut arc_spacing = 0.1_f64.to_radians();
        let mut arc_thickness = 1;
        let mut terrestrial_clock = false;
        let random_seed = match embedded_seed {
            Some(seed) => seed,
            None => SceneTime::now().map_err(io::Error::other)?.unix_seconds() as u32,
        };
        let mut random = stars::LegacyRandom::new(random_seed);
        let mut random_observer = false;
        let mut target_choice = None;
        let mut origin_choice = None;
        let mut random_projection = false;
        let mut star_map = None;
        let mut global_markers = Vec::new();
        let mut global_arcs = Vec::new();
        let mut projection_parameter = None;
        let mut seen = std::collections::HashSet::new();
        let mut args = args[if pipe { 2 } else { 0 }..].iter();
        while let Some(argument) = args.next() {
            let (key, attached) = if let Some((k, v)) = argument.split_once('=') {
                (k, Some(v))
            } else {
                (argument.as_str(), None)
            };
            let key = option_key(key);
            if matches!(key, "-fork" | "-hibernate" | "-idlewait") {
                return Err(invalid(format!("unsupported argument: {argument}")));
            }
            let invalid_option = || {
                invalid(format!(
                    "Invalid option or missing argument: {argument}. See -help."
                ))
            };
            if validation && key == "-validate" && attached.is_none() {
                return Err(invalid("-validate must appear before the scene options."));
            }
            if embedded_seed.is_some()
                && matches!(
                    key,
                    "-output"
                        | "-transpng"
                        | "-output_map"
                        | "-markerbounds"
                        | "-prev_command"
                        | "-post_command"
                        | "-num_times"
                        | "-output_start_index"
                        | "-wait"
                        | "-wa"
                        | "-timewarp"
                        | "-make_cloud_maps"
                        | "-tmpdir"
                        | "-create_scattering_tables"
                        | "-print_ephemeris"
                        | "-origin_file"
                        | "-interpolate_origin_file"
                        | "-help"
                        | "-version"
                        | "-validate"
                )
            {
                return Err(invalid(format!("{key} is not an in-memory scene option")));
            }
            // The file renderer accepts repeated arguments in command-line
            // order, as 1.6.2 does. Keep the frame protocol's stricter input
            // rules separate from the standalone CLI.
            if pipe
                && !matches!(
                    key,
                    "-marker_file"
                        | "-arc_file"
                        | "-searchdir"
                        | "-spice_file"
                        | "-spice_ephemeris"
                )
                && !seen.insert(key)
            {
                return Err(invalid(format!("repeated option {key}")));
            }
            if pipe
                && matches!(
                    key,
                    "-output"
                        | "-transpng"
                        | "-num_times"
                        | "-output_start_index"
                        | "-origin_file"
                        | "-interpolate_origin_file"
                        | "-prev_command"
                        | "-post_command"
                        | "-make_cloud_maps"
                )
            {
                return Err(invalid(format!(
                    "{key} is not supported in this frame-pipe preview"
                )));
            }
            if matches!(key, "-help" | "-version") {
                if validation {
                    return Err(if attached.is_some() {
                        invalid_option()
                    } else {
                        invalid(format!("{key} cannot be combined with -validate."))
                    });
                }
                if attached.is_some() || pipe {
                    return Err(invalid(format!(
                        "{key} is not available with this invocation"
                    )));
                }
                if key == "-help" {
                    println!("{HELP}");
                } else {
                    super::command::print_version();
                }
                return Ok(None);
            }
            if matches!(
                key,
                "-label" | "-gmtlabel" | "-utclabel" | "-label_altitude"
            ) {
                if attached.is_some() {
                    return Err(if validation {
                        invalid_option()
                    } else {
                        invalid(format!("unexpected value for {key}"))
                    });
                }
                status.enabled = true;
                status.utc |= matches!(key, "-gmtlabel" | "-utclabel");
                status.altitude |= key == "-label_altitude";
                continue;
            }
            if key == "-pango" && attached.is_none() {
                warn(NO_PANGO);
                continue;
            }
            if key == "-make_cloud_maps" && attached.is_none() {
                make_cloud_maps = true;
                continue;
            }
            if key == "-random" && attached.is_none() {
                [latitude, longitude, roll] = random.observer();
                origin = None;
                random_observer = true;
                continue;
            }
            if key == "-tt" && attached.is_none() {
                terrestrial_clock = true;
                continue;
            }
            if key == "-print_ephemeris" {
                if attached.is_some() || pipe {
                    return Err(invalid(
                        "-print_ephemeris does not accept a value or frame pipe output",
                    ));
                }
                print_ephemeris = true;
                continue;
            }
            if key == "-light_time" {
                if attached.is_some() {
                    return Err(invalid("unexpected value for -light_time"));
                }
                light_time = true;
                continue;
            }
            if key == "-interpolate_origin_file" {
                if attached.is_some() {
                    return Err(invalid("unexpected value for -interpolate_origin_file"));
                }
                interpolate_origin = true;
                continue;
            }
            let value = attached
                .or_else(|| args.next().map(String::as_str))
                .ok_or_else(|| {
                    if validation {
                        invalid_option()
                    } else {
                        invalid(format!("missing value for {key}"))
                    }
                })?;
            match key {
                "-XYZ_file" => {
                    return Err(invalid(
                        "-XYZ_file is unavailable; use -origin_file for observer paths.",
                    ));
                }
                "-geometry" => {
                    selected_geometry = Some(geometry(value).map_err(|error| {
                        if validation {
                            invalid("Invalid -geometry; supply positive WIDTHxHEIGHT.")
                        } else {
                            error
                        }
                    })?);
                }
                "-background" if !value.is_empty() => background = Some(value.to_owned()),
                "-config" => config = Some(PathBuf::from(value)),
                "-create_scattering_tables" if !pipe => {
                    generate_scattering = Some(PathBuf::from(value))
                }
                "-ephemeris_file" => ephemeris = Some(PathBuf::from(value)),
                "-spice_file" => spice_files.push(PathBuf::from(value)),
                "-spice_ephemeris" => spice_ids.push(
                    value
                        .parse()
                        .map_err(|_| invalid("expected a NAIF integer ID"))?,
                ),

                "-searchdir" => search.push(PathBuf::from(value)),
                // File publication must stage beside its destination for an
                // atomic rename. This preview does not need a scratch path.
                "-tmpdir" if !value.is_empty() => tmpdir = Some(PathBuf::from(value)),

                "-center" => {
                    center = Some(offset(value).map_err(|error| {
                        if validation {
                            invalid("Invalid -center; use +x+y.")
                        } else {
                            error
                        }
                    })?)
                }
                "-dynamic_origin" => dynamic_origin = Some(PathBuf::from(value)),
                "-origin_file" => origin_file = Some(PathBuf::from(value)),
                "-origin" => {
                    let (name, opposite) = value
                        .strip_prefix('-')
                        .map_or((value, false), |n| (n, true));
                    origin_choice = choice(name, true).map(|mode| (mode, opposite));
                    if origin_choice.is_some() {
                        origin = None;
                        continue;
                    }
                    origin = Some(
                        norad_selector(value)
                            .map(Observer::Norad)
                            .or_else(|| naif_selector(value).map(Observer::Naif))
                            .or_else(|| {
                                let value = value.to_ascii_lowercase();
                                if value.starts_with("ab") {
                                    Some(Observer::OrbitalPlane { below: false })
                                } else if value.starts_with('b') {
                                    Some(Observer::OrbitalPlane { below: true })
                                } else {
                                    None
                                }
                            })
                            .or_else(|| scene_body(value).map(Observer::Body))
                            .or_else(|| {
                                value
                                    .strip_prefix('-')
                                    .and_then(scene_body)
                                    .map(Observer::Opposite)
                            })
                            .ok_or_else(|| {
                                invalid("expected a supported celestial body or norad catalog ID")
                            })?,
                    );
                }
                "-date" => {
                    date = Some(
                        value
                            .parse()
                            .map_err(|e: crate::clock::InvalidRenderDate| {
                                if validation {
                                    invalid("Invalid -date; use YYYYMMDD[.HHMMSS] in UTC.")
                                } else {
                                    invalid(e.to_string())
                                }
                            })?,
                    )
                }
                "-jdate" => {
                    let julian =
                        number(key, value, -10_000_000.0..=10_000_000.0).map_err(|error| {
                            if validation {
                                invalid("Invalid -jdate; expected a supported Julian day number.")
                            } else {
                                error
                            }
                        })?;
                    date = Some(SceneTime::from_julian_day(julian).map_err(io::Error::other)?);
                }
                "-output" | "-transpng" => {
                    if output.is_some() {
                        return Err(invalid("choose one output option"));
                    }
                    transparent = key == "-transpng";
                    let path = output_path(value, transparent)?;
                    if validation
                        && transparent
                        && path
                            .extension()
                            .is_some_and(|ext| !ext.eq_ignore_ascii_case("png"))
                    {
                        return Err(invalid("-transpng requires a PNG output filename."));
                    }
                    let format = output_format(&path)?;
                    if transparent && format != OutputFormat::Png {
                        return Err(invalid("-transpng requires PNG output"));
                    }
                    output = Some(path);
                }
                "-north" => {
                    north = match value.bytes().next().map(|b| b.to_ascii_lowercase()) {
                        Some(b'b') => North::Body,
                        Some(b'g') => North::Galactic,
                        Some(b't') => North::Terrestrial,
                        Some(b'o') => North::Orbit,
                        Some(b'p') => North::Path,
                        Some(b's') => North::Separation,
                        _ => {
                            warn("Unknown value for -north, using body");
                            North::Body
                        }
                    }
                }
                "-separation" => {
                    let (name, value) = value
                        .split_once(':')
                        .ok_or_else(|| invalid("expected BODY:ANGLE for -separation"))?;
                    let other = scene_body(name)
                        .ok_or_else(|| invalid("expected a named separation body"))?;
                    separation = Some((other, number(key, value, -180.0..=180.)?.to_radians()));
                }
                "-path_relative_to" => {
                    path_relative_to = PathBody::parse(value).ok_or_else(|| {
                        invalid("expected a celestial body or numeric ID for -path_relative_to")
                    })?;
                }
                "-output_map" if !pipe => {
                    illuminated_map = Some(output_path(value, false)?);
                }
                "--map-quality" => {
                    map_quality = match value {
                        "legacy" => MapQuality::Legacy,
                        "linear" => MapQuality::Linear,
                        _ => return Err(invalid("expected --map-quality legacy or linear")),
                    };
                }
                "-quality" => {
                    image_quality = value
                        .parse::<i32>()
                        .map_err(|_| invalid("expected integer quality"))?
                        .clamp(0, 100)
                }
                "-num_times" => {
                    repetitions = value
                        .parse()
                        .map_err(|_| invalid("expected integer -num_times"))?
                }
                "-output_start_index" => {
                    start_index = value
                        .parse()
                        .map_err(|_| invalid("expected integer -output_start_index"))?
                }
                "-wait" | "-wa" => {
                    wait_seconds = value
                        .parse()
                        .map_err(|_| invalid("expected nonnegative integer wait in seconds"))?
                }
                "-prev_command" => prev_command = Some(value.to_owned()),
                "-markerbounds" if !pipe => marker_bounds = Some(PathBuf::from(value)),
                "-post_command" => post_command = Some(value.to_owned()),
                "-timewarp" => {
                    let warp = number(key, value, -f64::MAX..=f64::MAX)?;
                    if pipe && warp != 0.0 {
                        return Err(invalid(
                            "only -timewarp 0 is available in desktop frame mode",
                        ));
                    }
                    timewarp = Some(warp);
                }
                "-glare" => {
                    glare = number(key, value, 0.0..=f64::MAX).map_err(|error| {
                        if validation {
                            invalid("Invalid -glare; expected a nonnegative number.")
                        } else {
                            error
                        }
                    })?
                }
                "-grs_longitude" => {
                    grs_longitude = Some(number(key, value, -f64::MAX..=f64::MAX)? % 360.)
                }

                "-target" | "-body" => {
                    target_choice = choice(value, false);
                    if target_choice.is_some() {
                        aim_target = None;
                        continue;
                    }
                    aim_target = if value.to_ascii_lowercase().starts_with("pa") {
                        Some(AimTarget::AlongPath)
                    } else if let Some(id) = naif_selector(value) {
                        Some(AimTarget::Naif(id))
                    } else {
                        norad_selector(value).map(AimTarget::Norad)
                    };
                    body = if aim_target.is_some() {
                        SceneBody::Earth
                    } else {
                        scene_body(value).unwrap_or_else(|| {
                            if validation {
                                warn("parseBody: Unknown body specified");
                                warn("Unknown target body specified, using EARTH");
                            } else {
                                warn("Unknown target body, using Earth");
                            }
                            SceneBody::Earth
                        })
                    };
                }
                "-base_magnitude" => {
                    star_exposure.base_magnitude = number(key, value, -f64::MAX..=f64::MAX)?
                }
                "-log_magstep" => {
                    star_exposure.log_step = number(key, value, -f64::MAX..=f64::MAX)?
                }
                "-arc_spacing" => {
                    let spacing = number(key, value, -f64::MAX..=360.)?;
                    arc_spacing = if spacing < 0.0 {
                        warn("Arc spacing must be > 0; using 0.1 degrees");
                        0.1_f64.to_radians()
                    } else {
                        spacing.to_radians()
                    };
                }
                "-arc_thickness" => {
                    arc_thickness = arcs::thickness(value)
                        .ok_or_else(|| invalid("invalid global arc thickness"))?
                }
                "-starfreq" => {
                    star_frequency = number(key, value, -f64::MAX..=f64::MAX)?.clamp(0., 1.)
                }
                "-labelpos" => {
                    status.at = offset(value)?;
                    status.enabled = true;
                }
                "-label_body" => {
                    status.body = scene_body(value);
                    if status.body.is_some() {
                        status.enabled = true;
                    } else {
                        warn("unknown body specified for label_body");
                    }
                }
                "-label_string" => {
                    if value.len() > 510 {
                        return Err(invalid("status label exceeds 510 bytes"));
                    }
                    status.title = Some(value.to_owned());
                    status.enabled = true;
                }
                "-date_format" => {
                    if value.len() > 510 {
                        return Err(invalid("date format exceeds 510 bytes"));
                    }
                    status.format = value.to_owned();
                }
                "-color" => status.color = value.to_owned(),
                "-font" => {
                    status.font = PathBuf::from(value);
                    status.explicit_font = true;
                }
                "-verbosity" if value.parse::<u32>().is_ok() => {}
                "-fontsize" => {
                    let size = value
                        .parse::<i32>()
                        .map_err(|_| invalid("expected an integer font size"))?;
                    if size <= 0 {
                        if validation {
                            return Err(invalid("Invalid numeric value for -fontsize."));
                        }
                        warn("Nonpositive -fontsize ignored");
                    } else if size <= 256 {
                        status.size = size as u32;
                    } else {
                        return Err(invalid("status label font size must be 1 through 256"));
                    }
                }
                "-starmap" => star_map = Some(PathBuf::from(value)),
                "-marker_file" => global_markers.push(PathBuf::from(value)),
                "-arc_file" => global_arcs.push(PathBuf::from(value)),
                "-latitude" => {
                    latitude = number(key, value, -f64::MAX..=f64::MAX)
                        .map_err(|error| {
                            if validation {
                                invalid("Invalid numeric value for -latitude.")
                            } else {
                                error
                            }
                        })?
                        .clamp(-90.0, 90.0)
                        .to_radians();
                }
                "-longitude" => {
                    longitude = (number(key, value, -360.0..=360.0)? % 360.0).to_radians()
                }
                "-proj_param" => {
                    let bounds = if pipe {
                        -90.0..=90.0
                    } else {
                        -f64::MAX..=f64::MAX
                    };
                    let angle = number(key, value, bounds)?.to_radians();
                    // The 1.6.2 projection implementations consume only the first angle.
                    projection_parameter.get_or_insert(angle);
                }
                "-range" => {
                    let requested = number(key, value, -f64::MAX..=f64::MAX)?;
                    range = if requested > 1.0 {
                        Some(requested)
                    } else {
                        warn("range must be greater than 1; using 1000");
                        None
                    };
                }
                "-rotate" => {
                    roll = (number(key, value, -f64::MAX..=f64::MAX)? % 360.0).to_radians()
                }
                "-localtime" => {
                    let hour = number(key, value, -f64::MAX..=f64::MAX)?;
                    local_time = Some(if !(0.0..=24.0).contains(&hour) {
                        hour.rem_euclid(24.0)
                    } else {
                        hour
                    });
                    origin = None;
                }
                "-fov" => {
                    let requested = number(key, value, -f64::MAX..=f64::MAX)?;
                    if requested > 0.0 {
                        fov = Some(requested.to_radians());
                    } else {
                        warn("FOV must be positive; ignoring -fov");
                    }
                }
                "-radius" => {
                    fov = None;
                    radius_explicit = true;
                    if validation && number(key, value, -f64::MAX..=f64::MAX)? <= 0. {
                        return Err(invalid("radius must be positive"));
                    }
                    radius = number(key, value, f64::MIN_POSITIVE..=1000.0)? / 100.0;
                }
                "-projection" => {
                    let value = projection_name(value);
                    random_projection = value == "random";
                    if random_projection {
                        projection = Projection::Orthographic;
                        continue;
                    }
                    projection = match value {
                        "rectangular" => Projection::Rectangular,
                        "lambert" => Projection::Lambert,
                        "mercator" => Projection::Mercator,
                        "orthographic" => Projection::Orthographic,
                        "ancient" => Projection::Extended(MapStyle::Ancient),
                        "tsc" => Projection::Extended(MapStyle::Tsc),
                        "azimuthal" => Projection::Extended(MapStyle::Azimuthal),
                        "equal_area" => Projection::Extended(MapStyle::EqualArea),
                        "bonne" => Projection::Extended(MapStyle::Bonne),
                        "polyconic" => Projection::Extended(MapStyle::Polyconic),
                        "gnomonic" => Projection::Extended(MapStyle::Gnomonic),
                        "hemisphere" => Projection::Extended(MapStyle::Hemisphere),
                        "icosagnomonic" => Projection::Extended(MapStyle::Icosagnomonic),
                        "mollweide" => Projection::Extended(MapStyle::Mollweide),
                        "peters" => Projection::Extended(MapStyle::Peters),
                        _ if validation => return Err(invalid(format!(
                            "Unknown projection \"{}\".  Valid projections are:\n\tANCIENT\n\tAZIMUTHAL\n\tBONNE\n\tEQUAL_AREA\n\tGNOMONIC\n\tHEMISPHERE\n\tICOSAGNOMONIC\n\tLAMBERT\n\tMERCATOR\n\tMOLLWEIDE\n\tORTHOGRAPHIC\n\tPETERS\n\tPOLYCONIC\n\tRECTANGULAR\n\tTSC",
                            value.to_ascii_lowercase(),
                        ))),
                        _ => return Err(invalid(format!("unsupported projection {value}"))),
                    }
                }
                _ if validation => return Err(invalid_option()),
                _ => return Err(invalid(format!("unsupported argument: {key} {value}"))),
            }
        }
        if aim_target.is_some() {
            random_projection = false;
            projection = Projection::Globe;
            if matches!(north, North::Body | North::Orbit) {
                north = North::Terrestrial;
            }
            fov = Some(fov.unwrap_or(45_f64.to_radians()));
        }
        // Reject deterministically impossible camera requests in every entry
        // point. Date- and asset-dependent geometry still belongs to rendering.
        if !print_ephemeris && generate_scattering.is_none() {
            if !cfg!(feature = "cspice")
                && (matches!(origin, Some(Observer::Naif(_)))
                    || matches!(aim_target, Some(AimTarget::Naif(_))))
            {
                return Err(invalid("SPICE requires a build with the cspice feature"));
            }
            if aim_target.is_none() && target_choice.is_none() {
                if origin_file.is_none() && dynamic_origin.is_none() {
                    SceneCamera::validate_direct_observer(body, origin)?;
                }
                if separation.is_some_and(|(other, _)| other == body) {
                    return Err(invalid("could not set the requested angular separation"));
                }
            }
            if matches!(north, North::Path)
                && origin_choice.is_none()
                && matches!(
                    (PathBody::observer(origin), path_relative_to),
                    (Ok(PathBody::Named(from)), PathBody::Named(relative)) if from == relative
                )
            {
                return Err(invalid("could not set the camera north reference"));
            }
        }
        if search.is_empty() {
            search.push(PathBuf::from("."));
        }
        if embedded_seed.is_none() {
            add_packaged_data_root(&mut search);
        }
        let stepped = origin_file.is_some() && !interpolate_origin;
        if matches!(purpose, Purpose::Command)
            && !pipe
            && !print_ephemeris
            && generate_scattering.is_none()
            && output.is_none()
        {
            return Err(invalid("file mode requires -output or -transpng"));
        }
        repetitions = repetitions.max(0);
        let live_clock = date.is_none() && timewarp.is_none() && !stepped;
        if !SceneCamera::can_set_radius(projection) && seen.contains("-radius") {
            return Err(invalid("-radius is not supported for this projection"));
        }
        if let Some(angle) = projection_parameter.filter(|_| pipe) {
            if !matches!(
                projection,
                Projection::Mercator | Projection::Extended(MapStyle::Gnomonic | MapStyle::Bonne)
            ) {
                return Err(invalid("-proj_param is not supported for this projection"));
            }
            if (angle == 0.0 && projection != Projection::Extended(MapStyle::Bonne))
                || angle.abs() >= std::f64::consts::FRAC_PI_2
            {
                return Err(invalid(
                    "projection latitude must be within ±90 degrees (zero is only valid for Bonne)",
                ));
            }
        }
        if pipe
            && projection != Projection::Globe
            && (star_map.is_some() || !global_markers.is_empty() || !global_arcs.is_empty())
        {
            return Err(invalid(
                "-starmap and -marker_file currently require the perspective globe",
            ));
        }
        // With an explicit subframe, ROOT places it on the full canvas.
        let canvas = full.zip(selected_geometry.map(|(_, place)| place));
        let dimensions = selected_geometry
            .map(|(size, _)| size)
            .or(full)
            .unwrap_or((512, 512));
        let configured = config.unwrap_or_else(|| PathBuf::from("default"));
        let config = resolve(&search, "config", &configured);
        Ok(Some(Self {
            scene: SceneModel {
                clock: SceneClock {
                    date: match (date, purpose) {
                        (Some(date), _) | (None, Purpose::Embed { date, .. }) => date,
                        (None, _) => SceneTime::now().map_err(io::Error::other)?,
                    },
                    map_date: None,
                    embedded_seed,
                },
                camera: SceneCamera {
                    body,
                    origin,
                    aim_target,
                    north,
                    projection,
                    coordinates: Geographic {
                        latitude,
                        longitude,
                    },
                    local_time,
                    radius,
                    radius_explicit,
                    range,
                    roll,
                    fov,
                },
                lighting: LightingOverrides::default(),
                declared_assets: None,
            },
            configured,
            pipe,
            dimensions,
            canvas,
            background,
            star_frequency,
            star_exposure,
            arc_spacing,
            arc_thickness,
            terrestrial_clock,
            random: std::cell::RefCell::new(random),
            random_observer,
            target_choice,
            origin_choice,
            random_projection,
            config,
            ephemeris,
            spice_files,
            authored_spice: Vec::new(),
            authored_spice_annotations: Vec::new(),
            import_spice_annotations: Vec::new(),
            spice_ids,
            search,
            center,
            dynamic_origin,
            origin_file,
            authored_track: None,
            authored_track_policy: Default::default(),
            interpolate_origin,
            origin_position: None,
            light_time,
            previous_norad_light_origin: [0.; 3],

            previous_naif_light_origin: [0.; 3],
            print_ephemeris,
            generate_scattering,
            make_cloud_maps,
            tmpdir,
            status,
            display_label_scale: DisplayLabelScale::default(),
            output,
            repetitions,
            start_index,
            prev_command,
            post_command,
            marker_bounds,
            wait_seconds,
            timewarp: timewarp.unwrap_or(1.),
            live_clock,
            image_quality,
            map_quality,
            illuminated_map,
            transparent,
            star_map,
            global_markers,
            global_arcs,
            authored_sky_arcs: Default::default(),
            path_relative_to,
            separation,
            glare,
            grs_longitude,
            projection_parameter,
        }))
    }
}
