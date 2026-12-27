//! Saturn ring optics for the single-body renderer.

#![allow(
    clippy::needless_range_loop,
    clippy::neg_multiply,
    reason = "Keep the ported loop structure and arithmetic order."
)]

use crate::math::multiply_add as madd;

use crate::{
    clock::SceneTime,
    earth_geometry::{
        body_scene_with_ephemeris, BodyGeometry, Geographic, SceneBody, SceneEphemeris,
    },
    illumination::map_axis_sin_cos,
    math::Rounding,
    raster::RgbImage,
    saturn_moons::SaturnMoon,
    saturn_ring_tables::{BRIGHTNESS, TRANSPARENCY},
    view::View,
};
use std::f64::consts::PI;

const INNER: f64 = 74400.0 / 60368.0;
const OUTER: f64 = 140154.0 / 60368.0;
const EQUATOR: f64 = 60268.0;
const POLAR: f64 = EQUATOR * (1.0 - 0.09796);
const SHAPE: f64 = (1.0 - 0.09796) * (1.0 - 0.09796);
const OUTER_PAD: usize = 20;
const INNER_PAD: usize = 100;

struct RingProfile {
    outer: f64,
    step: f64,
    values: Vec<f64>,
}

impl RingProfile {
    fn transparency(rounding: Rounding, scale: f64) -> Self {
        let mut values = Vec::with_capacity(OUTER_PAD + TRANSPARENCY.len() + INNER_PAD);
        let blend = |value, weight| madd(rounding, value - 1.0, weight, 1.0);
        for i in 0..OUTER_PAD {
            values.push(blend(TRANSPARENCY[0], i as f64 / (OUTER_PAD - 1) as f64));
        }
        values.extend(TRANSPARENCY);
        for i in 0..INNER_PAD {
            values.push(blend(
                TRANSPARENCY[TRANSPARENCY.len() - 1],
                1.0 - i as f64 / (INNER_PAD - 1) as f64,
            ));
        }
        Self {
            outer: OUTER * scale * 1.01,
            step: (OUTER * scale - INNER * scale) / TRANSPARENCY.len() as f64,
            values,
        }
    }

    fn brightness(solar_factor: f64, scale: f64) -> Self {
        let mut values = Vec::with_capacity(OUTER_PAD + BRIGHTNESS.len() + INNER_PAD);
        for i in 0..OUTER_PAD {
            values.push(i as f64 / (OUTER_PAD - 1) as f64 * BRIGHTNESS[0]);
        }
        values.extend(BRIGHTNESS);
        values.resize(values.len() + INNER_PAD, BRIGHTNESS[BRIGHTNESS.len() - 1]);
        for value in &mut values {
            *value *= solar_factor;
        }
        Self {
            outer: OUTER * scale * 1.01,
            step: (OUTER * scale - INNER * scale) / BRIGHTNESS.len() as f64,
            values,
        }
    }

    fn sample(&self, radius: f64, width: f64) -> Option<f64> {
        self.sample_with(radius, width, |value, _| value)
    }

    fn sample_range(&self, radius: f64, width: f64) -> Option<std::ops::Range<usize>> {
        if !radius.is_finite() || !width.is_finite() {
            return None;
        }
        let i = usize::try_from(((self.outer - radius) / self.step) as isize).ok()?;
        if i >= self.values.len() {
            return None;
        }
        let window = ((width / self.step + 0.5) as usize / 2).saturating_add(1);
        Some(i.saturating_sub(window)..i.saturating_add(window).min(self.values.len() - 1))
    }

    fn sample_with(
        &self,
        radius: f64,
        width: f64,
        mut filter: impl FnMut(f64, f64) -> f64,
    ) -> Option<f64> {
        let range = self.sample_range(radius, width)?;
        let (first, last) = (range.start, range.end);
        let mut at = radius;
        let mut sum = 0.0;
        for &value in &self.values[first..last] {
            sum += filter(value, at);
            at += self.step;
        }
        Some(sum / (last - first) as f64)
    }
}

fn shadow_radius(lat: f64, west_lon: f64, sun_lat: f64, sun: [f64; 3], mode: Rounding) -> f64 {
    if sun_lat * lat >= 0.0 {
        return -1.0;
    }
    let lat = (SHAPE * lat.tan()).atan();
    let (sp, cp) = lat.sin_cos();
    let (sl, cl) = (-west_lon).sin_cos();
    let rs = EQUATOR * sp;
    let rc = POLAR * cp;
    let radius = POLAR / madd(mode, rc, rc, rs * rs).sqrt();
    let x = radius * cp * cl;
    let y = radius * cp * sl;
    let z = radius * sp;
    let distance = z / sun[2];
    let dx = madd(mode, -sun[0], distance, x);
    let dy = madd(mode, -sun[1], distance, y);
    madd(mode, dx, dx, dy * dy).sqrt()
}

