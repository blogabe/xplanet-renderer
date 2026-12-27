//! Single-frame embedding API with no output publication.

use super::*;
use super::document::{sample_authored_track, sample_replay_camera, AuthoredFramePlan, CameraKeyframe};
use super::warm::MapInputs;

/// An in-memory request for one compatibility frame.
///
/// Uses the same scene options and asset formats as the command, but does not
/// run hooks, enter a wall-clock loop, or write images, bounds, or trail files.
pub struct SceneRequest {
    pub(super) options: Options,
    pub(super) warnings: Vec<String>,
    pub(super) missing_sky_arcs: Vec<PathBuf>,
    camera_keys: std::sync::Arc<[CameraKeyframe]>,
}

impl SceneRequest {
    /// Translate an explicit-time authored plan at the compatibility boundary.
    /// Legacy switches and their mutable drawing state do not enter the plan.
    pub(super) fn authored(plan: AuthoredFramePlan<'_>) -> Self {
        let scene = plan.scene;
        Self {
            options: Options {
                scene: SceneModel {
                    clock: SceneClock {
                        date: plan
                            .origin_sample
                            .map_or(plan.instant, |sample| sample.observer_epoch),
                        map_date: plan.origin_sample.and_then(|sample| sample.map_epoch),
                        embedded_seed: Some(plan.seed),
                    },
                    camera: plan.camera,
                    lighting: scene.lighting,
                    declared_assets: Some(std::sync::Arc::clone(&scene.assets)),
                },
                configured: plan.path.to_owned(),
                pipe: false,
                dimensions: scene.dimensions,
                canvas: None,
                background: scene.background.clone(),
                star_frequency: scene.star_frequency.unwrap_or(0.001),
                star_exposure: scene.star_exposure,
                arc_spacing: scene.arc_spacing,
                arc_thickness: scene.arc_thickness,
                terrestrial_clock: false,
                random: std::cell::RefCell::new(stars::LegacyRandom::new(plan.seed)),
                random_observer: false,
                target_choice: None,
                origin_choice: None,
                random_projection: false,
                config: PathBuf::new(),
                ephemeris: scene.jpl.clone(),
                spice_files: Vec::new(),
                authored_spice: scene.spice.0.clone(),
                authored_spice_annotations: scene.spice_annotations.clone(),
                import_spice_annotations: Vec::new(),
                spice_ids: scene.spice.1.clone(),
                search: vec![scene.root.clone()],
                center: scene.center,
                dynamic_origin: None,
                origin_file: scene.track.as_ref().map(|(file, _)| file.clone()),
                authored_track: scene
                    .track
                    .as_ref()
                    .map(|(_, track)| std::sync::Arc::clone(track)),
                interpolate_origin: false,
                authored_track_policy: scene.track_policy,
                origin_position: plan.origin_sample.map(|sample| sample.position),
                light_time: scene.light_time,
                previous_norad_light_origin: [0.; 3],

                previous_naif_light_origin: [0.; 3],
                print_ephemeris: false,
                generate_scattering: None,
                make_cloud_maps: false,
                tmpdir: None,
                status: scene.status.clone(),
                display_label_scale: DisplayLabelScale::default(),
                star_map: scene.star_map.clone(),
                global_markers: scene.sky_markers.clone(),
                global_arcs: Vec::new(),
                authored_sky_arcs: std::sync::Arc::clone(&scene.sky_arcs),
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
                map_quality: scene.map_quality,
                illuminated_map: None,
                transparent: scene.transparent,
                path_relative_to: scene.path_relative_to,
                separation: scene.separation,
                glare: scene.sun_glare_ratio,
                grs_longitude: scene.grs_longitude,
                projection_parameter: scene.projection_parameter,
            },
            warnings: Vec::new(),
            missing_sky_arcs: scene.missing_sky_arcs.clone(),
            camera_keys: std::sync::Arc::clone(&scene.camera_keys),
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
        Ok(Self {
            options,
            warnings,
            missing_sky_arcs: Vec::new(),
            camera_keys: std::sync::Arc::default(),
        })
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
    /// preserving the random seed and sampling any authored camera path.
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
        if let Some(coordinates) = sample_replay_camera(&self.camera_keys, time) {
            options.scene.camera.coordinates = coordinates;
        }
        if let Some(track) = &options.authored_track {
            let sample = sample_authored_track(track, time, options.authored_track_policy)?;
            options.origin_position = Some(sample.position);
            options.scene.clock.date = sample.observer_epoch;
            options.scene.clock.map_date = sample.map_epoch;
        }
        render_with_inputs(&mut options, inputs)
    }

    /// Consume a fresh frame request without copying its drawing state.
    pub(crate) fn render_once(self) -> io::Result<SceneFrame> {
        self.render_once_with_inputs(&MapInputs::cold())
    }

    pub(super) fn render_once_with_inputs(
        mut self,
        inputs: &MapInputs<'_>,
    ) -> io::Result<SceneFrame> {
        render_with_inputs(&mut self.options, inputs)
    }

    pub(super) fn render_with_inputs(&self, inputs: &MapInputs<'_>) -> io::Result<SceneFrame> {
        render_with_inputs(&mut self.options.clone(), inputs)
    }
}
