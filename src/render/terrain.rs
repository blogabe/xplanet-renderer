//! Legacy Earth bump shading and specular reflection before illumination.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]
#![allow(
    clippy::needless_range_loop,
    reason = "Keep the ported loop structure and arithmetic order."
)]

use crate::math::multiply_add;

use crate::{
    earth_geometry::Geographic, illumination::map_axis_sin_cos, math::Rounding, parallel,
    raster::RgbImage,
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Controls a legacy bump map; heights are taken from its red channel.
#[derive(Clone, Copy, Debug)]
pub struct BumpSettings {
    /// Exaggeration scale for the elevation.
    pub scale: f64,
    /// If in 0–1 inclusive, use this fraction of the day color as the shade
    /// floor; otherwise use the corresponding night-color sample.
    pub shade: f64,
}

/// Applies legacy specular glint to a same-sized RGB day texture.
pub fn specular(
    day: &RgbImage,
    mask: &RgbImage,
    sun: Geographic,
    observer: Geographic,
    rounding: Rounding,
) -> Option<RgbImage> {
    let (w, h) = day.dimensions();
    if mask.dimensions() != (w, h) || !valid(sun) || !valid(observer) {
        return None;
    }
    let m = |a, b, c| multiply_add(rounding, a, b, c);
    let (ss, cs) = sin_cos(sun.latitude);
    let (so, co) = sin_cos(observer.latitude);
    let (sl, cl) = sin_cos(sun.longitude - observer.longitude);
    let distance = m(ss, so, cs * co * cl).clamp(-1.0, 1.0).acos();
    let course = (sl * co).atan2(m(cs, so, -(ss * co * cl))) % TAU;
    let (sc, cc) = sin_cos(course);
    let (sd, cd) = sin_cos(distance / 2.0);
    let mid_lat = m(ss, cd, cs * sd * cc).asin();
    let delta_lon = (sc * sd * cs).atan2(m(-ss, mid_lat.sin(), cd));
    let mid_lon = (sun.longitude - delta_lon + PI) % TAU - PI;
    let point = globe_vector(mid_lat, mid_lon);
    let grid = Grid::new(day, rounding);
    let mut pixels = day.rgb_bytes().to_vec();
    let width = w as usize;
    parallel::rows(
        &mut pixels,
        width * 3,
        #[inline(always)]
        |y, row| {
            let mask = &mask.rgb_bytes()[y * width * 3..][..width * 3];
            for (col, pixel) in row.chunks_exact_mut(3).enumerate() {
                let x = 0.96 * dot(grid.point(col, y, 1.0), point, rounding);
                if x > 0.8 {
                    let bright = x.powf(24.0) * f64::from(mask[3 * col]);
                    let retain = 1.0 - bright / 255.0;
                    for v in pixel {
                        // A specular highlight blends toward white. A white source
                        // channel must stay white instead of truncating a floating
                        // result one ulp below 255. Preserve other legacy samples.
                        if *v != u8::MAX {
                            *v = m(retain, f64::from(*v), bright) as u8;
                        }
                    }
                }
            }
        },
    );
    Some(RgbImage::from_rgb_bytes(w, h, pixels)?.with_map_bounds(day.map_bounds()))
}

/// Shades a same-sized RGB day texture using the legacy elevation stencil.
pub fn bump(
    day: &RgbImage,
    night: &RgbImage,
    elevation: &RgbImage,
    sun: Geographic,
    settings: BumpSettings,
    rounding: Rounding,
) -> Option<RgbImage> {
    bump_lit(day, night, elevation, sun, settings, None, rounding)
}

/// Texels whose shading is computed together: long enough to vectorize, short
/// enough to follow the edge of the lit hemisphere.
const SHADING_SPAN: usize = 64;

/// As [`bump`], but free to leave texels unshaded where the sine of the solar
/// elevation is below `unlit`, because the caller replaces them with night.
pub(crate) fn bump_lit(
    day: &RgbImage,
    night: &RgbImage,
    elevation: &RgbImage,
    sun: Geographic,
    settings: BumpSettings,
    unlit: Option<f64>,
    rounding: Rounding,
) -> Option<RgbImage> {
    let (w, h) = day.dimensions();
    if night.dimensions() != (w, h)
        || elevation.dimensions() != (w, h)
        || !valid(sun)
        || !settings.scale.is_finite()
        || !settings.shade.is_finite()
    {
        return None;
    }
    let (width, height) = (w as usize, h as usize);
    let mut pixels = day.rgb_bytes().to_vec();
    let grid = Grid::new(day, rounding);
    let sun = globe_vector(sun.latitude, sun.longitude);
    let scale = 0.1 * settings.scale / 255.0;
    let raised: [f64; 256] = std::array::from_fn(|sample| 1.0 + sample as f64 * scale);
    let raised = |index: usize| raised[usize::from(elevation.rgb_bytes()[3 * index])];
    let fixed_floor = (0.0..=1.0)
        .contains(&settings.shade)
        .then(|| -> [u8; 256] { std::array::from_fn(|day| (day as f64 * settings.shade) as u8) });
    // Solar elevation changes by at most the angle moved across the surface.
    let reach = SHADING_SPAN as f64 * TAU / f64::from(w);
    let m = |a, b, c| multiply_add(rounding, a, b, c);
    parallel::rows(
        &mut pixels,
        width * 3,
        #[inline(always)]
        |y, row| {
            if y == 0 || y + 1 >= height {
                return;
            }
            for (span, texels) in row.chunks_mut(3 * SHADING_SPAN).enumerate() {
                let start = span * SHADING_SPAN;
                if unlit.is_some_and(|limit| {
                    dot(sun, grid.point(start, y, 1.0), rounding) < limit - reach
                }) {
                    continue;
                }
                let count = texels.len() / 3;
                // Longitude coordinates wrap, but the reference height stencil
                // reads adjacent linear samples across the first/last column.
                let mut east = [(0.0, 0.0, 0.0); SHADING_SPAN];
                let mut west = east;
                let mut here = east;
                for offset in 0..count {
                    let x = start + offset;
                    let i = y * width + x;
                    let (sin, cos) = grid.lon[(x + 1) % width];
                    east[offset] = (sin, cos, raised(i + 1));
                    let (sin, cos) = grid.lon[(x + width - 1) % width];
                    west[offset] = (sin, cos, raised(i - 1));
                    let (sin, cos) = grid.lon[x];
                    here[offset] = (sin, cos, 0.0);
                }
                let mut north = [0.0; SHADING_SPAN];
                let mut south = [0.0; SHADING_SPAN];
                for offset in 0..count {
                    let i = y * width + start + offset;
                    north[offset] = raised(i - width);
                    south[offset] = raised(i + width);
                }
                let mut shading = [0.0; SHADING_SPAN];
                for offset in 0..SHADING_SPAN {
                    let (sin, cos, _) = here[offset];
                    let vertical = sub(
                        surface_point(grid.lat[y - 1], (sin, cos), north[offset]),
                        surface_point(grid.lat[y + 1], (sin, cos), south[offset]),
                    );
                    let (east_sin, east_cos, east_height) = east[offset];
                    let (west_sin, west_cos, west_height) = west[offset];
                    let lateral = sub(
                        surface_point(grid.lat[y], (east_sin, east_cos), east_height),
                        surface_point(grid.lat[y], (west_sin, west_cos), west_height),
                    );
                    let normal = [
                        m(lateral[1], vertical[2], -(vertical[1] * lateral[2])),
                        m(lateral[2], vertical[0], -(vertical[2] * lateral[0])),
                        m(lateral[0], vertical[1], -(vertical[0] * lateral[1])),
                    ];
                    let length = dot(normal, normal, rounding).sqrt();
                    // Dividing by one keeps a zero normal without a branch.
                    let length = if length > 0.0 { length } else { 1.0 };
                    let normal = [normal[0] / length, normal[1] / length, normal[2] / length];
                    let sphere = surface_point(grid.lat[y], (sin, cos), 1.0);
                    let from_terrain = 0.5 * (1.0 + cosine(sun, normal, rounding));
                    let from_sphere = 0.5 * (1.0 + cosine(sun, sphere, rounding));
                    shading[offset] = (from_terrain / from_sphere).clamp(0.0, 1.0);
                }
                let night = &night.rgb_bytes()[3 * (y * width + start)..][..texels.len()];
                for ((texel, night), &shading) in texels
                    .chunks_exact_mut(3)
                    .zip(night.chunks_exact(3))
                    .zip(&shading)
                {
                    for (sample, &night) in texel.iter_mut().zip(night) {
                        let floor = f64::from(
                            fixed_floor.map_or(night, |floor| floor[usize::from(*sample)]),
                        );
                        *sample = m(f64::from(*sample) - floor, shading, floor) as u8;
                    }
                }
            }
        },
    );
    Some(RgbImage::from_rgb_bytes(w, h, pixels)?.with_map_bounds(day.map_bounds()))
}

fn valid(angles: Geographic) -> bool {
    (-FRAC_PI_2..=FRAC_PI_2).contains(&angles.latitude) && angles.longitude.is_finite()
}

#[inline(always)]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn globe_vector(latitude: f64, longitude: f64) -> [f64; 3] {
    let (slat, clat) = sin_cos(latitude);
    let (slon, clon) = sin_cos(longitude);
    [clat * clon, clat * slon, slat]
}

