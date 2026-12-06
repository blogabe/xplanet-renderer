//! Bounded Netpbm (P1 through P6) decoding and legacy raw PNM output.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use crate::{
    image::resample::{AreaRows, SampleSpace},
    raster::RgbImage,
};
use std::io::{self, BufRead, Write};

fn invalid(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn next(input: &mut impl BufRead) -> io::Result<Option<u8>> {
    let value = input.fill_buf()?.first().copied();
    if value.is_some() {
        input.consume(1);
    }
    Ok(value)
}

fn skip_comment(input: &mut impl BufRead) -> io::Result<()> {
    while let Some(b) = next(input)? {
        if b == b'\n' || b == b'\r' {
            break;
        }
    }
    Ok(())
}

fn decimal(input: &mut impl BufRead) -> io::Result<u32> {
    let first = loop {
        match next(input)? {
            Some(b'#') => skip_comment(input)?,
            Some(b) if b.is_ascii_whitespace() => {}
            Some(b) if b.is_ascii_digit() => break b,
            _ => return Err(invalid("expected a decimal value in PNM")),
        }
    };
    let mut value = u32::from(first - b'0');
    let mut digits = 1u8;
    loop {
        match next(input)? {
            Some(b) if b.is_ascii_digit() => {
                digits += 1;
                if digits > 10 {
                    return Err(invalid("PNM decimal value is too long"));
                }
                value = value
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(u32::from(b - b'0')))
                    .ok_or_else(|| invalid("PNM decimal value exceeds range"))?;
            }
            Some(b'#') => {
                skip_comment(input)?;
                break;
            }
            Some(b) if b.is_ascii_whitespace() => break,
            None => break,
            _ => return Err(invalid("invalid delimiter after PNM decimal value")),
        }
    }
    Ok(value)
}

fn scaled(value: u32, max: u32) -> io::Result<u8> {
    if value > max {
        return Err(invalid("PNM channel exceeds declared range"));
    }
    Ok(((value * 255 + max / 2) / max) as u8)
}

/// Decode a single Netpbm surface. Bitmap bits are inverted into RGB brightness
/// and all other samples are rounded using the declared maximum value.
pub fn read_rgb(input: impl BufRead, max_rgb: usize) -> io::Result<RgbImage> {
    read(input, None, max_rgb)
}

#[cfg(feature = "png-codec")]
pub(crate) fn read_area(
    input: impl BufRead,
    target: (u32, u32),
    space: SampleSpace,
    max_rgb: usize,
) -> io::Result<RgbImage> {
    read(input, Some((target, space)), max_rgb)
}

fn read(
    mut input: impl BufRead,
    target: Option<((u32, u32), SampleSpace)>,
    max_rgb: usize,
) -> io::Result<RgbImage> {
    let mut magic = [0; 3];
    input.read_exact(&mut magic)?;
    if magic[0] != b'P' || !(b'1'..=b'6').contains(&magic[1]) || !magic[2].is_ascii_whitespace() {
        return Err(invalid("invalid Netpbm header"));
    }
    let variant = magic[1] - b'0';
    let (w, h) = (decimal(&mut input)?, decimal(&mut input)?);
    let len = RgbImage::rgb_byte_count(w, h)
        .filter(|&n| w <= 32768 && h <= 32768 && (target.is_none() || n <= 3 * 256 * 1024 * 1024))
        .ok_or_else(|| invalid("PNM decoded image exceeds its bounds"))?;
    let mut area = target
        .filter(|&((dw, dh), _)| dw <= w && dh <= h && (dw, dh) != (w, h))
        .map(|(target, space)| {
            AreaRows::new((w, h), target, space, max_rgb)
                .ok_or_else(|| invalid("PNM decoded image exceeds its bounds"))
        })
        .transpose()?;
    if area.is_none() && len > max_rgb {
        return Err(invalid("PNM decoded image exceeds its bounds"));
    }
    let max = if matches!(variant, 1 | 4) {
        1
    } else {
        decimal(&mut input)?
    };
    if !(1..=65535).contains(&max) {
        return Err(invalid("invalid Netpbm channel range"));
    }
    let mut rgb = Vec::new();
    let mut row = Vec::new();
    if area.is_some() {
        row.try_reserve_exact(w as usize)
            .map_err(io::Error::other)?;
    } else {
        rgb.try_reserve_exact(len).map_err(io::Error::other)?;
    }
    let wide = max > 255;
    let mut raw = vec![0; (w as usize).div_ceil(8)];
    for _ in 0..h {
        if variant == 4 {
            input.read_exact(&mut raw)?;
        }
        for x in 0..w as usize {
            let mut sample = || {
                let n = if variant <= 3 {
                    decimal(&mut input)?
                } else if wide {
                    let mut bytes = [0; 2];
                    input.read_exact(&mut bytes)?;
                    u32::from(u16::from_be_bytes(bytes))
                } else {
                    u32::from(next(&mut input)?.ok_or_else(|| invalid("PNM raster ended early"))?)
                };
                scaled(n, max)
            };
            let pixel = match variant {
                1 => [255 - sample()?; 3],
                4 => [255 - ((raw[x / 8] >> (7 - x % 8)) & 1) * 255; 3],
                2 | 5 => [sample()?; 3],
                _ => [sample()?, sample()?, sample()?],
            };
            if area.is_some() {
                row.push(pixel);
            } else {
                rgb.extend(pixel);
            }
        }
        if let Some(area) = &mut area {
            area.push(|x| row[x])
                .ok_or_else(|| invalid("PNM map has unexpected row count"))?;
            row.clear();
        }
    }
    if let Some(area) = area {
        return area
            .finish()
            .ok_or_else(|| invalid("PNM map has unexpected area-filter dimensions"));
    }
    RgbImage::from_rgb_bytes(w, h, rgb).ok_or_else(|| invalid("PNM has unexpected pixel size"))
}

