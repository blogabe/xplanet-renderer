//! The truncated ELP82B lunar ephemeris in the 1.6.2 analytic renderer.

use crate::math::multiply_add as madd;

use crate::{
    lunar_tables::{MAIN, PLANETS, TIDES},
    math::Rounding,
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

const RAD: f64 = PI / 180.0;
const SEC: f64 = RAD / 3600.0;
const AU_KM: f64 = 149597870.66;

/// Geocentric equatorial J2000 Moon position, in astronomical units.
/// The input is a dynamical (ephemeris) Julian day.
pub fn moon_relative(jd: f64, mode: Rounding) -> Option<[f64; 3]> {
    if !jd.is_finite() {
        return None;
    }
    let m = |a, b, c| madd(mode, a, b, c);
    let w = [
        [
            3600.0 * 218.0 + 60.0 * 18.0 + 59.95571,
            1732559343.73604,
            -5.8883,
            0.6604e-2,
            -0.3169e-4,
        ],
        [
            3600.0 * 83.0 + 60.0 * 21.0 + 11.67475,
            14643420.2632,
            -38.2776,
            -0.45047e-1,
            0.21301e-3,
        ],
        [
            3600.0 * 125.0 + 60.0 * 2.0 + 40.39816,
            -6967919.3622,
            6.3622,
            0.7625e-2,
            -0.3586e-4,
        ],
    ];
    let t_mean = [
        3600.0 * 100.0 + 60.0 * 27.0 + 59.22059,
        129597742.2758,
        -0.0202,
        0.9e-5,
        0.15e-6,
    ];
    let omega = [
        3600.0 * 102.0 + 60.0 * 56.0 + 14.42753,
        1161.2283,
        0.5327,
        -0.138e-3,
        0.0,
    ];
    let plon = [
        [3600.0 * 252.0 + 60.0 * 15.0 + 3.25986, 538101628.68898],
        [3600.0 * 181.0 + 60.0 * 58.0 + 47.28305, 210664136.43355],
        [t_mean[0], t_mean[1]],
        [3600.0 * 355.0 + 60.0 * 25.0 + 59.78866, 68905077.59284],
        [3600.0 * 34.0 + 60.0 * 21.0 + 5.34212, 10925660.42861],
        [3600.0 * 50.0 + 60.0 * 4.0 + 38.89694, 4399609.65932],
        [3600.0 * 314.0 + 60.0 * 3.0 + 18.01841, 1542481.19393],
        [3600.0 * 304.0 + 60.0 * 20.0 + 55.19575, 786550.32074],
    ]
    .map(|a| a.map(|n| n * SEC));
    let dnu = 0.55604 / w[0][1];
    let dn = -0.06424 / w[0][1];
    let dg = -0.08066 * SEC;
    let de = 0.01789 * SEC;
    let dep = -0.12879 * SEC;
    let mut del = [[0.0; 5]; 4];
    for k in 0..5 {
        del[0][k] = (w[0][k] - t_mean[k]) * SEC;
        del[1][k] = (t_mean[k] - omega[k]) * SEC;
        del[2][k] = (w[0][k] - w[1][k]) * SEC;
        del[3][k] = (w[0][k] - w[2][k]) * SEC;
    }
    del[0][0] += PI;
    let zeta = [w[0][0] * SEC, (w[0][1] + 5029.0966) * SEC];
    let p = [
        0.10180391e-4,
        0.47020439e-6,
        -0.5417367e-9,
        -0.2507948e-11,
        0.463486e-14,
    ];
    let q = [
        -0.113469002e-3,
        0.12372674e-6,
        0.1265417e-8,
        -0.1371808e-11,
        -0.320334e-14,
    ];
    let century = (jd - 2451545.0) / 36525.0;
    let square = century * century;
    let t = [1.0, century, square, square * century, square * square];
    let am = 0.074801329518;
    let dtasm = 2.0 * 0.002571881335 / (3.0 * am);

    let mut r = [0.0; 3];
    for (i, terms) in MAIN.into_iter().enumerate() {
        for &(indices, [c0, c1, c2, c3, c4, c5, _]) in terms {
            let tgv = m(dtasm, c5, c1);
            let c0 = if i == 2 {
                c0 - (2.0 * c0 * dnu) / 3.0
            } else {
                c0
            };
            let mut x = m(tgv, dn - am * dnu, c0);
            x = m(c2, dg, x);
            x = m(c3, de, x);
            x = m(c4, dep, x);
            let mut y = 0.0;
            for k in 0..5 {
                for j in 0..4 {
                    y += f64::from(indices[j]) * del[j][k] * t[k];
                }
            }
            if i == 2 {
                y += FRAC_PI_2;
            }
            r[i] = m(x, (y % TAU).sin(), r[i]);
        }
    }

    for &(i, terms) in TIDES {
        let component = (i - 1) % 3;
        for &(indices, iz, phase, mut amplitude) in terms {
            if (7..10).contains(&i) || (25..28).contains(&i) {
                amplitude *= t[1];
            }
            if (34..37).contains(&i) {
                amplitude *= t[2];
            }
            let mut y = phase * RAD;
            for k in 0..2 {
                y = m(f64::from(iz) * zeta[k], t[k], y);
                for j in 0..4 {
                    y += f64::from(indices[j]) * del[j][k] * t[k];
                }
            }
            r[component] = m(amplitude, (y % TAU).sin(), r[component]);
        }
    }

    for &(i, terms) in PLANETS {
        let component = (i - 1) % 3;
        for &(indices, phase, mut amplitude) in terms {
            if (13..16).contains(&i) || (19..22).contains(&i) {
                amplitude *= t[1];
            }
            let mut y = phase * RAD;
            for k in 0..2 {
                if i < 16 {
                    let base = match mode {
                        Rounding::Shipping => m(
                            f64::from(indices[8]),
                            del[0][k],
                            f64::from(indices[9]) * del[2][k],
                        ),
                        Rounding::Diagnostic => {
                            f64::from(indices[8]) * del[0][k] + f64::from(indices[9]) * del[2][k]
                        }
                    };
                    let base = m(f64::from(indices[10]), del[3][k], base);
                    y = m(base, t[k], y);
                    for j in 0..8 {
                        y += f64::from(indices[j]) * plon[j][k] * t[k];
                    }
                } else {
                    for j in 0..4 {
                        y += f64::from(indices[j + 7]) * del[j][k] * t[k];
                    }
                    for j in 0..7 {
                        y = m(f64::from(indices[j]) * plon[j][k], t[k], y);
                    }
                }
            }
            r[component] = m(amplitude, (y % TAU).sin(), r[component]);
        }
    }

    for i in 0..5 {
        r[0] = m(w[0][i], t[i], r[0]);
    }
    r[0] *= SEC;
    r[1] *= SEC;
    r[2] *= 384747.9806448954 / 384747.9806743165;
    let (sr0, cr0) = r[0].sin_cos();
    // The short Delaunay sums are vectorized in the shipping C++ build,
    // so both products round before the ordered scalar additions.
    let (sr1, cr1) = r[1].sin_cos();
    let x1 = r[2] * cr1;
    let x2 = x1 * sr0;
    let x1 = x1 * cr0;
    let x3 = r[2] * sr1;
    let (mut pw, mut qw) = (0.0, 0.0);
    for i in 0..5 {
        pw = m(p[i], t[i], pw);
        qw = m(q[i], t[i], qw);
    }
    pw *= t[1];
    qw *= t[1];
    let ra = 2.0 * m(-qw, qw, m(-pw, pw, 1.0)).sqrt();
    let pwqw = 2.0 * pw * qw;
    let pw2 = m(-2.0 * pw, pw, 1.0);
    let qw2 = m(-2.0 * qw, qw, 1.0);
    pw *= ra;
    qw *= ra;
    let r = [
        m(pw, x3, m(pw2, x1, pwqw * x2)),
        m(-qw, x3, m(pwqw, x1, qw2 * x2)),
        m(pw2 + qw2 - 1.0, x3, m(-pw, x1, qw * x2)),
    ]
    .map(|n| n / AU_KM);
    let (st, ct) = (-23.4392911 * RAD).sin_cos();
    Some([r[0], m(r[1], ct, r[2] * st), m(r[2], ct, -r[1] * st)])
}
