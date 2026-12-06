//! Bounded RGB PNG I/O for renderer parity fixtures.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use crate::{
    image::resample::{AreaRows, SampleSpace},
    raster::RgbImage,
};
use std::io::{self, BufRead, Seek, Write};

/// Reads an RGB8 PNG with an explicit maximum decoded byte count.
///
/// Other PNG color types are not implemented at this stage of the port.
pub fn read_rgb8(input: impl BufRead + Seek, max_decoded_bytes: usize) -> io::Result<RgbImage> {
    let mut decoder = png::Decoder::new(input);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let info = reader.info();
    if info.color_type != png::ColorType::Rgb
        || info.bit_depth != png::BitDepth::Eight
        || info.animation_control.is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a still RGB8 PNG",
        ));
    }
    let (width, height) = (info.width, info.height);
    let len = RgbImage::rgb_byte_count(width, height)
        .filter(|&size| size <= max_decoded_bytes)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PNG exceeds the decoded byte limit",
            )
        })?;
    if reader.output_buffer_size() != Some(len) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected PNG output size",
        ));
    }
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).map_err(io::Error::other)?;
    pixels.resize(len, 0);
    let out = reader.next_frame(&mut pixels).map_err(io::Error::other)?;
    if out.buffer_size() != len || out.width != width || out.height != height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected PNG frame size",
        ));
    }
    reader.finish().map_err(io::Error::other)?;
    RgbImage::from_rgb_bytes(width, height, pixels)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid decoded dimensions"))
}

/// Encodes RGB8 pixels. Exact color samples, not PNG compression bytes, are the contract.
pub fn write_rgb8(output: impl Write, image: &RgbImage) -> io::Result<()> {
    encode_rgb8(output, image, None)
}

pub(crate) fn write_pipe_rgb8(output: impl Write, image: &RgbImage) -> io::Result<()> {
    encode_rgb8(output, image, pipe_compression(image.rgb_bytes().len()))
}

// The macOS consumer accepts up to 64 MiB of PNG. Leave room for encoding
// overhead; near that limit keep the existing tighter compression.
fn pipe_compression(rgb_bytes: usize) -> Option<png::Compression> {
    if rgb_bytes <= 60 * 1024 * 1024 {
        Some(png::Compression::Fast)
    } else {
        None
    }
}

fn encode_rgb8(
    output: impl Write,
    image: &RgbImage,
    compression: Option<png::Compression>,
) -> io::Result<()> {
    let (width, height) = image.dimensions();
    let mut encoder = png::Encoder::new(output, width, height);
    if let Some(compression) = compression {
        encoder.set_compression(compression);
    }
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer
        .write_image_data(image.rgb_bytes())
        .map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}

/// Decodes color samples for an opaque surface map, discarding alpha.
///
/// Indexed and low-bit grayscale samples are expanded, and 16-bit samples
/// use their high byte. For an unadorned 8-bit grayscale map, an exact
/// power-of-two reduction can stream to the requested dimensions rather
/// than allocating a full-size RGB image. Other size changes remain the
/// responsibility of the overlay resampler. For APNG, read only the
/// default image, as the reference does. `max_rgb_bytes` bounds the
/// output; full-frame decode scratch is separately checked against the
/// same limit.
pub fn read_map_rgb(
    input: impl BufRead + Seek,
    target: Option<(u32, u32)>,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    read_map(input, target, None, max_rgb_bytes)
}

pub(crate) fn read_map_area(
    input: impl BufRead + Seek,
    target: (u32, u32),
    space: SampleSpace,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    read_map(input, Some(target), Some(space), max_rgb_bytes)
}

