//! Deep-space continuation of the legacy SDP4 lunar/solar and resonance model.

use crate::{
    orbit_elements::OrbitElements,
    orbit_near::{
        GroundPoint, MINUTES_PER_DAY, NearOrbit, OrbitState, PI, TAU, TWO_THIRDS, XKE, actan, wrap,
    },
    math::{Rounding, multiply_add},
    projection::{sin_cos},
};

const ZNS: f64 = 1.19459e-5;
const ZES: f64 = 1.675e-2;
const ZNL: f64 = 1.5835218e-4;
const ZEL: f64 = 5.490e-2;
const THDT: f64 = 4.3752691e-3;
const STEP: f64 = 720.0;
const STEP2: f64 = 259200.0;

/// A single SDP4 propagation session, with the original resonance cursor
/// and its 30-minute cache for lunar and solar corrections.
#[derive(Clone, Debug)]
pub struct DeepOrbit {
    core: NearOrbit,
    secular: [f64; 5],
    solar: Periodic,
    lunar: Periodic,
    sidereal: f64,
    resonance: Option<Resonance>,
    cursor: Cursor,
    last_time: f64,
    cached_periodic: [f64; 5],
}

#[derive(Clone, Copy, Debug)]
struct Cursor {
    at: f64,
    longitude: f64,
    motion: f64,
}

#[derive(Clone, Copy, Debug)]
enum ResonanceKind {
    Synch([f64; 3]),
    HalfDay([f64; 10]),
}

#[derive(Clone, Copy, Debug)]
struct Resonance {
    kind: ResonanceKind,
    initial_longitude: f64,
    frequency_offset: f64,
}

#[derive(Clone, Copy, Debug)]
struct Periodic {
    phase: f64,
    rate: f64,
    eccentricity: f64,
    // Terms for [eccentricity, inclination, mean longitude, perigee, node].
    terms: [[f64; 3]; 5],
}

struct Perturber {
    cosg: f64,
    sing: f64,
    cosi: f64,
    sini: f64,
    cosh: f64,
    sinh: f64,
    coefficient: f64,
    rate: f64,
    eccentricity: f64,
    phase: f64,
}

impl DeepOrbit {
    /// Initializes SDP4 for an orbit whose corrected period is at least
    /// 225 minutes. Near-Earth and invalid input return None.
    pub fn new(elements: &OrbitElements, mode: Rounding) -> Option<Self> {
        let core = NearOrbit::new_for(elements, mode, true)?;
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let ds50 = elements.deep_epoch_ds50;
        if !ds50.is_finite() {
            return None;
        }
        let day = ds50 + 18261.5;
        let sidereal = wrap(m(6.3003880987, ds50, 1.72944494), mode);
        let (sin_node, cos_node) = sin_cos(core.node);
        let (stem, ctem) = sin_cos(m(-9.2422029e-4, day, 4.5236020));
        let cosi = m(-0.03568096, ctem, 0.91375164);
        let sini = m(-cosi, cosi, 1.0).sqrt();
        let sinh = 0.089683511 * stem / sini;
        let cosh = m(-sinh, sinh, 1.0).sqrt();
        let c = m(0.22997150, day, 4.7199672);
        let gamma = m(0.0019443680, day, 5.8351514);
        let (sing, cosg) = sin_cos(
            gamma
                + actan(
                    0.39785416 * stem / sini,
                    m(cosh, ctem, 0.91744867 * sinh * stem),
                )
                - m(-9.2422029e-4, day, 4.5236020),
        );
        let lunar = Perturber {
            cosg,
            sing,
            cosi,
            sini,
            cosh: m(cosh, cos_node, sinh * sin_node),
            sinh: m(sin_node, cosh, -cos_node * sinh),
            coefficient: 4.7968065e-7,
            rate: ZNL,
            eccentricity: ZEL,
            phase: wrap(c - gamma, mode),
        };
        let solar = Perturber {
            cosg: 1.945905e-1,
            sing: -9.8088458e-1,
            cosi: 9.1744867e-1,
            sini: 3.9785416e-1,
            cosh: cos_node,
            sinh: sin_node,
            coefficient: 2.9864797e-6,
            rate: ZNS,
            eccentricity: ZES,
            phase: wrap(m(0.017201977, day, 6.2565837), mode),
        };
        let (solar, s) = solar.coefficients(&core);
        let (lunar, l) = lunar.coefficients(&core);
        let singular = core.is_omm && core.sinio.abs() < 1e-12;
        let solar_node = if singular { 0.0 } else { s[4] / core.sinio };
        let (peri, node) = if singular {
            (s[3] + l[3], 0.0)
        } else {
            (
                m(
                    -core.cosio / core.sinio,
                    l[4],
                    m(-core.cosio, solar_node, s[3]) + l[3],
                ),
                solar_node + l[4] / core.sinio,
            )
        };
        let secular = [s[0] + l[0], s[1] + l[1], s[2] + l[2], peri, node];
        let resonance = Resonance::new(&core, sidereal, secular);
        let cursor = Cursor {
            at: 0.0,
            longitude: resonance.map_or(0.0, |r| r.initial_longitude),
            motion: core.xnodp,
        };
        Some(Self {
            core,
            secular,
            solar,
            lunar,
            sidereal,
            resonance,
            cursor,
            last_time: 1e20,
            cached_periodic: [0.0; 5],
        })
    }

