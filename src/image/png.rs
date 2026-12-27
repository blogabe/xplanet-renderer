//! Bounded RGB PNG I/O for renderer parity fixtures.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use crate::{
    image::resample::{AreaRows, LegacyRows, SampleSpace},
    math::Rounding,
    raster::RgbImage,
};
use std::io::{self, BufRead, Seek, Write};

#[path = "png_bands.rs"]
mod bands;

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
    encode_rgb8(output, image, FILE_LEVEL)
}

/// The default balance between size and time, as before bands were used.
const FILE_LEVEL: u32 = 6;

pub(crate) fn write_pipe_rgb8(output: impl Write, image: &RgbImage) -> io::Result<()> {
    encode_rgb8(output, image, pipe_level(image.rgb_bytes().len()))
}

// The macOS consumer accepts up to 64 MiB of PNG. Leave room for encoding
// overhead; near that limit keep the existing tighter compression.
fn pipe_level(rgb_bytes: usize) -> u32 {
    if rgb_bytes <= 60 * 1024 * 1024 {
        1
    } else {
        FILE_LEVEL
    }
}

fn encode_rgb8(output: impl Write, image: &RgbImage, level: u32) -> io::Result<()> {
    encode(
        output,
        image.dimensions(),
        image.rgb_bytes(),
        png::ColorType::Rgb,
        level,
    )
}

fn encode(
    output: impl Write,
    (width, height): (u32, u32),
    pixels: &[u8],
    color: png::ColorType,
    level: u32,
) -> io::Result<()> {
    let mut encoder = png::Encoder::new(output, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    let samples = color.samples();
    for data in bands::image_data(pixels, width as usize * samples, samples, level)? {
        writer
            .write_chunk(png::chunk::IDAT, &data)
            .map_err(io::Error::other)?;
    }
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
    read_map(input, target, None, None, max_rgb_bytes).map(|(image, _)| image)
}

/// Decodes a legacy overlay layer at `target` size, resizing its rows as they
/// arrive. The second value reports whether that bilinear resize was needed;
/// the exact power-of-two gray reduction is part of decoding, not a resize.
/// An interlaced layer is returned at its own size.
pub(crate) fn read_map_layer(
    input: impl BufRead + Seek,
    target: (u32, u32),
    rounding: Rounding,
    max_rgb_bytes: usize,
) -> io::Result<(RgbImage, bool)> {
    read_map(input, Some(target), None, Some(rounding), max_rgb_bytes)
}

/// Reads only the declared dimensions.
pub(crate) fn dimensions(input: impl BufRead + Seek) -> Option<(u32, u32)> {
    let reader = png::Decoder::new(input).read_info().ok()?;
    Some((reader.info().width, reader.info().height))
}

pub(crate) fn read_map_area(
    input: impl BufRead + Seek,
    target: (u32, u32),
    space: SampleSpace,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    read_map(input, Some(target), Some(space), None, max_rgb_bytes).map(|(image, _)| image)
}

fn read_map(
    input: impl BufRead + Seek,
    target: Option<(u32, u32)>,
    space: Option<SampleSpace>,
    resize: Option<Rounding>,
    max_rgb_bytes: usize,
) -> io::Result<(RgbImage, bool)> {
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
            .map(|image| (image, false))
            .ok_or_else(|| invalid("PNG map has unexpected area-filter dimensions"));
    }
    let (out_w, out_h) = (width / step, height / step);
    let len = RgbImage::rgb_byte_count(out_w, out_h)
        .filter(|&n| n <= max_rgb_bytes)
        .ok_or_else(|| invalid("PNG map exceeds output byte limit"))?;
    if let Some((target, rounding)) = target.zip(resize).filter(|&((w, h), _)| {
        !interlaced && step == 1 && w != 0 && h != 0 && (w, h) != (width, height)
    }) {
        let mut rows = LegacyRows::new((width, height), target, channels, rounding, max_rgb_bytes)
            .ok_or_else(|| invalid("could not resize layer"))?;
        for _ in 0..height {
            let line = reader
                .next_row()
                .map_err(io::Error::other)?
                .ok_or_else(|| invalid("PNG map ended before all rows were decoded"))?;
            rows.push(line.data())
                .ok_or_else(|| invalid("PNG map has an unexpected row size"))?;
        }
        reader.finish().map_err(io::Error::other)?;
        return rows
            .finish()
            .map(|image| (image, true))
            .ok_or_else(|| invalid("could not resize layer"));
    }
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
        .map(|image| (image, false))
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
    encode(
        output,
        image.dimensions(),
        image.rgba_bytes(),
        png::ColorType::Rgba,
        FILE_LEVEL,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_compression_reserves_headroom_below_the_consumer_limit() {
        assert_eq!(pipe_level(5120 * 2880 * 3), 1);
        assert_eq!(pipe_level(60 * 1024 * 1024), 1);
        assert_eq!(pipe_level(60 * 1024 * 1024 + 1), FILE_LEVEL);
    }

    /// Inflate the joined image data as one zlib stream, which also checks the
    /// combined Adler-32 that the PNG decoder ignores by default.
    fn inflate_image_data(mut file: &[u8]) -> io::Result<Vec<u8>> {
        let mut stream = Vec::new();
        file = &file[8..];
        while let [a, b, c, d, rest @ ..] = file {
            let length = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
            if rest.starts_with(b"IDAT") {
                stream.extend_from_slice(&rest[4..][..length]);
            }
            file = &rest[length + 8..];
        }
        let mut samples = Vec::new();
        let mut decoder = flate2::read::ZlibDecoder::new(stream.as_slice());
        io::Read::read_to_end(&mut decoder, &mut samples)?;
        assert_eq!(decoder.total_in(), stream.len() as u64);
        // Prove that this decoder does reject a wrong checksum.
        *stream.last_mut().unwrap() ^= 1;
        let mut decoder = flate2::read::ZlibDecoder::new(stream.as_slice());
        assert!(io::Read::read_to_end(&mut decoder, &mut Vec::new()).is_err());
        Ok(samples)
    }

    #[test]
    fn banded_files_decode_to_the_same_samples() {
        let mut seed = 1u32;
        for (w, h) in [(1, 1), (2, 3), (640, 480), (1500, 900), (4000, 300)] {
            // Smooth, noisy and flat areas exercise every filter.
            let mut pixel = |i: usize| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                match (i / 5000) % 3 {
                    0 => (i / 40) as u8,
                    1 => (seed >> 24) as u8,
                    _ => 7,
                }
            };
            let rgb: Vec<u8> = (0..w * h * 3).map(&mut pixel).collect();
            let rgba: Vec<u8> = (0..w * h * 4).map(&mut pixel).collect();
            let rgb = RgbImage::from_rgb_bytes(w as u32, h as u32, rgb).unwrap();
            let rgba = crate::annotation::RgbaImage::from_rgba(w as u32, h as u32, rgba).unwrap();
            for level in [1, FILE_LEVEL] {
                let mut file = Vec::new();
                encode_rgb8(&mut file, &rgb, level).unwrap();
                assert!(read_rgb8(io::Cursor::new(&file), usize::MAX).unwrap() == rgb);
                assert_eq!(inflate_image_data(&file).unwrap().len(), h * (w * 3 + 1));
            }
            let mut file = Vec::new();
            write_rgba8(&mut file, &rgba).unwrap();
            assert!(read_rgba8(io::Cursor::new(&file), usize::MAX).unwrap() == rgba);
            assert_eq!(inflate_image_data(&file).unwrap().len(), h * (w * 4 + 1));
        }
    }
}

