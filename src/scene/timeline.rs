//! Deterministic UTC frame times and bounded offline PNG export.

use crate::clock::SceneTime;
use std::io;

/// Maximum number of frames in one timeline.
pub const MAX_FRAMES: usize = 10_000;

/// A forward UTC range sampled at whole-second intervals.
///
/// The start is always the first frame. The end is included only if it
/// falls on the sampling grid; no sample falls after the end.
#[derive(Clone, Debug)]
pub struct FrameTimeline {
    start_unix: i64,
    interval_seconds: u32,
    count: usize,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl FrameTimeline {
    /// Create a range of normalized, whole UTC seconds in 1900–9999.
    ///
    /// A zero interval, descending range, noncanonical/fractional instant
    /// or a count over [MAX_FRAMES] is rejected.
    pub fn new(start: SceneTime, end: SceneTime, interval_seconds: u32) -> io::Result<Self> {
        let to_seconds = |time: SceneTime| {
            let seconds = time.unix_seconds();
            if SceneTime::from_unix_seconds(seconds) == Ok(time) {
                Ok(seconds)
            } else {
                Err(invalid(
                    "timeline needs normalized UTC seconds in 1900–9999",
                ))
            }
        };
        if interval_seconds == 0 {
            return Err(invalid("timeline interval must be positive"));
        }
        let start_unix = to_seconds(start)?;
        let end_unix = to_seconds(end)?;
        if end_unix < start_unix {
            return Err(invalid("timeline end must not precede the start"));
        }
        let count = (end_unix - start_unix) / i64::from(interval_seconds) + 1;
        if count > MAX_FRAMES as i64 {
            return Err(invalid("timeline exceeds 10,000 frames"));
        }
        Ok(Self {
            start_unix,
            interval_seconds,
            count: count as usize,
        })
    }

    /// Create a range from two fixed-width ISO UTC dates.
    pub fn from_utc(start: &str, end: &str, interval_seconds: u32) -> io::Result<Self> {
        let start = SceneTime::parse_iso_utc(start)
            .map_err(|_| invalid("invalid timeline start; expected YYYY-MM-DDTHH:MM:SSZ"))?;
        let end = SceneTime::parse_iso_utc(end)
            .map_err(|_| invalid("invalid timeline end; expected YYYY-MM-DDTHH:MM:SSZ"))?;
        Self::new(start, end, interval_seconds)
    }

    /// Total number of samples (always at least one).
    pub fn frame_count(&self) -> usize {
        self.count
    }

    /// Return the time for a zero-based frame index, or `None` beyond the range.
    ///
    /// Compute each timestamp directly in integer UTC seconds, so seeking and
    /// sequential playback use the same date without Julian-day addition drift.
    pub fn frame(&self, index: usize) -> Option<SceneTime> {
        if index >= self.count {
            return None;
        }
        let seconds = self.start_unix + index as i64 * i64::from(self.interval_seconds);
        SceneTime::from_unix_seconds(seconds).ok()
    }

    /// Iterate in order, without sleeping or reading the wall clock.
    pub fn frames(&self) -> impl ExactSizeIterator<Item = SceneTime> + '_ {
        (0..self.count).map(|i| self.frame(i).expect("range checked by constructor"))
    }
}

#[cfg(feature = "png-codec")]
mod png_export {
    use super::*;
    use crate::{output_file, png_codec, SceneDocument, SceneFrame, SceneRequest, WarmRenderer};
    use std::{fs, io::Write, path::Path};

    impl FrameTimeline {
        /// Render PNGs in a newly created output directory, one frame at a time.
        ///
        /// Existing paths are never accepted as an export directory. Each frame
        /// is published atomically. On error, any complete prefix is retained,
        /// but `index.tsv` (the completion record) is not published.
        pub fn export_png(
            &self,
            new_directory: &Path,
            render: impl FnMut(SceneTime) -> io::Result<SceneFrame>,
        ) -> io::Result<()> {
            self.export_png_inner(new_directory, None, render)
        }

