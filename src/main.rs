//! Xplanet renderer executable.
#![forbid(unsafe_code)]

mod launcher_policy;
mod toml_handoff;

use std::{
    io::{self, Write as _},
    process::ExitCode,
};

fn main() -> ExitCode {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "expected UTF-8 options"))
        })
        .collect::<io::Result<Vec<_>>>();
    match args.and_then(|args| match args.as_slice() {
        [] if cfg!(feature = "toml-runtime") => xplanet_renderer::run_stock_scene(),
        [mode, rest @ ..] if mode == "--toml-handoff-v1" => {
            toml_handoff::run(rest, io::stdout().lock())
        }
        [mode, root] if mode == "--launcher-policy" => {
            launcher_policy::run(std::path::Path::new(root), io::stdout().lock())
        }
        [mode, root] if mode == "--launcher-policy-v1" => {
            launcher_policy::run_v1(std::path::Path::new(root), io::stdout().lock())
        }
        [mode, ..] if matches!(mode.as_str(), "--launcher-policy" | "--launcher-policy-v1") => {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("expected {mode} PROJECT_ROOT"),
            ))
        }
        [mode] if mode == "--dump-schema" => io::stdout()
            .lock()
            .write_all(include_bytes!("../docs/xplanet.schema.json"))
            .map(|()| true),
        [mode] if mode == "--generate-man" => io::stdout()
            .lock()
            .write_all(include_bytes!("../docs/man/xplanet.1"))
            .map(|()| true),
        [mode, ..] if mode == "--timeline" => {
            xplanet_renderer::timeline::run_command(&args[1..], io::stdout().lock()).map(|()| true)
        }
        [mode, ..] if mode == "--import-legacy" => {
            xplanet_renderer::run_import_command(&args[1..], io::stdout().lock()).map(|()| true)
        }
        [mode, _, form, ..] if mode == "--frame-pipe" && form == "--reactive" => {
            xplanet_renderer::run_reactive_pipe(&args[1..], io::stdout().lock())
        }
        [mode, _, form, ..] if mode == "--frame-pipe" && form == "--scene" => {
            xplanet_renderer::run_scene_frame_pipe(&args[1..], io::stdout().lock())
        }
        [mode, scene, root_flag, root] if mode == "--scene-size" && root_flag == "--project-root" => {
            let (width, height) = xplanet_renderer::SceneDocument::load_in_project(
                std::path::Path::new(scene),
                std::path::Path::new(root),
            )?
            .output_dimensions();
            writeln!(io::stdout().lock(), "{width}x{height}").map(|()| true)
        }
        [mode, flag, candidate, root_flag, root]
            if mode == "--validate" && flag == "--monthly-earth-map" && root_flag == "--project-root" =>
        {
            xplanet_renderer::validate_monthly_earth_map(std::path::Path::new(root), candidate)
        }
        [mode, ..] if mode == "--scene" => xplanet_renderer::run_scene_command(&args[1..], false),
        [mode, scene, ..]
            if matches!(mode.as_str(), "--validate" | "-validate") && scene == "--scene" =>
        {
            xplanet_renderer::run_scene_command(&args[2..], true)
        }
        [mode, _, form, ..]
            if matches!(mode.as_str(), "--frame-worker" | "--frame-worker-rgbx")
                && form == "--scene" =>
        {
            xplanet_renderer::run_legacy_command(&args)
        }
        [mode] if matches!(mode.as_str(), "-version" | "--version") => {
            xplanet_renderer::run_legacy_command(&args)
        }
        [mode] if cfg!(feature = "toml-runtime") && matches!(mode.as_str(), "-help" | "--help") => {
            println!("Render the installed default Earth scene to a new xplanet.png: xplanet2");
            println!("Render a TOML scene: xplanet2 --scene SCENE.toml --output IMAGE.png");
            println!("Validate: xplanet2 --validate --scene SCENE.toml");
            println!("Migrate: xplanet2 --import-legacy CONFIG.conf --write SCENE.toml -- SCENE_OPTIONS");
            Ok(true)
        }
        [flag, ..] if cfg!(feature = "toml-runtime") && flag == "--output" => {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "put --scene first: xplanet2 --scene SCENE.toml --output IMAGE.png",
            ))
        }
        _ if cfg!(feature = "toml-runtime") => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "legacy runtime options, including -config, are not supported in this build; use --import-legacy to migrate the .conf, then render with --scene SCENE.toml",
        )),
        _ => xplanet_renderer::run_legacy_command(&args),
    }) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("xplanet: {e}");
            ExitCode::FAILURE
        }
    }
}
