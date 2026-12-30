use std::f64::consts::{FRAC_PI_2, TAU};
use xplanet_renderer::earth_geometry::{scene_at, Geographic};
use xplanet_renderer::projection::Rounding;

const ORIGIN: Geographic = Geographic {
    latitude: 0.0,
    longitude: 0.0,
};

#[test]
fn default_scene_produces_geographic_angles() {
    for mode in [Rounding::Shipping, Rounding::Diagnostic] {
        let time = "20261204.030200".parse().unwrap();
        let geometry = scene_at(time, ORIGIN, mode).unwrap();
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
    let geometry = scene_at(time, ORIGIN, Rounding::Shipping).unwrap();
    assert_eq!(geometry.sun.latitude.to_bits(), 0xbfd8_f8dd_0367_544d);
    assert_eq!(geometry.sun.longitude.to_bits(), 0x4002_71dd_f202_4a57);
    assert_eq!(geometry.observer.longitude.to_bits(), TAU.to_bits());
}

#[test]
fn separation_north_zero_selects_original_negative_side() {
    use xplanet_renderer::earth_geometry::{body_scene_at, Geographic, SceneBody};
    let time = "20261204.030200".parse().unwrap();
    let observer = Geographic {
        latitude: 0.2,
        longitude: 0.4,
    };
    for mode in [Rounding::Shipping, Rounding::Diagnostic] {
        let geom = body_scene_at(SceneBody::Earth, time, observer, mode).unwrap();
        let other = body_scene_at(SceneBody::Sun, time, observer, mode).unwrap();
        let zero = geom.with_separation_north(other, 0.).unwrap().north_roll;
        let negative = geom
            .with_separation_north(other, -0.001)
            .unwrap()
            .north_roll;
        let positive = geom.with_separation_north(other, 0.001).unwrap().north_roll;
        assert_eq!(zero, negative);
        assert_ne!(zero, positive);
    }
}