    /// Samples a UTC Julian day, updating the session's periodic cache.
    pub fn at(&mut self, julian_day: f64) -> Option<OrbitState> {
        self.minutes_after_epoch((julian_day - self.core.epoch) * MINUTES_PER_DAY)
    }

    /// Returns the WGS-72 geographic point at a UTC Julian day.
    pub fn ground_at(&mut self, julian_day: f64) -> Option<GroundPoint> {
        self.at(julian_day)?
            .ground_point(julian_day, self.core.is_omm, self.core.mode)
    }

    /// Samples the original model at a signed offset in minutes.
    pub fn minutes_after_epoch(&mut self, t: f64) -> Option<OrbitState> {
        if !t.is_finite() || t.abs() > STEP * 100_000.0 {
            return None;
        }
        let c = &self.core;
        let m = |a, b, d| multiply_add(c.mode, a, b, d);
        let [sse, ssi, ssl, ssg, ssh] = self.secular;
        let mut mean = m(ssl, t, m(c.xmdot, t, c.anomaly));
        let mut peri = m(ssg, t, m(c.omgdot, t, c.perigee));
        let t2 = t * t;
        let mut node = m(ssh, t, m(c.xnodcf, t2, m(c.xnodot, t, c.node)));
        let mut incl = m(ssi, t, c.inclination);
        let mut ecc = m(sse, t, c.e0);
        if incl < 0.0 {
            incl = -incl;
            node += PI;
            peri -= PI;
        }
        let mut motion = c.xnodp;
        if let Some(resonance) = self.resonance {
            let (mean_new, motion_new) =
                resonance.update(&mut self.cursor, c, t, node, peri, self.sidereal)?;
            mean = mean_new;
            motion = motion_new;
        }
        let tempa = m(-c.c1, t, 1.0);
        let a = (XKE / motion).powf(TWO_THIRDS) * tempa * tempa;
        ecc -= c.bstar * c.c4 * t;
        mean = m(c.xnodp, c.t2cof * t2, mean);
        let (sinis, cosis) = sin_cos(incl);
        if (self.last_time - t).abs() >= 30.0 {
            self.last_time = t;
            let a = self.solar.at(t, c.mode);
            let b = self.lunar.at(t, c.mode);
            self.cached_periodic = std::array::from_fn(|i| a[i] + b[i]);
        }
        let [pe, pinc, pl, mut pgh, mut ph] = self.cached_periodic;
        incl += pinc;
        ecc += pe;
        if c.inclination >= 0.2 {
            ph = if c.is_omm && c.sinio.abs() < 1e-12 {
                0.0
            } else {
                ph / c.sinio
            };
            pgh = m(-c.cosio, ph, pgh);
            peri += pgh;
            node += ph;
            mean += pl;
        } else {
            let (sinok, cosok) = sin_cos(node);
            let alfdp = sinis * sinok + m(ph, cosok, pinc * cosis * sinok);
            let betdp = sinis * cosok + m(-ph, sinok, pinc * cosis * cosok);
            node = wrap(node, c.mode);
            let xls = m(cosis, node, mean + peri);
            let dls = m(-pinc * node, sinis, pl + pgh);
            let xls = xls + dls;
            let before = node;
            node = actan(alfdp, betdp);
            if (before - node).abs() > PI {
                if node < before {
                    node += TAU;
                } else {
                    node -= TAU;
                }
            }
            mean += pl;
            peri = m(-incl.cos(), node, xls - mean);
        }
        c.finish(a, ecc, mean + peri + node, node, peri, incl)
    }
}

