//! Versioned frame transport for a fixed-canvas warm renderer worker.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep the existing Rust API floor."
)]

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WireFormat {
    PngRgb8 = 1,
    RawRgbx8 = 2,
}

fn header(format: WireFormat, canvas: (u32, u32)) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(b"XPW1");
    bytes[4] = format as u8;
    bytes[8..12].copy_from_slice(&canvas.0.to_be_bytes());
    bytes[12..16].copy_from_slice(&canvas.1.to_be_bytes());
    bytes
}
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Stdout: a versioned canvas header, then a byte length and payload per 'F'.
/// Zero length reports a failed frame. EOF between requests cleanly ends
/// the session. A transport/I/O failure ends the session, not just the frame.
fn run(
    hello: [u8; 16],
    mut input: impl BufRead,
    mut output: impl Write,
    mut frame: impl FnMut() -> io::Result<Vec<u8>>,
    mut diagnostic: impl FnMut(&io::Error),
) -> io::Result<()> {
    output.write_all(&hello)?;
    output.flush()?;
    loop {
        let mut request = [0];
        if input.read(&mut request)? == 0 {
            return Ok(());
        }
        if request[0] != b'F' {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid frame worker request",
            ));
        }
        let payload = match frame() {
            Ok(payload) if !payload.is_empty() && payload.len() <= MAX_FRAME_BYTES => payload,
            Ok(_) => {
                diagnostic(&io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid frame length",
                ));
                Vec::new()
            }
            Err(error) => {
                diagnostic(&error);
                Vec::new()
            }
        };
        output.write_all(&(payload.len() as u32).to_be_bytes())?;
        output.write_all(&payload)?;
        output.flush()?;
    }
}

/// Reject writes beyond the framing budget before allocating for them.
#[derive(Default)]
struct FrameBuffer(Vec<u8>);

impl FrameBuffer {
    pub(super) fn finish(self) -> Vec<u8> {
        self.0
    }
}

