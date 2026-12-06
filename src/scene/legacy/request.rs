//! Single-frame embedding API with no output publication.

use super::*;
use super::warm::MapInputs;

/// An in-memory request for one compatibility frame.
///
/// Uses the same scene options and asset formats as the command, but does not
/// run hooks, enter a wall-clock loop, or write images, bounds, or trail files.
pub struct SceneRequest {
    pub(super) options: Options,
    pub(super) warnings: Vec<String>,
}

impl SceneRequest {
    /// Initialize authored drawing state directly, without interpreting an
    /// empty legacy command line or looking up a legacy default config.
    pub(super) fn authored(
        scene: SceneModel,
        path: PathBuf,
        root: PathBuf,
        dimensions: (u32, u32),
        seed: u32,
    ) -> Self {
        Self {
            options: Options {
                scene,
                configured: path,
                pipe: false,
                dimensions,
                canvas: None,
                background: None,
                star_frequency: 0.001,
                star_exposure: stars::Exposure::default(),
                arc_spacing: 0.1_f64.to_radians(),
                arc_thickness: 1,
                terrestrial_clock: false,
                random: std::cell::RefCell::new(stars::LegacyRandom::new(seed)),
                random_observer: false,
                target_choice: None,
                origin_choice: None,
                random_projection: false,
                config: PathBuf::new(),
                ephemeris: None,
                spice_files: Vec::new(),
                authored_spice: Vec::new(),
                spice_ids: Vec::new(),
                search: vec![root],
                center: None,
                dynamic_origin: None,
                origin_file: None,
                authored_track: None,
                interpolate_origin: false,
                origin_position: None,
                light_time: false,
                print_ephemeris: false,
                generate_scattering: None,
                make_cloud_maps: false,
                tmpdir: None,
                status: StatusOptions::default(),
                display_label_scale: DisplayLabelScale::default(),
                star_map: None,
                global_markers: Vec::new(),
                global_arcs: Vec::new(),
                authored_sky_arcs: Default::default(),
                output: None,
                repetitions: 1,
                start_index: 0,
                prev_command: None,
                post_command: None,
                marker_bounds: None,
                wait_seconds: 300,
                timewarp: 1.0,
                live_clock: true,
                image_quality: 80,
                map_quality: crate::raster::MapQuality::Legacy,
                illuminated_map: None,
                transparent: false,
                path_relative_to: PathBody::Named(SceneBody::Sun),
                separation: None,
                glare: 28.0,
                grs_longitude: None,
                projection_parameter: None,
            },
            warnings: Vec::new(),
        }
    }

    /// Parse a scene using the legacy option syntax, with a caller-supplied
    /// fallback date and random seed. An explicit `-date` or `-jdate` wins.
    /// Relative input paths follow legacy search order, including the current
    /// directory. Use explicit paths and `-searchdir` in embedded applications.
    /// File-output, frame-pipe, sequence, hook, and utility switches are rejected.
    pub fn from_legacy_args(args: &[String], date: SceneTime, seed: u32) -> io::Result<Self> {
        let mut warnings = Vec::new();
        let mut options = Options::parse_for(args, Purpose::Embed { date, seed }, |message| {
            warnings.push(message.to_owned());
        })?
        .ok_or_else(|| invalid("expected an in-memory scene"))?;
        options.repetitions = 1;
        Ok(Self { options, warnings })
    }

    /// Return nonfatal option diagnostics, such as a legacy fallback.
    pub fn option_warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Enable transparent rendering, as in the command's PNG-alpha mode.
    pub fn with_transparency(mut self, enabled: bool) -> Self {
        self.options.transparent = enabled;
        self
    }

    /// Read the requested assets and render a single frame into memory.
    /// Reusing the request resets the per-frame random and camera state.
    /// Legacy rendering warnings may still be written to stderr.
    pub fn render(&self) -> io::Result<SceneFrame> {
        render(&mut self.options.clone())
    }

    /// Render at an explicit replay instant, overriding any initial date but
    /// leaving the request's camera and random seed unchanged.
    pub fn render_at(&self, time: SceneTime) -> io::Result<SceneFrame> {
        self.render_at_with_inputs(time, &MapInputs::cold())
    }

    pub(super) fn render_at_with_inputs(
        &self,
        time: SceneTime,
        inputs: &MapInputs<'_>,
    ) -> io::Result<SceneFrame> {
        let mut options = self.options.clone();
        options.scene.clock.date = time;
        render_with_inputs(&mut options, inputs)
    }

    pub(super) fn render_with_inputs(&self, inputs: &MapInputs<'_>) -> io::Result<SceneFrame> {
        render_with_inputs(&mut self.options.clone(), inputs)
    }
}
