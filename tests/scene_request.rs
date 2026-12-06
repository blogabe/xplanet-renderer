#![cfg(feature = "png-codec")]

#[cfg(not(feature = "toml-runtime"))]
use std::{
    fs, io,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
#[cfg(not(feature = "toml-runtime"))]
use xplanet_renderer::{clock::SceneTime, png_codec, raster::RgbImage, SceneFrame};
use xplanet_renderer::SceneRequest;

#[cfg(not(feature = "toml-runtime"))]
struct Scratch(PathBuf);
#[cfg(not(feature = "toml-runtime"))]
impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "xplanet-scene-api-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}
#[cfg(not(feature = "toml-runtime"))]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

#[cfg(not(feature = "toml-runtime"))]
fn fixture(dir: &Scratch) -> io::Result<Vec<String>> {
    fs::write(dir.0.join("scene.conf"), "[earth]\nmap=day.png\n")?;
    fs::write(dir.0.join("empty-stars"), "# blank catalogue\n")?;
    let daytime = RgbImage::from_rgb_bytes(32, 16, vec![92; 32 * 16 * 3]).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("day.png"))?, &daytime)?;
    Ok(args(&[
        "-config",
        dir.0.join("scene.conf").to_str().unwrap(),
        "-searchdir",
        dir.0.to_str().unwrap(),
        "-geometry",
        "48x32",
        "-starmap",
        "empty-stars",
        "-starfreq",
        "0",
        "-background",
        "0x000080",
        "-projection",
        "orthographic",
        "-center",
        "+21+14",
    ]))
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn embedded_frame_matches_the_cli_and_repeats() -> io::Result<()> {
    let dir = Scratch::new()?;
    let flags = fixture(&dir)?;
    let date: SceneTime = "20261204.030200".parse().unwrap();
    let request = SceneRequest::from_legacy_args(&flags, date, 91)?;
    let pixels = |frame| match frame {
        SceneFrame::Rgb(ref image) => image.rgb_bytes().to_vec(),
        SceneFrame::Rgba(ref image) => image
            .rgba_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect(),
    };
    let frame = request.render()?;
    assert_eq!(frame.dimensions(), (48, 32));
    let first = pixels(frame);
    assert_eq!(first, pixels(request.render()?));
    assert_eq!(fs::read_dir(&dir.0)?.count(), 3);
    let output = dir.0.join("cli.png");
    let process = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(&flags)
        .args(["-date", "20261204.030200", "-num_times", "1", "-output"])
        .arg(&output)
        .output()?;
    assert!(
        process.status.success(),
        "{}",
        String::from_utf8_lossy(&process.stderr)
    );
    let cli =
        png_codec::read_map_rgb(io::BufReader::new(fs::File::open(output)?), None, 64 * 1024)?;
    assert_eq!(first, cli.rgb_bytes());
    Ok(())
}