/// The three binary Netpbm output variants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// Packed one-bit monochrome (P4).
    Bitmap,
    /// One eight-bit gray sample per pixel (P5).
    Gray,
    /// One eight-bit RGB tuple per pixel (P6).
    Color,
}

/// Encode raw Netpbm pixels with 1.6.2's average and bitmap threshold.
pub fn write(mut output: impl Write, image: &RgbImage, kind: Kind) -> io::Result<()> {
    let (w, h) = image.dimensions();
    let average =
        |rgb: &[u8]| ((u16::from(rgb[0]) + u16::from(rgb[1]) + u16::from(rgb[2])) / 3) as u8;
    match kind {
        Kind::Color => {
            write!(output, "P6\n{w} {h}\n255\n")?;
            output.write_all(image.rgb_bytes())
        }
        Kind::Gray => {
            write!(output, "P5\n{w} {h}\n255\n")?;
            let mut line = vec![0; w as usize];
            for input in image.rgb_bytes().chunks_exact(w as usize * 3) {
                for (dst, pixel) in line.iter_mut().zip(input.chunks_exact(3)) {
                    *dst = average(pixel);
                }
                output.write_all(&line)?;
            }
            Ok(())
        }
        Kind::Bitmap => {
            write!(output, "P4\n{w} {h}\n")?;
            let mut line = vec![0; (w as usize).div_ceil(8)];
            for input in image.rgb_bytes().chunks_exact(w as usize * 3) {
                line.fill(0);
                for (i, pixel) in input.chunks_exact(3).enumerate() {
                    if average(pixel) <= 127 {
                        line[i / 8] |= 1 << (7 - i % 8);
                    }
                }
                output.write_all(&line)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_comments_bitmap_bits_and_wide_samples() {
        let a = read_rgb(&b"P1\n#comment\n2 1\n0 1"[..], 6).unwrap();
        assert_eq!(a.rgb_bytes(), &[255, 255, 255, 0, 0, 0]);
        let b = read_rgb(
            &[b"P6\n1 1\n1023\n", &[0, 0, 2, 0, 3, 255][..]].concat()[..],
            3,
        )
        .unwrap();
        assert_eq!(b.rgb_bytes(), &[0, 128, 255]);
        let mut output = Vec::new();
        write(&mut output, &a, Kind::Bitmap).unwrap();
        assert_eq!(read_rgb(&output[..], 6).unwrap().rgb_bytes(), a.rgb_bytes());
    }
}

#[cfg(all(test, feature = "png-codec"))]
mod area_tests {
    use super::*;

    #[test]
    fn streams_binary_wide_and_ascii_map_samples_before_area_filtering() {
        let wide = [
            b"P6\n3 2\n1023\n".as_slice(),
            &[
                0, 0, 0, 0, 0, 0, 3, 255, 3, 255, 3, 255, 3, 255, 3, 255, 3, 255,
            ]
            .repeat(2),
        ]
        .concat();
        let ascii = b"P2\n3 2\n255\n0 255 255\n0 255 255\n".as_slice();
        for source in [&wide[..], ascii] {
            assert!(read_rgb(source, 6).is_err());
            let color = read_area(source, (2, 1), SampleSpace::Srgb, 6).unwrap();
            assert_eq!(color.rgb_bytes(), &[[156; 3], [255; 3]].concat());
            assert!(read_area(source, (2, 1), SampleSpace::Data, 5).is_err());
            assert!(read_area(&source[..source.len() / 2], (2, 1), SampleSpace::Data, 6).is_err());
        }
    }
}