fn read_map(
    input: impl BufRead + Seek,
    target: Option<(u32, u32)>,
    space: Option<SampleSpace>,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    let mut decoder = png::Decoder::new(input);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let info = reader.info();
    let (width, height, interlaced) = (info.width, info.height, info.interlaced);
    // Mirror the release's per-image limits before allocating even if the
    // requested reduction would make the result small.
    if width == 0
        || height == 0
        || width > 32_768
        || height > 32_768
        || u64::from(width) * u64::from(height) > 256 * 1024 * 1024
    {
        return Err(invalid("PNG map exceeds reference dimension limits"));
    }
    let step = target
        .filter(|_| {
            space.is_none()
                && !interlaced
                && info.color_type == png::ColorType::Grayscale
                && info.bit_depth == png::BitDepth::Eight
                && info.trns.is_none()
        })
        .filter(|&(w, h)| w != 0 && h != 0 && width % w == 0 && height % h == 0)
        .map(|(w, h)| (width / w, height / h))
        .filter(|&(x, y)| x == y && x >= 2 && x.is_power_of_two())
        .map_or(1, |(x, _)| x);
    let (color, depth) = reader.output_color_type();
    if depth != png::BitDepth::Eight {
        return Err(invalid("PNG map did not normalize to eight bits"));
    }
    let channels = match color {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(invalid("PNG palette was not expanded")),
    };
    if let Some((space, target)) = space.zip(target).filter(|&(_, (w, h))| {
        !interlaced && w <= width && h <= height && (w, h) != (width, height)
    }) {
        let mut area = AreaRows::new((width, height), target, space, max_rgb_bytes)
            .ok_or_else(|| invalid("PNG map exceeds area-filter budget"))?;
        for _ in 0..height {
            let row = reader
                .next_row()
                .map_err(io::Error::other)?
                .ok_or_else(|| invalid("PNG map ended before all rows were decoded"))?;
            let line = row.data();
            if line.len() != width as usize * channels {
                return Err(invalid("PNG map has an unexpected row size"));
            }
            area.push(|x| {
                let i = x * channels;
                if channels <= 2 {
                    [line[i]; 3]
                } else {
                    [line[i], line[i + 1], line[i + 2]]
                }
            })
            .ok_or_else(|| invalid("PNG map has unexpected row count"))?;
        }
        reader.finish().map_err(io::Error::other)?;
        return area
            .finish()
            .ok_or_else(|| invalid("PNG map has unexpected area-filter dimensions"));
    }
    let (out_w, out_h) = (width / step, height / step);
    let len = RgbImage::rgb_byte_count(out_w, out_h)
        .filter(|&n| n <= max_rgb_bytes)
        .ok_or_else(|| invalid("PNG map exceeds output byte limit"))?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).map_err(io::Error::other)?;
    let copy = |pixels: &mut Vec<u8>, source: &[u8]| {
        for px in source.chunks_exact(channels).step_by(step as usize) {
            if channels <= 2 {
                pixels.extend_from_slice(&[px[0]; 3]);
            } else {
                pixels.extend_from_slice(&px[..3]);
            }
        }
    };
    if interlaced {
        let bytes = reader
            .output_buffer_size()
            .filter(|&n| n <= max_rgb_bytes)
            .ok_or_else(|| invalid("interlaced PNG map exceeds full-frame decode budget"))?;
        let mut full = Vec::new();
        full.try_reserve_exact(bytes).map_err(io::Error::other)?;
        full.resize(bytes, 0);
        let frame = reader.next_frame(&mut full).map_err(io::Error::other)?;
        copy(&mut pixels, &full[..frame.buffer_size()]);
    } else {
        for row in 0..height {
            let line = reader
                .next_row()
                .map_err(io::Error::other)?
                .ok_or_else(|| invalid("PNG map ended before all rows were decoded"))?;
            let line = line.data();
            if line.len() != width as usize * channels {
                return Err(invalid("PNG map has an unexpected row size"));
            }
            if row % step == 0 {
                copy(&mut pixels, line);
            }
        }
    }
    reader.finish().map_err(io::Error::other)?;
    RgbImage::from_rgb_bytes(out_w, out_h, pixels)
        .ok_or_else(|| invalid("PNG map has unexpected decoded dimensions"))
}