#[test]
fn embedded_scene_rejects_process_and_publication_switches() {
    let date = "20261204".parse().unwrap();
    for values in [
        &["--frame-pipe", "32x32"][..],
        &["-prev_command=touch wrong"],
        &["--post_command", "false"],
        &["-output", "wrong.png"],
        &["-output_map=wrong.png"],
        &["-markerbounds", "wrong"],
        &["-make_cloud_maps"],
        &["-num_times=1"],
        &["-origin_file=unused"],
        &["--help"],
        &["-create_scattering_tables", "unused"],
    ] {
        assert!(
            SceneRequest::from_legacy_args(&args(values), date, 0).is_err(),
            "{values:?}"
        );
    }
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn validated_and_embedded_options_share_scalar_rules() -> io::Result<()> {
    let dir = Scratch::new()?;
    let date = "20261204".parse().unwrap();
    for values in [
        &["-quality", "3.5"][..],
        &["-wait", "-1"],
        &["-longitude", "361"],
        &["-radius", "1001"],
        &["-fontsize", "257"],
        &["-arc_thickness", "-2"],
    ] {
        let mut flags = fixture(&dir)?;
        flags.extend(args(values));
        assert!(
            SceneRequest::from_legacy_args(&flags, date, 0).is_err(),
            "{values:?}"
        );
        let cli = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .arg("-validate")
            .args(&flags)
            .output()?;
        assert_eq!(cli.status.code(), Some(1), "{values:?}");
        assert!(String::from_utf8_lossy(&cli.stdout).contains("\"valid\":false"));
    }
    Ok(())
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn embedded_satellite_scene_cannot_publish_a_trail_report() -> io::Result<()> {
    let dir = Scratch::new()?;
    let flags = fixture(&dir)?;
    let report = dir.0.join("tracking.trail");
    fs::write(
        dir.0.join("scene.conf"),
        "[earth]\nmap=day.png\nsatellite_file=tracking\n",
    )?;
    fs::write(
        dir.0.join("tracking"),
        format!(
            "25544 \"\" image=none trail={{ground,-5,10,2}} trail_output=\"{}\"\n",
            report.display(),
        ),
    )?;
    fs::write(
        dir.0.join("tracking.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n",
        ),
    )?;
    let date = "20040105.124000".parse().unwrap();
    SceneRequest::from_legacy_args(&flags, date, 91)?.render()?;
    assert!(!report.exists());
    let process = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(&flags)
        .args([
            "-date",
            "20040105.124000",
            "-num_times",
            "1",
            "-output",
            "cli.png",
        ])
        .output()?;
    assert!(
        process.status.success(),
        "{}",
        String::from_utf8_lossy(&process.stderr)
    );
    assert!(fs::read_to_string(report)?.contains("BEGIN ISS"));
    Ok(())
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn unavailable_satellite_trail_leaves_the_frame_and_other_markers_intact() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut flags = fixture(&dir)?;
    let at = flags.iter().position(|v| v == "-projection").unwrap();
    flags[at + 1] = "rectangular".to_owned();
    let config = dir.0.join("scene.conf");
    let body = "[earth]\nmap=day.png\n";
    fs::write(
        &config,
        format!("{body}satellite_file=old-iss\nsatellite_file=current\n"),
    )?;
    fs::write(
        dir.0.join("old-iss"),
        "25544 \"\" trail={orbit,-10,0,2} trail_output=failed.trail\n",
    )?;
    fs::write(
        dir.0.join("old-iss.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n",
        ),
    )?;
    fs::write(dir.0.join("current"), "12345 \"\" color={255,0,255}\n")?;
    fs::write(
        dir.0.join("current.omm.csv"),
        concat!(
            "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,",
            "RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n",
            "Healthy object,12345,1995-06-11T23:12:35Z,15.66405366,0.0006431,",
            "51.6297,78.4979,344.6528,119.5204,0,0,0\n",
        ),
    )?;
    let render = |name: &str| -> io::Result<(Vec<u8>, String)> {
        let output = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(&flags)
            .args([
                "-date",
                "19950611.231235",
                "-num_times",
                "1",
                "-output",
                name,
            ])
            .output()?;
        let diagnostics = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{diagnostics}");
        let frame = png_codec::read_map_rgb(
            io::BufReader::new(fs::File::open(dir.0.join(name))?),
            None,
            64 * 1024,
        )?;
        Ok((frame.rgb_bytes().to_vec(), diagnostics))
    };
    let (recovered, diagnostics) = render("recovered.png")?;
    assert!(
        diagnostics.contains("Cannot propagate satellite at trail start; skipping record"),
        "{diagnostics}"
    );
    assert!(!dir.0.join("failed.trail").exists());

    fs::write(&config, format!("{body}satellite_file=current\n"))?;
    let (healthy, healthy_diagnostics) = render("healthy.png")?;
    assert_eq!(recovered, healthy, "{healthy_diagnostics}");
    fs::write(config, body)?;
    let (blank, _) = render("blank.png")?;
    assert_ne!(recovered, blank, "{healthy_diagnostics}");
    Ok(())
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn frame_pipe_is_lossless_and_leaves_png_file_encoding_unchanged() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut flags = fixture(&dir)?;
    for flag in ["-geometry", "-center", "-projection", "-starmap"] {
        let at = flags.iter().position(|v| v == flag).unwrap();
        flags.drain(at..at + 2);
    }
    flags.extend(args(&["-date", "20261204.030200"]));
    let output = dir.0.join("cli.png");
    let run = |mode: &[&str], tail: &[&str]| {
        let command = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(mode)
            .args(&flags)
            .args(tail)
            .output()?;
        assert!(
            command.status.success(),
            "{}",
            String::from_utf8_lossy(&command.stderr)
        );
        Ok::<_, io::Error>(command.stdout)
    };

    // Orthographic exercises RGBA flattening, while rectangular emits RGB.
    for projection in ["orthographic", "rectangular"] {
        let pipe = run(&["--frame-pipe", "48x32"], &["-projection", projection])?;
        let disk_stdout = run(
            &[],
            &[
                "-geometry",
                "48x32",
                "-projection",
                projection,
                "-num_times",
                "1",
                "-output",
                output.to_str().unwrap(),
            ],
        )?;
        assert!(disk_stdout.is_empty());
        let disk_bytes = fs::read(&output)?;
        let limit = 64 * 1024;
        let pipe_rgb = png_codec::read_rgb8(io::Cursor::new(pipe), limit)?;
        let disk_rgb = png_codec::read_rgb8(io::Cursor::new(&disk_bytes), limit)?;
        assert_eq!(pipe_rgb.dimensions(), (48, 32));
        assert_eq!(pipe_rgb.rgb_bytes(), disk_rgb.rgb_bytes());

        let mut expected_disk = Vec::new();
        png_codec::write_rgb8(&mut expected_disk, &disk_rgb)?;
        assert_eq!(expected_disk, disk_bytes);
    }
    Ok(())
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn validator_refuses_cameras_that_cannot_render() -> io::Result<()> {
    let dir = Scratch::new()?;
    let flags = fixture(&dir)?;
    let mut cases = vec![
        (
            ["-origin", "earth"],
            "invalid observer location for this target",
        ),
        (
            ["-north", "path"],
            "could not set the camera north reference",
        ),
        (
            ["-separation", "earth:5"],
            "could not set the requested angular separation",
        ),
    ];
    if !cfg!(feature = "cspice") {
        cases.push((
            ["-origin", "naif-82"],
            "SPICE requires a build with the cspice feature",
        ));
    }
    for (options, reason) in cases {
        let exe = env!("CARGO_BIN_EXE_xplanet");
        let validation = Command::new(exe)
            .current_dir(&dir.0)
            .arg("-validate")
            .args(&flags)
            .args(options)
            .output()?;
        let json = String::from_utf8_lossy(&validation.stdout);
        assert!(
            !validation.status.success()
                && json.contains(r#""valid":false"#)
                && json.contains(reason),
            "{json}"
        );
        let render = Command::new(exe)
            .current_dir(&dir.0)
            .args(&flags)
            .args(options)
            .args(["-num_times", "1", "-output", "must-not-exist.png"])
            .output()?;
        let stderr = String::from_utf8_lossy(&render.stderr);
        assert!(
            !render.status.success() && stderr.contains(reason),
            "{stderr}"
        );
        assert!(!dir.0.join("must-not-exist.png").exists());
    }
    Ok(())
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn cli_map_quality_preserves_compatibility_and_accepts_linear_in_the_pipe() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut flags = fixture(&dir)?;
    for name in ["-geometry", "-starmap"] {
        let i = flags.iter().position(|arg| arg == name).unwrap();
        flags.drain(i..=i + 1);
    }
    flags.extend(args(&["-date", "20261204.030200"]));
    let run = |extra: &[&str]| -> io::Result<Vec<u8>> {
        let output = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(["--frame-pipe", "48x32"])
            .args(&flags)
            .args(extra)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output.stdout)
    };
    // File and in-memory rendering share this parser; existing invocations
    // and explicit compatibility mode must emit the same complete stream.
    assert_eq!(run(&[])?, run(&["--map-quality", "legacy"])?);
    let enhanced = run(&["--map-quality=linear"])?;
    assert_ne!(run(&[])?, enhanced);
    let pipe = png_codec::read_rgb8(io::Cursor::new(enhanced), 64 * 1024)?;
    let file = dir.0.join("linear.png");
    let process = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(&flags)
        .args([
            "-geometry",
            "48x32",
            "--map-quality",
            "linear",
            "-num_times",
            "1",
            "-output",
        ])
        .arg(&file)
        .output()?;
    assert!(
        process.status.success(),
        "{}",
        String::from_utf8_lossy(&process.stderr)
    );
    let standalone = png_codec::read_rgb8(io::BufReader::new(fs::File::open(file)?), 64 * 1024)?;
    assert_eq!(pipe.rgb_bytes(), standalone.rgb_bytes());

    for (value, expected) in [("linear", true), ("area", false)] {
        let check = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .arg("-validate")
            .args(&flags)
            .args(["--map-quality", value])
            .output()?;
        assert_eq!(
            check.status.success(),
            expected,
            "{}",
            String::from_utf8_lossy(&check.stdout)
        );
    }
    Ok(())
}
