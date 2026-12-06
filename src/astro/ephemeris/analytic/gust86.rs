//! GUST86 neighboring satellite positions, as used by the 1.6.2 renderer.

use crate::{
    analytic_orbit_math::precess_b1950,
    math::{multiply_add, Rounding},
    projection::{sin_cos},
    uranus_series,
};
use std::f64::consts::{PI, TAU};
const RAD: f64 = PI / 180.;
const AU_KM: f64 = 149597870.66;

/// The five natural satellites of Uranus in the reference catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UranusMoon {
    /// Miranda.
    Miranda,
    /// Ariel.
    Ariel,
    /// Umbriel.
    Umbriel,
    /// Titania.
    Titania,
    /// Oberon.
    Oberon,
}
impl UranusMoon {
    /// The known satellites in orbit order.
    pub const ALL: [Self; 5] = [
        Self::Miranda,
        Self::Ariel,
        Self::Umbriel,
        Self::Titania,
        Self::Oberon,
    ];

    /// The scene name.
    pub const fn name(self) -> &'static str {
        ["Miranda", "Ariel", "Umbriel", "Titania", "Oberon"][self as usize]
    }

    pub(crate) fn orientation(self, day: f64, t: f64, mode: Rounding) -> (f64, [f64; 3]) {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let u12 = m(2863.96, t, 316.41) * RAD;
        if self == Self::Miranda {
            let u11 = m(41887.66, t, 141.69) * RAD;
            let (s, c) = sin_cos(u11);
            let (s2, c2) = sin_cos(2. * u11);
            let w = m(
                -0.09,
                s2,
                m(
                    1.15,
                    s,
                    m(0.15, (2. * u12).sin(), m(-1.27, u12.sin(), 30.70)),
                ),
            );
            return (
                235.8,
                [
                    m(-0.04, s2, m(4.41, s, 257.42)),
                    m(-0.02, c2, m(4.25, c, -15.08)),
                    m(-254.6906892, day, w),
                ],
            );
        }
        let ix = self as usize - 1;
        let u = m(
            [-51.94, -93.17, -75.32, -504.81][ix],
            t,
            [304.01, 308.71, 340.82, 259.14][ix],
        ) * RAD;
        let (s, c) = sin_cos(u);
        let w = m(
            [0.08, 0.06, 0.08, 0.04][ix],
            s,
            m(
                [0.05, -0.09, 0., 0.][ix],
                u12.sin(),
                [156.22, 108.05, 77.74, 6.77][ix],
            ),
        );
        (
            [578.9, 584.7, 788.9, 761.4][ix],
            [
                m([0.29, 0.21, 0.29, 0.16][ix], s, 257.43),
                m([0.28, 0.20, 0.28, 0.16][ix], c, -15.10),
                m(
                    [-142.8356681, -86.8688923, -41.3514316, -26.7394932][ix],
                    day,
                    w,
                ),
            ],
        )
    }
}

fn eccentric_longitude(l: f64, k: f64, h: f64, mode: Rounding) -> f64 {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    if l == 0. {
        return 0.;
    }
    let mut f = l;
    let mut prev = l.abs();
    for _ in 0..20 {
        let (s, c) = sin_cos(f);
        let err = m(h, c, m(-k, s, f)) - l;
        let slope = m(-h, s, m(-k, c, 1.));
        let step = err / slope;
        let mut damp = 1.;
        for _ in 0..64 {
            let new = f - step / damp;
            let delta = (new - f).abs();
            if delta <= prev {
                if damp == 1. && delta <= 1e-16 && err <= 1e-16 {
                    return new;
                }
                prev = delta;
                f = new;
                break;
            }
            damp *= 2.;
        }
    }
    f
}

/// Original GUST86 analytic coordinates relative to Uranus, in equatorial J2000 AU.
pub fn relative_position(moon: UranusMoon, day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !day.is_finite() {
        return None;
    }
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let t = day - 2444239.5;
    let years = t / 365.25;
    let lon = [
        4.445190550,
        2.492952519,
        1.516148111,
        0.721718509,
        0.466692120,
    ];
    let l0 = [-0.238051, 3.098046, 2.285402, 0.856359, -0.915592];
    let nodes = std::array::from_fn(|i| m(lon[i], t, l0[i]) % TAU);
    let ecc = [20.082, 6.217, 2.865, 2.078, 0.386];
    let e0 = [0.611392, 2.408974, 2.067774, 0.735131, 0.426767];
    let e = std::array::from_fn(|i| m(ecc[i] * RAD, years, e0[i]));
    let inc = [-20.309, -6.288, -2.836, -1.843, -0.259];
    let i0 = [5.702313, 0.395757, 0.589326, 1.746237, 4.206896];
    let incl = std::array::from_fn(|i| m(inc[i] * RAD, years, i0[i]));
    let [rate, l, k, h, q, p] = uranus_series::elements(moon, t, nodes, e, incl, mode);
    let n = rate / 86400.;
    let gm = [4.4, 86.1, 84.0, 230.0, 200.0];
    let a = ((5794554.5 - (4.4 + 86.1 + 84.0 + 230.0 + 200.0) + gm[moon as usize]) / (n * n))
        .powf(1. / 3.)
        / AU_KM;
    let phi = m(-h, h, m(-k, k, 1.)).sqrt();
    let psi = 1. / (1. + phi);
    let rki = m(-p, p, m(-q, q, 1.)).sqrt();
    let (s, c) = sin_cos(eccentric_longitude(l % TAU, k, h, mode));
    let r = m(-k, s, h * c);
    let tx = [a * (m(-psi * h, r, c) - k), a * (m(psi * k, r, s) - h)];
    let cross = 2. * p * q;
    let x = m(m(-2. * p, p, 1.), tx[0], cross * tx[1]);
    let y = m(cross, tx[0], m(-2. * q, q, 1.) * tx[1]);
    let z = m(-2. * p * rki, tx[0], 2. * q * rki * tx[1]);
    let (sa, ca) = sin_cos(76.6067 * RAD);
    let (sd, cd) = sin_cos(15.0322 * RAD);
    let b1950 = [
        m(ca * cd, z, m(sa, x, ca * sd * y)),
        m(sa * cd, z, m(-ca, x, sa * sd * y)),
        m(-cd, y, sd * z),
    ];
    let result = precess_b1950(b1950, mode);
    result.iter().all(|v| v.is_finite()).then_some(result)
}
