use std::f64::consts::{FRAC_PI_2, TAU};
use xplanet_renderer::earth_geometry::default_scene;
use xplanet_renderer::projection::Rounding;

#[test]
fn default_scene_produces_geographic_angles() {
    for mode in [Rounding::Shipping, Rounding::Diagnostic] {
        let time = "20261204.030200".parse().unwrap();
        let geometry = default_scene(time, mode).unwrap();
        for angle in [geometry.sun, geometry.observer] {
            assert!((-FRAC_PI_2..=FRAC_PI_2).contains(&angle.latitude));
            assert!((0.0..=TAU).contains(&angle.longitude));
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn shipping_reference_solves_sun_and_seam_from_utc_date() {
    let time = "20261204.030200".parse().unwrap();
    let geometry = default_scene(time, Rounding::Shipping).unwrap();
    assert_eq!(geometry.sun.latitude.to_bits(), 0xbfd8_f8dd_0367_544d);
    assert_eq!(geometry.sun.longitude.to_bits(), 0x4002_71dd_f202_4a57);
    assert_eq!(geometry.observer.longitude.to_bits(), TAU.to_bits());
}
