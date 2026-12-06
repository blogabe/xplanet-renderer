//! Frame types and final canvas composition.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use super::*;
use crate::{image::resample::SampleSpace, raster::MapQuality};

/// Decoded output pixels before any file or frame-pipe encoding.
pub enum SceneFrame {
    /// Packed 8-bit RGB.
    Rgb(RgbImage),
    /// Packed 8-bit RGBA using the renderer's legacy alpha convention.
    Rgba(RgbaImage),
}

impl SceneFrame {
    /// Width and height of the rendered frame in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Rgb(frame) => frame.dimensions(),
            Self::Rgba(frame) => frame.dimensions(),
        }
    }
}

pub(super) type Frame = SceneFrame;

pub(super) fn placement_origin(
    full: (u32, u32),
    sub: (u32, u32),
    at: PlacementOffset,
) -> (i32, i32) {
    (
        at.x + if at.right {
            full.0 as i32 - sub.0 as i32
        } else {
            0
        },
        at.y + if at.bottom {
            full.1 as i32 - sub.1 as i32
        } else {
            0
        },
    )
}

pub(super) fn projected_background(
    opts: &Options,
    palette: &Palette,
    (w, h): (u32, u32),
    _skip: usize,
) -> io::Result<RgbImage> {
    if let Some(name) = &opts.background {
        if let Some(color) = palette.parse(name) {
            return RgbImage::from_rgb_bytes(w, h, color.repeat(w as usize * h as usize))
                .ok_or_else(|| invalid("invalid background dimensions"));
        }
        let file = resolve(&opts.search, "images", Path::new(name));
        let input = match opts.map_quality {
            MapQuality::Legacy => read_surface(&file, None),
            MapQuality::Linear => read_surface_area(&file, (w, h), SampleSpace::Srgb),
        }?;
        return if input.dimensions() == (w, h) {
            Ok(input)
        } else {
            resize_surface(
                &input,
                (w, h),
                opts.map_quality,
                SampleSpace::Srgb,
                Rounding::Shipping,
            )
            .ok_or_else(|| invalid("could not resize background"))
        };
    }
    stars::background_from(
        &mut opts.random.borrow_mut(),
        w,
        h,
        if opts.scene.camera.projection == Projection::Globe {
            0.
        } else {
            opts.star_frequency
        },
    )
    .ok_or_else(|| invalid("invalid background dimensions"))
}

pub(super) fn composite_canvas(
    frame: RgbImage,
    full: (u32, u32),
    offset: PlacementOffset,
    background: RgbImage,
) -> io::Result<RgbImage> {
    let (w, h) = full;
    let (sw, sh) = frame.dimensions();
    let (x, y) = placement_origin(full, (sw, sh), offset);
    if full == (sw, sh) && (x, y) == (0, 0) {
        return Ok(frame);
    }
    let mut data = background.rgb_bytes().to_vec();
    let left = x.max(0);
    let top = y.max(0);
    let right = (x + sw as i32).min(w as i32);
    let bottom = (y + sh as i32).min(h as i32);
    if left < right && top < bottom {
        let row_len = (right - left) as usize * 3;
        for dst_y in top..bottom {
            let src = ((dst_y - y) as usize * sw as usize + (left - x) as usize) * 3;
            let dst = (dst_y as usize * w as usize + left as usize) * 3;
            data[dst..dst + row_len].copy_from_slice(&frame.rgb_bytes()[src..src + row_len]);
        }
    }
    RgbImage::from_rgb_bytes(w, h, data).ok_or_else(|| invalid("invalid frame canvas"))
}

pub(super) fn promote(frame: RgbImage) -> io::Result<RgbaImage> {
    let (w, h) = frame.dimensions();
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(w as usize * h as usize * 4)
        .map_err(io::Error::other)?;
    for pixel in frame.rgb_bytes().chunks_exact(3) {
        rgba.extend([pixel[0], pixel[1], pixel[2], 255]);
    }
    RgbaImage::from_rgba(w, h, rgba).ok_or_else(|| invalid("could not promote RGB frame"))
}

pub(super) fn flatten(frame: RgbaImage) -> io::Result<RgbImage> {
    let (w, h) = frame.dimensions();
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(w as usize * h as usize * 3)
        .map_err(io::Error::other)?;
    for pixel in frame.rgba_bytes().chunks_exact(4) {
        rgb.extend_from_slice(&pixel[..3]);
    }
    RgbImage::from_rgb_bytes(w, h, rgb).ok_or_else(|| invalid("could not flatten RGBA frame"))
}
