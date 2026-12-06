//! Deterministic, offline orrery exported as two scaled SVG views.

#[path = "orrery/chart.rs"]
mod chart;

use std::{io, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match chart::run(&args, io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("orrery: {error}");
            ExitCode::FAILURE
        }
    }
}