#[inline(never)]
fn sin_cos(radians: f64) -> (f64, f64) {
    radians.sin_cos()
}

#[inline(always)]
fn dot(a: [f64; 3], b: [f64; 3], mode: Rounding) -> f64 {
    multiply_add(
        mode,
        a[2],
        b[2],
        multiply_add(mode, a[0], b[0], a[1] * b[1]),
    )
}

#[inline(always)]
fn cosine(a: [f64; 3], b: [f64; 3], mode: Rounding) -> f64 {
    dot(a, b, mode) / (dot(a, a, mode) * dot(b, b, mode)).sqrt()
}

struct Grid {
    lat: Vec<(f64, f64)>,
    lon: Vec<(f64, f64)>,
}

impl Grid {
    fn new(day: &RgbImage, rounding: Rounding) -> Self {
        let (w, h) = day.dimensions();
        let (north, west, dlat, dlon) = day.grid_axes(1.);
        let m = |a, b, c| multiply_add(rounding, a, b, c);
        let lat = (0..h)
            .map(|y| map_axis_sin_cos(m(-(f64::from(y) + 0.5), dlat, north), y, h, rounding))
            .collect();
        let lon = (0..w)
            .map(|x| map_axis_sin_cos(m(f64::from(x) + 0.5, dlon, west), x, w, rounding))
            .collect();
        Self { lat, lon }
    }

