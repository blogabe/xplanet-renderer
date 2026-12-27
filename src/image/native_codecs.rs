//! Optional codecs for Earth surface and weather maps.

#[cfg(feature = "tiff-codec")]
use crate::image::resample::SampleSpace;
use crate::raster::RgbImage;
use std::io;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn check_extent(w: u32, h: u32, ceiling: usize) -> io::Result<usize> {
    if w > 32_768 || h > 32_768 || u64::from(w) * u64::from(h) > 256 * 1024 * 1024 {
        return Err(invalid("map exceeds reference dimension limits"));
    }
    RgbImage::rgb_byte_count(w, h)
        .filter(|&n| n <= ceiling)
        .ok_or_else(|| invalid("map exceeds output byte limit"))
}

/// Decodes top-left, 8-bit RGB TIFF (including LZW) with bounded output.
///
/// Other TIFF color models and orientation tags are not qualified yet.
#[cfg(feature = "tiff-codec")]
pub fn read_tiff_rgb(
    input: impl io::Read + io::Seek,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    read_tiff(input, None, max_rgb_bytes)
}

#[cfg(all(feature = "tiff-codec", feature = "png-codec"))]
pub(crate) fn read_tiff_area(
    input: impl io::Read + io::Seek,
    target: (u32, u32),
    space: SampleSpace,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    read_tiff(input, Some((target, space)), max_rgb_bytes)
}

#[cfg(feature = "tiff-codec")]
fn read_tiff(
    input: impl io::Read + io::Seek,
    target: Option<((u32, u32), SampleSpace)>,
    max_rgb_bytes: usize,
) -> io::Result<RgbImage> {
    use crate::image::resample::AreaRows;
    use tiff::{
        decoder::{ChunkType, Decoder, DecodingResult, Limits},
        tags::Tag,
        ColorType,
    };
    let mut limits = Limits::default();
    limits.decoding_buffer_size = limits.decoding_buffer_size.min(max_rgb_bytes);
    limits.intermediate_buffer_size = limits.intermediate_buffer_size.min(max_rgb_bytes);
    let mut decoder = Decoder::new(input)
        .map_err(io::Error::other)?
        .with_limits(limits);
    let (w, h) = decoder.dimensions().map_err(io::Error::other)?;
    check_extent(w, h, usize::MAX)?;
    if decoder.colortype().map_err(io::Error::other)? != ColorType::RGB(8)
        || decoder
            .find_tag_unsigned::<u16>(Tag::Orientation)
            .map_err(io::Error::other)?
            .is_some_and(|value| value != 1)
    {
        return Err(invalid("expected an eight-bit, top-left RGB TIFF"));
    }
    if let Some((target, space)) = target.filter(|&((dw, dh), _)| {
        decoder.get_chunk_type() == ChunkType::Strip && dw <= w && dh <= h && (dw, dh) != (w, h)
    }) {
        let chunky = decoder
            .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
            .map_err(io::Error::other)?
            .is_none_or(|value| value == 1);
        if chunky {
            // A bounded decoder chunk and two destination-width working rows
            // replace the full-size RGB allocation. Each strip is validated
            // independently, including the final short strip.
            let mut area = AreaRows::new((w, h), target, space, max_rgb_bytes)
                .ok_or_else(|| invalid("TIFF map exceeds area-filter budget"))?;
            let row_bytes = w as usize * 3;
            for strip in 0..decoder.strip_count().map_err(io::Error::other)? {
                let decoded = decoder.read_chunk(strip).map_err(io::Error::other)?;
                let DecodingResult::U8(strip) = decoded else {
                    return Err(invalid("unexpected TIFF strip output format"));
                };
                if strip.is_empty() || strip.len() % row_bytes != 0 {
                    return Err(invalid("TIFF strip has an unexpected row size"));
                }
                for row in strip.chunks_exact(row_bytes) {
                    area.push(|x| [row[3 * x], row[3 * x + 1], row[3 * x + 2]])
                        .ok_or_else(|| invalid("TIFF map has unexpected strip coverage"))?;
                }
            }
            return area
                .finish()
                .ok_or_else(|| invalid("TIFF map has unexpected area-filter dimensions"));
        }
    }
    check_extent(w, h, max_rgb_bytes)?;
    let DecodingResult::U8(pixels) = decoder.read_image().map_err(io::Error::other)? else {
        return Err(invalid("unexpected TIFF output format"));
    };
    RgbImage::from_rgb_bytes(w, h, pixels)
        .ok_or_else(|| invalid("unexpected TIFF output dimensions"))
}