/// Applies the projected shadow of Saturn's rings after day/night compositing.
pub fn surface_shadow(
    map: RgbImage,
    night: &RgbImage,
    geometry: BodyGeometry,
    twilight: f64,
    mode: Rounding,
) -> Option<RgbImage> {
    let (w, h) = map.dimensions();
    if map.dimensions() != night.dimensions() {
        return None;
    }
    let profile = RingProfile::transparency(mode, geometry.render_scale);
    let sun_lat = geometry.sun.latitude;
    let (sp, cp) = sun_lat.sin_cos();
    let (sl, cl) = geometry.sun.longitude.sin_cos();
    let light = [cp * cl, cp * sl, sp];
    let body_sun = geometry.world_to_body([0.0; 3]);
    let dark_limit = -2.0 * (twilight * (PI / 180.0)).sin();
    let (north, west, dlat, dlon) = map.grid_axes(-1.);
    let axes: Vec<_> = (0..w)
        .map(|x| {
            let lon = madd(mode, f64::from(x) + 0.5, dlon, west);
            (lon, map_axis_sin_cos(lon, x, w, mode))
        })
        .collect();
    let mut rgb = map.rgb_bytes().to_vec();
    let stride = w as usize * 3;
    crate::parallel::rows(
        &mut rgb,
        stride,
        #[inline(always)]
        |y, rgb| {
            let night = &night.rgb_bytes()[y * stride..][..stride];
            let lat = madd(mode, -(y as f64 + 0.5), dlat, north);
            if sun_lat * lat > 0.0 {
                return;
            }
            let (sp, cp) = map_axis_sin_cos(lat, y as u32, h, mode);
            for (x, &(lon, (sl, cl))) in axes.iter().enumerate() {
                let dot = madd(
                    mode,
                    sp,
                    light[2],
                    madd(mode, cp * cl, light[0], cp * sl * light[1]),
                );
                if dot < dark_limit {
                    continue;
                }
                let radius = shadow_radius(lat, lon, sun_lat, body_sun, mode);
                let other = shadow_radius(lat + dlat, lon + dlon, sun_lat, body_sun, mode);
                if let Some(t) = profile
                    .sample(radius, 2.0 * (other - radius).abs())
                    .filter(|&t| t > 0.0)
                {
                    let i = 3 * x;
                    for j in i..i + 3 {
                        rgb[j] =
                            madd(mode, t, f64::from(rgb[j]), (1.0 - t) * f64::from(night[j])) as u8;
                    }
                }
            }
        },
    );
    Some(RgbImage::from_rgb_bytes(w, h, rgb)?.with_map_bounds(map.map_bounds()))
}

struct RingOccluder {
    body: BodyGeometry,
    sun: [f64; 3],
    coeff_c: f64,
    shape: f64,
}

pub(crate) fn satellite_occulters(
    time: SceneTime,
    source: &SceneEphemeris,
    mode: Rounding,
) -> Vec<BodyGeometry> {
    SaturnMoon::ALL
        .into_iter()
        .filter_map(|body| {
            body_scene_with_ephemeris(
                SceneBody::SaturnMoon(body),
                time,
                Geographic {
                    latitude: 0.,
                    longitude: 0.,
                },
                mode,
                source,
            )
        })
        .collect()
}

pub(crate) struct RingScreen {
    geometry: BodyGeometry,
    view: View,
    plane: [f64; 3],
    offset: f64,
    target_distance: f64,
    min_pixel_width: f64,
    pixel_width: f64,
    lit: bool,
    shade: f64,
    sun: [f64; 3],
    shadow_c: f64,
    transparency: RingProfile,
    brightness: RingProfile,
    moons: Vec<RingOccluder>,
    rounding: Rounding,
}

