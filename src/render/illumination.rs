//! Day/night compositing for globally mapped, east-positive Earth scenes.

#![allow(
    clippy::needless_range_loop,
    reason = "Keep the ported loop structure and arithmetic order."
)]

use xplanet_native_math::LegacyFma;

use crate::{math::Rounding, parallel, raster::RgbImage};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Subsolar coordinates, in radians, and the angular width of twilight.
#[derive(Clone, Copy, Debug)]
pub struct Sunlight {
    /// Subsolar longitude in radians east of Greenwich. The legacy path
    /// can return values from zero through a full turn.
    pub longitude: f64,
    /// Subsolar latitude in radians north of the equator.
    pub latitude: f64,
    /// Twilight parameter in degrees, as in a legacy body configuration.
    pub twilight_degrees: f64,
}

/// Composites matching RGB global day and night textures.
///
/// This does not apply clouds, shadows, bump maps, or specular light. Invalid
/// coordinates, different texture sizes, or negative twilight return `None`.
pub fn earth_day_night(
    day: &RgbImage,
    night: &RgbImage,
    sun: Sunlight,
    rounding: Rounding,
) -> Option<RgbImage> {
    day_night(day, night, sun, 1.0, rounding)
}

/// Composites a texture whose longitude direction matches the chosen body.
/// `flip` is +1 for east-positive or -1 for west-positive longitude maps.
pub fn day_night(
    day: &RgbImage,
    night: &RgbImage,
    sun: Sunlight,
    flip: f64,
    rounding: Rounding,
) -> Option<RgbImage> {
    let (w, h) = day.dimensions();
    if day.dimensions() != night.dimensions()
        || !matches!(flip, 1.0 | -1.0)
        || !(-PI..=TAU).contains(&sun.longitude)
        || !(-FRAC_PI_2..=FRAC_PI_2).contains(&sun.latitude)
        || !(0.0..=90.0).contains(&sun.twilight_degrees)
    {
        return None;
    }

    let (width, height) = (w as usize, h as usize);
    let (start_lat, start_lon, dlat, dlon) = day.grid_axes(flip);
    let latitudes: Vec<_> = (0..h)
        .map(|y| {
            let step = f64::from(y) + 0.5;
            match rounding {
                Rounding::Shipping => (-step).legacy_fma(dlat, start_lat),
                Rounding::Diagnostic => start_lat - step * dlat,
            }
        })
        .collect();
    let mut composite = day.rgb_bytes().to_vec();
    let border = (sun.twilight_degrees * (PI / 180.0)).sin();
    if border == 0.0 {
        let polar = ((sun.latitude / dlat).abs() as usize).min(height);
        let stride = width * 3;
        let dark_range = if sun.latitude < 0.0 {
            0..polar * stride
        } else {
            (height - polar) * stride..height * stride
        };
        composite[dark_range.clone()].copy_from_slice(&night.rgb_bytes()[dark_range]);
        // The legacy noon-column calculation uses integer division for half
        // the texture width before multiplying by the longitude term.
        let noon = (((width / 2) as f64 * (sun.longitude * flip / PI - 1.0)) as i64)
            .rem_euclid(i64::from(w)) as usize;
        let tan_sun = sun.latitude.tan();
        for (y, &latitude) in latitudes
            .iter()
            .enumerate()
            .take(height - polar)
            .skip(polar)
        {
            let hour_angle = latitude.tan() * tan_sun;
            let daylight = if hour_angle > 1.0 {
                1.0
            } else if hour_angle < -1.0 {
                0.0
            } else {
                1.0 - hour_angle.acos() / PI
            };
            let dark = (f64::from(w) * (1.0 - daylight)) as usize;
            let terminator = noon + (width - dark) / 2;
            for offset in 0..dark {
                let start = y * stride + ((terminator + offset) % width) * 3;
                composite[start..start + 3].copy_from_slice(&night.rgb_bytes()[start..start + 3]);
            }
        }
    } else {
        let lat_trig: Vec<_> = latitudes
            .into_iter()
            .enumerate()
            .map(|(y, angle)| map_axis_sin_cos(angle, y as u32, h, rounding))
            .collect();
        let lon_trig: Vec<_> = (0..w)
            .map(|x| {
                let step = f64::from(x) + 0.5;
                let angle = match rounding {
                    Rounding::Shipping => step.legacy_fma(dlon, start_lon),
                    Rounding::Diagnostic => step * dlon + start_lon,
                };
                map_axis_sin_cos(angle, x, w, rounding)
            })
            .collect();
        let (sin_sun_lat, cos_sun_lat) = paired_sin_cos(sun.latitude);
        let (sin_sun_lon, cos_sun_lon) = paired_sin_cos(sun.longitude);
        let sun_vector = [
            cos_sun_lat * cos_sun_lon,
            cos_sun_lat * sin_sun_lon,
            sin_sun_lat,
        ];
        let light_at = |x: usize, y: usize| {
            let (sin_lat, cos_lat) = lat_trig[y];
            let (sin_lon, cos_lon) = lon_trig[x];
            dot(
                [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat],
                sun_vector,
                rounding,
            )
        };
        let (dx, dy) = ((width / 100).max(1), (height / 100).max(1));
        let limit = 2.0 * border;
        let columns = width.div_ceil(dx);
        let midpoints: Vec<f64> = (0..height)
            .step_by(dy)
            .flat_map(|y| (0..width).step_by(dx).map(move |x| (x, y)))
            .map(|(x, y)| {
                let south = (y + dy).min(height - 1);
                let east = (x + dx).min(width - 1);
                light_at((x + east) / 2, (y + south) / 2)
            })
            .collect();
        let stride = width * 3;
        // Inclusive tiles overlap by design. The reference's row-major
        // writes matter at the boundaries where one tile shortcuts to night.
        // One row belongs to its own tile row and, on a shared boundary, first
        // to the tile row above, so rows are independent in that same order.
        parallel::rows(
            &mut composite,
            stride,
            #[inline(always)]
            |row, composite| {
                let day = &day.rgb_bytes()[row * stride..][..stride];
                let night = &night.rgb_bytes()[row * stride..][..stride];
                let above = (row % dy == 0 && row > 0).then(|| row / dy - 1);
                for tiles in above.into_iter().chain([row / dy]) {
                    for (tile, x) in (0..width).step_by(dx).enumerate() {
                        let east = (x + dx).min(width - 1);
                        let midpoint = midpoints[tiles * columns + tile];
                        if midpoint < -limit {
                            let range = 3 * x..3 * (east + 1);
                            composite[range.clone()].copy_from_slice(&night[range]);
                        } else if midpoint < limit {
                            for col in x..=east {
                                let linear = (border + light_at(col, row)) / limit;
                                let start = 3 * col;
                                if linear < 0.0 {
                                    composite[start..start + 3]
                                        .copy_from_slice(&night[start..start + 3]);
                                } else if linear < 1.0 {
                                    let weight = (1.0 - (linear * PI).cos()) / 2.0;
                                    for c in start..start + 3 {
                                        let bright = day[c];
                                        let night = night[c];
                                        // Equal samples must not darken when a blend rounds
                                        // just below their value before conversion to u8.
                                        if bright == night {
                                            composite[c] = bright;
                                            continue;
                                        }
                                        let bright = f64::from(bright);
                                        let dark = (1.0 - weight) * f64::from(night);
                                        composite[c] = match rounding {
                                            Rounding::Shipping => weight.legacy_fma(bright, dark),
                                            Rounding::Diagnostic => weight * bright + dark,
                                        }
                                            as u8;
                                    }
                                }
                            }
                        }
                    }
                }
            },
        );
    }
    Some(RgbImage::from_rgb_bytes(w, h, composite)?.with_map_bounds(day.map_bounds()))
}

