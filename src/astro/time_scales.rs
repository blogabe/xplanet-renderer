//! Time correction as used by the 1.6.2 analytic ephemeris.
//!
//! Reproduces historical coefficients and the release's leap-second data;
//! this is not a new astronomical time standard or an updated leap table.

use xplanet_native_math::LegacyFma;

use crate::{clock::SceneTime, math::Rounding};

/// Converts the scene's universal-time Julian day to the Julian day used
/// by the legacy ephemeris calculations.
pub fn ephemeris_julian_day(utc: SceneTime, rounding: Rounding) -> f64 {
    let jd = utc.julian_day();
    jd + delta_seconds(utc, rounding) / 86_400.0
}

/// Returns the difference in seconds between ephemeris and universal time
/// using the same branches as the reference release.
pub fn delta_seconds(utc: SceneTime, rounding: Rounding) -> f64 {
    delta_seconds_at_jd(utc.julian_day(), rounding)
}

pub(crate) fn delta_seconds_at_jd(jd: f64, rounding: Rounding) -> f64 {
    const HISTORICAL: [[f64; 4]; 7] = [
        [10.4, -80.8, 413.9, -572.3],
        [6.6, 46.3, -358.4, 18.8],
        [-3.9, -10.8, -166.2, 867.4],
        [-2.6, 114.1, 327.5, -1467.4],
        [24.2, -6.3, -8.2, 483.4],
        [29.3, 32.5, -3.8, 550.7],
        [45.3, 130.5, -570.5, 1516.7],
    ];
    // UTC midnight boundaries after the initial 1972 offset. Records after
    // the last boundary retain the release's final 37-second TAI offset.
    const LEAP_DAYS: [&str; 28] = [
        "19720101", "19720701", "19730101", "19740101", "19750101", "19760101", "19770101",
        "19780101", "19790101", "19800101", "19810701", "19820701", "19830701", "19850701",
        "19880101", "19900101", "19910101", "19920701", "19930701", "19940701", "19960101",
        "19970701", "19990101", "20060101", "20090101", "20120701", "20150701", "20170101",
    ];
    let date = |s: &str| {
        s.parse::<SceneTime>()
            .expect("valid fixed date")
            .julian_day()
    };
    let madd = |a: f64, b: f64, c: f64| match rounding {
        Rounding::Shipping => a.legacy_fma(b, c),
        Rounding::Diagnostic => a * b + c,
    };
    if jd < date("18380101") {
        // Pre-1838 approximation (McCarthy and Babcock, 1986).
        let t = (jd - 2_378_496.5) / 36_525.0 - 0.19;
        return madd(13.3066 * t, t, 5.156);
    }
    if jd < date(LEAP_DAYS[0]) {
        // Historical piecewise approximation (Montenbruck and Pfleger).
        let centuries = (jd - 2_451_545.0) / 36_525.0;
        let segment = (centuries / 0.25).floor() as i32;
        let (index, t) = match segment + 7 {
            n if n < 0 => (0, 0.0),
            n if n > 6 => (6, 0.25),
            n => (n as usize, centuries - f64::from(segment) * 0.25),
        };
        let [a, b, c, d] = HISTORICAL[index];
        return madd(t, madd(t, madd(t, d, c), b), a);
    }
    let leaps = 9 + LEAP_DAYS.iter().take_while(|s| date(s) <= jd).count() as u32;
    let m = madd(1.990_968_71e-7 * (jd - 2_451_545.0), 86_400.0, 6.239_996);
    let e = madd(1.671e-2, m.sin(), m);
    madd(1.657e-3, e.sin(), 32.184) + f64::from(leaps)
}
