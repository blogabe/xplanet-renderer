//! Near-Earth orbit sampling for the renderer's legacy catalog model.
//!
//! The constants and operation order follow the Kelso/Kyriazis model
//! used by Xplanet 1.6.2. Deep-space sampling uses a different model.

#![allow(
    clippy::approx_constant,
    reason = "Preserve literal coefficients and constants from the compatibility reference."
)]

use crate::{
    orbit_elements::OrbitElements,
    math::{Rounding, multiply_add},
    projection::{sin_cos},
};

const RAD: f64 = 1.74532925E-2;
pub(crate) const PI: f64 = 3.1415926535898;
const HALF_PI: f64 = 1.5707963267949;
const THREE_HALF_PI: f64 = 4.71238898;
pub(crate) const TAU: f64 = 6.2831853071796;
pub(crate) const TWO_THIRDS: f64 = 6.6666667E-1;
pub(crate) const XKE: f64 = 7.43669161E-2;
const CK2: f64 = 5.413079E-4;
const CK4: f64 = 6.209887E-7;
const XJ3: f64 = -2.53881E-6;
const EARTH_KM: f64 = 6378.135;
pub(crate) const MINUTES_PER_DAY: f64 = 1440.0;

/// A snapshot in the TEME frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitState {
    /// Earth-centered position in kilometres.
    pub position_km: [f64; 3],
    /// Velocity in kilometres per second.
    pub velocity_km_s: [f64; 3],
}

/// Immutable coefficients for sampling a near-Earth orbit.
#[derive(Clone, Debug)]
pub struct NearOrbit {
    pub(crate) mode: Rounding,
    pub(crate) is_omm: bool,
    pub(crate) epoch: f64,
    pub(crate) inclination: f64,
    pub(crate) node: f64,
    pub(crate) e0: f64,
    pub(crate) perigee: f64,
    pub(crate) anomaly: f64,
    pub(crate) bstar: f64,
    pub(crate) aodp: f64,
    pub(crate) c1: f64,
    pub(crate) c4: f64,
    c5: f64,
    pub(crate) cosio: f64,
    delmo: f64,
    omgcof: f64,
    eta: f64,
    pub(crate) omgdot: f64,
    pub(crate) sinio: f64,
    pub(crate) xnodp: f64,
    sinmo: f64,
    pub(crate) t2cof: f64,
    x1mth2: f64,
    x3thm1: f64,
    x7thm1: f64,
    xmcof: f64,
    pub(crate) xmdot: f64,
    pub(crate) xnodcf: f64,
    pub(crate) xnodot: f64,
    xlcof: f64,
    aycof: f64,
    non_simple: Option<[f64; 6]>,
}

/// The geodetic point used for an Xplanet satellite overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundPoint {
    /// Latitude north, in radians.
    pub latitude: f64,
    /// Longitude east, in radians from zero through one turn.
    pub longitude: f64,
    /// Radial coordinate, with one at the nominal Earth surface.
    pub radius: f64,
}

impl NearOrbit {
    /// Builds coefficients for an orbit with a corrected period under
    /// 225 minutes. A deep-space or invalid orbit returns None.
    pub fn new(elements: &OrbitElements, mode: Rounding) -> Option<Self> {
        Self::new_for(elements, mode, false)
    }