/// Decodes JPEG to RGB via the existing libjpeg-turbo library.
///
/// Using the same codec avoids changing valid grayscale cloud-map pixels
/// in the 1.6.2 parity fixtures. CMYK/YCCK are rejected like the reference.
#[cfg(feature = "jpeg-turbo-codec")]
pub fn read_jpeg_rgb(input: impl io::Read, max_rgb_bytes: usize) -> io::Result<RgbImage> {
    use std::io::Read;
    use turbojpeg::{Colorspace, Decompressor, Image, PixelFormat};
    const INPUT_CAP: u64 = 128 * 1024 * 1024;
    let mut bytes = Vec::new();
    input.take(INPUT_CAP + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > INPUT_CAP {
        return Err(invalid("JPEG exceeds compressed input limit"));
    }
    let mut decoder = Decompressor::new().map_err(io::Error::other)?;
    let header = decoder.read_header(&bytes).map_err(io::Error::other)?;
    if matches!(header.colorspace, Colorspace::CMYK | Colorspace::YCCK) {
        return Err(invalid("CMYK and YCCK are not supported for JPEG maps"));
    }
    let w = u32::try_from(header.width).map_err(io::Error::other)?;
    let h = u32::try_from(header.height).map_err(io::Error::other)?;
    let len = check_extent(w, h, max_rgb_bytes)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).map_err(io::Error::other)?;
    pixels.resize(len, 0);
    let output = Image {
        pixels: pixels.as_mut_slice(),
        width: w as usize,
        height: h as usize,
        pitch: w as usize * 3,
        format: PixelFormat::RGB,
    };
    decoder
        .decompress(&bytes, output)
        .map_err(io::Error::other)?;
    RgbImage::from_rgb_bytes(w, h, pixels)
        .ok_or_else(|| invalid("unexpected JPEG output dimensions"))
}

/// Reads only the declared dimensions of a TIFF.
#[cfg(feature = "tiff-codec")]
pub(crate) fn tiff_dimensions(input: impl io::Read + io::Seek) -> Option<(u32, u32)> {
    tiff::decoder::Decoder::new(input).ok()?.dimensions().ok()
}

/// Reads only the declared dimensions of a JPEG whose frame header comes
/// early in the file, as it does unless large metadata precedes it.
#[cfg(feature = "jpeg-turbo-codec")]
pub(crate) fn jpeg_dimensions(input: impl io::Read) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut bytes = Vec::new();
    input.take(256 * 1024).read_to_end(&mut bytes).ok()?;
    let header = turbojpeg::Decompressor::new()
        .ok()?
        .read_header(&bytes)
        .ok()?;
    Some((
        header.width.try_into().ok()?,
        header.height.try_into().ok()?,
    ))
}

/// Write an eight-bit RGB TIFF, without compression.
#[cfg(feature = "tiff-codec")]
pub fn write_tiff_rgb(output: impl io::Write + io::Seek, image: &RgbImage) -> io::Result<()> {
    use tiff::encoder::{colortype::RGB8, TiffEncoder};
    let (w, h) = image.dimensions();
    let mut encoder = TiffEncoder::new(output).map_err(io::Error::other)?;
    let mut raster = encoder.new_image::<RGB8>(w, h).map_err(io::Error::other)?;
    raster
        .rows_per_strip((8192 / (w * 3)).max(1))
        .map_err(io::Error::other)?;
    raster
        .write_data(image.rgb_bytes())
        .map_err(io::Error::other)
}

/// Write JPEG using 1.6.2's default 4:2:0 sampling and baseline quality limits.
#[cfg(feature = "jpeg-turbo-codec")]
pub fn write_jpeg_rgb(
    mut output: impl io::Write,
    image: &RgbImage,
    quality: i32,
) -> io::Result<()> {
    use turbojpeg::{Image, PixelFormat, Subsamp};
    let (width, height) = image.dimensions();
    let raster = Image {
        pixels: image.rgb_bytes(),
        width: width as usize,
        height: height as usize,
        pitch: width as usize * 3,
        format: PixelFormat::RGB,
    };
    let encoded = turbojpeg::compress(raster, quality.clamp(1, 100), Subsamp::Sub2x2)
        .map_err(io::Error::other)?;
    output.write_all(&encoded)
}

#[cfg(all(test, feature = "tiff-codec", feature = "png-codec"))]
mod area_tests {
    use super::*;
    use std::io::Cursor;
    use tiff::encoder::{colortype::RGB8, TiffEncoder};

    #[test]
    fn streams_chunky_tiff_strips_to_the_same_area_output() {
        let mut output = Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut output).unwrap();
        let mut image = enc.new_image::<RGB8>(3, 3).unwrap();
        image.rows_per_strip(2).unwrap();
        image
            .write_data(&[[0; 3], [255; 3], [255; 3]].concat().repeat(3))
            .unwrap();
        let bytes = output.into_inner();
        let budget = 18; // 27-byte full frame, 18-byte first strip, 9-byte final strip.
        assert!(read_tiff_rgb(Cursor::new(&bytes), budget).is_err());
        let reduced =
            read_tiff_area(Cursor::new(&bytes), (2, 1), SampleSpace::Srgb, budget).unwrap();
        assert_eq!(reduced.rgb_bytes(), &[[156; 3], [255; 3]].concat());
        let full = read_tiff_rgb(Cursor::new(&bytes), 27).unwrap();
        assert_eq!(full.resized_linear_area(2, 1, 6).unwrap(), reduced);
    }
}
