//! Analytic planet positions for the legacy default ephemeris.
//!
//! The constants are from the Simon et al. (1994) model as
//! used by Xplanet 1.6.2's EphemerisLow. The position is referred to
//! J2000-equatorial axes, not Earth-fixed axes.

#![allow(
    clippy::needless_range_loop,
    reason = "Keep the ported loop structure and arithmetic order."
)]

use crate::math::multiply_add as madd;

use crate::math::Rounding;
use std::f64::consts::{PI, TAU};

/// Planets covered by the 1.6.2 default analytic mean-elements model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyticPlanet {
    /// Mercury.
    Mercury,
    /// Venus.
    Venus,
    /// Earth (the Earth-Moon barycentric solution as used by 1.6.2).
    Earth,
    /// Mars.
    Mars,
    /// Jupiter.
    Jupiter,
    /// Saturn.
    Saturn,
    /// Uranus.
    Uranus,
    /// Neptune.
    Neptune,
}

/// Returns the heliocentric Earth position in AU for a Julian ephemeris day.
pub fn position(julian_ephemeris_day: f64, rounding: Rounding) -> Option<[f64; 3]> {
    planet_position(AnalyticPlanet::Earth, julian_ephemeris_day, rounding)
}

/// Returns a heliocentric position in J2000-equatorial axes and AU.
/// The Sun, Pluto, moons, JPL kernels and CSPICE use separate paths.
pub fn planet_position(
    planet: AnalyticPlanet,
    julian_ephemeris_day: f64,
    rounding: Rounding,
) -> Option<[f64; 3]> {
    if !julian_ephemeris_day.is_finite() {
        return None;
    }
    const RAD: f64 = PI / 180.0;
    let t = (julian_ephemeris_day - 2_451_545.0) / 365_250.0;
    let t2 = t * t;
    let m = |a: f64, b: f64, c: f64| madd(rounding, a, b, c);
    let quadratic = |origin, linear, square| m(t2, square, m(t, linear, origin));
    let arcsec =
        |origin, linear, square| m(t2, square, m(3_600.0, origin, t * linear)) * RAD / 3_600.0;
    let model = &crate::planet_coefficients::MODEL[planet as usize];
    let [c0, c1, c2] = model.semi_major;
    let mut a = quadratic(c0, c1, c2);
    let [c0, c1, c2] = model.longitude;
    let mut longitude = arcsec(c0, c1, c2);
    let [c0, c1, c2] = model.eccentricity;
    let ecc = quadratic(c0, c1, c2);
    let [c0, c1, c2] = model.perihelion;
    let perihelion = arcsec(c0, c1, c2) % TAU;
    let [c0, c1, c2] = model.inclination;
    let inclination = arcsec(c0, c1, c2);
    let [c0, c1, c2] = model.ascending_node;
    let node = arcsec(c0, c1, c2) % TAU;
    let phase = 0.359_536_20 * t;
    let term = |(frequency, cosine, sine): (i32, f64, f64)| {
        let (sin, cos) = sin_cos(f64::from(frequency) * phase);
        m(cosine, cos, sine * sin)
    };
    for j in 0..8 {
        a += term(model.distance_terms[j]) * 1e-7;
        longitude += term(model.longitude_terms[j]) * 1e-7;
    }
    a += (t * term(model.distance_terms[8])) * 1e-7;
    for j in 8..10 {
        longitude += (t * term(model.longitude_terms[j])) * 1e-7;
    }
    longitude %= TAU;

    let (sp, cp) = sin_cos(perihelion);
    let (sn, cn) = sin_cos(node);
    let half_sin = (inclination / 2.0).sin();
    let (k, h) = (ecc * cp, ecc * sp);
    let (q, p) = (half_sin * cn, half_sin * sn);
    let ellipsoid_e = m(-h, h, m(-k, k, 1.0)).sqrt();
    let ellipsoid_i = m(-p, p, m(-q, q, 1.0)).sqrt();
    let (cos_w, sin_w, r) = solve(longitude, [k, h], 1.0 / (1.0 + ellipsoid_e), rounding)?;
    let perpendicular = m(p, cos_w, -(q * sin_w));
    let scaled = a * r;
    let x = scaled * m(-2.0 * p, perpendicular, cos_w);
    let y = scaled * m(2.0 * q, perpendicular, sin_w);
    let z = -2.0 * scaled * ellipsoid_i * perpendicular;
    let (se, ce) = sin_cos(23.439_291_1 * RAD);
    Some([x, m(y, ce, -(z * se)), m(z, ce, y * se)])
}

#[inline(never)]
fn sin_cos(x: f64) -> (f64, f64) {
    x.sin_cos()
}

fn solve(longitude: f64, [k, h]: [f64; 2], u: f64, rounding: Rounding) -> Option<(f64, f64, f64)> {
    let magnitude = k.hypot(h);
    let square = magnitude * magnitude;
    let cube = magnitude * square;
    let m = |a, b, c| madd(rounding, a, b, c);
    let mut anomaly = m(
        0.375 * cube,
        (3.0 * longitude).sin(),
        m(
            0.5 * square,
            (2.0 * longitude).sin(),
            m(magnitude - cube / 8.0, longitude.sin(), longitude),
        ),
    );
    for _ in 0..10 {
        let (sin, cos) = sin_cos(anomaly);
        // Preserve the separate operations in the reference complex
        // multiplication. Fusing these changes the Kepler iterate.
        let real = k * cos - (-h * sin);
        let imag = k * sin + (-h * cos);
        let correction = longitude - anomaly + imag;
        let r = 1.0 - real;
        if correction.abs() < 1e-12 {
            let re = ((-k + cos) + (u * h) * imag) / r;
            let im = ((-h + sin) - (u * k) * imag) / r;
            return Some((re, im, r));
        }
        anomaly += correction / r;
    }
    None
}