#[cfg(test)]
mod layer_tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn streamed_layers_match_decoding_first_and_resizing_afterwards() {
        use png::{BitDepth, ColorType};
        for (color, depth, sample_bytes) in [
            (ColorType::Grayscale, BitDepth::Eight, 1),
            (ColorType::GrayscaleAlpha, BitDepth::Eight, 2),
            (ColorType::Rgb, BitDepth::Eight, 3),
            (ColorType::Rgba, BitDepth::Eight, 4),
            (ColorType::Indexed, BitDepth::Eight, 1),
            (ColorType::Grayscale, BitDepth::Sixteen, 2),
            (ColorType::Rgb, BitDepth::Sixteen, 6),
            (ColorType::Rgba, BitDepth::Sixteen, 8),
        ] {
            for (w, h) in [(1, 1), (3, 2), (17, 9), (40, 33)] {
                let pixels: Vec<u8> = (0..w as usize * h as usize * sample_bytes)
                    .map(|i| ((i * 37 + i / 5 * 11) % 256) as u8)
                    .collect();
                let mut file = Vec::new();
                let mut encoder = png::Encoder::new(&mut file, w, h);
                encoder.set_color(color);
                encoder.set_depth(depth);
                if color == ColorType::Indexed {
                    encoder.set_palette(
                        (0..=255)
                            .flat_map(|i| [i, 255 - i, i / 3])
                            .collect::<Vec<u8>>(),
                    );
                    encoder.set_trns((0..=255).rev().collect::<Vec<u8>>());
                }
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&pixels)
                    .unwrap();
                let full = read_map_rgb(Cursor::new(&file), None, usize::MAX).unwrap();
                for target in [(1, 1), (2, 7), (16, 8), (17, 9), (50, 21), (61, 70)] {
                    for rounding in [Rounding::Shipping, Rounding::Diagnostic] {
                        let expected = read_map_rgb(Cursor::new(&file), Some(target), usize::MAX)
                            .unwrap()
                            .resized_legacy(target.0, target.1, rounding, usize::MAX)
                            .unwrap();
                        let (actual, resized) =
                            read_map_layer(Cursor::new(&file), target, rounding, usize::MAX)
                                .unwrap();
                        assert!(
                            actual == expected,
                            "{color:?} {depth:?} {w}x{h} -> {target:?} {rounding:?}"
                        );
                        assert!(resized == (full.dimensions() != target));
                    }
                }
                // A truncated layer fails even when its last rows are unused.
                assert!(read_map_layer(
                    Cursor::new(&file[..file.len() - 14]),
                    (1, 1),
                    Rounding::Shipping,
                    usize::MAX
                )
                .is_err());
            }
        }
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
