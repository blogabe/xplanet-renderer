//! Bounded, indexed GIF support with the 1.6.2 static-map and palette semantics.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    clippy::manual_is_multiple_of,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]
#![allow(
    clippy::useless_conversion,
    reason = "Keep the existing decoder conversion expressions."
)]

use crate::raster::RgbImage;
use core::num::NonZeroU64;
use std::{
    borrow::Cow,
    io::{self, Read, Write},
};

fn invalid(detail: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, detail)
}

fn sample_interval(size: (u32, u32), target: Option<(u32, u32)>) -> u32 {
    target
        .filter(|&(w, h)| w != 0 && h != 0 && size.0 % w == 0 && size.1 % h == 0)
        .map(|(w, h)| (size.0 / w, size.1 / h))
        .filter(|&(a, b)| a == b && a >= 2 && a.is_power_of_two())
        .map_or(1, |(step, _)| step)
}

/// Read a logical screen, applying all frame rectangles as opaque palette
/// patches. Only a single decoded index row is held outside the final image.
pub fn read_map(
    input: impl Read,
    target: Option<(u32, u32)>,
    max_rgb: usize,
) -> io::Result<RgbImage> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.check_frame_consistency(true);
    options.set_memory_limit(gif::MemoryLimit::Bytes(
        NonZeroU64::new(max_rgb as u64).ok_or_else(|| invalid("GIF decode budget is zero"))?,
    ));
    let mut decoder = options.read_info(input).map_err(io::Error::other)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    if width == 0
        || height == 0
        || width > 32768
        || height > 32768
        || u64::from(width) * u64::from(height) > 256 * 1024 * 1024
    {
        return Err(invalid("GIF logical screen exceeds the release bounds"));
    }
    let step = sample_interval((width, height), target);
    let (output_w, output_h) = (width / step, height / step);
    let len = RgbImage::rgb_byte_count(output_w, output_h)
        .filter(|&n| n <= max_rgb)
        .ok_or_else(|| invalid("GIF decoded image exceeds the byte limit"))?;
    let background = decoder
        .bg_color()
        .zip(decoder.global_palette())
        .and_then(|(i, p)| p.get(3 * i..3 * i + 3))
        .map(|v| <[u8; 3]>::try_from(v).unwrap_or([0; 3]))
        .unwrap_or([0; 3]);
    let mut rgb = Vec::new();
    let mut row = Vec::new();
    let mut frames = 0usize;
    while let Some(frame) = decoder.next_frame_info().map_err(io::Error::other)? {
        let (left, top, w, h, interlaced) = (
            u32::from(frame.left),
            u32::from(frame.top),
            u32::from(frame.width),
            u32::from(frame.height),
            frame.interlaced,
        );
        if w == 0 || h == 0 || left + w > width || top + h > height {
            return Err(invalid("GIF frame is outside its logical screen"));
        }
        if frames == 4096 {
            return Err(invalid("GIF frame count exceeds the decode limit"));
        }
        if rgb.is_empty() {
            rgb.try_reserve_exact(len).map_err(io::Error::other)?;
            rgb.resize(len, 0);
            if (w, h) != (width, height) && background != [0; 3] {
                for dst in rgb.chunks_exact_mut(3) {
                    dst.copy_from_slice(&background);
                }
            }
        }
        let colors = decoder.palette().map_err(io::Error::other)?.to_vec();
        row.resize(w as usize, 0);
        let passes: &[(u32, u32)] = if interlaced {
            &[(0, 8), (4, 8), (2, 4), (1, 2)]
        } else {
            &[(0, 1)]
        };
        for (first, jump) in passes {
            for y in (*first..h).step_by(*jump as usize) {
                if !decoder.fill_buffer(&mut row).map_err(io::Error::other)? {
                    return Err(invalid("GIF frame ended before all rows"));
                }
                let screen_y = top + y;
                for (x, &index) in row.iter().enumerate() {
                    let color = colors
                        .get(3 * usize::from(index)..3 * usize::from(index) + 3)
                        .ok_or_else(|| invalid("GIF frame index is outside its palette"))?;
                    let screen_x = left + x as u32;
                    if screen_x % step == 0 && screen_y % step == 0 {
                        let dst = 3
                            * ((screen_y / step) as usize * output_w as usize
                                + (screen_x / step) as usize);
                        rgb[dst..dst + 3].copy_from_slice(color);
                    }
                }
            }
        }
        frames += 1;
    }
    RgbImage::from_rgb_bytes(output_w, output_h, rgb)
        .ok_or_else(|| invalid("GIF has no complete image frame"))
}

fn cell(rgb: &[u8]) -> usize {
    (usize::from(rgb[0] >> 3) << 10) | (usize::from(rgb[1] >> 3) << 5) | usize::from(rgb[2] >> 3)
}
fn component(cell: usize, axis: usize) -> u8 {
    ((cell >> [10, 5, 0][axis]) & 31) as u8
}

