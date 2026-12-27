//! Solar occultation shadows on the day texture.

#![allow(
    clippy::needless_range_loop,
    reason = "Keep the ported loop structure and arithmetic order."
)]
#![allow(
    clippy::too_many_arguments,
    reason = "Keep the existing parity interfaces; parameter-object refactors are separate work."
)]

use crate::math::multiply_add as madd;

use crate::{
    clock::SceneTime,
    distant_bodies::NeptuneMoon,
    earth_ephemeris::{AnalyticPlanet, planet_position},
    earth_geometry::{
        BodyGeometry, Geographic, SceneBody, SceneEphemeris, body_scene_with_ephemeris,
    },
    jupiter_moons::JupiterMoon,
    lunar_ephemeris::moon_relative,
    mars_moons::MarsMoon,
    math::Rounding,
    raster::RgbImage,
    saturn_moons::SaturnMoon,
    uranus_moons::UranusMoon,
};
use std::f64::consts::{FRAC_PI_2, PI};

const AU_KM: f64 = 149597870.66;

// Keep the physical occultation selection shared with the authored geometry
// preflight. Shadow bodies are not optional merely because they have no
// visible marker or texture in the selected projection.
fn earth_moon_occulter(body: SceneBody) -> Option<SceneBody> {
    match body {
        SceneBody::Earth => Some(SceneBody::Moon),
        SceneBody::Moon => Some(SceneBody::Earth),
        _ => None,
    }
}

/// Applies Earth/Moon shadows with the chosen ephemeris.
pub fn earth_moon_shadow_with_ephemeris(
    day: RgbImage,
    night: &RgbImage,
    target: BodyGeometry,
    time: SceneTime,
    twilight: f64,
    mode: Rounding,
    source: &SceneEphemeris,
) -> Option<RgbImage> {
    let Some(other) = earth_moon_occulter(target.body) else {
        return Some(day);
    };
    let jd = source.ephemeris_day(time, mode);
    let (center, radius) =
        if source.range().is_some() || source.uses_light_time() || source.has_spice() {
            let geo = Geographic {
                latitude: 0.,
                longitude: 0.,
            };
            let occulter = body_scene_with_ephemeris(other, time, geo, mode, source)?;
            (occulter.center, occulter.radius_au)
        } else if target.body == SceneBody::Earth {
            let moon = moon_relative(jd, mode)?;
            (
                std::array::from_fn(|i| target.center[i] + moon[i]),
                1737.5 / AU_KM,
            )
        } else {
            (
                planet_position(AnalyticPlanet::Earth, jd, mode)?,
                6378.137 / AU_KM,
            )
        };
    occultation(day, night, target, center, radius, None, twilight, mode)
}

fn natural_system_occulters(target: SceneBody) -> Vec<SceneBody> {
    let mut bodies: Vec<_> = match target {
        SceneBody::Saturn | SceneBody::SaturnMoon(_) => SaturnMoon::ALL
            .into_iter()
            .map(SceneBody::SaturnMoon)
            .chain([SceneBody::Saturn])
            .collect(),
        SceneBody::Jupiter | SceneBody::JupiterMoon(_) => JupiterMoon::ALL
            .into_iter()
            .map(SceneBody::JupiterMoon)
            .chain([SceneBody::Jupiter])
            .collect(),
        SceneBody::Uranus | SceneBody::UranusMoon(_) => UranusMoon::ALL
            .into_iter()
            .map(SceneBody::UranusMoon)
            .chain([SceneBody::Uranus])
            .collect(),
        SceneBody::Mars | SceneBody::MarsMoon(_) => vec![
            SceneBody::Mars,
            SceneBody::MarsMoon(MarsMoon::Phobos),
            SceneBody::MarsMoon(MarsMoon::Deimos),
        ],
        SceneBody::Neptune | SceneBody::NeptuneMoon(_) => vec![
            SceneBody::Neptune,
            SceneBody::NeptuneMoon(NeptuneMoon::Triton),
            SceneBody::NeptuneMoon(NeptuneMoon::Nereid),
        ],
        SceneBody::Pluto | SceneBody::Charon => vec![SceneBody::Pluto, SceneBody::Charon],
        _ => Vec::new(),
    };
    bodies.retain(|body| *body != target);
    bodies
}