    pub(crate) fn new_for(elements: &OrbitElements, mode: Rounding, deep: bool) -> Option<Self> {
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let e0 = elements.eccentricity;
        let bstar = elements.bstar;
        let [inclination, node, perigee, anomaly] = [
            elements.inclination,
            elements.node,
            elements.perigee,
            elements.anomaly,
        ]
        .map(|n| n * RAD);
        if !elements.epoch.is_finite()
            || !(0.0001..=20.0).contains(&elements.mean_motion)
            || !(0.0..1.0).contains(&e0)
            || !bstar.is_finite()
            || ![inclination, node, perigee, anomaly]
                .iter()
                .all(|n| n.is_finite())
        {
            return None;
        }
        let n = elements.mean_motion * (TAU / MINUTES_PER_DAY / MINUTES_PER_DAY) * MINUTES_PER_DAY;
        let a1 = (XKE / n).powf(TWO_THIRDS);
        let (sinio, cosio) = sin_cos(inclination);
        let theta2 = cosio * cosio;
        let betao2 = m(-e0, e0, 1.0);
        let deep_coeff = CK2 * 1.5 * m(theta2, 3.0, -1.0) / betao2.powf(1.5);
        let deep_del = deep_coeff / (a1 * a1);
        let deep_ao = a1
            * m(
                -deep_del,
                m(
                    deep_del,
                    m(deep_del, 1.654320987654321, 1.0),
                    TWO_THIRDS * 0.5,
                ),
                1.0,
            );
        let deep_motion = n / (deep_coeff / (deep_ao * deep_ao) + 1.0);
        if (TAU / deep_motion / MINUTES_PER_DAY >= 0.15625) != deep {
            return None;
        }

        let x3thm1 = m(3.0, theta2, -1.0);
        let betao = betao2.sqrt();
        let del1 = 1.5 * CK2 * x3thm1 / (a1 * a1 * betao * betao2);
        // The reference expression 134/81 is integer division.
        let ao = a1 * m(-del1, m(del1, 1.0 + del1, 0.5 * TWO_THIRDS), 1.0);
        let delo = 1.5 * CK2 * x3thm1 / (ao * ao * betao * betao2);
        let xnodp = n / (1.0 + delo);
        let aodp = ao / (1.0 - delo);
        let simple = aodp * (1.0 - e0) < 220.0 / EARTH_KM + 1.0;
        let perige = m(aodp, 1.0 - e0, -1.0) * EARTH_KM;
        let (s4, qoms24) = if perige < 156.0 {
            let s4 = if perige <= 98.0 { 20.0 } else { perige - 78.0 };
            (s4 / EARTH_KM + 1.0, ((120.0 - s4) / EARTH_KM).powf(4.0))
        } else {
            (1.012229, 1.880279E-09)
        };
        let pinvsq = 1.0 / (aodp * aodp * betao2 * betao2);
        let tsi = 1.0 / (aodp - s4);
        let eta = aodp * e0 * tsi;
        let etasq = eta * eta;
        let eeta = e0 * eta;
        let psisq = (1.0 - etasq).abs();
        let coef = qoms24 * tsi.powf(4.0);
        let coef1 = coef / psisq.powf(3.5);
        let c2 = coef1
            * xnodp
            * m(
                aodp,
                m(eeta, 4.0 + etasq, m(1.5, etasq, 1.0)),
                0.75 * CK2 * tsi / psisq * x3thm1 * m(3.0 * etasq, 8.0 + etasq, 8.0),
            );
        let c1 = bstar * c2;
        let a3ovk2 = -XJ3 / CK2;
        let circular = elements.is_omm && e0 == 0.0;
        let c3 = if circular {
            0.0
        } else {
            coef * tsi * a3ovk2 * xnodp * sinio / e0
        };
        let x1mth2 = 1.0 - theta2;
        let c4 = 2.0
            * xnodp
            * coef1
            * aodp
            * betao2
            * (m(eta, m(0.5, etasq, 2.0), e0 * m(2.0, etasq, 0.5))
                - 2.0 * CK2 * tsi / (aodp * psisq)
                    * m(
                        -3.0 * x3thm1,
                        m(etasq, m(-0.5, eeta, 1.5), m(-2.0, eeta, 1.0)),
                        0.75 * x1mth2 * m(-eeta, 1.0 + etasq, 2.0 * etasq) * (2.0 * perigee).cos(),
                    ));
        let c5 = 2.0 * coef1 * aodp * betao2 * m(eeta, etasq, m(2.75, etasq + eeta, 1.0));
        let theta4 = theta2 * theta2;
        let t1 = 3.0 * CK2 * pinvsq * xnodp;
        let t2 = t1 * CK2 * pinvsq;
        let t3 = 1.25 * CK4 * pinvsq * pinvsq * xnodp;
        let xmdot = m(
            0.0625 * t2 * betao,
            m(137.0, theta4, m(-78.0, theta2, 13.0)),
            m(0.5 * t1 * betao, x3thm1, xnodp),
        );
        let omgdot = m(
            t3,
            m(49.0, theta4, m(-36.0, theta2, 3.0)),
            m(
                -0.5 * t1,
                m(-5.0, theta2, 1.0),
                0.0625 * t2 * m(395.0, theta4, m(-114.0, theta2, 7.0)),
            ),
        );
        let hdot = -t1 * cosio;
        let xnodot = m(
            m(
                0.5 * t2,
                m(-19.0, theta2, 4.0),
                2.0 * t3 * m(-7.0, theta2, 3.0),
            ),
            cosio,
            hdot,
        );
        let omgcof = bstar * c3 * perigee.cos();
        let xmcof = if circular {
            0.0
        } else {
            -TWO_THIRDS * coef * bstar / eeta
        };
        let xnodcf = 3.5 * betao2 * hdot * c1;
        let t2cof = 1.5 * c1;
        let temp = 1.0 + cosio;
        let temp = if elements.is_omm {
            temp.max(1.5e-12)
        } else {
            temp
        };
        let xlcof = 0.125 * a3ovk2 * sinio * m(5.0, cosio, 3.0) / temp;
        let aycof = 0.25 * a3ovk2 * sinio;
        let (sinmo, cosmo) = sin_cos(anomaly);
        let delmo = m(eta, cosmo, 1.0).powf(3.0);
        let x7thm1 = m(7.0, theta2, -1.0);
        let non_simple = (!simple).then(|| {
            let c1sq = c1 * c1;
            let d2 = 4.0 * aodp * tsi * c1sq;
            let temp = d2 * tsi * c1 / 3.0;
            let d3 = m(17.0, aodp, s4) * temp;
            let d4 = 0.5 * temp * aodp * tsi * m(221.0, aodp, 31.0 * s4) * c1;
            [
                d2,
                d3,
                d4,
                m(2.0, c1sq, d2),
                drag_fourth_order(c1, c1sq, d2, d3, mode),
                0.2 * m(
                    15.0 * c1sq,
                    m(2.0, d2, c1sq),
                    m(6.0 * d2, d2, m(12.0 * c1, d3, 3.0 * d4)),
                ),
            ]
        });
        Some(Self {
            mode,
            is_omm: elements.is_omm,
            epoch: elements.epoch,
            inclination,
            node,
            e0,
            perigee,
            anomaly,
            bstar,
            aodp,
            c1,
            c4,
            c5,
            cosio,
            delmo,
            omgcof,
            eta,
            omgdot,
            sinio,
            xnodp,
            sinmo,
            t2cof,
            x1mth2,
            x3thm1,
            x7thm1,
            xmcof,
            xmdot,
            xnodcf,
            xnodot,
            xlcof,
            aycof,
            non_simple,
        })
    }

