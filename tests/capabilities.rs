#![cfg(feature = "png-codec")]

use serde_json::{json, Value};
use std::{io, process::Command};

#[test]
fn capability_json_reports_compiled_features_without_rendering() -> io::Result<()> {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .args(args)
            .output()
    };
    let result = run(&["--capabilities"])?;
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    let doc: Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["version"], env!("CARGO_PKG_VERSION"));
    let profile = if cfg!(feature = "toml-runtime") {
        "toml-runtime"
    } else {
        "development-compatibility"
    };
    assert_eq!(doc["profile"], profile);
    assert_eq!(doc["freetype"], cfg!(feature = "freetype-text"));
    assert_eq!(doc["cspice"]["compiled"], cfg!(feature = "cspice"));
    if cfg!(feature = "cspice") {
        assert!(doc["cspice"]["version"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
    } else {
        assert!(doc["cspice"]["version"].is_null());
    }
    let codecs = doc["codecs"].as_array().unwrap();
    for (name, enabled) in [
        ("PNG", true),
        ("GIF", cfg!(feature = "gif-codec")),
        ("PBM", cfg!(feature = "pnm-codec")),
        ("JPEG", cfg!(feature = "jpeg-turbo-codec")),
        ("TIFF", cfg!(feature = "tiff-codec")),
    ] {
        assert_eq!(codecs.contains(&json!(name)), enabled);
    }
    assert_eq!(doc["tle_catalog_ids"], json!(["Alpha-5"]));
    assert_eq!(doc["frame_pipe"], 1);
    assert_eq!(doc["authored_frame_worker"], 1);
    assert_eq!(doc["display_label_scale"], 1);
    assert_eq!(doc["scattering_generation"], 1);
    assert_eq!(doc["scene_resolver"], 1);
    let mut features = vec![
        "layers.sun_glare_ratio",
        "camera.grs_longitude_deg",
        "layers.star_base_magnitude",
        "layers.star_log_step",
        "maps.quality",
        "maps.bounds_deg",
        "maps.bounds_fallback_rgb",
        "maps.cloud_ssec",
        "layers.sky_markers",
        "layers.arc_spacing_deg",
        "layers.arc_thickness",
        "system.body_appearance.v1",
        "system.body_rayleigh.v1",
        "system.body_ground_layers.v1",
        "system.body_grid.v1",
        "system.body_satellites.v1",
        "system.body_annotation_style.v1",
        "records.satellites.diagnostics.v1",
        "dependencies.native.v1",
        "handoff.native_dependencies.v2",
        "records.satellites.v2",
        "records.arcs.v2",
        "records.markers.v2",
        "records.markers.body_position.v1",
        "records.markers.body_position.light_time.v1",
        "records.markers.body_position.light_time_extended.v1",
        "records.markers.companion_body_position.v1",
        "records.markers.companion_body_position.light_time.v1",
        "records.markers.companion_body_position.track_light_time.v1",
        "ephemeris.jpl_file",
        "camera.observer_opposite_body",
        "camera.observer_orbital_plane",
        "camera.projection_latitude_deg",
        "camera.center_px",
        "camera.path_relative_to",
        "camera.aim_along_path",
        "camera.separation_body",
        "camera.separation_deg",
        "camera.observer_track_mode",
        "camera.observer_track_clamp",
        "camera.observer_norad_id",
        "camera.aim_norad_id",
        "camera.norad_catalog",
        "camera.norad_light_time.v1",
        "camera.numeric_projection.v1",
        "camera.numeric_path.v1",
        "camera.path_relative_norad_id",
    ];
    if cfg!(feature = "freetype-text") {
        features.extend(["label.title", "label.body", "label.altitude", "label.utc"]);
    }
    if cfg!(feature = "cspice") {
        features.extend([
            "layers.spice_annotations",
            "camera.observer_naif_id",
            "camera.aim_naif_id",
            "camera.naif_light_time.v1",
            "camera.numeric_mixed.v1",
            "camera.path_relative_naif_id",
            "layers.spice_annotations.light_time.v1",
        ]);
    }
    assert_eq!(doc["scene_features"], json!(features));

    let old = run(&["--version"])?;
    assert!(old.status.success(), "{old:?}");
    let banner = String::from_utf8_lossy(&old.stdout);
    for line in [
        "TLE catalog IDs: Alpha-5",
        "Frame pipe: 1",
        "Authored frame worker: 1",
        "Display label scale: 1",
    ] {
        assert!(
            banner.lines().any(|candidate| candidate == line),
            "{banner}"
        );
    }
    let extra = run(&["--capabilities", "--scene", "unused.toml"])?;
    assert!(!extra.status.success(), "{extra:?}");
    assert!(extra.stdout.is_empty());
    Ok(())
}