impl Perturber {
    fn coefficients(self, c: &NearOrbit) -> (Periodic, [f64; 5]) {
        let m = |a, b, d| multiply_add(c.mode, a, b, d);
        let (sing, cosg) = sin_cos(c.perigee);
        let a1 = m(self.cosg, self.cosh, self.sing * self.cosi * self.sinh);
        let a3 = m(-self.sing, self.cosh, self.cosg * self.cosi * self.sinh);
        let a7 = m(-self.cosg, self.sinh, self.sing * self.cosi * self.cosh);
        let a8 = self.sing * self.sini;
        let a9 = m(self.sing, self.sinh, self.cosg * self.cosi * self.cosh);
        let a10 = self.cosg * self.sini;
        let a2 = m(c.cosio, a7, c.sinio * a8);
        let a4 = m(c.cosio, a9, c.sinio * a10);
        let a5 = m(-c.sinio, a7, c.cosio * a8);
        let a6 = m(-c.sinio, a9, c.cosio * a10);
        let x1 = m(a1, cosg, a2 * sing);
        let x2 = m(a3, cosg, a4 * sing);
        let x3 = m(-a1, sing, a2 * cosg);
        let x4 = m(-a3, sing, a4 * cosg);
        let x5 = a5 * sing;
        let x6 = a6 * sing;
        let x7 = a5 * cosg;
        let x8 = a6 * cosg;
        let z31 = m(12.0 * x1, x1, -3.0 * x3 * x3);
        let z32 = m(24.0 * x1, x2, -6.0 * x3 * x4);
        let z33 = m(12.0 * x2, x2, -3.0 * x4 * x4);
        let e2 = c.e0 * c.e0;
        let beta2 = 1.0 - e2;
        let beta = beta2.sqrt();
        let z1 = m(z31, e2, 3.0 * m(a1, a1, a2 * a2));
        let z2 = m(z32, e2, 6.0 * m(a1, a3, a2 * a4));
        let z3 = m(z33, e2, 3.0 * m(a3, a3, a4 * a4));
        let z11 = m(e2, m(-24.0 * x1, x7, -6.0 * x3 * x5), -6.0 * a1 * a5);
        let z12 = m(
            e2,
            m(-24.0, m(x2, x7, x1 * x8), -6.0 * m(x3, x6, x4 * x5)),
            -6.0 * m(a1, a6, a3 * a5),
        );
        let z13 = m(e2, m(-24.0 * x2, x8, -6.0 * x4 * x6), -6.0 * a3 * a6);
        let z21 = m(e2, m(24.0 * x1, x5, -6.0 * x3 * x7), 6.0 * a2 * a5);
        let z22 = m(
            e2,
            m(24.0, m(x2, x5, x1 * x6), -6.0 * m(x4, x7, x3 * x8)),
            6.0 * m(a4, a5, a2 * a6),
        );
        let z23 = m(e2, m(24.0 * x2, x6, -6.0 * x4 * x8), 6.0 * a4 * a6);
        let z1 = m(beta2, z31, z1 + z1);
        let z2 = m(beta2, z32, z2 + z2);
        let z3 = m(beta2, z33, z3 + z3);
        let s3 = self.coefficient * (1.0 / c.xnodp);
        let s2 = -0.5 * s3 / beta;
        let s4 = s3 * beta;
        let s1 = -15.0 * c.e0 * s4;
        let s5 = m(x1, x3, x2 * x4);
        let s6 = m(x2, x3, x1 * x4);
        let s7 = m(x2, x4, -x1 * x3);
        let nodal = if c.inclination < 5.2359877e-2 {
            0.0
        } else {
            -self.rate * s2 * (z21 + z23)
        };
        let secular = [
            s1 * self.rate * s5,
            s2 * self.rate * (z11 + z13),
            -self.rate * s3 * m(-6.0, e2, z1 + z3 - 14.0),
            s4 * self.rate * (z31 + z33 - 6.0),
            nodal,
        ];
        let terms = [
            [2.0 * s1 * s6, 2.0 * s1 * s7, 0.0],
            [2.0 * s2 * z12, 2.0 * s2 * (z13 - z11), 0.0],
            [
                -2.0 * s3 * z2,
                -2.0 * s3 * (z3 - z1),
                -2.0 * s3 * m(-9.0, e2, -21.0) * self.eccentricity,
            ],
            [
                2.0 * s4 * z32,
                2.0 * s4 * (z33 - z31),
                -18.0 * s4 * self.eccentricity,
            ],
            [-2.0 * s2 * z22, -2.0 * s2 * (z23 - z21), 0.0],
        ];
        (
            Periodic {
                phase: self.phase,
                rate: self.rate,
                eccentricity: self.eccentricity,
                terms,
            },
            secular,
        )
    }
}
impl Periodic {
    fn at(self, t: f64, mode: Rounding) -> [f64; 5] {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let angle = m(self.rate, t, self.phase);
        let (sn, cn) = sin_cos(m(2.0 * self.eccentricity, angle.sin(), angle));
        let f2 = m(0.5 * sn, sn, -0.25);
        let f3 = -0.5 * sn * cn;
        std::array::from_fn(|i| {
            let [a, b, c] = self.terms[i];
            let value = m(a, f2, b * f3);
            if i == 2 || i == 3 {
                m(c, sn, value)
            } else {
                value
            }
        })
    }
}