    /// Samples the legacy near-Earth model at a UTC Julian day.
    pub fn at(&self, julian_day: f64) -> Option<OrbitState> {
        self.minutes_after_epoch((julian_day - self.epoch) * MINUTES_PER_DAY)
    }

    /// Converts a sampled state to the renderer's WGS-72 geodetic point.
    pub fn ground_at(&self, julian_day: f64) -> Option<GroundPoint> {
        self.at(julian_day)?
            .ground_point(julian_day, self.is_omm, self.mode)
    }

    /// Samples a signed offset in minutes from the element epoch.
    pub fn minutes_after_epoch(&self, t: f64) -> Option<OrbitState> {
        if !t.is_finite() {
            return None;
        }
        let m = |a, b, c| multiply_add(self.mode, a, b, c);
        let mean = m(self.xmdot, t, self.anomaly);
        let apsis = m(self.omgdot, t, self.perigee);
        let node = m(self.xnodot, t, self.node);
        let t2 = t * t;
        let node = m(self.xnodcf, t2, node);
        let (mut xmp, mut omega) = (mean, apsis);
        let (mut tempa, mut tempe, mut templ) = (
            m(-self.c1, t, 1.0),
            self.bstar * self.c4 * t,
            self.t2cof * t2,
        );
        if let Some([d2, d3, d4, t3cof, t4cof, t5cof]) = self.non_simple {
            let delta = self.omgcof * t
                + self.xmcof * (m(self.eta, mean.cos(), 1.0).powf(3.0) - self.delmo);
            xmp += delta;
            omega -= delta;
            let t3 = t2 * t;
            let t4 = t * t3;
            tempa = m(-d4, t4, m(-d3, t3, m(-d2, t2, tempa)));
            tempe = m(self.bstar * self.c5, xmp.sin() - self.sinmo, tempe);
            templ = m(t4, m(t, t5cof, t4cof), m(t3cof, t3, templ));
        }
        let a = self.aodp * tempa.powf(2.0);
        let e = self.e0 - tempe;
        let xl = m(self.xnodp, templ, xmp + omega + node);
        self.finish(a, e, xl, node, omega, self.inclination)
    }