impl Write for FrameBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_FRAME_BYTES - self.0.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds 64 MiB",
            ));
        }
        let needed = self.0.len() + bytes.len();
        if needed > self.0.capacity() {
            let target = needed
                .max(self.0.capacity().saturating_mul(2))
                .min(MAX_FRAME_BYTES);
            self.0
                .try_reserve_exact(target - self.0.len())
                .map_err(io::Error::other)?;
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn raw_rgbx(rgb: &RgbImage) -> io::Result<Vec<u8>> {
    let (width, height) = rgb.dimensions();
    let (width, height) = (width as usize, height as usize);
    if width * height * 4 > MAX_FRAME_BYTES {
        return Err(invalid("raw frame exceeds 64 MiB"));
    }
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(width * height * 4)
        .map_err(io::Error::other)?;
    pixels.resize(width * height * 4, 255);
    crate::parallel::rows(&mut pixels, width * 4, |y, row| {
        let source = &rgb.rgb_bytes()[y * width * 3..][..width * 3];
        for (pixel, sample) in row.chunks_exact_mut(4).zip(source.chunks_exact(3)) {
            pixel[..3].copy_from_slice(sample);
        }
    });
    Ok(pixels)
}

fn serve_frames(
    format: WireFormat,
    size: (u32, u32),
    mut render: impl FnMut() -> io::Result<Frame>,
) -> io::Result<()> {
    if format == WireFormat::RawRgbx8
        && u64::from(size.0) * u64::from(size.1) * 4 > MAX_FRAME_BYTES as u64
    {
        return Err(invalid("raw canvas exceeds 64 MiB"));
    }
    run(
        header(format, size),
        io::stdin().lock(),
        io::stdout().lock(),
        || {
            let rgb = match render()? {
                Frame::Rgb(rgb) => rgb,
                Frame::Rgba(rgba) => flatten(rgba)?,
            };
            if rgb.dimensions() != size {
                return Err(invalid("frame does not match stream canvas"));
            }
            if format == WireFormat::RawRgbx8 {
                return raw_rgbx(&rgb);
            }
            let mut buffer = FrameBuffer::default();
            crate::png_codec::write_pipe_rgb8(&mut buffer, &rgb)?;
            Ok(buffer.finish())
        },
        |err| eprintln!("xplanet: {err}; frame not published"),
    )
}

pub(super) fn serve(args: &[String], format: WireFormat) -> io::Result<()> {
    let mut renderer = warm::WarmRenderer::default();
    if matches!(args, [_, mode, ..] if mode == "--scene") {
        let authored = document::AuthoredFrame::parse(args)?;
        let size = authored
            .canvas
            .ok_or_else(|| invalid("frame worker needs an explicit fixed canvas"))?;
        // Reject unsupported/invalid documents before negotiating. Check
        // again per frame without reopening or decoding any map at handshake.
        authored.request()?;
        return serve_frames(format, size, || renderer.render_once(authored.request()?));
    }
    #[cfg(feature = "toml-runtime")]
    return Err(invalid("a shipping frame worker needs --scene SCENE.toml"));
    #[cfg(not(feature = "toml-runtime"))]
    serve_legacy(args, format, &mut renderer)
}

#[cfg(not(feature = "toml-runtime"))]
fn serve_legacy(
    args: &[String],
    format: WireFormat,
    renderer: &mut warm::WarmRenderer,
) -> io::Result<()> {
    let args: Vec<_> = std::iter::once("--frame-pipe".to_owned())
        .chain(args.iter().cloned())
        .collect();
    let parse = |warn: fn(&str)| {
        let opts = Options::parse_for(&args, Purpose::Command, warn)?
            .ok_or_else(|| invalid("expected one in-memory desktop scene"))?;
        if !opts.pipe
            || opts.marker_bounds.is_some()
            || opts.illuminated_map.is_some()
            || opts.generate_scattering.is_some()
            || opts.print_ephemeris
        {
            return Err(invalid("frame worker does not allow extra output"));
        }
        Ok(opts)
    };
    // Validate before advertising protocol readiness; defer diagnostics to each frame.
    parse(|_: &str| {})?;
    let size = dimensions(&args[1])?;
    serve_frames(format, size, || {
        let mut opts = parse(|message| eprintln!("Warning: {message}"))?;
        let frame = renderer.render_pipe(&mut opts)?;
        assemble_output_canvas(&opts, frame)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_HEADER: [u8; 16] = *b"XPW1\x01\0\0\0\0\0\0\x20\0\0\0\x10";

    #[test]
    fn good_failed_then_good_keeps_frame_boundaries() {
        let mut n = 0;
        let mut errors = 0;
        let mut output = Vec::new();
        run(
            TEST_HEADER,
            &b"FFF"[..],
            &mut output,
            || {
                n += 1;
                match n {
                    1 => Ok(vec![1, 2]),
                    2 => Err(io::Error::other("can't decode")),
                    _ => Ok(vec![9]),
                }
            },
            |_| errors += 1,
        )
        .unwrap();
        assert_eq!(&output[..16], &TEST_HEADER);
        assert_eq!(&output[16..], b"\0\0\0\x02\x01\x02\0\0\0\0\0\0\0\x01\x09");
        assert_eq!(errors, 1);
    }

    #[test]
    fn invalid_request_cannot_emit_a_frame() {
        let mut output = Vec::new();
        let e = run(
            TEST_HEADER,
            &b"?"[..],
            &mut output,
            || panic!("unexpected render"),
            |_| {},
        )
        .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert_eq!(output, TEST_HEADER);
    }

    #[test]
    fn caller_can_end_on_eof_without_rendering() {
        let mut output = Vec::new();
        run(
            TEST_HEADER,
            &b""[..],
            &mut output,
            || panic!("unexpected render"),
            |_| {},
        )
        .unwrap();
        assert_eq!(output, TEST_HEADER);
    }

    #[test]
    fn header_identifies_format_dimensions_and_version() {
        assert_eq!(header(WireFormat::PngRgb8, (32, 16)), TEST_HEADER);
        let raw = header(WireFormat::RawRgbx8, (32, 16));
        assert_eq!(raw[4], 2);
        assert_eq!(&raw[5..], &TEST_HEADER[5..]);
    }

    #[test]
    fn frame_buffer_checks_budget_and_accumulates() {
        let mut b = FrameBuffer::default();
        b.write_all(b"one").unwrap();
        b.write_all(b"two").unwrap();
        assert_eq!(b.finish(), b"onetwo");
        // A same-byte input from a shared test buffer avoids a separate large allocation.
        let over = vec![0; MAX_FRAME_BYTES + 1];
        let mut b = FrameBuffer::default();
        assert_eq!(
            b.write_all(&over).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(b.finish().is_empty());
    }
}