impl Resonance {
    fn new(c: &NearOrbit, thgr: f64, secular: [f64; 5]) -> Option<Self> {
        let n = c.xnodp;
        let esq = c.e0 * c.e0;
        let inv = 1.0 / c.aodp;
        let m = |a, b, d| multiply_add(c.mode, a, b, d);
        let [_, _, ssl, ssg, ssh] = secular;
        if n < 0.0052359877 && n > 0.0034906585 {
            let g200 = m(esq, m(0.8125, esq, -2.5), 1.0);
            let g310 = m(2.0, esq, 1.0);
            let g300 = m(esq, m(6.60937, esq, -6.0), 1.0);
            let f220 = 0.75 * (1.0 + c.cosio) * (1.0 + c.cosio);
            let f311 = m(
                0.9375 * c.sinio * c.sinio,
                m(3.0, c.cosio, 1.0),
                -0.75 * (1.0 + c.cosio),
            );
            let f330 = 1.0 + c.cosio;
            let f330 = 1.875 * f330 * f330 * f330;
            let factor = 3.0 * n * n * inv * inv;
            let coeff = [
                factor * f311 * g310 * 2.1460748e-6 * inv,
                2.0 * factor * f220 * g200 * 1.7891679e-6,
                3.0 * factor * f330 * g300 * 2.2123015e-7 * inv,
            ];
            let initial = c.anomaly + c.node + c.perigee - thgr;
            let delta = c.xmdot + (c.omgdot + c.xnodot) - THDT + ssl + ssg + ssh;
            Some(Self {
                kind: ResonanceKind::Synch(coeff),
                initial_longitude: initial,
                frequency_offset: delta - n,
            })
        } else if (0.00826..=0.00924).contains(&n) && c.e0 >= 0.5 {
            let e = c.e0;
            let ec = e * esq;
            let g = |a, b, d, f| m(f, ec, m(d, esq, m(b, e, a)));
            let g201 = m(e - 0.64, -0.440, -0.306);
            let [g211, g310, g322, g410, g422, g520] = if e <= 0.65 {
                [
                    g(3.616, -13.247, 16.290, 0.0),
                    g(-19.302, 117.390, -228.419, 156.591),
                    g(-18.9068, 109.7927, -214.6334, 146.5816),
                    g(-41.122, 242.694, -471.094, 313.953),
                    g(-146.407, 841.880, -1629.014, 1083.435),
                    g(-532.114, 3017.977, -5740.0, 3708.276),
                ]
            } else {
                [
                    g(-72.099, 331.819, -508.738, 266.724),
                    g(-346.844, 1582.851, -2415.925, 1246.113),
                    g(-342.585, 1554.908, -2366.899, 1215.972),
                    g(-1052.797, 4758.686, -7193.992, 3651.957),
                    g(-3581.69, 16178.11, -24462.77, 12422.52),
                    if e <= 0.715 {
                        g(1464.74, -4664.75, 3763.64, 0.0)
                    } else {
                        g(-5149.66, 29936.92, -54087.36, 31324.56)
                    },
                ]
            };
            let [g533, g521, g532] = if e < 0.7 {
                [
                    g(-919.2277, 4988.61, -9064.77, 5542.21),
                    g(-822.71072, 4568.6173, -8491.4146, 5337.524),
                    g(-853.666, 4690.25, -8624.77, 5341.4),
                ]
            } else {
                [
                    g(-37995.78, 161616.52, -229838.2, 109377.94),
                    g(-51752.104, 218913.95, -309468.16, 146349.42),
                    g(-40023.88, 170470.89, -242699.48, 115605.82),
                ]
            };
            let co = c.cosio;
            let theta2 = co * co;
            let si = c.sinio;
            let si2 = si * si;
            let f220 = 0.75 * (m(2.0, co, 1.0) + theta2);
            let f221 = 1.5 * si2;
            let f321 = 1.875 * si * m(-3.0, theta2, m(-2.0, co, 1.0));
            let f322 = -1.875 * si * m(-3.0, theta2, m(2.0, co, 1.0));
            let f441 = 35.0 * si2 * f220;
            let f442 = 39.3750 * si2 * si2;
            let f522 = 9.84375
                * si
                * m(
                    si2,
                    m(-5.0, theta2, m(-2.0, co, 1.0)),
                    0.33333333 * m(6.0, theta2, m(4.0, co, -2.0)),
                );
            let f523 = si
                * m(
                    4.92187512 * si2,
                    m(10.0, theta2, m(-4.0, co, -2.0)),
                    6.56250012 * m(-3.0, theta2, m(2.0, co, 1.0)),
                );
            let f542 =
                29.53125 * si * m(theta2, m(10.0, theta2, m(8.0, co, -12.0)), m(-8.0, co, 2.0));
            let f543 = 29.53125
                * si
                * m(
                    theta2,
                    m(-10.0, theta2, m(8.0, co, 12.0)),
                    m(-8.0, co, -2.0),
                );
            let mut term = 3.0 * (n * n) * (inv * inv);
            let mut k = term * 1.7891679e-6;
            let d0 = k * f220 * g201;
            let d1 = k * f221 * g211;
            term *= inv;
            k = term * 3.7393792e-7;
            let d2 = k * f321 * g310;
            let d3 = k * f322 * g322;
            term *= inv;
            k = 2.0 * term * 7.3636953e-9;
            let d4 = k * f441 * g410;
            let d5 = k * f442 * g422;
            term *= inv;
            k = term * 1.1428639e-7;
            let d6 = k * f522 * g520;
            let d7 = k * f523 * g532;
            k = 2.0 * term * 2.1765803e-9;
            let d8 = k * f542 * g521;
            let d9 = k * f543 * g533;
            let initial = c.anomaly + c.node + c.node - thgr - thgr;
            let delta = c.xmdot + c.xnodot + c.xnodot - THDT - THDT + ssl + ssh + ssh;
            Some(Self {
                kind: ResonanceKind::HalfDay([d0, d1, d2, d3, d4, d5, d6, d7, d8, d9]),
                initial_longitude: initial,
                frequency_offset: delta - n,
            })
        } else {
            None
        }
    }