struct Region {
    cells: Vec<usize>,
    min: [u8; 3],
    span: [u8; 3],
    split_weight: u64,
}

fn legacy_palette(image: &RgbImage) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let mut counts = vec![0_u64; 32768];
    for px in image.rgb_bytes().chunks_exact(3) {
        counts[usize::from(cell(px))] += 1;
    }
    let present = counts
        .iter()
        .enumerate()
        .filter(|(_, count)| **count != 0)
        .map(|(i, _)| i)
        .collect();
    let mut regions = vec![Region {
        cells: present,
        min: [0; 3],
        span: [255; 3],
        split_weight: (image.rgb_bytes().len() / 3) as u64,
    }];
    while regions.len() < 256 {
        let mut best = None;
        for (i, region) in regions
            .iter()
            .enumerate()
            .filter(|(_, r)| r.cells.len() > 1)
        {
            for (axis, &span) in region.span.iter().enumerate() {
                if best.is_none_or(|(largest, _, _)| span > largest) {
                    best = Some((span, i, axis));
                }
            }
        }
        let Some((_, i, axis)) = best else {
            break;
        };
        let left = &mut regions[i];
        // The original leaves ties to the host C sorting implementation.
        xplanet_native_math::sort_palette_cells(&mut left.cells, axis);
        let (mut index, mut mass) = (1, counts[usize::from(left.cells[0])]);
        let mut left_of_median = (left.split_weight / 2).wrapping_sub(mass) as i64;
        while index + 1 < left.cells.len() {
            let next = counts[usize::from(left.cells[index])];
            left_of_median -= next as i64;
            if left_of_median < 0 {
                break;
            }
            mass += next;
            index += 1;
        }
        let mut right = Region {
            cells: left.cells.split_off(index),
            min: left.min,
            span: left.span,
            split_weight: mass,
        };
        // The original carries *left* mass in the new right region and
        // subtracts it from the remaining region. Preserve the bookkeeping.
        left.split_weight = left.split_weight.wrapping_sub(mass);
        let left_end = component(*left.cells.last().expect("nonempty split"), axis) * 8;
        let right_start = component(right.cells[0], axis) * 8;
        right.span[axis] = right.min[axis]
            .wrapping_add(right.span[axis])
            .wrapping_sub(right_start);
        right.min[axis] = right_start;
        left.span[axis] = left_end.wrapping_sub(left.min[axis]);
        regions.push(right);
    }
    let mut palette = vec![0; 3 * 256];
    let mut index = vec![0; 32768];
    for (i, region) in regions.into_iter().enumerate() {
        let average = |a| {
            region
                .cells
                .iter()
                .map(|&v| usize::from(component(v, a)))
                .sum::<usize>()
                * 8
                / region.cells.len()
        };
        for a in 0..3 {
            palette[3 * i + a] = average(a) as u8;
        }
        for v in region.cells {
            index[usize::from(v)] = i as u8;
        }
    }
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(image.rgb_bytes().len() / 3)
        .map_err(io::Error::other)?;
    pixels.extend(
        image
            .rgb_bytes()
            .chunks_exact(3)
            .map(|p| index[usize::from(cell(p))]),
    );
    Ok((palette, pixels))
}

/// Encode a single GIF image with a legacy 256-entry indexed color table.
pub fn write_rgb(output: impl Write, image: &RgbImage) -> io::Result<()> {
    let (w, h) = image.dimensions();
    let w = u16::try_from(w).map_err(io::Error::other)?;
    let h = u16::try_from(h).map_err(io::Error::other)?;
    let (palette, pixels) = legacy_palette(image)?;
    let mut encoder = gif::Encoder::new(output, w, h, &palette).map_err(io::Error::other)?;
    encoder
        .write_frame(&gif::Frame {
            width: w,
            height: h,
            buffer: Cow::Owned(pixels),
            ..gif::Frame::default()
        })
        .map_err(io::Error::other)?;
    encoder.into_inner().map_err(io::Error::other)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logical_canvas_uses_background_and_preserves_reduced_patch_origin() {
        let mut input = Vec::new();
        {
            let mut g = gif::Encoder::new(&mut input, 8, 6, &[21, 47, 86, 120, 24, 90]).unwrap();
            g.write_frame(&gif::Frame {
                left: 3,
                top: 1,
                width: 3,
                height: 3,
                transparent: Some(1),
                buffer: Cow::Owned(vec![1; 9]),
                ..gif::Frame::default()
            })
            .unwrap();
            g.into_inner().unwrap();
        }
        let map = read_map(&input[..], Some((4, 3)), 36).unwrap();
        assert_eq!(map.dimensions(), (4, 3));
        assert_eq!(&map.rgb_bytes()[3 * (4 + 2)..3 * (4 + 3)], &[120, 24, 90]);
        assert_eq!(&map.rgb_bytes()[..3], &[21, 47, 86]);
    }
}
