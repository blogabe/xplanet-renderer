//! Xplanet renderer executable.
#![forbid(unsafe_code)]

mod capabilities;
mod launcher_policy;
mod scene_resolver;
mod toml_handoff;

use std::{
    io::{self, Write as _},
    process::ExitCode,
};

#[cfg(feature = "toml-runtime")]
fn strict_cli_error(args: &[String]) -> io::Error {
    let flag = args.first().map_or("", String::as_str);
    // A .conf argument remains a migration case when it follows a command
    // prefix shared with the 1.x CLI. Plain malformed v2 commands get usage.
    if matches!(
        flag,
        "--validate" | "-validate" | "--frame-pipe" | "--frame-worker" | "--frame-worker-rgbx"
    ) && args[1..].iter().any(|arg| arg == "-config")
    {
        return io::Error::new(
            io::ErrorKind::InvalidInput,
            "legacy runtime option \"-config\" is not supported in this build; use --import-legacy to migrate a .conf, then render with --scene SCENE.toml",
        );
    }
    let hint = match flag {
        "--validate" | "-validate" => {
            "expected --validate --scene SCENE.toml (or --validate --monthly-earth-map FILE --project-root ROOT)".into()
        }
        "--frame-pipe" => {
            "expected --frame-pipe WIDTHxHEIGHT|scene --scene SCENE.toml or --reactive POLICY".into()
        }
        "--frame-worker" | "--frame-worker-rgbx" => {
            format!("expected {flag} WIDTHxHEIGHT|scene --scene SCENE.toml")
        }
        "--scene-size" => "expected --scene-size SCENE.toml --project-root ROOT".into(),
        "--dump-schema" | "--generate-man" | "--help" | "-help" | "--version" | "-version" => {
            format!("{flag} does not take arguments")
        }
        "--output" => "put --scene first: xplanet2 --scene SCENE.toml --output IMAGE.png".into(),
        flag if xplanet_renderer::is_legacy_runtime_switch(flag) => format!(
            "legacy runtime option {flag:?} is not supported in this build; use --import-legacy to migrate a .conf, then render with --scene SCENE.toml",
        ),
        _ => format!("unknown command or option {flag:?}; see xplanet2 --help"),
    };
    io::Error::new(io::ErrorKind::InvalidInput, hint)
}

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
        [mode, rest @ ..] if mode == "--resolve-scene-v1" => {
            scene_resolver::run(rest, io::stdout().lock())
        }
        [mode, rest @ ..] if mode == "--scene-dependencies-v1" => {
            toml_handoff::run_scene_dependencies(rest, io::stdout().lock())
        }
        [mode, rest @ ..] if mode == "--toml-handoff-v1" => {
            toml_handoff::run(toml_handoff::Protocol::Legacy, rest, io::stdout().lock())
        }
        [mode, rest @ ..] if mode == "--toml-handoff-v2" => {
            toml_handoff::run(toml_handoff::Protocol::Native, rest, io::stdout().lock())
        }
        [mode] if mode == "--capabilities" => {
            capabilities::write(io::stdout().lock()).map(|()| true)
        }
        [mode, ..] if mode == "--capabilities" => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--capabilities does not take arguments",
        )),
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
        [mode, rest @ ..] if mode == "--generate-scattering-tables" => {
            xplanet_renderer::rayleigh::run_generation_command(rest, io::stdout().lock())
                .map(|()| true)
        }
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
        [mode, scene, root_flag, root]
            if mode == "--scene-size" && root_flag == "--project-root" =>
        {
            let (width, height) = xplanet_renderer::SceneDocument::load_in_project(
                std::path::Path::new(scene),
                std::path::Path::new(root),
            )?
            .output_dimensions();
            writeln!(io::stdout().lock(), "{width}x{height}").map(|()| true)
        }
        [mode, flag, candidate, root_flag, root]
            if mode == "--validate"
                && flag == "--monthly-earth-map"
                && root_flag == "--project-root" =>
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
            xplanet_renderer::run_authored_worker(mode == "--frame-worker-rgbx", &args[1..])
        }
        [mode] if matches!(mode.as_str(), "-version" | "--version") => {
            xplanet_renderer::print_renderer_version();
            Ok(true)
        }
        [mode] if cfg!(feature = "toml-runtime") && matches!(mode.as_str(), "-help" | "--help") => {
            println!("Render the installed default Earth scene to a new xplanet.png: xplanet2");
            println!("Render a TOML scene: xplanet2 --scene SCENE.toml --output IMAGE.png");
            println!("Validate: xplanet2 --validate --scene SCENE.toml");
            println!("Show compiled capabilities as JSON: xplanet2 --capabilities");
            println!("Offline Rayleigh tables: xplanet2 --generate-scattering-tables RECIPE --project-root ROOT (--check | --output-dir NEW_DIR)");
            println!(
                "Migrate: xplanet2 --import-legacy CONFIG.conf --write SCENE.toml -- SCENE_OPTIONS"
            );
            if cfg!(feature="cspice") {
                println!("Explicit SPICE import options: --spice-kernel FILE --spice-annotation FILE (repeat for each selected path)");
            }
            Ok(true)
        }
        #[cfg(feature = "toml-runtime")]
        _ => Err(strict_cli_error(&args)),
        #[cfg(not(feature = "toml-runtime"))]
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