    fn update(
        self,
        pos: &mut Cursor,
        c: &NearOrbit,
        t: f64,
        node: f64,
        peri: f64,
        thgr: f64,
    ) -> Option<(f64, f64)> {
        let m = |a, b, d| multiply_add(c.mode, a, b, d);
        let mut step = if t >= 0.0 { STEP } else { -STEP };
        if pos.at == 0.0 || (t >= 0.0 && pos.at < 0.0) || (t < 0.0 && pos.at >= 0.0) {
            *pos = Cursor {
                at: 0.0,
                motion: c.xnodp,
                longitude: self.initial_longitude,
            };
        }
        for _ in 0..100_001 {
            let delta = t - pos.at;
            let restart = t.abs() < pos.at.abs();
            let advance = delta.abs() >= STEP || restart;
            if restart {
                step = if t >= 0.0 { -STEP } else { STEP };
            }
            let (dot, ddot) = self.dots(pos, c);
            let fd = pos.motion + self.frequency_offset;
            let ddot = ddot * fd;
            if advance {
                pos.longitude = m(dot, STEP2, m(fd, step, pos.longitude));
                pos.motion = m(ddot, STEP2, m(dot, step, pos.motion));
                pos.at += step;
                // Walking the historical integrator back through the epoch
                // re-enters its outer restart path and resets both values.
                if restart && pos.at == 0.0 {
                    pos.motion = c.xnodp;
                    pos.longitude = self.initial_longitude;
                    step = if t >= 0.0 { STEP } else { -STEP };
                }
                continue;
            }
            let motion = m(ddot * delta * delta, 0.5, m(dot, delta, pos.motion));
            let longitude = m(dot * delta * delta, 0.5, m(fd, delta, pos.longitude));
            let temp = m(t, THDT, -node + thgr);
            let mean = match self.kind {
                ResonanceKind::Synch(_) => longitude - peri + temp,
                ResonanceKind::HalfDay(_) => longitude + temp + temp,
            };
            return Some((mean, motion));
        }
        None
    }

