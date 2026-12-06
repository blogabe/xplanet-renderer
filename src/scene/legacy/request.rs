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