// The shipping -Os build calls scalar trig for both map axes. The
// Apple-silicon -O2 diagnostic build vectorizes nonoverlapping axes of
// length at least eight; paired trig is used for complete two-entry
// groups, then scalar trig is used for the tail. Match the observed
// profile rather than assuming all standard-library calls are equivalent.
pub(crate) fn map_axis_sin_cos(x: f64, index: u32, count: u32, rounding: Rounding) -> (f64, f64) {
    if rounding == Rounding::Diagnostic && count >= 8 && index < count & !1 {
        paired_sin_cos(x)
    } else {
        (axis_sin(x), axis_cos(x))
    }
}

#[inline(never)]
fn axis_sin(x: f64) -> f64 {
    x.sin()
}

#[inline(never)]
fn axis_cos(x: f64) -> f64 {
    x.cos()
}

#[inline(never)]
fn paired_sin_cos(x: f64) -> (f64, f64) {
    x.sin_cos()
}

#[inline(always)]
fn dot(a: [f64; 3], b: [f64; 3], rounding: Rounding) -> f64 {
    let middle = a[1] * b[1];
    match rounding {
        Rounding::Shipping => a[2].legacy_fma(b[2], a[0].legacy_fma(b[0], middle)),
        Rounding::Diagnostic => (a[0] * b[0] + middle) + a[2] * b[2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twilight_preserves_equal_channels() {
        const WIDTH: u32 = 128;
        const HEIGHT: u32 = 64;
        let mut day = Vec::new();
        let mut night = Vec::new();
        for sample in 0..WIDTH * HEIGHT {
            let green = (sample % 256) as u8;
            day.extend_from_slice(&[220, green, 30]);
            night.extend_from_slice(&[20, green, 230]);
        }
        let day = RgbImage::from_rgb_bytes(WIDTH, HEIGHT, day).unwrap();
        let night = RgbImage::from_rgb_bytes(WIDTH, HEIGHT, night).unwrap();
        let sun = Sunlight {
            longitude: 0.35,
            latitude: -0.25,
            twilight_degrees: 12.0,
        };
        for rounding in [Rounding::Shipping, Rounding::Diagnostic] {
            let actual = earth_day_night(&day, &night, sun, rounding).unwrap();
            let mut blended = 0;
            for (i, pixel) in actual.rgb_bytes().as_chunks::<3>().0.iter().enumerate() {
                assert_eq!(pixel[1], (i % 256) as u8, "texel {i}");
                if (21..220).contains(&pixel[0]) {
                    blended += 1;
                }
            }
            assert!(blended > 0, "fixture must exercise a nontrivial blend");
        }
    }
}
