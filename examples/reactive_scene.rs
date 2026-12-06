//! Offline replay of a local eclipse scene policy.

#[cfg(feature = "png-codec")]
fn main() -> std::process::ExitCode {
    match xplanet_renderer::run_replay(std::env::args_os().skip(1)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("reactive_scene: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(feature = "png-codec"))]
fn main() -> std::process::ExitCode {
    eprintln!("reactive_scene requires the png-codec feature");
    std::process::ExitCode::FAILURE
}
