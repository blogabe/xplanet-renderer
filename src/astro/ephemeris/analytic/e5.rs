//! E5 analytic positions for Jupiter's four Galilean satellites.
use crate::{
    analytic_orbit_math::{precess_b1950, rotate_x, rotate_z},
    jupiter_series,
    math::{multiply_add, Rounding},
    projection::{sin_cos},
};

const RAD: f64 = std::f64::consts::PI / 180.;

/// Galilean satellites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JupiterMoon {
    /// Io.
    Io,
    /// Europa.
    Europa,
    /// Ganymede.
    Ganymede,
    /// Callisto.
    Callisto,
}
impl JupiterMoon {
    /// Galilean satellites in orbital order.
    pub const ALL: [Self; 4] = [Self::Io, Self::Europa, Self::Ganymede, Self::Callisto];
    /// Name used by the scene format.
    pub const fn name(self) -> &'static str {
        ["Io", "Europa", "Ganymede", "Callisto"][self as usize]
    }
    pub(crate) fn orientation(self, day: f64, t: f64, mode: Rounding) -> (f64, [f64; 3]) {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let vals: [(f64, f64); 6] = std::array::from_fn(|i| {
            sin_cos(
                m(
                    [4850.7, 1191.3, 262.1, 64.3, 2382.6, 6070.0][i],
                    t,
                    [283.90, 355.80, 119.90, 229.80, 352.25, 113.35][i],
                ) * RAD,
            )
        });
        let (a, d, w, rate, radius, da, dd, dw) = match self {
            Self::Io => (
                268.05,
                64.50,
                200.39,
                203.4889538,
                1821.6,
                [0.094, 0.024, 0., 0., 0., 0.],
                [0.040, 0.011, 0., 0., 0., 0.],
                [-0.085, -0.022, 0., 0., 0., 0.],
            ),
            Self::Europa => (
                268.08,
                64.51,
                35.67,
                101.3747235,
                1560.8,
                [0., 1.086, 0.060, 0.015, 0.009, 0.],
                [0., 0.468, 0.026, 0.007, 0.002, 0.],
                [0., -0.980, -0.054, -0.014, -0.008, 0.],
            ),
            Self::Ganymede => (
                268.20,
                64.57,
                44.04,
                50.3176081,
                2631.2,
                [0., -0.037, 0.431, 0.091, 0., 0.],
                [0., -0.016, 0.186, 0.039, 0., 0.],
                [0., 0.033, -0.389, -0.082, 0., 0.],
            ),
            Self::Callisto => (
                268.72,
                64.83,
                259.73,
                21.5710715,
                2410.3,
                [0., 0., -0.068, 0.590, 0., 0.010],
                [0., 0., -0.029, 0.254, 0., -0.004],
                [0., 0., 0.061, -0.533, 0., -0.009],
            ),
        };
        let mut values = [m(-0.009, t, a), m(0.003, t, d), w];
        for (i, (s, c)) in vals.into_iter().enumerate() {
            values[0] = m(da[i], s, values[0]);
            values[1] = m(dd[i], c, values[1]);
            values[2] = m(dw[i], s, values[2]);
        }
        values[2] = m(rate, day, values[2]);
        (radius, values)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Arguments {
    pub l: [f64; 4],
    pub node: [f64; 4],
    pub psi: f64,
    pub gp: f64,
    pub g: f64,
    pub phi: f64,
    pub peri: [f64; 4],
    pub phase: [f64; 4],
    pub pij: f64,
    pub pig2: f64,
}
const MOTION: [f64; 4] = [
    203.48895579033,
    101.37472473479,
    50.31760920702,
    21.57107117668,
];
impl Arguments {
    fn at(t: f64, mode: Rounding) -> Self {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let time_polys = |a: [f64; 4], b: [f64; 4]| std::array::from_fn(|i| m(a[i], t, b[i]) * RAD);
        let g = m(0.08309257010, t, 30.237557) * RAD;
        let pij = 13.469942 * RAD;
        Self {
            l: time_polys(MOTION, [106.077187, 175.731615, 120.558829, 84.444587]),
            node: time_polys(
                [
                    -0.13279385940,
                    -0.03263063731,
                    -0.00717703155,
                    -0.00175933880,
                ],
                [312.334566, 100.441116, 119.194241, 322.618633],
            ),
            peri: time_polys(
                [0.16138586144, 0.04726306609, 0.00712733949, 0.00183999637],
                [97.088086, 154.866335, 188.184037, 335.286807],
            ),
            psi: m(-2.08362e-6, t, 316.518203) * RAD,
            gp: m(0.03345973390, t, 31.978528) * RAD,
            phi: m(0.17379190461, t, 199.676608) * RAD,
            phase: [
                188.374346 * RAD,
                52.224824 * RAD,
                257.184000 * RAD,
                149.152605 * RAD,
            ],
            g,
            pij,
            pig2: 2. * (pij + g),
        }
    }
    fn complete(self, t: f64, mode: Rounding) -> Self {
        let Self {
            l,
            node,
            psi,
            gp,
            g,
            ..
        } = Self::at(t, mode);
        Self {
            l,
            node,
            psi,
            gp,
            g,
            ..self
        }
    }
}
/// Jupiter-relative equatorial J2000 position in AU at a dynamical Julian day.
pub fn relative_position(moon: JupiterMoon, day: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !day.is_finite() {
        return None;
    }
    let t = day - 2443000.5;
    let a = Arguments::at(t, mode);
    let i = moon as usize;
    let l = a.l[i];
    let r = [2.819353e-3, 4.485883e-3, 7.155366e-3, 12.585464e-3][i]
        * (1. + jupiter_series::terms(moon, 0, a, mode));
    let ups = jupiter_series::terms(moon, 1, a, mode);
    let a = a.complete(t + ups / (MOTION[i] * RAD), mode);
    let (s, c) = sin_cos(l - a.psi + ups);
    let v = rotate_x(
        [r * c, r * s, r * jupiter_series::terms(moon, 2, a, mode)],
        -3.10401 * RAD,
        mode,
    );
    let om = 99.95326 * RAD;
    let v = rotate_z(v, om - a.psi, mode);
    let v = rotate_x(v, -1.30691 * RAD, mode);
    let v = rotate_z(v, -om, mode);
    let result = precess_b1950(rotate_x(v, -23.4457889 * RAD, mode), mode);
    result.iter().all(|v| v.is_finite()).then_some(result)
}