        fn export_png_inner(
            &self,
            new_directory: &Path,
            transparency: Option<bool>,
            mut render: impl FnMut(SceneTime) -> io::Result<SceneFrame>,
        ) -> io::Result<()> {
            fs::create_dir(new_directory).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("timeline directory {}: {e}", new_directory.display()),
                )
            })?;
            for (i, time) in self.frames().enumerate() {
                let image = render(time).map_err(|e| {
                    io::Error::new(e.kind(), format!("timeline frame {}: {e}", i + 1))
                })?;
                let path = new_directory.join(format!("frame-{:05}.png", i + 1));
                output_file::write_new_atomically(&path, |file| {
                    let mut output = io::BufWriter::new(file);
                    if let Some(transparent) = transparency {
                        return crate::scene::runtime::document::write_png(
                            output,
                            image,
                            transparent,
                        );
                    }
                    match image {
                        SceneFrame::Rgb(frame) => png_codec::write_rgb8(&mut output, &frame)?,
                        SceneFrame::Rgba(frame) => png_codec::write_rgba8(&mut output, &frame)?,
                    }
                    output.flush()
                })?;
            }
            output_file::write_new_atomically(&new_directory.join("index.tsv"), |file| {
                let mut output = io::BufWriter::new(file);
                writeln!(output, "frame\tutc\tfile")?;
                for (i, time) in self.frames().enumerate() {
                    let utc = time.to_iso_utc().map_err(io::Error::other)?;
                    let n = i + 1;
                    writeln!(output, "{n}\t{utc}\tframe-{n:05}.png")?;
                }
                output.flush()
            })
        }
    }

    const USAGE: &str = "Usage: xplanet --timeline START_UTC END_UTC STEP_SECONDS \
        --plan\n       xplanet --timeline START_UTC END_UTC STEP_SECONDS \
        --output-dir NEW_DIR [--warm] -- [scene options | --scene FILE.toml|FILE.json [--project-root ROOT] [--stdin]]\n\
        Dates use YYYY-MM-DDTHH:MM:SSZ (UTC). Sequence output overrides the \
        scene date and fixes the random seed.";

    /// Dispatch the explicit timeline command. Used by the renderer executable.
    #[doc(hidden)]
    pub fn run_command(args: &[String], mut out: impl Write) -> io::Result<()> {
        const STRICT_USAGE: &str = "Usage: xplanet2 --timeline START_UTC END_UTC STEP_SECONDS \
            --plan\n       xplanet2 --timeline START_UTC END_UTC STEP_SECONDS \
            --output-dir NEW_DIR [--warm] -- --scene FILE.toml [--project-root ROOT] [--stdin]\n\
            Dates use YYYY-MM-DDTHH:MM:SSZ (UTC). Sequence output overrides \
            the scene date and fixes the random seed.";
        let usage = if cfg!(feature = "toml-runtime") {
            STRICT_USAGE
        } else {
            USAGE
        };
        if matches!(args, [help] if help == "--help") {
            return writeln!(out, "{usage}");
        }
        let [start, end, interval, action, rest @ ..] = args else {
            return Err(invalid(usage));
        };
        let step = interval
            .parse()
            .map_err(|_| invalid("timeline interval must be a whole number of seconds"))?;
        let range = FrameTimeline::from_utc(start, end, step)?;
        match (action.as_str(), rest) {
            ("--plan", []) => {
                writeln!(out, "frame\tutc")?;
                for (i, time) in range.frames().enumerate() {
                    writeln!(
                        out,
                        "{}\t{}",
                        i + 1,
                        time.to_iso_utc().map_err(io::Error::other)?
                    )?;
                }
                Ok(())
            }
            ("--output-dir", [dir, tail @ ..]) => {
                let (warm, scene) = match tail {
                    [separator, scene @ ..] if separator == "--" => (false, scene),
                    [flag, separator, scene @ ..] if flag == "--warm" && separator == "--" => {
                        (true, scene)
                    }
                    _ => return Err(invalid(usage)),
                };
                let first = range.frame(0).expect("range has at least one frame");
                let mut renderer = warm.then(WarmRenderer::default);
                if let [mode, ..] = scene {
                    if mode == "--scene" {
                        let [_, file, opts @ ..] = scene else {
                            return Err(invalid(usage));
                        };
                        let (project, opts) = match opts {
                            [flag, root, rest @ ..] if flag == "--project-root" => {
                                (Some(Path::new(root)), rest)
                            }
                            _ => (None, opts),
                        };
                        let from_stdin = match opts {
                            [] => false,
                            [flag] if flag == "--stdin" => true,
                            _ => return Err(invalid(usage)),
                        };
                        // Resolve and validate the draft anchor before creating
                        // the output directory. No input scene is published.
                        let document = SceneDocument::load_command_input(
                            Path::new(file),
                            project,
                            from_stdin,
                        )?;
                        let initial = document.request_at_with_seed_time(first, first)?;
                        for warning in initial.option_warnings() {
                            eprintln!("Warning: {warning}");
                        }
                        return range.export_png_inner(
                            Path::new(dir),
                            Some(document.transparent_output()),
                            |time| {
                                let request = document.request_at_with_seed_time(time, first)?;
                                match &mut renderer {
                                    Some(renderer) => renderer.render_once(request),
                                    None => request.render_once(),
                                }
                            },
                        );
                    }
                }
                if cfg!(feature = "toml-runtime") {
                    return Err(invalid(
                        "legacy timeline options are not supported; use --import-legacy and pass -- --scene SCENE.toml",
                    ));
                }
                let request = SceneRequest::from_legacy_args(scene, first, 0)?;
                for warning in request.option_warnings() {
                    eprintln!("Warning: {warning}");
                }
                range.export_png(Path::new(dir), |time| match &mut renderer {
                    Some(renderer) => renderer.render_at(&request, time),
                    None => request.render_at(time),
                })
            }
            _ => Err(invalid(usage)),
        }
    }
}

#[cfg(feature = "png-codec")]
#[doc(hidden)]
pub use png_export::run_command;