impl RingScreen {
    pub(crate) fn new(
        geometry: BodyGeometry,
        view: View,
        radius_pixels: f64,
        shade: f64,
        rounding: Rounding,
        moons: Vec<BodyGeometry>,
    ) -> Self {
        let [a, b, c] = [0.0, 120.0, -120.0].map(|degrees| {
            view.to_view(geometry.surface_point(degrees * (PI / 180.0) * -1.0, 0.0, 1.0))
        });
        let p: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let q: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let plane = std::array::from_fn(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            madd(rounding, p[j], q[k], -(q[j] * p[k]))
        });
        let center = view.to_view(geometry.center);
        let sun = geometry.world_to_body([0.0; 3]);
        let [sx, sy, sz] = sun;
        let shadow_c = madd(rounding, sx, sx, madd(rounding, sy, sy, sz * sz / SHAPE)) - 1.0;
        let min_pixel_width = 1.0 / radius_pixels;
        let transparency = RingProfile::transparency(rounding, geometry.render_scale);
        let solar_factor = geometry.sun.latitude.sin().abs().powf(0.25);
        let lit = geometry.sun.latitude * geometry.observer.latitude > 0.0;
        let brightness = if lit {
            RingProfile::brightness(solar_factor, geometry.render_scale)
        } else {
            RingProfile {
                outer: transparency.outer,
                step: transparency.step,
                values: transparency
                    .values
                    .iter()
                    .map(|t| t * solar_factor)
                    .collect(),
            }
        };
        let center_squared = dot(geometry.center, geometry.center, rounding);
        let center_distance = center_squared.sqrt();
        let mut moons: Vec<_> = moons
            .into_iter()
            .filter_map(|moon| {
                let moon_distance = dot(moon.center, moon.center, rounding);
                if moon_distance >= center_squared {
                    return None;
                }
                let sep = (dot(moon.center, geometry.center, rounding)
                    / (moon_distance * center_squared).sqrt())
                .acos()
                .abs();
                if sep > transparency.outer * geometry.radius_au / center_distance {
                    return None;
                }
                let sun = moon.world_to_body([0.; 3]);
                let [x, y, z] = sun;
                let shape = moon.shadow_shape();
                let coeff_c = madd(rounding, x, x, madd(rounding, y, y, z * z / shape)) - 1.;
                Some((
                    moon_distance,
                    RingOccluder {
                        body: moon,
                        sun,
                        coeff_c,
                        shape,
                    },
                ))
            })
            .collect();
        moons.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        Self {
            geometry,
            view,
            plane,
            offset: dot(plane, a, rounding),
            target_distance: dot(center, center, rounding).sqrt(),
            min_pixel_width,
            pixel_width: min_pixel_width / geometry.observer.latitude.sin().abs(),
            lit,
            shade,
            sun,
            shadow_c,
            transparency,
            brightness,
            moons: moons.into_iter().map(|(_, m)| m).collect(),
            rounding,
        }
    }

    #[inline(always)]
    pub(crate) fn pixel(&self, x: f64, y: f64) -> Option<(bool, [u8; 3], f64)> {
        let ray = self.view.pixel_at_target_plane(x, y);
        let u = self.offset / dot(self.plane, ray, self.rounding);
        if !u.is_finite() || u < 0.0 {
            return None;
        }
        let p = ray.map(|c| u * c);
        let distance = dot(p, p, self.rounding).sqrt();
        let world = self.view.to_world(p);
        let d: [f64; 3] = std::array::from_fn(|i| world[i] - self.geometry.center[i]);
        let rad = dot(d, d, self.rounding).sqrt() / self.geometry.radius_au;
        let lon = self.geometry.world_to_geographic(world).longitude;
        let width = (self.pixel_width
            * (self.geometry.observer.longitude - lon).cos().abs()
            * (distance / self.target_distance))
            .max(self.min_pixel_width);
        let t = self.transparency.sample(rad, width)?;
        let brightness = if !self.lit && t == 1.0 {
            0.0
        } else {
            let shadow = (lon - self.geometry.sun.longitude).cos() <= -0.45;
            let (sin, cos) = lon.sin_cos();
            if self.moons.is_empty() {
                self.brightness.sample_with(rad, width, |value, r| {
                    if shadow && self.in_shadow(r, sin, cos) {
                        self.shade * value
                    } else {
                        value
                    }
                })?
            } else {
                let range = self.brightness.sample_range(rad, width)?;
                let mut covered = vec![false; range.len()];
                for moon in &self.moons {
                    let mut r = rad;
                    for mark in &mut covered {
                        if *mark {
                            continue;
                        }
                        let world = self.geometry.body_to_world([r * cos, -r * sin, 0.]);
                        let [x, y, z] = moon.body.world_to_body(world);
                        *mark =
                            self.shadow_determinant([x, y, z], moon.sun, moon.shape, moon.coeff_c);
                        r += self.brightness.step;
                    }
                }
                let mut r = rad;
                let mut sum = 0.0;
                for (&value, &marked) in self.brightness.values[range.clone()].iter().zip(&covered)
                {
                    if marked {
                        sum += self.shade * value;
                        continue;
                    }
                    sum += if shadow && self.in_shadow(r, sin, cos) {
                        self.shade * value
                    } else {
                        value
                    };
                    r += self.brightness.step;
                }
                sum / range.len() as f64
            }
        };
        Some((
            distance > self.target_distance,
            [255.0, 224.0, 209.0].map(|v| (v * brightness) as u8),
            1.0 - t,
        ))
    }

    fn in_shadow(&self, radius: f64, sin: f64, cos: f64) -> bool {
        let world = self
            .geometry
            .body_to_world([radius * cos, -radius * sin, 0.0]);
        self.shadow_determinant(
            self.geometry.world_to_body(world),
            self.sun,
            SHAPE,
            self.shadow_c,
        )
    }

    fn shadow_determinant(
        &self,
        [x, y, z]: [f64; 3],
        [sx, sy, sz]: [f64; 3],
        shape: f64,
        c: f64,
    ) -> bool {
        let [x, y, z] = [x - sx, y - sy, z - sz];
        let a = madd(
            self.rounding,
            x,
            x,
            madd(self.rounding, y, y, z * z / shape),
        );
        let b = madd(
            self.rounding,
            x,
            sx,
            madd(self.rounding, y, sy, z * sz / shape),
        );
        madd(self.rounding, b, b, -(a * c)) > 0.
    }
}

#[inline(always)]
fn dot(a: [f64; 3], b: [f64; 3], rounding: Rounding) -> f64 {
    madd(
        rounding,
        a[2],
        b[2],
        madd(rounding, a[0], b[0], a[1] * b[1]),
    )
}
