//! Equatorial J2000 ephemerides for the natural satellites of Saturn.

#![allow(
    clippy::excessive_precision,
    reason = "Preserve literal coefficients and constants from the compatibility reference."
)]

use crate::{
    analytic_orbit_math::{kepler, precess_b1950, rotate_x, rotate_z},
    math::{multiply_add, Rounding},
    projection::{sin_cos},
    saturn_moon_tables::{Term, AL0, AM, AN0, MOONS, P, PREFIX, Q, TAM, Z, ZT},
};
use std::f64::consts::{PI, TAU};

const RAD: f64 = PI / 180.0;

/// Natural satellites in the Saturn system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaturnMoon {
    /// Mimas.
    Mimas,
    /// Enceladus.
    Enceladus,
    /// Tethys.
    Tethys,
    /// Dione.
    Dione,
    /// Rhea.
    Rhea,
    /// Titan.
    Titan,
    /// Iapetus.
    Iapetus,
    /// Hyperion.
    Hyperion,
    /// Phoebe.
    Phoebe,
}

impl SaturnMoon {
    /// Bodies tabulated in the 1.6.2 analytic ephemeris.
    pub const ALL: [Self; 9] = [
        Self::Mimas,
        Self::Enceladus,
        Self::Tethys,
        Self::Dione,
        Self::Rhea,
        Self::Titan,
        Self::Iapetus,
        Self::Hyperion,
        Self::Phoebe,
    ];

    /// The conventional name used by scene files.
    pub const fn name(self) -> &'static str {
        [
            "Mimas",
            "Enceladus",
            "Tethys",
            "Dione",
            "Rhea",
            "Titan",
            "Iapetus",
            "Hyperion",
            "Phoebe",
        ][self as usize]
    }

    pub(crate) const fn radius_km(self) -> f64 {
        [198.6, 249.4, 529.8, 559., 764., 2575., 718., 141.5, 110.][self as usize]
    }

    pub(crate) fn rotation(self, days: f64, centuries: f64, mode: Rounding) -> [f64; 3] {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let t = centuries;
        let a = m(-0.036, t, 40.66);
        let d = m(-0.004, t, 83.52);
        let s5 = (m(506.2, t, 316.45) * RAD).sin();
        let (ra, dec, meridian, rate) = match self {
            Self::Mimas => {
                let (s, c) = sin_cos(m(-36505.5, t, 177.40) * RAD);
                (
                    m(13.56, s, a),
                    m(-1.53, c, d),
                    m(-44.85, s5, m(-13.48, s, 337.46)),
                    381.994550,
                )
            }
            Self::Enceladus => (a, d, 2.82, 262.7318996),
            Self::Tethys => {
                let (s, c) = sin_cos(m(-7225.9, t, 300.00) * RAD);
                (
                    m(9.66, s, a),
                    m(-1.09, c, d),
                    m(2.23, s5, m(-9.60, s, 10.45)),
                    190.6979085,
                )
            }
            Self::Dione => (a, d, 357.00, 131.5349316),
            Self::Rhea => {
                let (s, c) = sin_cos(m(-1016.3, t, 345.20) * RAD);
                (
                    m(3.10, s, m(-0.036, t, 40.38)),
                    m(-0.35, c, m(-0.004, t, 83.55)),
                    m(-3.08, s, 235.16),
                    79.6900478,
                )
            }
            Self::Titan => {
                let (s, c) = sin_cos(m(-52.1, t, 29.80) * RAD);
                (
                    m(2.66, s, m(-0.036, t, 36.41)),
                    m(-0.30, c, m(-0.004, t, 83.94)),
                    m(-2.64, s, 189.64),
                    22.5769768,
                )
            }
            Self::Iapetus => (m(-3.949, t, 318.16), m(-1.143, t, 75.03), 350.20, 4.5379572),
            Self::Hyperion => (m(-0.036, t, 40.589), m(-0.004, t, 83.537), 0., 0.),
            Self::Phoebe => (355., 68.70, 304.70, 930.8338720),
        };
        [ra, dec, m(rate, days, meridian)]
    }
}

fn tass(day: f64, index: usize, mode: Rounding) -> [f64; 6] {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let t = (day - 2444240.0) / 365.25;
    let mut lon = [0.; 7];
    for (i, v) in lon.iter_mut().enumerate() {
        for &([a, p, f], _) in &MOONS[i][1][..PREFIX[i]] {
            *v = m(a, m(t, f, p).sin(), *v);
        }
    }
    let angle = |&([_, p, f], ks): &Term| {
        let phase = ks
            .into_iter()
            .zip(lon)
            .fold(p, |sum, (ki, longitude)| m(f64::from(ki), longitude, sum));
        m(t, f, phase)
    };
    let terms = &MOONS[index];
    let mut e = [0.0; 6];
    for term in terms[0] {
        e[0] = m(term.0[0], angle(term).cos(), e[0]);
    }
    let mut mean = lon[index] + AL0[index];
    for term in &terms[1][PREFIX[index]..] {
        mean = m(term.0[0], angle(term).sin(), mean);
    }
    let (s, c) = sin_cos(m(AN0[index], t, mean));
    e[1] = s.atan2(c);
    for (component, pos) in [(2, 2), (3, 4)] {
        for term in terms[component] {
            let (s, c) = sin_cos(angle(term));
            e[pos] = m(term.0[0], c, e[pos]);
            e[pos + 1] = m(term.0[0], s, e[pos + 1]);
        }
    }
    e
}

