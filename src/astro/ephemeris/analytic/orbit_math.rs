//! Shared orbital anomaly, coordinate rotation and frame conversion.

use crate::math::{multiply_add, Rounding};
use crate::projection::sin_cos;
use std::f64::consts::TAU;

pub(crate) fn rotate_x([x, y, z]: [f64; 3], theta: f64, mode: Rounding) -> [f64; 3] {
    let (s, c) = sin_cos(theta);
    let m = |a, b, d| multiply_add(mode, a, b, d);
    [x, m(y, c, z * s), m(z, c, -y * s)]
}
pub(crate) fn rotate_z([x, y, z]: [f64; 3], theta: f64, mode: Rounding) -> [f64; 3] {
    let (s, c) = sin_cos(theta);
    let m = |a, b, d| multiply_add(mode, a, b, d);
    [m(x, c, y * s), m(y, c, -x * s), z]
}
pub(crate) fn precess_b1950([x, y, z]: [f64; 3], mode: Rounding) -> [f64; 3] {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    [
        [0.9999256791774783, -0.0111815116768724, -0.0048590038154553],
        [0.0111815116959975, 0.9999374845751042, -0.0000271625775175],
        [0.0048590037714450, -0.0000271704492210, 0.9999881946023742],
    ]
    .map(|[a, b, c]| m(c, z, m(a, x, b * y)))
}

pub(crate) fn kepler(e: f64, mean: f64, mode: Rounding) -> f64 {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let mean = mean % TAU;
    let (mut low, mut high, mut value) = (mean - e, mean + e, mean);
    for _ in 0..80 {
        let error = m(-e, sine_only(value), value) - mean;
        if error == 0. {
            break;
        }
        if error > 0. {
            high = value;
        } else {
            low = value;
        }
        if high - low <= 1e-10 {
            value = (low + high) / 2.;
            break;
        }
        let next = value - error / m(-e, cosine_only(value), 1.);
        value = if low < next && next < high {
            next
        } else {
            (low + high) / 2.
        };
    }
    value
}

// The Newton branch computes sine before it knows whether cosine is needed.
// Keep those calls separate from the paired sin/cos used by final coordinates.
#[inline(never)]
fn sine_only(x: f64) -> f64 {
    x.sin()
}
#[inline(never)]
fn cosine_only(x: f64) -> f64 {
    x.cos()
}
