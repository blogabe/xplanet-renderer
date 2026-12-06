//! File naming, hooks, frame encoding, and publication.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OutputFormat {
    Png,
    Bmp,
    #[cfg(feature = "gif-codec")]
    Gif,
    #[cfg(feature = "pnm-codec")]
    Netpbm(crate::pnm_codec::Kind),
    #[cfg(feature = "jpeg-turbo-codec")]
    Jpeg,
    #[cfg(feature = "tiff-codec")]
    Tiff,
}

pub(super) fn output_path(raw: &str, transparent: bool) -> io::Result<PathBuf> {
    if raw.is_empty() || raw.ends_with('/') {
        return Err(invalid("expected an image filename"));
    }
    let mut path = PathBuf::from(raw);
    if path.extension().is_none() {
        path.set_extension(if transparent { "png" } else { "jpg" });
    }
    Ok(path)
}

pub(super) fn sequence_path(path: &Path, frame: i64, start: i32, count: i32) -> PathBuf {
    let end = i64::from(start) + i64::from(count) - 1;
    if end <= 0 {
        return path.to_path_buf();
    }
    let width = end.ilog10() as usize + 1;
    let index = i64::from(start).saturating_add(frame);
    let sign = if index < 0 { "-" } else { "" };
    let digits = index.unsigned_abs();
    let filename = format!(
        "{}{sign}{digits:0width$}.{}",
        path.file_stem().unwrap().to_string_lossy(),
        path.extension().unwrap().to_string_lossy()
    );
    path.with_file_name(filename)
}

pub(super) fn output_format(path: &Path) -> io::Result<OutputFormat> {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Ok(OutputFormat::Png),
        "bmp" => Ok(OutputFormat::Bmp),
        #[cfg(feature = "gif-codec")]
        "gif" => Ok(OutputFormat::Gif),
        #[cfg(feature = "pnm-codec")]
        "pbm" => Ok(OutputFormat::Netpbm(crate::pnm_codec::Kind::Bitmap)),
        #[cfg(feature = "pnm-codec")]
        "pgm" => Ok(OutputFormat::Netpbm(crate::pnm_codec::Kind::Gray)),
        #[cfg(feature = "pnm-codec")]
        "ppm" => Ok(OutputFormat::Netpbm(crate::pnm_codec::Kind::Color)),
        #[cfg(feature = "jpeg-turbo-codec")]
        "jpeg" | "jpg" => Ok(OutputFormat::Jpeg),
        #[cfg(feature = "tiff-codec")]
        "tiff" | "tif" => Ok(OutputFormat::Tiff),
        _ => Err(invalid("unsupported or disabled output image format")),
    }
}

pub(super) fn write_rgb_file(
    mut out: impl Write + std::io::Seek,
    format: OutputFormat,
    rgb: &RgbImage,
    _quality: i32,
) -> io::Result<()> {
    match format {
        OutputFormat::Png => write_rgb8(&mut out, rgb),
        OutputFormat::Bmp => crate::bmp::write_rgb24(&mut out, rgb),
        #[cfg(feature = "gif-codec")]
        OutputFormat::Gif => crate::gif_codec::write_rgb(&mut out, rgb),
        #[cfg(feature = "pnm-codec")]
        OutputFormat::Netpbm(kind) => crate::pnm_codec::write(&mut out, rgb, kind),
        #[cfg(feature = "jpeg-turbo-codec")]
        OutputFormat::Jpeg => crate::surface_codecs::write_jpeg_rgb(&mut out, rgb, _quality),
        #[cfg(feature = "tiff-codec")]
        OutputFormat::Tiff => crate::surface_codecs::write_tiff_rgb(&mut out, rgb),
    }?;
    out.flush()
}

#[derive(Debug)]
pub(super) struct OutputFailure(io::Error);
impl std::fmt::Display for OutputFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for OutputFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(not(feature = "toml-runtime"))]
pub(super) fn run_hook(command: Option<&str>, phase: &str) {
    let Some(command) = command.filter(|v| !v.is_empty()) else {
        return;
    };
    #[cfg(not(windows))]
    let result = std::process::Command::new("/bin/sh")
        .args(["-c", command])
        .status();
    #[cfg(windows)]
    let result = std::process::Command::new("cmd")
        .args(["/C", command])
        .status();
    if !result.is_ok_and(|status| status.success()) {
        eprintln!("Warning: the {phase}-render command did not complete successfully.");
    }
}

pub(super) fn assemble_output_canvas(opts: &Options, frame: Frame) -> io::Result<Frame> {
    let mut frame = frame;
    if let Some((size, offset)) = opts.canvas {
        let palette = match File::open(resolve(&opts.search, "", Path::new("rgb.txt"))) {
            Ok(file) => Palette::read(file)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Palette::default(),
            Err(e) => return Err(e),
        };
        let skip = if opts.background.is_none() && opts.scene.camera.projection != Projection::Globe
        {
            (opts.dimensions.0 as f64 * opts.dimensions.1 as f64 * opts.star_frequency) as usize
        } else {
            0
        };
        let color = projected_background(opts, &palette, size, skip)?;
        let rgb = match frame {
            Frame::Rgb(rgb) => rgb,
            Frame::Rgba(rgba) => flatten(rgba)?,
        };
        frame = Frame::Rgb(composite_canvas(rgb, size, offset, color)?);
    }
    Ok(frame)
}

pub(super) fn render_output(opts: &mut Options, path: Option<&Path>) -> io::Result<()> {
    #[cfg(not(feature = "jpeg-turbo-codec"))]
    let _ = opts.image_quality;
    let frame = render(opts)?;
    let frame = assemble_output_canvas(opts, frame)?;
    fn png(mut out: impl Write, frame: Frame, transparent: bool) -> io::Result<()> {
        match (frame, transparent) {
            (Frame::Rgba(rgba), true) => write_rgba8(&mut out, &rgba)?,
            (Frame::Rgb(rgb), true) => write_rgba8(&mut out, &promote(rgb)?)?,
            (Frame::Rgba(rgba), false) => write_rgb8(&mut out, &flatten(rgba)?)?,
            (Frame::Rgb(rgb), false) => write_rgb8(&mut out, &rgb)?,
        }
        out.flush()
    }

    let Some(path) = path else {
        // Frame-pipe mode rejects transparent PNGs and emits one RGB frame.
        let rgb = match frame {
            Frame::Rgba(rgba) => flatten(rgba)?,
            Frame::Rgb(rgb) => rgb,
        };
        let mut out = BufWriter::new(io::stdout().lock());
        crate::png_codec::write_pipe_rgb8(&mut out, &rgb)?;
        return out.flush();
    };
    let format = output_format(path)?;
    crate::output_file::write_atomically(path, |file| {
        let mut out = BufWriter::new(file);
        if format == OutputFormat::Png {
            return png(&mut out, frame, opts.transparent);
        }
        let rgb = match frame {
            Frame::Rgb(rgb) => rgb,
            Frame::Rgba(rgba) => flatten(rgba)?,
        };
        write_rgb_file(out, format, &rgb, opts.image_quality)
    })
    .map_err(|e| io::Error::other(OutputFailure(e)))
}