    // Common final Kepler solve and short-period state conversion used by
    // both of the original paths. Only the secular/periodic input differs.
    pub(crate) fn finish(
        &self,
        a: f64,
        e: f64,
        xl: f64,
        node: f64,
        omega: f64,
        inclination: f64,
    ) -> Option<OrbitState> {
        let m = |a, b, c| multiply_add(self.mode, a, b, c);
        let beta = m(-e, e, 1.0).sqrt();
        let xn = XKE / a.powf(1.5);
        let (so, co) = sin_cos(omega);
        let axn = e * co;
        let temp = 1.0 / (a * beta * beta);
        let xll = temp * self.xlcof * axn;
        let aynl = temp * self.aycof;
        let xlt = xl + xll;
        let ayn = m(e, so, aynl);
        let capu = wrap(xlt - node, self.mode);
        let mut curr = capu;
        let mut tuple = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for _ in 0..=10 {
            let (sn, cn) = sin_cos(curr);
            let (axsin, aycos, axcos, aysin) = (axn * sn, ayn * cn, axn * cn, ayn * sn);
            tuple = (sn, cn, axsin, aycos, axcos, aysin);
            let next = (capu - aycos + axsin - curr) / (1.0 - axcos - aysin) + curr;
            if (next - curr).abs() <= 1.0e-6 {
                break;
            }
            curr = next;
        }
        let (sn, cn, axsin, aycos, axcos, aysin) = tuple;
        let ecose = axcos + aysin;
        let esine = axsin - aycos;
        let elsq = m(axn, axn, ayn * ayn);
        let pl = a * (1.0 - elsq);
        let r = a * (1.0 - ecose);
        let t1 = 1.0 / r;
        let rdot = XKE * a.sqrt() * esine * t1;
        let rfdot = XKE * pl.sqrt() * t1;
        let t2 = a * t1;
        let betal = (1.0 - elsq).sqrt();
        let t3 = 1.0 / (1.0 + betal);
        let cosu = t2 * m(ayn * esine, t3, cn - axn);
        let sinu = t2 * m(-axn * esine, t3, sn - ayn);
        let u = actan(sinu, cosu);
        let sin2u = 2.0 * sinu * cosu;
        let cos2u = m(2.0 * cosu, cosu, -1.0);
        let temp = 1.0 / pl;
        let t1 = CK2 * temp;
        let t2 = t1 * temp;
        let rk = m(
            r,
            m(-1.5 * t2 * betal, self.x3thm1, 1.0),
            0.5 * t1 * self.x1mth2 * cos2u,
        );
        let uk = m(-0.25 * t2 * self.x7thm1, sin2u, u);
        let node = m(1.5 * t2 * self.cosio, sin2u, node);
        let inclination = m(1.5 * t2 * self.cosio * self.sinio, cos2u, inclination);
        let rdotk = m(-xn * t1 * self.x1mth2, sin2u, rdot);
        let rfdotk = m(xn * t1, m(self.x1mth2, cos2u, 1.5 * self.x3thm1), rfdot);
        let (su, cu) = sin_cos(uk);
        let (si, ci) = sin_cos(inclination);
        let (sn, cn) = sin_cos(node);
        let (xmx, xmy) = (-sn * ci, cn * ci);
        let u = [m(xmx, su, cn * cu), m(xmy, su, sn * cu), si * su];
        let v = [m(xmx, cu, -cn * su), m(xmy, cu, -sn * su), si * cu];
        let position_km = u.map(|n| EARTH_KM * (rk * n));
        let velocity_km_s = std::array::from_fn(|i| {
            (EARTH_KM * MINUTES_PER_DAY / 86400.0) * m(rdotk, u[i], rfdotk * v[i])
        });
        (position_km
            .iter()
            .chain(&velocity_km_s)
            .all(|n| n.is_finite()))
        .then_some(OrbitState {
            position_km,
            velocity_km_s,
        })
    }
}

