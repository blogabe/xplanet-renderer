//! Process-facing legacy command dispatch and scheduling.

use super::*;

#[doc(hidden)]
pub fn print_version() {
    let profile = if cfg!(feature = "toml-runtime") {
        "TOML runtime"
    } else {
        "development compatibility build"
    };
    println!(
        "Xplanet {} (Rust renderer; {profile})",
        env!("CARGO_PKG_VERSION")
    );
    println!("Compiled with support for:\n\tPNG");
    #[cfg(feature = "gif-codec")]
    println!("\tGIF");
    #[cfg(feature = "pnm-codec")]
    println!("\tPBM");
    #[cfg(feature = "jpeg-turbo-codec")]
    println!("\tJPEG");
    #[cfg(feature = "tiff-codec")]
    println!("\tTIFF");
    #[cfg(feature = "freetype-text")]
    println!("\tFreeType");
    #[cfg(feature = "cspice")]
    if let Ok(pool) = xplanet_cspice::KernelPool::new() {
        println!("\t{}", pool.version());
    }
    println!(
        "TLE catalog IDs: Alpha-5\nFrame pipe: 1\nAuthored frame worker: 1\nDisplay label scale: 1"
    );
}

/// Run the compatibility command with already-decoded arguments. A false
/// return means validation emitted a failure report; no process is exited.
#[doc(hidden)]
pub fn run_legacy_command(args: &[String]) -> io::Result<bool> {
    match args.first().map(String::as_str) {
        Some("--frame-worker") => {
            return worker::serve(&args[1..], worker::WireFormat::PngRgb8).map(|_| true);
        }
        Some("--frame-worker-rgbx") => {
            return worker::serve(&args[1..], worker::WireFormat::RawRgbx8).map(|_| true);
        }
        _ => {}
    }
    let validate = args
        .first()
        .is_some_and(|arg| matches!(arg.as_str(), "-validate" | "--validate"));
    if validate {
        return native_validation::run(&args[1..], io::stdout().lock());
    }
    let Some(mut opts) = Options::parse(args)? else {
        return Ok(true);
    };
    if let Some(recipe) = &opts.generate_scattering {
        let path = resolve(&opts.search, "scattering", recipe);
        return crate::rayleigh::Tables::load(&path)?
            .generate(&std::env::current_dir()?, Rounding::Shipping)
            .map(|_| true);
    }
    if opts.print_ephemeris {
        return print_ephemeris(&opts, io::stdout().lock()).map(|_| true);
    }
    if opts.make_cloud_maps {
        return render(&mut opts).map(|_| true);
    }
    if opts.pipe {
        return render_output(&mut opts, None).map(|_| true);
    }
    use crate::origin_path::OriginMode;
    let camera_file = opts
        .origin_file
        .as_ref()
        .map(|path| {
            let path = resolve(&opts.search, "origin", path);
            let mode = if opts.interpolate_origin {
                OriginMode::Interpolated
            } else {
                OriginMode::Stepped
            };
            load_origin(&path, mode)
        })
        .transpose()?;
    let stepped = camera_file.is_some() && !opts.interpolate_origin;
    if let Some(file) = camera_file.as_ref().filter(|_| stepped) {
        opts.repetitions = i32::try_from(file.rows.len()).map_err(io::Error::other)?;
    }
    let target = opts.output.take().expect("validated file output");
    if opts
        .marker_bounds
        .as_ref()
        .is_some_and(|p| p == &target || opts.illuminated_map.as_ref() == Some(p))
    {
        return Err(invalid(
            "marker bounds, illuminated texture and render require distinct outputs",
        ));
    }
    if opts.illuminated_map.as_ref() == Some(&target) {
        return Err(invalid(
            "illuminated map and projected image require separate output paths",
        ));
    }
    let interval = std::time::Duration::from_secs(u64::from(opts.wait_seconds));
    let mut frame = 0i64;
    let mut attempts = 0u64;
    loop {
        let started = std::time::Instant::now();
        #[cfg(not(feature = "toml-runtime"))]
        run_hook(opts.prev_command.as_deref(), "prev");
        if attempts > 0 && opts.live_clock {
            opts.scene.clock.date = SceneTime::now().map_err(io::Error::other)?;
        }
        if let Some(file) = &camera_file {
            if stepped {
                let row = file.rows[frame as usize];
                opts.scene.clock.map_date = Some(opts.scene.clock.date);
                opts.scene.clock.date = row.time;
                if let Some(position) = row.position {
                    opts.scene.camera.coordinates.latitude = position.coordinates.latitude;
                    opts.scene.camera.coordinates.longitude = position.coordinates.longitude;
                    opts.scene.camera.range = Some(position.range);
                    if let Some(hour) = position.hour.filter(|h| *h > 0.) {
                        opts.scene.camera.local_time = Some(hour);
                    }
                }
            } else {
                opts.origin_position = file.interpolate(opts.scene.clock.date, Rounding::Shipping);
            }
        }
        let path = sequence_path(&target, frame, opts.start_index, opts.repetitions);
        match render_output(&mut opts, Some(&path)) {
            Ok(()) => {
                frame = frame.saturating_add(1);
                #[cfg(not(feature = "toml-runtime"))]
                run_hook(opts.post_command.as_deref(), "post");
            }
            Err(e)
                if opts.repetitions == 0
                    && e.get_ref()
                        .is_none_or(|reason| !reason.is::<OutputFailure>()) =>
            {
                eprintln!("Warning: {e}; frame not published. Retrying at the next update.");
            }
            Err(e) => return Err(e),
        }
        if opts.repetitions > 0 && frame >= i64::from(opts.repetitions) {
            break;
        }
        attempts = attempts.saturating_add(1);
        if !opts.live_clock {
            opts.scene.clock.date = opts
                .scene
                .clock
                .date
                .advance(opts.timewarp * interval.as_secs_f64())
                .map_err(io::Error::other)?;
        }
        std::thread::sleep(interval.saturating_sub(started.elapsed()));
    }
    Ok(true)
}
