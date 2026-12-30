//! The platform-independent Xplanet renderer.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod astro;
mod scene;
mod geometry;
mod render;
mod overlay;
mod image;
mod math;
mod output;
mod parallel;

// Preserve existing library imports for integration tests and probe programs.
pub use astro::time as clock;
pub use astro::time_scales as ephemeris_time;
pub use astro::ephemeris::jpl as jpl_ephemeris;
pub use astro::ephemeris::analytic::secular_elements as earth_ephemeris;
pub(crate) use astro::ephemeris::analytic::secular_coefficients as planet_coefficients;
pub use astro::ephemeris::analytic::elp82b as lunar_ephemeris;
pub(crate) use astro::ephemeris::analytic::elp82b_coefficients as lunar_tables;
pub(crate) use astro::ephemeris::analytic::orbit_math as analytic_orbit_math;
pub use astro::ephemeris::analytic::sinclair as mars_moons;
pub use astro::ephemeris::analytic::e5 as jupiter_moons;
pub(crate) use astro::ephemeris::analytic::e5_coefficients as jupiter_series;
pub use astro::ephemeris::analytic::tass_and_alternates as saturn_moons;
pub(crate) use astro::ephemeris::analytic::tass_coefficients as saturn_moon_tables;
pub use astro::ephemeris::analytic::gust86 as uranus_moons;
pub(crate) use astro::ephemeris::analytic::gust86_coefficients as uranus_series;
pub use astro::ephemeris::analytic::outer_system_models as distant_bodies;
pub(crate) use astro::ephemeris::analytic::chapront_coefficients as pluto_tables;
pub use astro::orbits::catalog as orbit_elements;
pub use astro::orbits::sgp4 as orbit_near;
pub use astro::orbits::sdp4 as orbit_deep;
pub use scene::body_state as earth_geometry;
pub use scene::camera_path as origin_path;
pub use scene::records;
pub use scene::timeline;
pub use geometry::projection;
pub use geometry::map_lens as extended_projection;
pub(crate) use geometry::icosahedral as icosa;
pub use geometry::view;
pub use render::perspective as globe;
pub use render::projected as raster;
pub use render::illumination;
pub use render::clouds;
pub use render::terrain;
pub use render::eclipses;
pub use render::rings as saturn;
pub(crate) use render::ring_profiles as saturn_ring_tables;
pub use render::atmosphere as rayleigh;
pub use render::stars;
pub use overlay::annotation;
pub use overlay::arcs;
pub use overlay::markers;
pub use overlay::grid;
pub use overlay::layout;
pub use overlay::satellites as satellite_layers;
#[cfg(feature = "freetype-text")]
pub use overlay::text;
#[cfg(feature = "freetype-text")]
pub use overlay::status_label;
#[cfg(feature = "freetype-text")]
pub use overlay::label_time as marker_time;
pub use image::bmp;
#[cfg(feature = "gif-codec")]
pub use image::gif as gif_codec;
#[cfg(feature = "png-codec")]
pub use image::png as png_codec;
#[cfg(feature = "pnm-codec")]
pub use image::netpbm as pnm_codec;
#[cfg(any(feature = "tiff-codec", feature = "jpeg-turbo-codec"))]
pub use image::native_codecs as surface_codecs;
pub use image::palette as colors;
pub use output::atomic_file as output_file;

#[cfg(feature = "png-codec")]
pub use scene::runtime::{
    DependencyInventory, SceneDocument, SceneFrame, SceneRequest, WarmRenderer, WarmRendererStats,
};

#[cfg(feature = "png-codec")]
#[doc(hidden)]
pub use scene::runtime::{
    installed_share, is_legacy_runtime_switch, print_renderer_version, run_authored_worker,
    run_import_command, run_legacy_command, run_scene_command, run_scene_frame_pipe,
    run_stock_scene, validate_monthly_earth_map,
};

#[cfg(feature = "png-codec")]
#[doc(hidden)]
pub use scene::reactive::{run_reactive_pipe, run_replay};