/// Probe implicit occulting bodies at exactly the frame's selected epoch,
/// geometric light-time observer and ephemeris. The companion selection is the
/// same as the actual shadow shader, including Saturn's ring occulting moons.
/// Already evaluated bodies need not be sampled again. The Earth/Moon shadow
/// is required; undefined analytic members of other systems retain the
/// original omission, but selected native DE/SPICE errors are never hidden.
#[cfg(feature = "png-codec")]
pub(crate) fn preflight_shadow_dependencies(
    target: SceneBody,
    time: SceneTime,
    mode: Rounding,
    source: &SceneEphemeris,
    verified: &mut Vec<SceneBody>,
) -> std::io::Result<()> {
    let direct = earth_moon_occulter(target);
    let geo = Geographic {
        latitude: 0.0,
        longitude: 0.0,
    };
    for body in direct.into_iter().chain(natural_system_occulters(target)) {
        if verified.contains(&body) {
            continue;
        }
        let geometry = body_scene_with_ephemeris(body, time, geo, mode, source);
        source.check_ephemeris_error()?;
        if geometry.is_some() {
            verified.push(body);
        } else if direct == Some(body) {
            return Err(std::io::Error::other(format!(
                "implicit occultation geometry unavailable for {}",
                body.name()
            )));
        }
    }
    Ok(())
}

/// Applies natural-satellite shadows with the chosen ephemeris.
pub fn natural_system_shadows_with_ephemeris(
    mut day: RgbImage,
    night: &RgbImage,
    target: BodyGeometry,
    time: SceneTime,
    twilight: f64,
    mode: Rounding,
    source: &SceneEphemeris,
) -> Option<RgbImage> {
    let bodies = natural_system_occulters(target.body);
    let zero = Geographic {
        latitude: 0.0,
        longitude: 0.0,
    };
    let mut companions: Vec<_> = bodies
        .into_iter()
        .filter_map(|body| body_scene_with_ephemeris(body, time, zero, mode, source))
        .collect();
    companions
        .sort_by(|a, b| dot(a.center, a.center, mode).total_cmp(&dot(b.center, b.center, mode)));
    for companion in companions {
        day = occultation(
            day,
            night,
            target,
            companion.center,
            companion.radius_au,
            matches!(companion.body, SceneBody::Saturn | SceneBody::Jupiter).then_some(companion),
            twilight,
            mode,
        )?;
    }
    Some(day)
}

