//! Scene parsing, assembly, and compatibility adapters.

mod arguments;
mod command;
mod worker;
mod request;
mod warm;
mod prepared;
mod model;
pub(crate) mod document;
mod importer;
mod configuration;
mod config_syntax;
mod assets;
mod canvas;
mod publication;
mod observation;
mod scene_render;
mod native_validation;
mod dependencies;
mod typed_input;
mod spice_layers;

use arguments::*;
use configuration::*;
use model::*;
use assets::*;
use canvas::*;
use publication::*;
use observation::*;
use scene_render::*;

use xplanet_native_math::LegacyFma;

use std::{
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};
use crate::{
    annotation::{PreparedMarker, RgbaImage},
    arcs::{self, ArcStyle},
    clock::SceneTime,
    clouds::{self, CloudSettings},
    colors::Palette,
    earth_geometry::{self, Geographic, SceneBody},
    extended_projection::{MapLens, MapStyle},
    grid::Grid,
    illumination::{day_night, Sunlight},
    markers,
    png_codec::{read_map_rgb, read_rgba8, write_rgb8, write_rgba8},
    projection::{Lambert, Mercator, Orthographic, Rectangular, Rounding},
    raster::{
        render_body_rectangular, render_lambert, render_mercator, render_orthographic, RgbImage,
    },
    stars,
    terrain::{self, BumpSettings},
};

use crate::geometry::MAX_FRAME_PIXELS as MAX_PIXELS;
const MAX_TEXTURE_BYTES: usize = 512 * 1024 * 1024;

pub use assets::installed_share;
pub use canvas::SceneFrame;
pub use dependencies::DependencyInventory;
pub use request::SceneRequest;
pub use warm::{WarmRenderer, WarmRendererStats};
pub use document::{
    SceneDocument, run_scene_command, run_scene_frame_pipe, run_stock_scene,
    validate_monthly_earth_map,
};
pub use command::{print_version as print_renderer_version, run_legacy_command};
pub use importer::run_import_command;

pub(crate) use document::pipe_authored_document;

/// Recognize legacy runtime switches without running the compatibility parser.
#[doc(hidden)]
pub fn is_legacy_runtime_switch(flag: &str) -> bool {
    arguments::is_legacy_switch(flag)
}

// Authored desktop worker dispatch must not share the legacy command loop.
#[doc(hidden)]
pub fn run_authored_worker(raw: bool, args: &[String]) -> io::Result<bool> {
    let format = if raw {
        worker::WireFormat::RawRgbx8
    } else {
        worker::WireFormat::PngRgb8
    };
    worker::serve(args, format).map(|_| true)
}