    fn dots(self, pos: &Cursor, c: &NearOrbit) -> (f64, f64) {
        let m = |a, b, d| multiply_add(c.mode, a, b, d);
        let x = pos.longitude;
        match self.kind {
            ResonanceKind::Synch(d) => {
                let a = [
                    x - 0.13130908,
                    2.0 * (x - 2.8843198),
                    3.0 * (x - 0.37448087),
                ]
                .map(sin_cos);
                (
                    m(d[2], a[2].0, m(d[0], a[0].0, d[1] * a[1].0)),
                    m(3.0 * d[2], a[2].1, m(d[0], a[0].1, 2.0 * d[1] * a[1].1)),
                )
            }
            ResonanceKind::HalfDay(d) => {
                let peri = m(c.omgdot, pos.at, c.perigee);
                let p2 = peri + peri;
                let x2 = x + x;
                let a = [
                    p2 + x - 5.7686396,
                    x - 5.7686396,
                    peri + x - 0.95240898,
                    -peri + x - 0.95240898,
                    p2 + x2 - 1.8014998,
                    x2 - 1.8014998,
                    peri + x - 1.0508330,
                    -peri + x - 1.0508330,
                    peri + x2 - 4.4108898,
                    -peri + x2 - 4.4108898,
                ]
                .map(sin_cos);
                let mut d0 = m(d[0], a[0].0, d[1] * a[1].0);
                for i in 2..10 {
                    d0 = m(d[i], a[i].0, d0);
                }
                let mut d1 = m(d[0], a[0].1, d[1] * a[1].1);
                for i in [2, 3, 6, 7] {
                    d1 = m(d[i], a[i].1, d1);
                }
                let mut rest = m(d[4], a[4].1, d[5] * a[5].1);
                for i in [8, 9] {
                    rest = m(d[i], a[i].1, rest);
                }
                (d0, m(2.0, rest, d1))
            }
        }
    }
}