/// Apply an occulter in heliocentric space. Its oblate geometry is consulted
/// for moons crossing the limb of their primary’s shadow.
fn occultation(
    day: RgbImage,
    night: &RgbImage,
    target: BodyGeometry,
    center: [f64; 3],
    radius: f64,
    ellipse: Option<BodyGeometry>,
    twilight: f64,
    mode: Rounding,
) -> Option<RgbImage> {
    let (w, h) = day.dimensions();
    if day.dimensions() != night.dimensions() {
        return None;
    }
    let target_range = dot(target.center, target.center, mode).sqrt();
    let companion_range = dot(center, center, mode).sqrt();
    if companion_range > target_range {
        return Some(day);
    }
    let t = target.center.map(|n| n / target_range);
    let p = center.map(|n| n / companion_range);
    let delta = dot(p, t, mode).acos();
    if delta > 1.1 * (target.radius_au / target_range + radius / companion_range) {
        return Some(day);
    }
    let sun_size = (696000.0 / AU_KM) / target_range;
    let border = (twilight * (PI / 180.0)).sin();
    let bounds = day.map_bounds();
    let (north, west, dlat, dlon) = day.grid_axes(1.);
    let flip = if bounds.is_some() {
        1.0
    } else {
        target.body.flip()
    };
    let mut data = day.rgb_bytes().to_vec();
    let eclipse = ellipse.and_then(|p| {
        let ratio = p.ellipsoid_ratio()?;
        let mut sun = p.world_to_body([0.; 3]);
        sun[2] *= ratio;
        Some((p, ratio, sun))
    });
    let stride = w as usize * 3;
    crate::parallel::rows(
        &mut data,
        stride,
        #[inline(always)]
        |y, row| {
            let night = &night.rgb_bytes()[y * stride..][..stride];
            let lat = madd(mode, -(y as f64 + 0.5), dlat, north);
            for x in 0..w {
                let lon = madd(mode, f64::from(x) + 0.5, dlon, west);
                let xyz = target.surface_point(lon * flip, lat, target.surface_radius(lat));
                let n = sub(target.center, xyz);
                if dot(n, target.center, mode)
                    / (dot(n, n, mode) * dot(target.center, target.center, mode)).sqrt()
                    < -border
                {
                    continue;
                }
                let ray = sub(center, xyz);
                let p_range = dot(ray, ray, mode).sqrt();
                let p_size = radius / p_range;
                let solar_range = dot(xyz, xyz, mode).sqrt();
                let s = xyz.map(|n| -n / solar_range);
                let p = ray.map(|n| n / p_range);
                let sep = dot(s, p, mode).acos();
                if sep > sun_size + p_size {
                    continue;
                }
                let cover = if let Some((body, ratio, sun)) = eclipse {
                    let mut point = body.world_to_body(xyz);
                    point[2] *= ratio;
                    let ray = sub(point, sun);
                    let u = dot(sun.map(|v| -v), ray, mode) / dot(ray, ray, mode);
                    let mut closest = std::array::from_fn(|i| madd(mode, u, ray[i], sun[i]));
                    closest[2] /= ratio;
                    let lat = body
                        .world_to_geographic(body.body_to_world(closest))
                        .latitude;
                    let d = (body.surface_radius(lat) - sep / p_size) / (sun_size / p_size);
                    if d < -1.0 {
                        0.0
                    } else if d > 1.0 {
                        1.0
                    } else {
                        (madd(mode, d, madd(mode, -d, d, 1.0).sqrt(), d.asin()) + FRAC_PI_2) / PI
                    }
                } else {
                    disk_overlap(sep, sun_size, p_size, mode)
                };
                if cover >= 0.0 {
                    let offset = 3 * x as usize;
                    for i in offset..offset + 3 {
                        row[i] = madd(
                            mode,
                            1.0 - cover,
                            f64::from(row[i]),
                            cover * f64::from(night[i]),
                        ) as u8;
                    }
                }
            }
        },
    );
    Some(RgbImage::from_rgb_bytes(w, h, data)?.with_map_bounds(bounds))
}

fn disk_overlap(d: f64, r0: f64, r1: f64, mode: Rounding) -> f64 {
    if d > r0 + r1 {
        return 0.0;
    }
    if d < (r0 - r1).abs() {
        if r0 < r1 {
            return 1.0;
        }
        let ratio = r1 / r0;
        return ratio * ratio;
    }
    let r0sq = r0 * r0;
    let r1sq = r1 * r1;
    let c0 = (madd(mode, d, d, r0sq) - r1sq) / (2.0 * r0 * d);
    let c1 = (madd(mode, d, d, r1sq) - r0sq) / (2.0 * r1 * d);
    let a0 = c0.acos();
    let a1 = c1.acos();
    let s0 = madd(mode, -c0, a0.sin(), a0);
    let s1 = madd(mode, -c1, a1.sin(), a1);
    madd(mode, r0sq, s0, r1sq * s1) / (PI * r0sq)
}

#[inline(always)]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

#[inline(always)]
fn dot(a: [f64; 3], b: [f64; 3], mode: Rounding) -> f64 {
    madd(mode, a[2], b[2], madd(mode, a[0], b[0], a[1] * b[1]))
}
