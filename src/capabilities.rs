//! Read-only machine-readable build inventory (not scene validation).

use std::io::{self, Write};

pub fn write(mut out: impl Write) -> io::Result<()> {
    let mut codecs = vec!["PNG"];
    for (enabled, name) in [
        (cfg!(feature = "gif-codec"), "GIF"),
        (cfg!(feature = "pnm-codec"), "PBM"),
        (cfg!(feature = "jpeg-turbo-codec"), "JPEG"),
        (cfg!(feature = "tiff-codec"), "TIFF"),
    ] {
        if enabled {
            codecs.push(name);
        }
    }
    #[cfg(feature = "cspice")]
    let cspice_version = xplanet_cspice::KernelPool::new()
        .ok()
        .map(|pool| pool.version().to_owned());
    #[cfg(not(feature = "cspice"))]
    let cspice_version: Option<String> = None;
    let mut scene_features = vec![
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
        scene_features.extend(["label.title", "label.body", "label.altitude", "label.utc"]);
    }
    if cfg!(feature = "cspice") {
        scene_features.extend([
            "layers.spice_annotations",
            "camera.observer_naif_id",
            "camera.aim_naif_id",
            "camera.naif_light_time.v1",
            "camera.numeric_mixed.v1",
            "camera.path_relative_naif_id",
            "layers.spice_annotations.light_time.v1",
        ]);
    }
    serde_json::to_writer(
        &mut out,
        &serde_json::json!({
            "schema_version": 1,
            "version": env!("CARGO_PKG_VERSION"),
            "profile": if cfg!(feature = "toml-runtime") {
                "toml-runtime"
            } else {
                "development-compatibility"
            },
            "codecs": codecs,
            "freetype": cfg!(feature = "freetype-text"),
            "cspice": {
                "compiled": cfg!(feature = "cspice"),
                "version": cspice_version,
            },
            "tle_catalog_ids": ["Alpha-5"],
            "frame_pipe": 1,
            "authored_frame_worker": 1,
            "display_label_scale": 1,
            "scattering_generation": 1,
            "scene_resolver": 1,
            "scene_features": scene_features,
        }),
    )?;
    writeln!(out)
}