fn drag_fourth_order(c1: f64, c1sq: f64, d2: f64, d3: f64, mode: Rounding) -> f64 {
    // The shipping 1.6.2 build fuses 3*d3 with the already-rounded c1
    // product, not the other way around. The one-bit difference can
    // survive orbit extrapolation and change a trail pixel.
    let inner = multiply_add(mode, 12.0, d2, 10.0 * c1sq);
    0.25 * multiply_add(mode, 3.0, d3, c1 * inner)
}

impl OrbitState {
    /// Converts this position to WGS-72 latitude, longitude, and radius.
    pub fn ground_point(
        self,
        julian_day: f64,
        is_omm: bool,
        mode: Rounding,
    ) -> Option<GroundPoint> {
        const F: f64 = 3.352779E-3;
        let [x, y, z] = self.position_km;
        let m = |a, b, c| multiply_add(mode, a, b, c);
        if is_omm && m(x, x, m(y, y, z * z)).sqrt() < 6350.0 {
            return None;
        }
        let longitude = wrap(actan(y, x) - greenwich(julian_day, mode), mode);
        let r = (x * x + y * y).sqrt();
        let e2 = F * (2.0 - F);
        let mut latitude = actan(z, r);
        let mut c = 0.0;
        let mut converged = false;
        for _ in 0..32 {
            let phi = latitude;
            let sin = phi.sin();
            c = 1.0 / m(-e2, sin * sin, 1.0).sqrt();
            latitude = actan(m(EARTH_KM * c * e2, sin, z), r);
            if (latitude - phi).abs() < 1e-10 {
                converged = true;
                break;
            }
        }
        if !converged {
            return None;
        }
        let altitude = m(-EARTH_KM, c, r / latitude.cos());
        if latitude > HALF_PI {
            latitude -= TAU;
        }
        let radius = altitude / 6378.14 + 1.0;
        (latitude.is_finite()
            && longitude.is_finite()
            && radius.is_finite()
            && (!is_omm || radius >= 1.0))
            .then_some(GroundPoint {
                latitude,
                longitude,
                radius,
            })
    }
}

pub(crate) fn actan(s: f64, c: f64) -> f64 {
    if c == 0.0 {
        if s > 0.0 {
            HALF_PI
        } else {
            THREE_HALF_PI
        }
    } else if c > 0.0 {
        if s > 0.0 {
            (s / c).atan()
        } else {
            TAU + (s / c).atan()
        }
    } else {
        PI + (s / c).atan()
    }
}

pub(crate) fn wrap(x: f64, mode: Rounding) -> f64 {
    let n = (x / TAU) as i32;
    let rest = multiply_add(mode, -f64::from(n), TAU, x);
    if rest < 0.0 {
        rest + TAU
    } else {
        rest
    }
}

fn greenwich(jd: f64, mode: Rounding) -> f64 {
    let ut = (jd + 0.5).fract();
    let century = (jd - ut - 2451545.0) / 36525.0;
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let gmst = m(
        century,
        m(century, m(-century, 6.2E-6, 0.093104), 8640184.812866),
        24110.54841,
    );
    let gmst = m(86400.0 * 1.0027379, ut, gmst);
    let truncated = (gmst / 86400.0) as i32;
    let gmst = m(-f64::from(truncated), 86400.0, gmst);
    TAU * (if gmst < 0.0 { gmst + 86400.0 } else { gmst }) / 86400.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_fourth_order_drag_matches_shipping_coefficients() {
        // Inputs and result sampled from the archived ISS orbit in 1.6.2.
        let [c1, d2, d3] = [
            0x3e39_c319_2686_b495,
            0x3ced_fc14_2303_0355,
            0x3baa_1c96_0bb8_68f1,
        ]
        .map(f64::from_bits);
        assert_eq!(
            drag_fourth_order(c1, c1 * c1, d2, d3, Rounding::Shipping).to_bits(),
            0x3ba4_2794_f6ee_5233,
        );
    }
}
