//! Analytic Mars satellite positions used in the Xplanet 1.6.2 reference.
//!
//! Orbital elements: Sinclair, A&A 220, 321–328 (1989).

use crate::{
    analytic_orbit_math::{kepler, precess_b1950, rotate_x, rotate_z},
    math::{multiply_add, Rounding},
    projection::{sin_cos},
};

const RAD: f64 = std::f64::consts::PI / 180.;
const AU_KM: f64 = 149597870.66;

/// Natural satellites of Mars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarsMoon {
    /// Phobos.
    Phobos,
    /// Deimos.
    Deimos,
}

impl MarsMoon {
    /// Conventional name in the scene configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Phobos => "Phobos",
            Self::Deimos => "Deimos",
        }
    }

    pub(crate) fn orientation(self, d: f64, t: f64, mode: Rounding) -> (f64, [f64; 3]) {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        match self {
            Self::Phobos => {
                let (s, c) = sin_cos(m(-0.4357640, d, 169.51) * RAD);
                let s2 = (m(1128.4096700, d, 192.93) * RAD).sin();
                let a = m(1.79, s, m(-0.108, t, 317.68));
                let delta = m(-1.08, c, m(-0.061, t, 52.90));
                let w = m(-0.78, s2, m(-1.42, s, m(8.864 * t, t, 35.06)));
                (10., [a, delta, m(1128.8445850, d, w)])
            }
            Self::Deimos => {
                let (s, c) = sin_cos(m(-0.0181510, d, 53.47) * RAD);
                let a = m(2.98, s, m(-0.108, t, 316.65));
                let delta = m(-1.78, c, m(-0.061, t, 53.52));
                let w = m(0.19, c, m(-2.58, s, m(-0.520 * t, t, 79.41)));
                (6., [a, delta, m(285.1618970, d, w)])
            }
        }
    }
}

/// Equatorial J2000 coordinates relative to Mars, in AU, at a dynamical Julian day.
pub fn relative_position(moon: MarsMoon, day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !day.is_finite() {
        return None;
    }
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let d = day - 2441266.5;
    let y = d / 365.25;
    let (a, e, i, l, p, k, n, j) = match moon {
        MarsMoon::Phobos => (
            9379.40,
            0.014979,
            1.1029 * RAD,
            m(0.001237 * y, y, m(1128.8445566, d, 232.412)) * RAD,
            m(0.435258, d, 278.96) * RAD,
            m(-0.435330, d, 327.90) * RAD,
            m(-0.00140, y, 47.386) * RAD,
            m(0.00080, y, 37.271) * RAD,
        ),
        MarsMoon::Deimos => {
            let k = m(-0.018008, d, 240.38) * RAD;
            let l = m(285.1618875, d, 28.963) * RAD + (-0.274 * (k - 43.83 * RAD).sin()) * RAD;
            (
                23461.13,
                0.000391,
                1.7901 * RAD,
                l,
                m(0.017985, d, 111.7) * RAD,
                k,
                m(-0.00138, y, 46.367) * RAD,
                m(0.00079, y, 36.623) * RAD,
            )
        }
    };
    let axis = a / AU_KM;
    let (s, c) = sin_cos(kepler(e, l - p, mode));
    let v = [axis * (c - e), axis * m(-e, e, 1.).sqrt() * s, 0.];
    let v = rotate_z(v, -(p - (k + n)), mode);
    let v = rotate_x(v, -i, mode);
    let v = rotate_z(v, -k, mode);
    let v = rotate_x(v, -j, mode);
    let result = precess_b1950(rotate_z(v, -n, mode), mode);
    result.iter().all(|c| c.is_finite()).then_some(result)
}
