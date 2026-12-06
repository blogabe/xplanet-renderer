//! The legacy analytic ephemerides for Pluto, Charon, Triton and Nereid.

#![allow(
    clippy::approx_constant,
    reason = "Preserve literal coefficients and constants from the compatibility reference."
)]

use crate::{
    analytic_orbit_math::{kepler, precess_b1950, rotate_x, rotate_z},
    pluto_tables::{AX, AY, AZ, CX, CY, CZ, FQ, SX, SY, SZ},
    math::{multiply_add, Rounding},
    projection::{sin_cos},
};

const RAD: f64 = std::f64::consts::PI / 180.;
const AU_KM: f64 = 149597870.66;

// The Chapront polynomial uses a normalized time in [-1, 1].
const PLUTO_FIRST_DAY: f64 = 2_341_972.5;
const PLUTO_SPAN: f64 = 146_120.0;

pub(crate) fn pluto_in_range(day: f64) -> bool {
    (PLUTO_FIRST_DAY..=PLUTO_FIRST_DAY + PLUTO_SPAN).contains(&day)
}

/// Heliocentric equatorial J2000 Pluto coordinates in AU, at a dynamical Julian day.
/// Returns no position outside the fitted interval (approximately 1700–2100).
pub fn pluto(day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !pluto_in_range(day) {
        return None;
    }
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let x = 2. * (day - PLUTO_FIRST_DAY) / PLUTO_SPAN - 1.;
    let f = x * 73060.;
    let mut out = [0.; 3];
    let mut power = 1.;
    for i in 0..4 {
        for (j, a) in [AX[i], AY[i], AZ[i]].into_iter().enumerate() {
            out[j] = m(a, power, out[j]);
        }
        power *= x;
    }
    power = 1.;
    for terms in [0..82, 82..101, 101..106] {
        let mut series = [0.; 3];
        for i in terms {
            let (s, c) = sin_cos(FQ[i] * f);
            let cos = [CX[i], CY[i], CZ[i]];
            let sin = [SX[i], SY[i], SZ[i]];
            for j in 0..3 {
                series[j] += m(cos[j], c, sin[j] * s);
            }
        }
        for j in 0..3 {
            out[j] = m(series[j], power, out[j]);
        }
        power *= x;
    }
    let result = out.map(|n| n / 1e10);
    result.iter().all(|c| c.is_finite()).then_some(result)
}

/// Equatorial J2000 Charon coordinates relative to Pluto, in AU.
pub fn charon(day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !day.is_finite() {
        return None;
    }
    let a = 19130. / AU_KM;
    let (s, c) = sin_cos(multiply_add(mode, 360. / 6.38723, day - 2445000.5, 78.6) * RAD);
    let v = rotate_x([a * c, a * s, 0.], -94.3 * RAD, mode);
    Some(precess_b1950(rotate_z(v, -223.7 * RAD, mode), mode))
}

/// Natural satellites of Neptune in the old analytic ephemeris.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeptuneMoon {
    /// Triton.
    Triton,
    /// Nereid.
    Nereid,
}

impl NeptuneMoon {
    /// Name as used in the scene configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Triton => "Triton",
            Self::Nereid => "Nereid",
        }
    }

    pub(crate) fn orientation(self, days: f64, t: f64, mode: Rounding) -> (f64, [f64; 3]) {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        match self {
            Self::Nereid => (170., [299.36, 43.46, 0.]),
            Self::Triton => {
                let n = m(52.316, t, 177.85) * RAD;
                let mut abc = [299.36, 43.46, 296.53];
                let aa = [
                    -32.35, -6.28, -2.08, -0.74, -0.28, -0.11, -0.07, -0.02, -0.01,
                ];
                let dd = [22.55, 2.10, 0.55, 0.16, 0.05, 0.02, 0.01];
                let ww = [22.25, 6.73, 2.05, 0.74, 0.28, 0.11, 0.05, 0.02, 0.01];
                for i in 0..9 {
                    let (s, c) = sin_cos((i + 1) as f64 * n);
                    abc[0] = m(aa[i], s, abc[0]);
                    if let Some(&v) = dd.get(i) {
                        abc[1] = m(v, c, abc[1]);
                    }
                    abc[2] = m(ww[i], s, abc[2]);
                }
                abc[2] = m(-61.2572637, days, abc[2]);
                (1353., abc)
            }
        }
    }
}

/// Equatorial J2000 satellite coordinates relative to Neptune, in AU.
pub fn neptune_moon(moon: NeptuneMoon, day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !day.is_finite() {
        return None;
    }
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let (axis, l, e, i, o, w_arg, w, n, j) = match moon {
        NeptuneMoon::Triton => {
            let d = day - 2433282.5;
            let y = d / 365.25;
            let o = m(0.5430763965, y, 151.7973992) * RAD;
            let w = m(0.5295275852, y, 236.7318362) * RAD;
            (
                354611.773,
                m(61.25726751, d, 49.85334766) * RAD,
                0.0004102259410,
                157.6852321 * RAD,
                o,
                w,
                w + o,
                (90. + 298.3065940) * RAD,
                (90. - 42.51071244) * RAD,
            )
        }
        NeptuneMoon::Nereid => {
            let d = day - 2433680.5;
            let t = d / 36525.;
            let o = m(-3.650272562, t, 315.9958928) * RAD;
            let w = m(0.8696048083, t, 251.7242240) * RAD;
            (
                5511233.255,
                m(0.9996465329, d, 251.14984688) * RAD,
                0.750876291,
                6.748231850 * RAD,
                o,
                w,
                w - o,
                3.522 * RAD,
                22.313 * RAD,
            )
        }
    };
    let a = axis / AU_KM;
    let (s, c) = sin_cos(kepler(e, l - w_arg, mode));
    let v = [a * (c - e), a * m(-e, e, 1.).sqrt() * s, 0.];
    let v = rotate_z(v, -w, mode);
    let v = rotate_x(v, -i, mode);
    let v = rotate_z(v, -o, mode);
    let v = rotate_x(v, -j, mode);
    let result = precess_b1950(rotate_z(v, -n, mode), mode);
    result.iter().all(|c| c.is_finite()).then_some(result)
}