    #[inline(always)]
    fn point(&self, x: usize, y: usize, height: f64) -> [f64; 3] {
        surface_point(self.lat[y], self.lon[x], height)
    }
}

#[inline(always)]
fn surface_point((slat, clat): (f64, f64), (slon, clon): (f64, f64), height: f64) -> [f64; 3] {
    [height * clat * clon, height * clat * slon, height * slat]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specular_preserves_white_channels() {
        const WIDTH: u32 = 128;
        const HEIGHT: u32 = 64;
        let day = RgbImage::from_rgb_bytes(
            WIDTH,
            HEIGHT,
            [90, 255, 120].repeat((WIDTH * HEIGHT) as usize),
        )
        .unwrap();
        let mask = RgbImage::from_rgb_bytes(
            WIDTH,
            HEIGHT,
            (0..WIDTH * HEIGHT)
                .flat_map(|i| [(i % 256) as u8; 3])
                .collect(),
        )
        .unwrap();
        let sun = Geographic {
            latitude: -0.43,
            longitude: 1.1,
        };
        let observer = Geographic {
            latitude: -1.16,
            longitude: 1.82,
        };
        for rounding in [Rounding::Shipping, Rounding::Diagnostic] {
            let result = specular(&day, &mask, sun, observer, rounding).unwrap();
            let mut lit = 0;
            for (i, rgb) in result.rgb_bytes().chunks_exact(3).enumerate() {
                assert_eq!(rgb[1], 255, "texel {i}, {rounding:?}");
                if rgb[0] > 90 {
                    lit += 1;
                }
            }
            assert!(lit > 0, "fixture must actually apply specular reflection");
        }
    }
}