fn hyperion(day: f64, mode: Rounding) -> [f64; 6] {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let t = day - 2451545.0;
    let mut e = [-0.1574686065780747e-2, 0.4348683610500939e1, 0., 0., 0., 0.];
    for &[a, p, f] in P {
        e[0] = m(a, m(t, f, p).cos(), e[0]);
    }
    for &[a, p, f] in Q {
        e[1] = m(a, m(t, f, p).sin(), e[1]);
    }
    e[1] = m(0.2953088138695055, t, e[1]) % TAU;
    if e[1] < 0. {
        e[1] += TAU;
    }
    for (terms, pos) in [(Z, 2), (ZT, 4)] {
        for &[a, p, f] in terms {
            let (s, c) = sin_cos(m(t, f, p));
            e[pos] = m(a, c, e[pos]);
            e[pos + 1] = m(a, s, e[pos + 1]);
        }
    }
    e
}

fn phoebe(day: f64, mode: Rounding) -> [f64; 3] {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let t = day - 2433282.5;
    let years = t / 365.25;
    let axis = 0.0865752;
    let e = 0.16326;
    let lambda = m(-0.6541068, t, 277.872) * RAD;
    let lp = m(-0.19586, years, 280.165) * RAD;
    let inc = m(m(-0.020, years, 173.949), RAD, -PI);
    let node = m(-0.41353, years, 245.998) * RAD;
    let value = kepler(e, lambda - lp, mode);
    let (s, c) = sin_cos(value);
    let v = [axis * (c - e), axis * f64::sqrt(1. - e * e) * s, 0.];
    let v = rotate_z(v, -(lp - node), mode);
    let v = rotate_x(v, -inc, mode);
    let v = rotate_z(v, -node, mode);
    precess_b1950(rotate_x(v, -23.4457889 * RAD, mode), mode)
}

/// Position relative to Saturn, in AU, at the specified dynamical Julian day.
pub fn relative_position(moon: SaturnMoon, day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !day.is_finite() {
        return None;
    }
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let (elements, mass, rate) = match moon {
        SaturnMoon::Phoebe => {
            let result = phoebe(day, mode);
            return result.iter().all(|c| c.is_finite()).then_some(result);
        }
        SaturnMoon::Hyperion => (
            hyperion(day, mode),
            1. / 0.3333333333333000e8,
            0.2953088138695000 * 365.25,
        ),
        _ => {
            let i = moon as usize;
            (tass(day, i, mode), 1. / TAM[i], AM[i] * 365.25)
        }
    };
    let [delta, lon, k, h, p, q] = elements;
    let n = rate * (1. + delta);
    let g: f64 = 0.01720209895 * 365.25;
    let mu = g * g / 3498.790 * (1. + mass);
    let axis = (mu / (n * n)).powf(1. / 3.);
    let (sin_lon, cos_lon) = sin_cos(lon);
    let mut fle = m(h, cos_lon, m(-k, sin_lon, lon));
    for _ in 0..80 {
        let (s, c) = sin_cos(fle);
        let correction = m(-h, c, m(k, s, lon - fle)) / m(-h, s, m(-k, c, 1.));
        fle += correction;
        if correction.abs() <= 1e-14 {
            break;
        }
    }
    let (s, c) = sin_cos(fle);
    let dlf = m(-k, s, h * c);
    let phi = m(-h, h, m(-k, k, 1.)).sqrt();
    let psi = 1. / (1. + phi);
    let x = axis * m(-psi * h, dlf, c - k);
    let y = axis * m(psi * k, dlf, s - h);
    let dwho = 2. * m(-p, p, m(-q, q, 1.)).sqrt();
    let rtp = m(-2. * q, q, 1.);
    let rtq = m(-2. * p, p, 1.);
    let rdg = 2. * q * p;
    let x1 = m(x, rtp, y * rdg);
    let y1 = m(x, rdg, y * rtq);
    let z1 = m(-x, q, y * p) * dwho;
    let (si, ci) = sin_cos(28.0512 * RAD);
    let (so, co) = sin_cos(169.5291 * RAD);
    let out = [
        m(so * si, z1, m(co, x1, -so * ci * y1)),
        m(-co * si, z1, m(so, x1, co * ci * y1)),
        m(si, y1, ci * z1),
    ];
    let result = rotate_x(out, -23.4392911 * RAD, mode);
    result.iter().all(|c| c.is_finite()).then_some(result)
}