/// Reads the default PNG image into RGBA8 like libpng's
/// expand/strip16/gray-to-RGB path. Extra APNG frames do not affect it.
/// A sprite without alpha or a transparency entry is fully opaque.
pub fn read_rgba8(
    input: impl BufRead + Seek,
    max_decoded_bytes: usize,
) -> io::Result<crate::annotation::RgbaImage> {
    use crate::annotation::{len_rgba, RgbaImage};
    let invalid = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
    let mut decoder = png::Decoder::new(input);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let info = reader.info();
    if info.width > 32768 || info.height > 32768 {
        return Err(invalid("unsupported PNG image"));
    }
    let len = len_rgba(info.width, info.height)
        .filter(|&len| len <= max_decoded_bytes)
        .ok_or_else(|| invalid("RGBA image exceeds decode limit or dimensions are invalid"))?;
    let decoded = reader
        .output_buffer_size()
        .filter(|&n| n <= len)
        .ok_or_else(|| invalid("invalid PNG decode dimensions"))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(decoded).map_err(io::Error::other)?;
    bytes.resize(decoded, 0);
    let frame = reader.next_frame(&mut bytes).map_err(io::Error::other)?;
    reader.finish().map_err(io::Error::other)?;
    if frame.bit_depth != png::BitDepth::Eight {
        return Err(invalid("PNG did not normalize to 8-bit channels"));
    }
    let w = frame.width;
    let h = frame.height;
    bytes.truncate(frame.buffer_size());
    let rgba = if frame.color_type == png::ColorType::Rgba {
        bytes
    } else {
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(len).map_err(io::Error::other)?;
        match frame.color_type {
            png::ColorType::Grayscale => {
                for v in bytes {
                    rgba.extend([v, v, v, 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for v in bytes.chunks_exact(2) {
                    rgba.extend([v[0], v[0], v[0], v[1]]);
                }
            }
            png::ColorType::Rgb => {
                for v in bytes.chunks_exact(3) {
                    rgba.extend([v[0], v[1], v[2], 255]);
                }
            }
            _ => return Err(invalid("unexpected expanded PNG color type")),
        }
        rgba
    };
    RgbaImage::from_rgba(w, h, rgba).ok_or_else(|| invalid("unexpected RGBA frame shape"))
}

/// Writes the stored RGBA values without unpremultiplying them.
pub fn write_rgba8(output: impl Write, image: &crate::annotation::RgbaImage) -> io::Result<()> {
    let (w, h) = image.dimensions();
    let mut encoder = png::Encoder::new(output, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer
        .write_image_data(image.rgba_bytes())
        .map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_compression_reserves_headroom_below_the_consumer_limit() {
        assert!(matches!(
            pipe_compression(5120 * 2880 * 3),
            Some(png::Compression::Fast)
        ));
        assert!(matches!(
            pipe_compression(60 * 1024 * 1024),
            Some(png::Compression::Fast)
        ));
        assert!(pipe_compression(60 * 1024 * 1024 + 1).is_none());
    }
}

#[cfg(test)]
mod area_tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn area_decode_streams_rgb_rgba_gray_and_indexed_rows_under_full_image_budget() {
        for (color, source) in [
            (
                png::ColorType::Rgb,
                vec![0, 0, 0, 255, 255, 255, 255, 255, 255],
            ),
            (
                png::ColorType::Rgba,
                vec![0, 0, 0, 255, 255, 255, 255, 0, 255, 255, 255, 255],
            ),
            (png::ColorType::Grayscale, vec![0, 255, 255]),
            (png::ColorType::Indexed, vec![0, 1, 1]),
        ] {
            let mut file = Vec::new();
            let mut enc = png::Encoder::new(&mut file, 3, 2);
            enc.set_color(color);
            if color == png::ColorType::Indexed {
                enc.set_palette(vec![0, 0, 0, 255, 255, 255]);
                enc.set_trns(vec![255, 0]);
            }
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&source.repeat(2)).unwrap();
            writer.finish().unwrap();

            assert!(read_map_rgb(Cursor::new(&file), None, 6).is_err());
            let reduced = read_map_area(Cursor::new(&file), (2, 1), SampleSpace::Srgb, 6).unwrap();
            assert_eq!(
                reduced.rgb_bytes(),
                &[[156; 3], [255; 3]].concat(),
                "{color:?}"
            );
            let reduced = read_map_area(Cursor::new(&file), (2, 1), SampleSpace::Data, 6).unwrap();
            assert_eq!(
                reduced.rgb_bytes(),
                &[[85; 3], [255; 3]].concat(),
                "{color:?}"
            );
            let decoded = read_map_rgb(Cursor::new(&file), None, 18).unwrap();
            assert_eq!(
                decoded.resized_linear_area(2, 1, 6).unwrap().rgb_bytes(),
                &[[156; 3], [255; 3]].concat(),
                "{color:?}"
            );
            assert!(read_map_area(Cursor::new(&file), (2, 1), SampleSpace::Srgb, 5).is_err());
            assert!(read_map_area(
                Cursor::new(&file[..file.len() - 14]),
                (2, 1),
                SampleSpace::Srgb,
                6
            )
            .is_err());
        }
    }
}
