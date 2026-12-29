#![cfg(feature = "png-codec")]

use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Cursor, Write},
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};
use xplanet_renderer::{annotation::RgbaImage, png_codec, raster::RgbImage, SceneDocument, SceneFrame};

#[cfg(feature = "toml-runtime")]
mod support;

const DATE: &str = "2026-12-04T03:02:00Z";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "xplanet-declarative-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn document() -> Value {
    json!({
        "schema_version": 1,
        "camera": {"body": "earth", "projection": "globe", "latitude_deg": 13.0, "longitude_deg": 25.0},
        "clock": {"utc": DATE, "seed": 91},
        "maps": {"day": "assets/day # map.png", "night": "assets/night.png"},
        "layers": {"markers": ["assets/pins"]},
        "output": {"width": 128, "height": 96, "background_rgb": [0, 0, 128]}
    })
}

fn assets(dir: &Scratch) -> io::Result<()> {
    fs::create_dir(dir.0.join("assets"))?;
    let daytime = RgbImage::from_rgb_bytes(32, 16, [50, 220, 180].repeat(32 * 16)).unwrap();
    png_codec::write_rgb8(
        fs::File::create(dir.0.join("assets/day # map.png"))?,
        &daytime,
    )?;
    let nighttime = RgbImage::from_rgb_bytes(32, 16, [10, 20, 60].repeat(32 * 16)).unwrap();
    png_codec::write_rgb8(
        fs::File::create(dir.0.join("assets/night.png"))?,
        &nighttime,
    )?;
    let pin = RgbaImage::from_rgba(5, 5, [255, 0, 11, 255].repeat(25)).unwrap();
    png_codec::write_rgba8(fs::File::create(dir.0.join("assets/pin.png"))?, &pin)?;
    fs::write(dir.0.join("assets/pins"), "13 25 image=assets/pin.png\n")?;
    Ok(())
}

fn cli(dir: &Scratch, args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(args)
        .output()
}

fn assert_success(result: &Output) {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn rgb(bytes: &[u8]) -> Vec<u8> {
    let img = png_codec::read_rgb8(Cursor::new(bytes), 512 * 1024).unwrap();
    assert_eq!(img.dimensions(), (128, 96));
    img.rgb_bytes().to_vec()
}

#[test]
fn portable_document_renders_globe_and_lambert_outside_bundle() -> io::Result<()> {
    let bundle = Scratch::new()?;
    let elsewhere = Scratch::new()?;
    assets(&bundle)?;
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(
            bundle.0.join("legacy.conf"),
            "[earth]\nmap=\"assets/day # map.png\"\nnight_map=assets/night.png\nmarker_file=assets/pins\n",
        )?;
    }
    // Deliberately unusable cwd palette/nearby asset should be ignored.
    fs::create_dir(elsewhere.0.join("rgb.txt"))?;
    fs::create_dir(elsewhere.0.join("assets"))?;
    fs::write(elsewhere.0.join("assets/day # map.png"), b"not a map")?;

    let document_path = bundle.0.join("scene.json");
    let path = document_path.to_str().unwrap();
    for projection in ["globe", "lambert"] {
        let mut value = document();
        value["camera"]["projection"] = json!(projection);
        fs::write(&document_path, value.to_string())?;

        let check = cli(&elsewhere, &["--validate", "--scene", path])?;
        assert_success(&check);
        let diagnostics: Value = serde_json::from_slice(&check.stdout)?;
        assert_eq!(diagnostics["schema_version"], 1);
        assert_eq!(diagnostics["valid"], true);

        let actual = cli(&elsewhere, &["--scene", path, "--output", "-"])?;
        assert_success(&actual);
        let repeat = cli(&elsewhere, &["--scene", path, "--output", "scene.png"])?;
        assert_success(&repeat);
        assert_eq!(actual.stdout, fs::read(elsewhere.0.join("scene.png"))?);

        #[cfg(not(feature = "toml-runtime"))]
        {
            let mut legacy = vec![
                "-config",
                "legacy.conf",
                "-date",
                "20261204.030200",
                "-body",
                "earth",
                "-latitude",
                "13",
                "-longitude",
                "25",
                "-geometry",
                "128x96",
                "-background",
                "0x000080",
                "-num_times",
                "1",
                "-output",
                "legacy.png",
            ];
            if projection != "globe" {
                legacy.extend(["-projection", projection]);
            }
            assert_success(&cli(&bundle, &legacy)?);
            assert_eq!(
                rgb(&actual.stdout),
                rgb(&fs::read(bundle.0.join("legacy.png"))?)
            );
        }

        if projection == "globe" {
            value["layers"]["markers"] = json!([]);
            fs::write(&document_path, value.to_string())?;
            let without_pin = cli(&elsewhere, &["--scene", path, "--output", "-"])?;
            assert_success(&without_pin);
            let pixels = rgb(&actual.stdout);
            assert_ne!(pixels, rgb(&without_pin.stdout));
            assert!(pixels.as_chunks::<3>().0.contains(&[255, 0, 11]));
        }
    }
    Ok(())
}

#[test]
fn validate_reports_invalid_documents_without_creating_outputs() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let path = dir.0.join("scene.json");
    let mut cases = vec![];
    let mut add = |modify: fn(&mut Value), expected: &str| {
        let mut source = document();
        modify(&mut source);
        cases.push((source.to_string(), expected.to_owned()));
    };
    add(
        |v| v["schema_version"] = json!(2),
        "unsupported scene schema_version",
    );
    add(|v| v["output"]["path"] = json!("bad.png"), "unknown field");
    add(
        |v| v["camera"]["observer_body"] = json!("earth"),
        "choose either camera.observer_body",
    );
    add(
        |v| {
            v["camera"].as_object_mut().unwrap().remove("latitude_deg");
            v["camera"].as_object_mut().unwrap().remove("longitude_deg");
            v["camera"]["observer_body"] = json!("earth");
        },
        "invalid observer location for this target",
    );
    add(
        |v| v["camera"]["projection"] = json!("glob"),
        "unknown variant",
    );
    add(
        |v| v["clock"]["utc"] = json!("2026-11-31T01:23:45Z"),
        "clock.utc",
    );
    add(|v| v["maps"]["day"] = json!("../day.png"), "maps.day");
    add(|v| v["maps"]["day"] = json!("C:/secret.png"), "maps.day");
    add(
        |v| v["output"]["width"] = json!(1_000_000),
        "33,177,600 pixel limit",
    );
    add(
        |v| v["output"]["height"] = json!(0),
        "33,177,600 pixel limit",
    );
    cases.push((
        "{\"schema_version\":1,\"schema_version\":1}".into(),
        "duplicate field".into(),
    ));
    cases.push((" ".repeat(1_048_577), "exceeds 1 MiB".into()));
    for (source, expected) in cases {
        fs::write(&path, source)?;
        let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
        assert!(!check.status.success());
        let report: Value = serde_json::from_slice(&check.stdout)?;
        assert_eq!(report["valid"], false);
        assert_eq!(report["diagnostics"][0]["code"], "scene_document");
        assert!(
            report["diagnostics"][0]["message"]
                .as_str()
                .is_some_and(|value| value.contains(&expected)),
            "{report}"
        );
        let render = cli(&dir, &["--scene", "scene.json", "--output", "result.png"])?;
        assert!(!render.status.success());
        assert!(!dir.0.join("result.png").exists());
    }
    Ok(())
}

#[test]
fn authored_companion_must_be_regular_when_present() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let scene = dir.0.join("scene.json");
    let directory = dir.0.join("assets/folder");
    fs::create_dir(&directory)?;
    for (field, diagnostic) in [
        ("night", "night_map"),
        ("cloud", "cloud_map"),
        ("bump", "bump_map"),
        ("specular", "specular_map"),
    ] {
        let mut value = document();
        value["maps"][field] = json!("assets/folder");
        fs::write(&scene, value.to_string())?;

        let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
        assert!(!check.status.success());
        let report: Value = serde_json::from_slice(&check.stdout)?;
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| {
                    issue["field"] == format!("earth.{diagnostic}")
                        && issue["severity"] == "error"
                        && issue["message"]
                            .as_str()
                            .unwrap()
                            .contains("expected a regular file")
                }),
            "{report}"
        );

        let render = cli(&dir, &["--scene", "scene.json", "--output", "result.png"])?;
        assert!(!render.status.success());
        assert!(String::from_utf8_lossy(&render.stderr).contains("expected a regular file"));
        assert!(!dir.0.join("result.png").exists());
    }
    Ok(())
}

#[test]
fn authored_marker_image_is_checked_before_rendering() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    fs::write(dir.0.join("scene.json"), document().to_string())?;
    fs::write(
        dir.0.join("assets/pins"),
        "13 25 image=assets/renamed-pin.png\n",
    )?;
    let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    assert!(!check.status.success());
    let report: Value = serde_json::from_slice(&check.stdout)?;
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["field"] == "earth.marker_file"
                    && issue["message"]
                        .as_str()
                        .unwrap()
                        .contains("assets/renamed-pin.png")
            }),
        "{report}"
    );
    Ok(())
}

#[test]
fn missing_assets_are_reported_without_creating_a_frame() -> io::Result<()> {
    let dir = Scratch::new()?;
    let value = document();
    fs::write(dir.0.join("scene.json"), value.to_string())?;
    let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    assert!(!check.status.success());
    let report: Value = serde_json::from_slice(&check.stdout)?;
    assert_eq!(report["valid"], false);
    let issues = report["diagnostics"].as_array().unwrap();
    assert!(issues.iter().any(|entry| entry["field"] == "earth.map"
        && entry["severity"] == "error"
        && entry["code"] == "missing_file"));
    assert!(issues
        .iter()
        .any(|entry| entry["field"] == "earth.night_map" && entry["severity"] == "warning"));
    let render = cli(&dir, &["--scene", "scene.json", "--output", "result.png"])?;
    assert!(!render.status.success());
    assert!(!dir.0.join("result.png").exists());
    Ok(())
}

#[test]
fn unsaved_document_can_render_at_a_new_time_and_emit_alpha() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let mut value = document();
    value["output"]["transparent"] = json!(true);
    let source = value.to_string();
    let path = dir.0.join("scene.json");
    let scene = SceneDocument::from_json(&source, &path)?;
    assert!(!path.exists());
    let first = scene.request()?.render()?;
    let changed = scene
        .request_at(scene.instant().advance(43_200.).unwrap())?
        .render()?;
    let (SceneFrame::Rgba(first), SceneFrame::Rgba(changed)) = (first, changed) else {
        panic!("expected RGBA frames");
    };
    assert_ne!(first.rgba_bytes(), changed.rgba_bytes());
    assert!(first
        .rgba_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[3] == 0));
    fs::write(&path, source)?;
    let result = cli(&dir, &["--scene", "scene.json", "--output", "-"])?;
    assert_success(&result);
    let decoded = png_codec::read_rgba8(Cursor::new(result.stdout), 128 * 1024)?;
    assert_eq!(first.rgba_bytes(), decoded.rgba_bytes());
    Ok(())
}

#[test]
fn editor_validates_and_renders_unsaved_stdin_without_touching_the_bundle() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let source = document().to_string();
    let run = |args: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child.stdin.take().unwrap().write_all(source.as_bytes())?;
        child.wait_with_output()
    };
    let check = run(&["--validate", "--scene", "unsaved.json", "--stdin"])?;
    assert_success(&check);
    assert_eq!(
        serde_json::from_slice::<Value>(&check.stdout)?["valid"],
        true
    );
    let render = run(&["--scene", "unsaved.json", "--stdin", "--output", "-"])?;
    assert_success(&render);
    assert_eq!(rgb(&render.stdout).len(), 128 * 96 * 3);
    assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
    Ok(())
}

#[test]
fn project_editor_anchors_unsaved_toml_to_project_without_reading_or_writing_the_anchor(
) -> io::Result<()> {
    let project = Scratch::new()?;
    let outside = Scratch::new()?;
    assets(&project)?;
    fs::create_dir(project.0.join("config"))?;
    let table = toml::Table::try_from(document()).unwrap();
    let source = toml::to_string(&table).unwrap();
    let existing = project.0.join("config/existing.scene.toml");
    let new = project.0.join("config/new.scene.toml");
    fs::write(&existing, &source)?;
    let root = project.0.to_str().unwrap();
    let existing_path = existing.to_str().unwrap();
    let new_path = new.to_str().unwrap();
    let from_file = cli(
        &outside,
        &[
            "--scene",
            existing_path,
            "--project-root",
            root,
            "--output",
            "-",
        ],
    )?;
    assert_success(&from_file);
    // Poison the existing anchor after the independent control: stdin must
    // supply the scene document and must not replace the anchor.
    fs::write(&existing, "not a scene")?;
    let run = |anchor: &str, validate: bool, output: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xplanet"));
        command.current_dir(&outside.0);
        if validate {
            command.arg("--validate");
        }
        command.args(["--scene", anchor, "--project-root", root, "--stdin"]);
        if !validate {
            command.args(["--output", output]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let written = child.stdin.take().unwrap().write_all(source.as_bytes());
        let result = child.wait_with_output()?;
        if result.status.success() {
            written?;
        }
        Ok::<Output, io::Error>(result)
    };
    for anchor in [existing_path, new_path] {
        let check = run(anchor, true, "-")?;
        assert_success(&check);
        assert_eq!(
            serde_json::from_slice::<Value>(&check.stdout)?["valid"],
            true
        );
        let output = run(anchor, false, "-")?;
        assert_success(&output);
        assert_eq!(rgb(&output.stdout), rgb(&from_file.stdout));
    }
    assert!(!new.exists());
    assert_eq!(fs::read_to_string(existing)?, "not a scene");

    let escape = outside.0.join("other.scene.toml");
    let refused = run(escape.to_str().unwrap(), true, "-")?;
    assert!(!refused.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&refused.stdout)?["valid"],
        false
    );
    assert!(!escape.exists());
    let destination = project.0.join("unexpected.png");
    let refused = run(new_path, false, destination.to_str().unwrap())?;
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(!destination.exists());

    #[cfg(unix)]
    {
        let linked_parent = project.0.join("linked");
        std::os::unix::fs::symlink(&outside.0, &linked_parent)?;
        let anchor = linked_parent.join("escapes.scene.toml");
        assert!(!run(anchor.to_str().unwrap(), true, "-")?.status.success());
        let linked_file = project.0.join("config/link.scene.toml");
        std::os::unix::fs::symlink(escape, &linked_file)?;
        assert!(!run(linked_file.to_str().unwrap(), true, "-")?
            .status
            .success());
    }
    Ok(())
}

#[test]
fn named_observer_fov_and_turns_match_the_legacy_camera() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut value = document();
    value["camera"] = json!({
        "body": "moon",
        "observer_body": "earth",
        "projection": "globe",
        "field_of_view_deg": 8.4,
        "roll_deg": 431.5
    });
    value["maps"] = json!({"solid_rgb": [120, 75, 44]});
    value["layers"] = json!({});
    fs::write(dir.0.join("scene.json"), value.to_string())?;
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(
            dir.0.join("legacy.conf"),
            "[moon]\nmap=none\ncolor=0x784B2C\n",
        )?;
    }

    let typed = cli(&dir, &["--scene", "scene.json", "--output", "-"])?;
    assert_success(&typed);
    let pixels = rgb(&typed.stdout);
    #[cfg(not(feature = "toml-runtime"))]
    {
        let compat = cli(
            &dir,
            &[
                "-config",
                "legacy.conf",
                "-date",
                "20261204.030200",
                "-geometry",
                "128x96",
                "-body",
                "moon",
                "-origin",
                "earth",
                "-fov",
                "8.4",
                "-rotate",
                "431.5",
                "-background",
                "0x000080",
                "-num_times",
                "1",
                "-output",
                "legacy.png",
            ],
        )?;
        assert_success(&compat);
        assert_eq!(pixels, rgb(&fs::read(dir.0.join("legacy.png"))?));
    }
    assert!(pixels
        .as_chunks::<3>()
        .0
        .iter()
        .any(|px| px != &[0, 0, 128]));
    Ok(())
}

#[test]
fn authored_map_quality_is_opt_in_and_matches_file_pipe_and_worker() -> io::Result<()> {
    let dir = Scratch::new()?;
    let pixels = (0..64 * 32)
        .flat_map(|i| {
            let code = if (i % 64 + i / 64) % 2 == 0 { 0 } else { 255 };
            [code, 255 - code, 255]
        })
        .collect();
    let day = RgbImage::from_rgb_bytes(64, 32, pixels).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("day.png"))?, &day)?;
    let base = format!(
        "schema_version = 1\n[camera]\nprojection = \"lambert\"\nlatitude_deg = 13\nlongitude_deg = 25\n[clock]\nutc = \"{DATE}\"\n[maps]\nday = \"day.png\"\n"
    );
    let tail = "\n[layers]\nstar_frequency = 0\n[output]\nwidth = 128\nheight = 96\n";
    for (name, quality) in [
        ("default.toml", ""),
        ("legacy.toml", "quality = \"legacy\"\n"),
        ("linear.toml", "quality = \"linear\"\n"),
    ] {
        fs::write(dir.0.join(name), format!("{base}{quality}{tail}"))?;
        assert_success(&cli(&dir, &["--validate", "--scene", name])?);
    }
    let render = |name| -> io::Result<Vec<u8>> {
        let p = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&p);
        Ok(rgb(&p.stdout))
    };
    let default = render("default.toml")?;
    assert_eq!(default, render("legacy.toml")?);
    let linear = render("linear.toml")?;
    assert_ne!(default, linear, "linear must visibly affect decoded pixels");
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(dir.0.join("quality.conf"), "[earth]\nmap=day.png\n")?;
        for (profile, expected) in [("legacy", &default), ("linear", &linear)] {
            let compatibility = cli(
                &dir,
                &[
                    "--frame-pipe",
                    "128x96",
                    "-config",
                    "quality.conf",
                    "-target",
                    "earth",
                    "-projection",
                    "lambert",
                    "-latitude",
                    "13",
                    "-longitude",
                    "25",
                    "-date",
                    "20261204.030200",
                    "-starfreq",
                    "0",
                    "--map-quality",
                    profile,
                ],
            )?;
            assert_success(&compatibility);
            assert_eq!(expected, &rgb(&compatibility.stdout));
        }
    }
    let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", "linear.toml"])?;
    assert_success(&pipe);
    assert_eq!(linear, rgb(&pipe.stdout));
    assert_success(&cli(
        &dir,
        &["--scene", "linear.toml", "--output", "linear.png"],
    )?);
    assert_eq!(linear, rgb(&fs::read(dir.0.join("linear.png"))?));

    assert_success(&cli(
        &dir,
        &[
            "--timeline",
            DATE,
            "2026-12-04T04:02:00Z",
            "3600",
            "--output-dir",
            "linear-timeline",
            "--warm",
            "--",
            "--scene",
            "linear.toml",
        ],
    )?);
    assert_eq!(
        linear,
        rgb(&fs::read(dir.0.join("linear-timeline/frame-00001.png"))?)
    );
    let later = cli(
        &dir,
        &[
            "--frame-pipe",
            "scene",
            "--scene",
            "linear.toml",
            "--at",
            "2026-12-04T04:02:00Z",
        ],
    )?;
    assert_success(&later);
    assert_eq!(
        rgb(&later.stdout),
        rgb(&fs::read(dir.0.join("linear-timeline/frame-00002.png"))?)
    );

    // A globe with alpha must retain coverage exactly; only color sampling differs.
    let alpha_base = base.replace("lambert", "globe");
    let alpha_render = |name, quality| -> io::Result<Vec<u8>> {
        fs::write(
            dir.0.join(name),
            format!("{alpha_base}{quality}{tail}transparent = true\n"),
        )?;
        let p = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&p);
        Ok(png_codec::read_rgba8(Cursor::new(p.stdout), 512 * 1024)?
            .rgba_bytes()
            .to_vec())
    };
    let default_alpha = alpha_render("default-alpha.toml", "")?;
    assert_eq!(
        default_alpha,
        alpha_render("legacy-alpha.toml", "quality = \"legacy\"\n")?
    );
    let linear_alpha = alpha_render("linear-alpha.toml", "quality = \"linear\"\n")?;
    assert_ne!(default_alpha, linear_alpha);
    assert!(default_alpha.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
    assert!(default_alpha.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    assert!(default_alpha
        .as_chunks::<4>()
        .0
        .iter()
        .zip(linear_alpha.as_chunks::<4>().0.iter())
        .all(|(a, b)| a[3] == b[3]));

    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "linear.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    worker.stdin.take().unwrap().write_all(b"FF")?;
    let result = worker.wait_with_output()?;
    assert_success(&result);
    assert_eq!(&result.stdout[..16], b"XPW1\x01\0\0\0\0\0\0\x80\0\0\0\x60");
    let mut frames = &result.stdout[16..];
    for _ in 0..2 {
        let size = u32::from_be_bytes(frames[..4].try_into().unwrap()) as usize;
        assert!(size > 0);
        assert_eq!(linear, rgb(&frames[4..4 + size]));
        frames = &frames[4 + size..];
    }
    assert!(frames.is_empty());

    for invalid in ["quality = \"area\"\n", "quality = 1\n"] {
        fs::write(dir.0.join("invalid.toml"), format!("{base}{invalid}{tail}"))?;
        let validation = cli(&dir, &["--validate", "--scene", "invalid.toml"])?;
        assert!(!validation.status.success());
        let rejected = cli(&dir, &["--scene", "invalid.toml", "--output", "-"])?;
        assert!(!rejected.status.success());
        assert!(rejected.stdout.is_empty());
    }
    Ok(())
}

#[test]
fn typed_json_at_multiple_times_reuses_warm_maps_without_reusing_frame_state() -> io::Result<()> {
    use xplanet_renderer::WarmRenderer;

    fn pixels(frame: &SceneFrame) -> &[u8] {
        match frame {
            SceneFrame::Rgb(image) => image.rgb_bytes(),
            SceneFrame::Rgba(image) => image.rgba_bytes(),
        }
    }

    let dir = Scratch::new()?;
    assets(&dir)?;
    let source = document().to_string();
    let scene = SceneDocument::from_json(&source, &dir.0.join("scene.json"))?;
    let at_start = scene.request()?;
    let at_end = scene.request_at("20261204.150200".parse().unwrap())?;
    let start_cold = at_start.render()?;
    let end_cold = at_end.render()?;
    assert!(
        pixels(&start_cold) != pixels(&end_cold),
        "fresh UTC frames differ"
    );
    let mut warm = WarmRenderer::default();
    assert!(pixels(&start_cold) == pixels(&warm.render(&at_start)?));
    assert!(pixels(&end_cold) == pixels(&warm.render(&at_end)?));
    assert!(pixels(&start_cold) == pixels(&warm.render(&at_start)?));
    assert_eq!(warm.stats().decoded, 2);
    assert_eq!(warm.stats().reused, 4);
    Ok(())
}

#[test]
fn authored_solar_hour_north_and_light_use_the_existing_renderer() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let mut authored = document();
    authored["camera"] = json!({
        "body": "mars", "projection": "globe", "latitude_deg": 23.0,
        "local_solar_time_hours": 18.0, "north": "galactic", "roll_deg": 8.0,
        "radius_percent": 90.0
    });
    authored["lighting"] = json!({"twilight_deg": 15, "night_shade_percent": 65});
    authored["maps"].as_object_mut().unwrap().remove("night");
    authored["layers"] = json!({});
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(
            dir.0.join("legacy.conf"),
            "[mars]\nmap=\"assets/day # map.png\"\ntwilight=15\nshade=65\n",
        )?;
    }
    let render = |value: &Value| -> io::Result<Vec<u8>> {
        fs::write(dir.0.join("scene.json"), value.to_string())?;
        let result = cli(&dir, &["--scene", "scene.json", "--output", "-"])?;
        assert_success(&result);
        Ok(rgb(&result.stdout))
    };
    let expected = render(&authored)?;
    #[cfg(not(feature = "toml-runtime"))]
    {
        let legacy = cli(
            &dir,
            &[
                "-config",
                "legacy.conf",
                "-date",
                "20261204.030200",
                "-geometry",
                "128x96",
                "-body",
                "mars",
                "-latitude",
                "23",
                "-localtime",
                "18",
                "-north",
                "galactic",
                "-rotate",
                "8",
                "-radius",
                "90",
                "-background",
                "0x000080",
                "-num_times",
                "1",
                "-output",
                "legacy.png",
            ],
        )?;
        assert_success(&legacy);
        assert_eq!(expected, rgb(&fs::read(dir.0.join("legacy.png"))?));
    }

    for (section, field, alternate) in [
        ("camera", "local_solar_time_hours", json!(12.0)),
        ("camera", "north", json!("body")),
        ("lighting", "twilight_deg", json!(0)),
        ("lighting", "night_shade_percent", json!(0)),
    ] {
        let mut changed = authored.clone();
        changed[section][field] = alternate;
        assert!(
            expected != render(&changed)?,
            "changing {section}.{field} must change the scene"
        );
    }
    Ok(())
}

#[test]
fn authored_viewpoint_checks_reject_unbounded_or_conflicting_values() -> io::Result<()> {
    let dir = Scratch::new()?;
    let path = dir.0.join("scene.json");
    let mut value = document();
    value["camera"]
        .as_object_mut()
        .unwrap()
        .remove("longitude_deg");
    for (section, field, bad) in [
        ("camera", "local_solar_time_hours", json!(-1)),
        ("camera", "local_solar_time_hours", json!(24)),
        ("camera", "north", json!("path")),
        ("lighting", "twilight_deg", json!(91)),
        ("lighting", "night_shade_percent", json!(101)),
        ("lighting", "night_shade_percent", json!(0.5)),
        ("lighting", "solar_azimuth_deg", json!(65)),
    ] {
        let mut changed = value.clone();
        changed[section][field] = bad;
        assert!(
            SceneDocument::from_json(&changed.to_string(), &path).is_err(),
            "{section}.{field}"
        );
    }
    value["camera"]["local_solar_time_hours"] = json!(18.5);
    let mut sun = value.clone();
    sun["camera"]["body"] = json!("sun");
    assert!(SceneDocument::from_json(&sun.to_string(), &path).is_err());

    for (field, bad) in [
        ("longitude_deg", json!(5)),
        ("observer_body", json!("moon")),
    ] {
        let mut changed = value.clone();
        changed["camera"][field] = bad;
        fs::write(&path, changed.to_string())?;
        let result = cli(&dir, &["--validate", "--scene", "scene.json"])?;
        assert!(!result.status.success());
        let report: Value = serde_json::from_slice(&result.stdout)?;
        assert_eq!(report["diagnostics"][0]["code"], "scene_document");
        assert!(report["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("camera.local_solar_time_hours cannot be combined"));
    }
    Ok(())
}

#[test]
fn validation_only_warns_about_the_night_map_when_it_is_used() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let mut value = document();
    value["maps"]["night"] = json!("missing-night.png");
    for (shade, warn) in [(0, false), (40, true), (100, false)] {
        value["lighting"]["night_shade_percent"] = json!(shade);
        fs::write(dir.0.join("scene.json"), value.to_string())?;
        let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
        assert_success(&check);
        let report: Value = serde_json::from_slice(&check.stdout)?;
        assert_eq!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["field"] == "earth.night_map"),
            warn,
        );
    }
    Ok(())
}

#[test]
fn authored_companions_can_decode_small_without_a_full_size_rgb_allocation() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::create_dir(dir.0.join("assets"))?;
    let day = RgbImage::from_rgb_bytes(128, 32, vec![127; 128 * 32 * 3]).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("assets/day.png"))?, &day)?;

    // The full 768 MiB RGB image is inadmissible; the renderer streams the
    // native grayscale rows directly to the day-map dimensions instead.
    let mut encoder = png::Encoder::new(
        fs::File::create(dir.0.join("assets/bump.png"))?,
        32768,
        8192,
    );
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_filter(png::Filter::NoFilter);
    encoder.set_compression(png::Compression::Fastest);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    let mut pixels = writer.stream_writer().map_err(io::Error::other)?;
    let row = vec![127; 32768];
    for _ in 0..8192 {
        pixels.write_all(&row)?;
    }
    pixels.finish().map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;

    let mut value = document();
    value["maps"] = json!({"day":"assets/day.png","bump":"assets/bump.png"});
    value["layers"] = json!({});
    fs::write(dir.0.join("scene.json"), value.to_string())?;
    let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    let report: Value = serde_json::from_slice(&check.stdout)?;
    assert!(check.status.success(), "{report}");
    assert_eq!(report["valid"], true);
    let rendered = cli(&dir, &["--scene", "scene.json", "--output", "-"])?;
    assert_success(&rendered);
    assert_eq!(rgb(&rendered.stdout).len(), 128 * 96 * 3);
    Ok(())
}

#[test]
fn authored_named_marker_and_arc_colors_match_legacy_pixels() -> io::Result<()> {
    let bundle = Scratch::new()?;
    let elsewhere = Scratch::new()?;
    // A different launch-directory palette must not affect authored scenes.
    fs::write(
        elsewhere.0.join("rgb.txt"),
        "255 0 0 SkyBlue\n255 128 0 Blue\n",
    )?;
    let palette = "# explicit scene colors\n135 206 235 SkyBlue\n0 0 255 Blue\n";
    fs::create_dir(bundle.0.join("assets"))?;
    fs::write(bundle.0.join("assets/colors.txt"), palette)?;
    #[cfg(not(feature = "toml-runtime"))]
    fs::write(bundle.0.join("rgb.txt"), palette)?;
    fs::write(
        bundle.0.join("pin.markers"),
        "23 27 position=absolute color=SkyBlue symbolsize=12 outlined=false\n",
    )?;
    fs::write(
        bundle.0.join("band.arcs"),
        "9 -6 25 52 color=Blue thickness=6\n",
    )?;
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(
            bundle.0.join("legacy.conf"),
            "[earth]\nmap=none\ncolor=0x5A4632\nmarker_file=pin.markers\narc_file=band.arcs\n",
        )?;
    }

    let path = bundle.0.join("scene.json");
    let path_str = path.to_str().unwrap();
    let mut scene = document();
    scene["camera"]["radius_percent"] = json!(90);
    scene["maps"] = json!({"solid_rgb": [90, 70, 50]});
    scene["palette"] = json!("assets/colors.txt");
    scene["layers"] = json!({"markers": ["pin.markers"], "arcs": ["band.arcs"]});
    fs::write(&path, scene.to_string())?;

    let check = cli(&elsewhere, &["--validate", "--scene", path_str])?;
    assert_success(&check);
    let authored = cli(&elsewhere, &["--scene", path_str, "--output", "-"])?;
    assert_success(&authored);
    let pixels = rgb(&authored.stdout);
    #[cfg(not(feature = "toml-runtime"))]
    {
        let legacy = cli(
            &bundle,
            &[
                "-config",
                "legacy.conf",
                "-date",
                "20261204.030200",
                "-geometry",
                "128x96",
                "-latitude",
                "13",
                "-longitude",
                "25",
                "-radius",
                "90",
                "-background",
                "0x000080",
                "-num_times",
                "1",
                "-output",
                "legacy.png",
            ],
        )?;
        assert_success(&legacy);
        assert_eq!(pixels, rgb(&fs::read(bundle.0.join("legacy.png"))?));
    }
    assert!(
        pixels.as_chunks::<3>().0.contains(&[135, 206, 235]),
        "marker drew SkyBlue"
    );

    // Independent positive controls: the same RGB values without any palette
    // draw the same pixels, and removing the overlay layers changes them.
    fs::write(
        bundle.0.join("pin.markers"),
        "23 27 position=absolute color=0x87CEEB symbolsize=12 outlined=false\n",
    )?;
    fs::write(
        bundle.0.join("band.arcs"),
        "9 -6 25 52 color={0,0,255} thickness=6\n",
    )?;
    scene.as_object_mut().unwrap().remove("palette");
    fs::write(&path, scene.to_string())?;
    let explicit = cli(&elsewhere, &["--scene", path_str, "--output", "-"])?;
    assert_success(&explicit);
    assert!(pixels == rgb(&explicit.stdout));

    let mut marker_only = scene.clone();
    marker_only["layers"]
        .as_object_mut()
        .unwrap()
        .remove("arcs");
    fs::write(&path, marker_only.to_string())?;
    let no_arc = cli(&elsewhere, &["--scene", path_str, "--output", "-"])?;
    assert_success(&no_arc);
    let no_arc = rgb(&no_arc.stdout);
    assert!(
        pixels
            .as_chunks::<3>()
            .0
            .iter()
            .zip(no_arc.as_chunks::<3>().0)
            .any(
                |(blue_arc, background)| blue_arc[2] > background[2] && blue_arc[0] < background[0]
            ),
        "the Blue arc must draw visible, blue-tinted pixels"
    );

    scene["layers"] = json!({});
    fs::write(&path, scene.to_string())?;
    let without = cli(&elsewhere, &["--scene", path_str, "--output", "-"])?;
    assert_success(&without);
    assert!(pixels != rgb(&without.stdout));
    Ok(())
}

#[test]
fn missing_authored_color_is_a_validation_and_render_error_not_a_hidden_skip() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::write(
        dir.0.join("markers"),
        "# first line\n45 45 position=absolute color=SkyBlue symbolsize=6 outlined=false\n",
    )?;
    fs::write(dir.0.join("arcs"), "9 -6 25 52 color=Blue thickness=4\n")?;
    // No explicit palette: even a correct implicit local rgb.txt is ignored.
    fs::write(dir.0.join("rgb.txt"), "135 206 235 SkyBlue\n0 0 255 Blue\n")?;
    let mut scene = document();
    scene["maps"] = json!({"solid_rgb": [90, 70, 50]});
    scene["layers"] = json!({"markers": ["markers"], "arcs": ["arcs"]});
    fs::write(dir.0.join("scene.json"), scene.to_string())?;

    let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    assert!(!check.status.success());
    let report: Value = serde_json::from_slice(&check.stdout)?;
    let diagnostics = report["diagnostics"].as_array().unwrap();
    for (field, color, line) in [
        ("earth.marker_file", "SkyBlue", 2),
        ("earth.arc_file", "Blue", 1),
    ] {
        assert!(diagnostics
            .iter()
            .any(|issue| issue["code"] == "invalid_annotation_color"
                && issue["field"] == field
                && issue["line"] == line
                && issue["message"].as_str().unwrap().contains(color)));
    }
    let render = cli(
        &dir,
        &["--scene", "scene.json", "--output", "must-not-exist.png"],
    )?;
    assert!(!render.status.success());
    assert!(String::from_utf8_lossy(&render.stderr).contains("add it to the scene palette"));
    assert!(!dir.0.join("must-not-exist.png").exists());
    Ok(())
}

#[test]
fn explicit_palette_must_be_local_regular_decodable_and_bounded() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut scene = document();
    scene["maps"] = json!({"solid_rgb": [90, 70, 50]});
    scene["layers"] = json!({});
    fs::create_dir(dir.0.join("directory.txt"))?;
    let mut oversized = b"135 206 235 SkyBlue\n".to_vec();
    oversized.resize(128 * 1024 + 1, b' ');
    fs::write(dir.0.join("oversized.txt"), oversized)?;
    fs::write(dir.0.join("bad-utf8.txt"), [0xff])?;
    fs::write(
        dir.0.join("malformed.txt"),
        "135 206 235 SkyBlue\n300 0 255 Blue\n",
    )?;
    fs::write(dir.0.join("empty.txt"), "! header without any entries\n")?;
    for name in [
        "missing.txt",
        "directory.txt",
        "oversized.txt",
        "bad-utf8.txt",
        "malformed.txt",
        "empty.txt",
    ] {
        scene["palette"] = json!(name);
        fs::write(dir.0.join("scene.json"), scene.to_string())?;
        let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
        assert!(!check.status.success(), "{name}");
        let report: Value = serde_json::from_slice(&check.stdout)?;
        assert_eq!(
            report["diagnostics"][0]["code"], "invalid_scene_palette",
            "{name}"
        );
        assert_eq!(report["diagnostics"][0]["field"], "palette");
        let render = cli(
            &dir,
            &["--scene", "scene.json", "--output", "must-not-exist.png"],
        )?;
        assert!(!render.status.success(), "{name}");
        assert!(!dir.0.join("must-not-exist.png").exists());
    }

    for name in ["/etc/rgb.txt", "../rgb.txt", "C:/private/rgb.txt"] {
        scene["palette"] = json!(name);
        assert!(SceneDocument::from_json(&scene.to_string(), &dir.0.join("scene.json")).is_err());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn authored_palette_cannot_follow_a_symlink_outside_its_bundle() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = Scratch::new()?;
    let elsewhere = Scratch::new()?;
    let target = elsewhere.0.join("private-colors.txt");
    fs::write(&target, "0 0 255 Blue\n")?;
    symlink(&target, dir.0.join("outside.txt"))?;
    let mut scene = document();
    scene["maps"] = json!({"solid_rgb": [90, 70, 50]});
    scene["layers"] = json!({});
    scene["palette"] = json!("outside.txt");
    fs::write(dir.0.join("scene.json"), scene.to_string())?;
    let check = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    assert!(!check.status.success());
    let report: Value = serde_json::from_slice(&check.stdout)?;
    assert_eq!(report["diagnostics"][0]["code"], "invalid_scene_palette");
    assert!(report["diagnostics"][0]["message"]
        .as_str()
        .unwrap()
        .contains("outside the scene directory"));
    let render = cli(&dir, &["--scene", "scene.json", "--output", "-"])?;
    assert!(!render.status.success());
    assert!(render.stdout.is_empty());
    assert_eq!(fs::read(target)?, b"0 0 255 Blue\n");
    Ok(())
}

#[test]
fn clockless_toml_renders_live_and_requires_a_time_for_a_frozen_pipe() -> io::Result<()> {
    let dir = Scratch::new()?;
    let source = r#"schema_version = 1
[maps]
solid_rgb = [80, 120, 160]
[layers]
star_frequency = 0.02
[output]
width = 128
height = 96
"#;
    fs::write(dir.0.join("live.toml"), source)?;
    fs::write(
        dir.0.join("fixed.toml"),
        format!("{source}\n[clock]\nutc = \"{DATE}\"\n"),
    )?;
    let live = cli(
        &dir,
        &["--frame-pipe", "scene", "--scene", "live.toml", "--live"],
    )?;
    assert_success(&live);
    assert_eq!(rgb(&live.stdout).len(), 128 * 96 * 3);
    let selected = cli(
        &dir,
        &[
            "--frame-pipe",
            "scene",
            "--scene",
            "live.toml",
            "--at",
            DATE,
        ],
    )?;
    let fixed = cli(&dir, &["--frame-pipe", "scene", "--scene", "fixed.toml"])?;
    assert_success(&selected);
    assert_success(&fixed);
    assert_eq!(rgb(&selected.stdout), rgb(&fixed.stdout));

    let no_time = cli(&dir, &["--frame-pipe", "scene", "--scene", "live.toml"])?;
    assert!(!no_time.status.success());
    assert!(no_time.stdout.is_empty());
    let frozen = cli(
        &dir,
        &[
            "--validate",
            "--scene",
            "live.toml",
            "--require-fixed-clock",
        ],
    )?;
    assert!(!frozen.status.success());
    assert!(String::from_utf8_lossy(&frozen.stdout).contains("requires clock.utc"));
    Ok(())
}

#[test]
fn display_label_scale_is_an_authored_one_shot_frame_option() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut spec = document();
    spec["maps"] = json!({"solid_rgb": [80, 120, 160]});
    spec["layers"] = json!({});
    fs::write(
        dir.0.join("display.toml"),
        toml::to_string(&toml::Table::try_from(spec).unwrap()).unwrap(),
    )?;
    let base = ["--frame-pipe", "128x96", "--scene", "display.toml"];
    let reference = cli(&dir, &base)?;
    assert_success(&reference);
    for value in ["125", "1000", "2000", "8000"] {
        let args = [&base[..], &["--display-label-scale", value]].concat();
        let scaled = cli(&dir, &args)?;
        assert_success(&scaled);
        // No annotation is enabled, so even the maximum scale must leave
        // scene geometry and the underlying render unchanged.
        assert_eq!(scaled.stdout, reference.stdout);
    }
    for value in ["124", "8001", "1.0", "-1000"] {
        let args = [&base[..], &["--display-label-scale", value]].concat();
        let result = cli(&dir, &args)?;
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("125 through 8000"));
    }
    for mode in ["--frame-worker", "--frame-worker-rgbx"] {
        let result = cli(
            &dir,
            &[
                mode,
                "128x96",
                "--scene",
                "display.toml",
                "--display-label-scale",
                "2000",
            ],
        )?;
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
    let rejected_export = cli(
        &dir,
        &[
            "--scene",
            "display.toml",
            "--output",
            "-",
            "--display-label-scale",
            "2000",
        ],
    )?;
    assert!(!rejected_export.status.success());
    assert!(rejected_export.stdout.is_empty());
    Ok(())
}

#[cfg(feature = "freetype-text")]
#[test]
#[ignore = "requires original FreeMonoBold.ttf; set XP_REFERENCE_FONT to the pinned reference font"]
fn display_label_scale_has_a_visible_effect_on_status_text() -> io::Result<()> {
    let dir = Scratch::new()?;
    let font = std::env::var_os("XP_REFERENCE_FONT").expect("pinned original FreeMonoBold.ttf");
    fs::copy(font, dir.0.join("font.ttf"))?;
    let mut scene = document();
    scene["maps"] = json!({"solid_rgb":[80,120,160]});
    scene["layers"] = json!({"star_frequency":0});
    scene["output"] = json!({"width":320,"height":180});
    scene["label"] = json!({"font":"font.ttf","offset":"+4+4","color_rgb":[255,255,255],"size":12,"title":"Scale"});
    fs::write(dir.0.join("display.json"), scene.to_string())?;
    let render = |scale: &str| {
        cli(
            &dir,
            &[
                "--frame-pipe",
                "320x180",
                "--scene",
                "display.json",
                "--display-label-scale",
                scale,
            ],
        )
    };
    let base = render("1000")?;
    let big = render("2000")?;
    assert_success(&base);
    assert_success(&big);
    let decode = |bytes| {
        png_codec::read_rgb8(Cursor::new(bytes), 320 * 180 * 3)
            .unwrap()
            .rgb_bytes()
            .to_vec()
    };
    assert_ne!(
        decode(&base.stdout),
        decode(&big.stdout),
        "status label scale is inert"
    );
    scene.as_object_mut().unwrap().remove("label");
    fs::write(dir.0.join("display.json"), scene.to_string())?;
    let unlabeled = render("1000")?;
    assert_success(&unlabeled);
    let raw = decode(&unlabeled.stdout);
    assert_ne!(
        raw,
        decode(&base.stdout),
        "base frame did not draw status text"
    );
    assert_ne!(
        raw,
        decode(&big.stdout),
        "scaled frame did not draw status text"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn preflight_checks_proposed_texture_without_reading_or_replacing_active_link() -> io::Result<()> {
    use std::os::unix::fs::symlink;

    let dir = Scratch::new()?;
    let root = dir.0.canonicalize()?;
    fs::create_dir_all(root.join("maps/world"))?;
    fs::create_dir(root.join("images"))?;
    let old = root.join("maps/world/old.png");
    let next = root.join("maps/world/next.png");
    let alias = root.join("images/earth.png");
    let scene = root.join("desktop.toml");
    fs::write(
        &scene,
        "schema_version = 1\n[maps]\nday = 'images/earth.png'\n[output]\nwidth = 64\nheight = 32\n",
    )?;
    let image = RgbImage::from_rgb_bytes(8, 4, [42, 77, 111].repeat(8 * 4)).unwrap();
    png_codec::write_rgb8(fs::File::create(&old)?, &image)?;
    symlink("../maps/world/old.png", &alias)?;
    fs::write(&next, b"corrupt image")?;
    let validate = |candidate: Option<&str>| {
        let mut run = Command::new(env!("CARGO_BIN_EXE_xplanet"));
        run.arg("--validate")
            .arg("--scene")
            .arg(&scene)
            .arg("--project-root")
            .arg(&root);
        if let Some(candidate) = candidate {
            run.args(["--monthly-earth-map", candidate]);
        }
        run.output()
    };

    let decode = || {
        cli(
            &dir,
            &[
                "--validate",
                "--monthly-earth-map",
                "maps/world/next.png",
                "--project-root",
                ".",
            ],
        )
    };
    assert!(!decode()?.status.success());
    assert!(validate(None)?.status.success());
    let invalid = validate(Some("maps/world/next.png"))?;
    assert!(!invalid.status.success());
    let report = String::from_utf8_lossy(&invalid.stdout);
    assert!(
        report.contains("invalid_image") && report.contains("next.png"),
        "{report}"
    );
    assert_eq!(
        fs::read_link(&alias)?,
        std::path::Path::new("../maps/world/old.png")
    );

    fs::remove_file(&alias)?;
    png_codec::write_rgb8(fs::File::create(&next)?, &image)?;
    assert!(!validate(None)?.status.success());
    let valid = validate(Some("maps/world/next.png"))?;
    assert!(valid.status.success(), "{valid:?}");
    assert!(decode()?.status.success());
    assert!(!alias.exists());

    // A real, decodable contained PNG outside the exact three-component
    // maps/SET/FILE.png path must not be accepted as a monthly map.
    fs::copy(&next, root.join("wrong.png"))?;
    let rejected = validate(Some("wrong.png"))?;
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("maps/SET/FILE.png")
            || String::from_utf8_lossy(&rejected.stderr).contains("maps/SET/FILE.png")
    );

    fs::remove_file(&next)?;
    symlink("old.png", &next)?;
    assert!(!validate(Some("maps/world/next.png"))?.status.success());
    assert!(!validate(Some("maps/world/../world/old.png"))?
        .status
        .success());
    Ok(())
}

#[cfg(feature = "toml-runtime")]
#[test]
fn bare_cli_uses_only_its_installed_stock_scene_and_creates_new_output() -> io::Result<()> {
    for in_bin_dir in [true, false] {
        let scratch = Scratch::new()?;
        let package = scratch.0.join("package");
        let bin = if in_bin_dir {
            package.join("bin")
        } else {
            package.clone()
        };
        let share = package.join("share/xplanet");
        let cwd = scratch.0.join("cwd");
        fs::create_dir_all(&bin)?;
        fs::create_dir_all(&share)?;
        fs::create_dir_all(&cwd)?;
        let installed = bin.join(format!("xplanet2{}", std::env::consts::EXE_SUFFIX));
        fs::copy(env!("CARGO_BIN_EXE_xplanet"), &installed)?;
        fs::write(cwd.join("default.scene.toml"), "not a scene")?;
        let run = || support::output_after_copy(Command::new(&installed).current_dir(&cwd));
        let missing = run()?;
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr)
            .contains("cannot load installed default scene"));
        assert!(!cwd.join("xplanet.png").exists());
        fs::write(
            share.join("default.scene.toml"),
            r#"
schema_version = 1
[target]
body = "earth"
[clock]
utc = "2026-12-04T03:02:00Z"
[maps]
solid_rgb = [50, 120, 170]
[output]
width = 64
height = 32
"#,
        )?;
        let render = run()?;
        assert!(render.status.success(), "{render:?}");
        let file = cwd.join("xplanet.png");
        let bytes = fs::read(&file)?;
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let repeat = run()?;
        assert!(!repeat.status.success());
        assert!(String::from_utf8_lossy(&repeat.stderr).contains("xplanet.png already exists"));
        assert_eq!(fs::read(file)?, bytes);
    }
    Ok(())
}

#[cfg(feature = "toml-runtime")]
#[test]
fn authored_stock_palette_and_label_font_fall_back_to_installed_share() -> io::Result<()> {
    for in_bin_dir in [true, false] {
        let scratch = Scratch::new()?;
        let package = scratch.0.join("package");
        let bin = if in_bin_dir {
            package.join("bin")
        } else {
            package.clone()
        };
        let share = package.join("share/xplanet");
        let project = scratch.0.join("project");
        let cwd = scratch.0.join("cwd");
        fs::create_dir_all(&bin)?;
        fs::create_dir_all(share.join("fonts"))?;
        fs::create_dir_all(project.join("config"))?;
        fs::create_dir_all(&cwd)?;
        fs::write(cwd.join("rgb.txt"), b"must not read the working directory")?;
        let installed = bin.join(format!("xplanet2{}", std::env::consts::EXE_SUFFIX));
        fs::copy(env!("CARGO_BIN_EXE_xplanet"), &installed)?;
        let scene = project.join("config/earth.toml");
        let source = r#"
schema_version = 1
palette = "rgb.txt"
[maps]
solid_rgb = [50, 120, 170]
[output]
width = 64
height = 32
[label]
font = "fonts/FreeMonoBold.ttf"
offset = "+1+1"
color_rgb = [255, 255, 255]
"#;
        fs::write(&scene, source)?;
        let run = || {
            support::output_after_copy(
                Command::new(&installed)
                    .current_dir(&cwd)
                    .args(["--validate", "--scene"])
                    .arg(&scene)
                    .arg("--project-root")
                    .arg(&project),
            )
        };
        assert!(!run()?.status.success());
        fs::write(share.join("rgb.txt"), "0 0 255 Blue\n")?;
        // Validation checks the explicit font path is readable, not the glyphs.
        fs::write(
            share.join("fonts/FreeMonoBold.ttf"),
            b"readable font fixture",
        )?;
        let valid = run()?;
        let source = if cfg!(feature = "freetype-text") {
            assert!(valid.status.success(), "{valid:?}");
            source
        } else {
            assert!(!valid.status.success(), "{valid:?}");
            assert!(String::from_utf8_lossy(&valid.stdout).contains("status_label_freetype"));
            // Continue isolating the palette fallback rather than letting an
            // unavailable label font make unrelated negative controls pass.
            let (without_label, _) = source.split_once("[label]").unwrap();
            fs::write(&scene, without_label)?;
            let valid = run()?;
            assert!(valid.status.success(), "{valid:?}");
            without_label
        };
        assert!(!project.join("rgb.txt").exists());
        assert!(!project.join("fonts").exists());

        fs::write(project.join("rgb.txt"), b"unusable local palette")?;
        assert!(
            !run()?.status.success(),
            "a bad local palette must not be masked"
        );
        fs::remove_file(project.join("rgb.txt"))?;
        fs::write(share.join("arbitrary.txt"), "0 0 255 Blue\n")?;
        fs::write(&scene, source.replace("rgb.txt", "arbitrary.txt"))?;
        assert!(
            !run()?.status.success(),
            "custom paths may not use the package"
        );
        fs::write(&scene, source)?;

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(project.join("missing"), project.join("rgb.txt"))?;
            assert!(
                !run()?.status.success(),
                "dangling local palette must not be masked"
            );
            fs::remove_file(project.join("rgb.txt"))?;
            fs::remove_file(share.join("rgb.txt"))?;
            std::os::unix::fs::symlink(share.join("arbitrary.txt"), share.join("rgb.txt"))?;
            assert!(
                !run()?.status.success(),
                "packaged fallback needs a regular path"
            );
        }
    }
    Ok(())
}

#[test]
fn body_relative_observer_track_can_target_its_reference_body() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::write(dir.0.join("track"), "20040630.210000 6.010 -11.477 261.561 9.715\n20040630.210200 5.983 -11.436 262.557 9.724\n")?;
    let src = r#"
schema_version = 1
[target]
body = "saturn"
[camera]
projection = "globe"
observer_body = "saturn"
observer_track = "track"
[clock]
utc = "2004-06-30T21:01:00Z"
[maps]
solid_rgb = [150, 130, 100]
[output]
width = 128
height = 96
"#;
    let file = dir.0.join("scene.toml");
    fs::write(&file, src)?;
    SceneDocument::load(&file)?.request()?.render()?;
    fs::write(&file, src.replace("observer_track = \"track\"\n", ""))?;
    assert!(SceneDocument::load(&file).is_err());
    Ok(())
}

#[test]
fn launcher_policy_stock_is_explicit_and_does_not_emit_partial_rows() -> io::Result<()> {
    let dir = Scratch::new()?;
    let config = dir.0.join("config");
    fs::create_dir(&config)?;
    let file = config.join("launcher.toml");
    let policy = || {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .args(["--launcher-policy-v1"])
            .arg(&dir.0)
            .output()
    };
    assert!(String::from_utf8_lossy(&policy()?.stdout).contains("scene\tconfig/xplanet.toml\n"));
    let base = "schema_version = 1\n[desktop]\nscene = \"stock\"\n";
    fs::write(&file, base)?;
    let actual = policy()?;
    assert!(actual.status.success());
    assert!(String::from_utf8_lossy(&actual.stdout).contains("scene\tstock\nlive\ttrue\n"));
    for conflict in [
        "live = false\n",
        "reactive_policy = \"reactive.toml\"\n",
        "watch = [\"images/cloud.png\"]\n",
        "\n[maps]\nmonthly_set = \"world.topo\"\n",
    ] {
        fs::write(&file, format!("{base}{conflict}"))?;
        let refused = policy()?;
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
    }
    Ok(())
}

#[test]
fn authored_sky_markers_are_visible_and_strictly_preflighted() -> io::Result<()> {
    let dir = Scratch::new()?;
    let selector = dir.0.join("sky");
    let base = "schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='globe'\n[clock]\nutc='2026-06-21T00:00:00Z'\n[maps]\nsolid_rgb=[80,100,120]\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n";
    fs::create_dir(dir.0.join("images"))?;
    png_codec::write_rgb8(
        fs::File::create(dir.0.join("images/pin.png"))?,
        &xplanet_renderer::raster::RgbImage::from_rgb_bytes(5, 5, [255, 0, 180].repeat(25))
            .unwrap(),
    )?;
    fs::write(&selector, "20 30 position=absolute image=pin.png\n")?;
    let render = |text: &str| -> io::Result<_> {
        fs::write(dir.0.join("scene.toml"), text)?;
        cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])
    };
    let bare = render(base)?;
    assert_success(&bare);
    let with = base.replace("[layers]", "[layers]\nsky_markers=['sky']");
    let drawn = render(&with)?;
    assert_success(&drawn);
    assert_ne!(rgb(&drawn.stdout), rgb(&bare.stdout));
    assert_success(&cli(&dir, &["--validate", "--scene", "scene.toml"])?);
    fs::write(&selector, "position=moon image=pin.png\n")?;
    for result in [
        render(&with)?,
        cli(&dir, &["--validate", "--scene", "scene.toml"])?,
    ] {
        assert!(!result.status.success());
        let text = String::from_utf8_lossy(&result.stdout).to_string()
            + &String::from_utf8_lossy(&result.stderr);
        assert!(
            text.contains("named marker positions require a host body"),
            "{text}"
        );
    }
    fs::remove_file(selector)?;
    let omitted = render(&with)?;
    assert_success(&omitted);
    assert_eq!(rgb(&omitted.stdout), rgb(&bare.stdout));
    assert!(
        !render(&with.replace("projection='globe'", "projection='rectangular'"))?
            .status
            .success()
    );
    Ok(())
}

#[test]
fn authored_sky_arcs_validate_and_draw_behind_the_globe() -> io::Result<()> {
    let bundle = Scratch::new()?;
    let records: String = (-60..=60)
        .step_by(15)
        .flat_map(|dec| {
            (0..24).map(move |ra| format!("{dec} {ra}.0 {dec} {ra}.7 color=0xFF00FF\n"))
        })
        .collect();
    fs::create_dir(bundle.0.join("assets"))?;
    let sky = bundle.0.join("assets").join("sky");
    fs::write(&sky, records)?;
    fs::write(bundle.0.join("empty-stars"), "")?;
    let plain = r#"schema_version = 1
[target]
body = "earth"
[camera]
projection = "globe"
latitude_deg = 0
longitude_deg = 0
range_body_radii = 10
field_of_view_deg = 65
[clock]
utc = "2026-06-21T00:00:00Z"
[maps]
solid_rgb = [80, 100, 120]
[layers]
stars = "empty-stars"
star_frequency = 0
[output]
width = 960
height = 540
"#;
    let scene = bundle.0.join("scene.toml");
    let render = |text| -> io::Result<Vec<u8>> {
        fs::write(&scene, text)?;
        let output = cli(&bundle, &["--scene", "scene.toml", "--output", "-"])?;
        assert_success(&output);
        let decoded = png_codec::read_rgb8(Cursor::new(output.stdout), 4 * 1024 * 1024)?;
        Ok(decoded.rgb_bytes().to_vec())
    };
    let with = plain.replace("[layers]", "[layers]\nsky_arcs = [\"assets/sky\"]");
    let a = render(plain.to_owned())?;
    let b = render(with.clone())?;
    assert_eq!(
        b,
        render(with.replace("[layers]", "[layers]\narc_spacing_deg=0.1\narc_thickness=1"))?
    );
    assert_ne!(
        b,
        render(with.replace("[layers]", "[layers]\narc_thickness=4"))?
    );
    let reordered: String = (-60..=60)
        .step_by(15)
        .flat_map(|dec| {
            (0..24).map(move |ra| {
                format!("color=0xFF00FF {dec} {ra}.0 arc_thickness=1 {dec} {ra}.7\n")
            })
        })
        .collect();
    fs::write(&sky, reordered)?;
    assert_eq!(b, render(with.clone())?);
    let (a_pixels, a_remainder) = a.as_chunks::<3>();
    let (b_pixels, b_remainder) = b.as_chunks::<3>();
    assert!(a_remainder.is_empty() && b_remainder.is_empty());
    let n = a_pixels
        .iter()
        .zip(b_pixels)
        .filter(|(x, y)| x != y)
        .count();
    assert!(n > 20, "{n} pixels changed");
    assert_eq!(
        &a[(269 * 960 + 479) * 3..(269 * 960 + 480) * 3],
        &b[(269 * 960 + 479) * 3..(269 * 960 + 480) * 3]
    );
    let refuse = |text: String, hint: &str| -> io::Result<()> {
        fs::write(&scene, text)?;
        let result = cli(&bundle, &["--validate", "--scene", "scene.toml"])?;
        let output = [result.stdout, result.stderr].concat();
        let output = String::from_utf8_lossy(&output);
        assert!(
            !result.status.success() && output.contains(hint),
            "{output}"
        );
        Ok(())
    };
    for (setting, field) in [
        ("arc_spacing_deg=0", "layers.arc_spacing_deg"),
        ("arc_spacing_deg=0.0001", "layers.arc_spacing_deg"),
        ("arc_spacing_deg=361", "layers.arc_spacing_deg"),
        ("arc_spacing_deg=nan", "layers.arc_spacing_deg"),
        ("arc_thickness=0", "layers.arc_thickness"),
        ("arc_thickness=129", "layers.arc_thickness"),
    ] {
        refuse(
            with.replace("[layers]", &format!("[layers]\n{setting}")),
            field,
        )?;
    }
    refuse(
        with.replace("projection = \"globe\"", "projection = \"orthographic\""),
        "layers.sky_arcs requires a globe",
    )?;
    fs::write(&scene, with.replace("[\"assets/sky\"]", "[\"missing\"]"))?;
    let missing = cli(&bundle, &["--validate", "--scene", "scene.toml"])?;
    assert_success(&missing);
    let missing_report: Value = serde_json::from_slice(&missing.stdout)?;
    assert!(missing_report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["severity"] == "warning"
            && d["field"] == "layers.sky_arcs"
            && d["path"].as_str().unwrap().ends_with("missing")));
    refuse(
        with.replace("[\"assets/sky\"]", "[\"../sky\"]"),
        "portable relative file path",
    )?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("assets/sky", bundle.0.join("link"))?;
        let linked = with.replace("[\"assets/sky\"]", "[\"link\"]");
        assert_eq!(b, render(linked.clone())?);
        let deps = cli(
            &bundle,
            &[
                "--scene-dependencies-v1",
                "--scene",
                "scene.toml",
                "--project-root",
                ".",
            ],
        )?;
        assert_success(&deps);
        let report: Value = serde_json::from_slice(&deps.stdout)?;
        let row = report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["role"] == "layers.sky_arcs")
            .unwrap();
        assert_eq!(row["path"], "link");
        assert_eq!(row["resolved_path"], "assets/sky");
        let outside = Scratch::new()?;
        fs::write(outside.0.join("sky"), fs::read(&sky)?)?;
        fs::remove_file(bundle.0.join("link"))?;
        std::os::unix::fs::symlink(outside.0.join("sky"), bundle.0.join("link"))?;
        refuse(linked, "outside its declared root")?;
    }
    fs::write(&sky, "not a record\n")?;
    refuse(with.clone(), "unsupported arc at line 1")?;
    fs::write(&sky, " ".repeat(256))?;
    refuse(with.clone(), "record exceeds 255 bytes")?;
    fs::write(&sky, [0xff])?;
    refuse(with, "expected UTF-8")?;
    Ok(())
}

#[test]
fn authored_globe_ignores_ambient_star_catalogues() -> io::Result<()> {
    let temp = Scratch::new()?;
    let scene = temp.0.join("scene.toml");
    fs::write(
        &scene,
        include_str!("../examples/solid-earth.scene.toml").replace("orthographic", "globe"),
    )?;
    let other = temp.0.join("other");
    fs::create_dir(&other)?;
    // A directory catches any unintended implicit cwd lookup; the project
    // and package are the only locations consulted for BSC.
    fs::create_dir(other.join("BSC"))?;
    let render = |cwd: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(cwd)
            .arg("--scene")
            .arg(&scene)
            .args(["--output", "-"])
            .output()
    };
    let a = render(&temp.0)?;
    let b = render(&other)?;
    assert!(a.status.success() && b.status.success(), "{a:?} {b:?}");
    assert_eq!(a.stdout, b.stdout);
    fs::create_dir(temp.0.join("BSC"))?;
    let rejected = render(&other)?;
    assert!(!rejected.status.success());
    let error = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        error.contains("star catalogue") && error.contains("BSC"),
        "{error}"
    );
    Ok(())
}

#[cfg(feature = "freetype-text")]
#[test]
fn validation_rejects_invalid_explicit_marker_fonts_even_on_a_tiny_canvas() -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let mut scene = document();
    scene["output"]["width"] = json!(64);
    scene["output"]["height"] = json!(64);
    fs::write(dir.0.join("scene.json"), scene.to_string())?;
    let marker = dir.0.join("assets/pins");
    fs::write(&marker, "13 25 {Test} font=bad.ttf\n")?;
    let result = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    assert!(!result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("bad.ttf"),
        "{result:?}"
    );
    fs::write(dir.0.join("bad.ttf"), "not a font")?;
    let result = cli(&dir, &["--validate", "--scene", "scene.json"])?;
    assert!(!result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("marker font"),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn authored_satellite_caption_overrides_are_validated() -> io::Result<()> {
    let dir = Scratch::new()?;
    let selector = dir.0.join("iss");
    fs::write(
        dir.0.join("iss.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n",
        ),
    )?;
    fs::write(
        dir.0.join("scene.toml"),
        r#"
schema_version = 1
[camera]
body = "earth"
[clock]
utc = "2004-01-05T12:40:00Z"
[maps]
solid_rgb = [0, 0, 48]
[layers]
satellites = ["iss"]
[output]
width = 128
height = 96
"#,
    )?;
    let check = || cli(&dir, &["--validate", "--scene", "scene.toml"]);
    for row in ["25544 image=none\n", "25544 image=none fontsize=12\n"] {
        fs::write(&selector, row)?;
        let result = check()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    }
    for size in ["0", "257", "huge"] {
        fs::write(&selector, format!("25544 image=none fontsize={size}\n"))?;
        let invalid = check()?;
        assert!(!invalid.status.success(), "{invalid:?}");
        assert!(String::from_utf8_lossy(&invalid.stdout).contains("Invalid satellite fontsize"));
    }
    #[cfg(feature = "freetype-text")]
    {
        fs::write(&selector, "25544 image=none font=bad.ttf\n")?;
        fs::write(dir.0.join("bad.ttf"), "not a font")?;
        let invalid = check()?;
        assert!(!invalid.status.success(), "{invalid:?}");
        assert!(String::from_utf8_lossy(&invalid.stdout).contains("satellite font bad.ttf"));
    }
    Ok(())
}

#[test]
fn authored_ground_overlays_skip_absence_but_reject_invalid_inputs() -> io::Result<()> {
    let dir = Scratch::new()?;
    let layers = dir.0.join("layers");
    fs::create_dir(&layers)?;
    let scene_path = dir.0.join("scene.toml");
    let validate = || cli(&dir, &["--validate", "--scene", "scene.toml"]);
    let render = || cli(&dir, &["--scene", "scene.toml", "--output", "-"]);
    for projection in ["globe", "lambert", "rectangular"] {
        let base = format!(
            r#"schema_version = 1
[camera]
body = "earth"
projection = "{projection}"
latitude_deg = 13
longitude_deg = 25
[clock]
utc = "{DATE}"
seed = 1
[maps]
solid_rgb = [80, 100, 120]
[output]
width = 128
height = 96
"#
        );
        fs::write(&scene_path, &base)?;
        let baseline = render()?;
        assert_success(&baseline);
        for (key, field, label, records) in [
            (
                "markers",
                "marker_file",
                "marker",
                "23 27 position=absolute color=0xff0000 symbolsize=12 outlined=false\n",
            ),
            (
                "arcs",
                "arc_file",
                "arc",
                "9 -6 25 52 color=0xff0000 thickness=6\n",
            ),
            (
                "optional_markers",
                "optional_marker_file",
                "optional marker",
                "23 27 position=absolute color=0xff0000 symbolsize=12 outlined=false\n",
            ),
        ] {
            let layer = layers.join(key);
            let scene = format!("{base}\n[layers]\n{key} = [\"layers/{key}\"]\n");
            let wanted = format!("earth.{field}");
            let issues = |checked: &Output| -> io::Result<Vec<Value>> {
                let report: Value = serde_json::from_slice(&checked.stdout)?;
                assert_eq!(report["valid"], checked.status.success());
                Ok(report["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|entry| entry["field"] == wanted)
                    .cloned()
                    .collect())
            };
            fs::write(&scene_path, &scene)?;
            let check = validate()?;
            assert_success(&check);
            let diagnostics = issues(&check)?;
            assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
            assert_eq!(diagnostics[0]["code"], "missing_file");
            assert_eq!(diagnostics[0]["severity"], "warning");
            let absent = render()?;
            assert_success(&absent);
            assert!(
                String::from_utf8_lossy(&absent.stderr).contains(&format!("Warning: {label} file"))
            );
            assert_eq!(
                rgb(&absent.stdout),
                rgb(&baseline.stdout),
                "{projection}/{key}"
            );

            for contents in ["", "# no overlay today\n"] {
                fs::write(&layer, contents)?;
                let check = validate()?;
                assert_success(&check);
                assert!(issues(&check)?.is_empty());
                let empty = render()?;
                assert_success(&empty);
                assert!(empty.stderr.is_empty(), "{empty:?}");
                assert_eq!(
                    rgb(&empty.stdout),
                    rgb(&baseline.stdout),
                    "{projection}/{key}"
                );
            }

            fs::write(&layer, records)?;
            assert_success(&validate()?);
            let present = render()?;
            assert_success(&present);
            assert_ne!(
                rgb(&present.stdout),
                rgb(&baseline.stdout),
                "{projection}/{key}"
            );

            let check_invalid = || -> io::Result<()> {
                let check = validate()?;
                assert!(!check.status.success(), "{check:?}");
                let diagnostics = issues(&check)?;
                assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
                assert_eq!(diagnostics[0]["code"], "invalid_annotation");
                assert_eq!(diagnostics[0]["severity"], "error");
                let invalid = render()?;
                assert!(!invalid.status.success(), "{invalid:?}");
                assert!(invalid.stdout.is_empty());
                Ok(())
            };
            fs::write(&layer, "not a ground overlay record\n")?;
            check_invalid()?;
            fs::remove_file(&layer)?;
            fs::create_dir(&layer)?;
            check_invalid()?;
            fs::remove_dir(&layer)?;
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink("missing-target", &layer)?;
                check_invalid()?;
                fs::remove_file(&layer)?;
                std::os::unix::fs::symlink("missing-target-directory", dir.0.join("broken"))?;
                fs::write(&scene_path, scene.replace("layers/", "broken/"))?;
                check_invalid()?;
                fs::remove_file(dir.0.join("broken"))?;
            }
            fs::write(&scene_path, scene.replace("layers/", "../"))?;
            assert!(!validate()?.status.success());
            assert!(!render()?.status.success());
        }
    }
    Ok(())
}

#[test]
fn authored_primary_map_controls_are_visible_and_match_all_entry_points() -> io::Result<()> {
    let dir = Scratch::new()?;
    let pixels = (0..64 * 32)
        .flat_map(|i| [((i % 64) * 3) as u8, ((i / 64) * 7) as u8, (i % 255) as u8])
        .collect();
    let day = RgbImage::from_rgb_bytes(64, 32, pixels).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("day.png"))?, &day)?;
    let pixels = (0..640 * 350)
        .flat_map(|i| {
            let (x, y) = (i % 640, i / 640);
            let v = ((x * 3 + y * 5) % 256) as u8;
            if (x + y) % 17 == 0 || (80..110).contains(&x) && (100..130).contains(&y) {
                [255, 0, 255]
            } else {
                [v; 3]
            }
        })
        .collect();
    let cloud = RgbImage::from_rgb_bytes(640, 350, pixels).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("ssec.png"))?, &cloud)?;
    let wrong = RgbImage::from_rgb_bytes(639, 350, vec![111; 639 * 350 * 3]).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("wrong.png"))?, &wrong)?;
    fs::write(dir.0.join("broken.png"), b"not an image")?;
    let base = format!(
        "schema_version = 1\n[camera]\nprojection = \"globe\"\nlatitude_deg = 13\nlongitude_deg = 25\n[clock]\nutc = \"{DATE}\"\n[maps]\nday = \"day.png\"\n"
    );
    let tail = "\n[layers]\nstar_frequency = 0\n[output]\nwidth = 128\nheight = 96\n";
    let bounds = "bounds_deg = [60, -90, -20, 45]\nbounds_fallback_rgb = [20, 40, 60]\n";
    let ssec = "cloud = \"ssec.png\"\ncloud_ssec = true\n";
    let raw = "cloud = \"ssec.png\"\n";
    let write = |name: &str, body: &str, maps: &str| {
        fs::write(dir.0.join(name), format!("{body}{maps}{tail}"))
    };
    let render = |name: &str| -> io::Result<Vec<u8>> {
        assert_success(&cli(&dir, &["--validate", "--scene", name])?);
        let result = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&result);
        Ok(rgb(&result.stdout))
    };
    for (name, body, maps) in [
        ("default.toml", base.clone(), ""),
        ("bounded.toml", base.clone(), bounds),
        (
            "bounded-rect.toml",
            base.replace("globe", "rectangular"),
            bounds,
        ),
        ("full-rect.toml", base.replace("globe", "rectangular"), ""),
        ("ordinary-cloud.toml", base.clone(), raw),
        ("ssec.toml", base.clone(), ssec),
    ] {
        write(name, &body, maps)?;
    }
    let full = render("default.toml")?;
    let bounded = render("bounded.toml")?;
    assert_ne!(full, bounded);
    assert_ne!(render("bounded-rect.toml")?, render("full-rect.toml")?);
    let normalized = render("ssec.toml")?;
    assert_ne!(normalized, render("ordinary-cloud.toml")?);
    #[cfg(not(feature = "toml-runtime"))]
    for (name, projection, config, expected) in [
        (
            "bound",
            "globe",
            "map_bounds={60,-90,-20,45}\ncolor=0x14283c\n",
            bounded.clone(),
        ),
        (
            "rect",
            "rectangular",
            "map_bounds={60,-90,-20,45}\ncolor=0x14283c\n",
            render("bounded-rect.toml")?,
        ),
        (
            "ssec",
            "globe",
            "cloud_map=ssec.png\ncloud_ssec=true\n",
            normalized.clone(),
        ),
    ] {
        let path = format!("{name}.conf");
        fs::write(dir.0.join(&path), format!("[earth]\nmap=day.png\n{config}"))?;
        let mut args = vec![
            "--frame-pipe",
            "128x96",
            "-config",
            &path,
            "-target",
            "earth",
            "-latitude",
            "13",
            "-longitude",
            "25",
            "-date",
            "20261204.030200",
            "-starfreq",
            "0",
        ];
        if projection != "globe" {
            args.extend(["-projection", projection]);
        }
        let legacy = cli(&dir, &args)?;
        assert_success(&legacy);
        assert!(
            expected == rgb(&legacy.stdout),
            "{name} decoded pixels differed"
        );
    }
    write(
        "off.toml",
        &base,
        "cloud = \"ssec.png\"\ncloud_ssec = false\n",
    )?;
    assert_eq!(render("off.toml")?, render("ordinary-cloud.toml")?);
    // Ordinary equirectangular cloud feeds do not use SSEC preprocessing,
    // even if their upstream data source is SSEC.
    write("ordinary-equirect.toml", &base, "cloud = \"day.png\"\n")?;
    write(
        "ordinary-equirect-off.toml",
        &base,
        "cloud = \"day.png\"\ncloud_ssec = false\n",
    )?;
    assert_eq!(
        render("ordinary-equirect.toml")?,
        render("ordinary-equirect-off.toml")?
    );

    for (name, frames) in [("bounded.toml", bounded), ("ssec.toml", normalized)] {
        let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", name])?;
        assert_success(&pipe);
        assert_eq!(frames, rgb(&pipe.stdout));
        assert_success(&cli(&dir, &["--scene", name, "--output", "frame.png"])?);
        assert_eq!(frames, rgb(&fs::read(dir.0.join("frame.png"))?));
        let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(["--frame-worker", "128x96", "--scene", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        worker.stdin.take().unwrap().write_all(b"FF")?;
        let result = worker.wait_with_output()?;
        assert_success(&result);
        assert_eq!(&result.stdout[..16], b"XPW1\x01\0\0\0\0\0\0\x80\0\0\0\x60");
        let mut rest = &result.stdout[16..];
        for _ in 0..2 {
            let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            assert_eq!(frames, rgb(&rest[4..4 + size]));
            rest = &rest[4 + size..];
        }
        assert!(rest.is_empty());
    }
    for (bad_base, maps) in [
        (base.clone(), "bounds_deg = [60, -90, -20]\n"),
        (base.clone(), "bounds_deg = [60, -90, -20, 400]\n"),
        (base.clone(), "bounds_deg = [60, 10, -20, 10]\n"),
        (base.clone(), "bounds_deg = [-20, -90, 60, 45]\n"),
        (base.clone(), "bounds_deg = [nan, -90, -20, 45]\n"),
        (base.clone(), "bounds_fallback_rgb = [20, 40, 60]\n"),
        (
            base.replace("day = \"day.png\"", "solid_rgb = [20, 40, 60]"),
            bounds,
        ),
        (base.clone(), "cloud_ssec = true\n"),
        (base.clone(), "cloud = \"wrong.png\"\ncloud_ssec = true\n"),
        (base.clone(), "cloud = \"broken.png\"\ncloud_ssec = true\n"),
        (base.clone(), "cloud = \"absent.png\"\ncloud_ssec = true\n"),
        (base.clone(), "cloud_ssec = \"true\"\n"),
    ] {
        write("bad.toml", &bad_base, maps)?;
        let check = cli(&dir, &["--validate", "--scene", "bad.toml"])?;
        assert!(!check.status.success(), "{maps}");
        let rendered = cli(&dir, &["--scene", "bad.toml", "--output", "-"])?;
        assert!(!rendered.status.success(), "{maps}");
        assert!(rendered.stdout.is_empty());
    }
    Ok(())
}

#[test]
fn authored_map_quality_combined_assets_and_warm_profile_switches() -> io::Result<()> {
    use xplanet_renderer::WarmRenderer;
    let dir = Scratch::new()?;
    // Companion maps are larger than the day texture to exercise both color
    // and data reductions as well as color interpolation.
    for (name, width, height, color) in [
        ("day.png", 64, 32, true),
        ("night.png", 128, 64, true),
        ("cloud.png", 128, 64, false),
        ("bump.png", 128, 64, false),
        ("specular.png", 128, 64, false),
        ("background.png", 47, 31, true),
    ] {
        let bytes = (0..width * height)
            .flat_map(|i| {
                let code = if (i % width + i / width) % 3 == 0 {
                    0
                } else {
                    255
                };
                if color {
                    [code, 255 - code, 120]
                } else {
                    [code; 3]
                }
            })
            .collect();
        let image = RgbImage::from_rgb_bytes(width, height, bytes).unwrap();
        png_codec::write_rgb8(fs::File::create(dir.0.join(name))?, &image)?;
    }
    let base = format!("schema_version=1\n[camera]\nprojection='globe'\nlatitude_deg=13\nlongitude_deg=25\n[clock]\nutc='{DATE}'\n[maps]\nday='day.png'\n");
    let tail = "\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\nbackground_image='background.png'\n";
    let paths = "night='night.png'\ncloud='cloud.png'\nbump='bump.png'\nspecular='specular.png'\ncloud_threshold=90\nbump_scale=2\n";
    let scene = |quality: &str, other: &str| {
        SceneDocument::from_toml(
            &format!("{base}{other}{quality}{tail}"),
            &dir.0.join("combined.toml"),
        )
    };
    let pixels = |frame: SceneFrame| match frame {
        SceneFrame::Rgb(img) => img.rgb_bytes().to_vec(),
        SceneFrame::Rgba(img) => img.rgba_bytes().to_vec(),
    };
    let default = scene("", paths)?.request()?;
    let legacy = scene("quality='legacy'\n", paths)?.request()?;
    let linear = scene("quality='linear'\n", paths)?.request()?;
    let legacy_pixels = pixels(legacy.render()?);
    let linear_pixels = pixels(linear.render()?);
    assert_eq!(legacy_pixels, pixels(default.render()?));
    assert_ne!(legacy_pixels, linear_pixels);
    let day_background_only = scene("quality='legacy'\n", "")?.request()?;
    assert_ne!(legacy_pixels, pixels(day_background_only.render()?));
    // Warm quality switches must match cold rendering on every request.
    let mut warm = WarmRenderer::default();
    for (request, expected) in [
        (&legacy, &legacy_pixels),
        (&linear, &linear_pixels),
        (&legacy, &legacy_pixels),
        (&linear, &linear_pixels),
        (&default, &legacy_pixels),
    ] {
        assert_eq!(&pixels(warm.render(request)?), expected);
    }
    // A solid surface does not do color-map lookup but the background
    // still selects the same authored sampling profile.
    let solid_scene = base.replace("day='day.png'", "solid_rgb=[40,50,60]");
    let solid = |quality| {
        SceneDocument::from_toml(
            &format!("{solid_scene}{quality}{tail}"),
            &dir.0.join("solid.toml"),
        )
    };
    let default_solid = pixels(solid("")?.request()?.render()?);
    assert_eq!(
        default_solid,
        pixels(solid("quality='legacy'\n")?.request()?.render()?)
    );
    assert_ne!(
        default_solid,
        pixels(solid("quality='linear'\n")?.request()?.render()?)
    );
    Ok(())
}

#[test]
fn authored_satellite_record_diagnostics_are_shared_by_runtime_and_validation() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    let selector = dir.0.join("iss");
    fs::write(
        dir.0.join("iss.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n",
        ),
    )?;
    let date = "2004-01-05T12:40:00Z";
    fs::write(dir.0.join("scene.toml"),format!("schema_version=1\n[camera]\nbody='earth'\nprojection='rectangular'\n[clock]\nutc='{date}'\n[maps]\nsolid_rgb=[0,0,48]\n[layers]\nstar_frequency=0\nsatellites=['iss']\n[output]\nwidth=128\nheight=96\n"))?;
    let control = "25544 \"\" color=0xE196CE trail={ground,-10,0,5}";
    fs::write(&selector, format!("{control}\n"))?;
    let pipe = || cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"]);
    let validate = || cli(&dir, &["--validate", "--scene", "scene.toml"]);
    let expected = pipe()?;
    assert_success(&expected);
    fs::write(
        &selector,
        format!("# circle=0 in comment\r\n\r\n{control} bogus=1 trail_output=never.txt\r\n"),
    )?;
    let report = validate()?;
    assert_success(&report);
    let diagnostics: Value = serde_json::from_slice(&report.stdout)?;
    let warnings = diagnostics["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "warning")
        .collect::<Vec<_>>();
    assert_eq!(warnings.len(), 2);
    for field in ["bogus", "trail_output"] {
        assert!(warnings.iter().any(|d| d["line"] == 3
            && d["field"] == format!("earth.satellite_file.{field}")
            && d["path"].as_str().unwrap().ends_with("iss")));
    }
    let warned = pipe()?;
    assert_success(&warned);
    assert_eq!(rgb(&warned.stdout), rgb(&expected.stdout));
    let stderr = String::from_utf8_lossy(&warned.stderr);
    assert!(stderr.contains("iss:3: [unknown_satellite_field]"));
    assert!(stderr.contains("iss:3: [unsupported_satellite_field]"));
    assert!(!dir.0.join("never.txt").exists());
    let file = cli(&dir, &["--scene", "scene.toml", "--output", "good.png"])?;
    assert_success(&file);
    assert_eq!(
        rgb(&fs::read(dir.0.join("good.png"))?),
        rgb(&expected.stdout)
    );
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            date,
            "2004-01-05T12:41:00Z",
            "60",
            "--output-dir",
            "good-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert_success(&timeline);
    assert_eq!(
        rgb(&fs::read(dir.0.join("good-timeline/frame-00001.png"))?),
        rgb(&expected.stdout)
    );

    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "scene.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut length = [0; 4];
        output.read_exact(&mut length)?;
        let mut frame = vec![0; u32::from_be_bytes(length) as usize];
        output.read_exact(&mut frame)?;
        Ok(frame)
    };
    assert_eq!(rgb(&frame()?), rgb(&expected.stdout));
    for (row, key) in [
        ("25544 \"\" thickness=abc", "thickness"),
        ("25544 \"\" trail={orbit,5,0,1}", "trail"),
        ("25544 \"\" fontsize=257", "fontsize"),
        ("25544 \"\" spacing=NaN", "spacing"),
        ("25544 \"\" altcirc=abc", "altcirc"),
        ("25544 \"\" circle=abc", "circle"),
        ("25544 \"\" arc_thickness=abc", "arc_thickness"),
        ("25544 \"\" thickness=2 arc_thickness=3", "arc_thickness"),
        ("25544 \"\" {duplicate}", "title"),
        ("25544 \"\" color=nonexistent", "color"),
        ("99999 \"\" image=../escape.png", "image"),
        ("99999 \"\" font=../escape.ttf", "font"),
        ("99999 \"\" thickness=abc", "thickness"),
        ("25544 25544 \"\"", ""),
        ("25544 \"unterminated", ""),
    ] {
        fs::write(&selector, format!("# comment\r\n{row}\r\n"))?;
        let invalid = validate()?;
        assert!(!invalid.status.success(), "{row}");
        let report: Value = serde_json::from_slice(&invalid.stdout)?;
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == "error"
                    && d["line"] == 2
                    && d["path"].as_str().unwrap().ends_with("iss")
                    && d["field"].as_str().unwrap().ends_with(key)),
            "{row}: {report}"
        );
        let rejected = pipe()?;
        assert!(!rejected.status.success(), "{row}");
        assert!(rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("iss:2:"));
        assert!(frame()?.is_empty(), "{row}");
    }
    // Worker can recover without restarting, and failed export doesn't publish.
    let bad = cli(&dir, &["--scene", "scene.toml", "--output", "bad.png"])?;
    assert!(!bad.status.success() && !dir.0.join("bad.png").exists());
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            date,
            "2004-01-05T12:41:00Z",
            "60",
            "--output-dir",
            "bad-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert!(!timeline.status.success());
    assert!(!dir.0.join("bad-timeline/frame-00001.png").exists());
    for bytes in [
        b"# comment\n25544 \xff\n".to_vec(),
        format!("# comment\n{}\n", "x".repeat(512)).into_bytes(),
    ] {
        fs::write(&selector, bytes)?;
        let rejected = validate()?;
        assert!(!rejected.status.success());
        let report: Value = serde_json::from_slice(&rejected.stdout)?;
        assert!(report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == "error" && d["line"] == 2));
        assert!(frame()?.is_empty());
    }
    fs::write(&selector, format!("{control}\n"))?;
    assert_eq!(rgb(&frame()?), rgb(&expected.stdout));
    drop(input);
    assert!(worker.wait()?.success());
    Ok(())
}

#[test]
fn authored_satellite_epoch_preflight_matches_every_frame_transport() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    let scene = |date: &str, selectors: &str| {
        format!("schema_version=1\n[camera]\nbody='earth'\nprojection='rectangular'\n[clock]\nutc='{date}'\n[maps]\nsolid_rgb=[0,0,48]\n[layers]\nstar_frequency=0\nsatellites={selectors}\n[output]\nwidth=128\nheight=96\n")
    };
    fs::write(
        dir.0.join("a-old.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n",
        ),
    )?;
    let control = "25544 \"\" color=0xE196CE trail={ground,-10,0,5}\n";
    fs::write(dir.0.join("a-old"), control)?;
    // A valid record at the older clock, with the same ID as the old TLE.
    let header = "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT";
    let omm = |date: &str, bstar: &str| {
        format!("{header}\nSynthetic ISS,25544,{date},15.66405360,0.0006431,51.6297,78.4979,344.6528,119.5204,{bstar},0,0\n")
    };
    fs::write(
        dir.0.join("z-current.omm.csv"),
        omm("1995-06-11T23:12:35Z", "0"),
    )?;
    fs::write(dir.0.join("z-current"), control)?;
    let validate = || cli(&dir, &["--validate", "--scene", "scene.toml"]);
    let pipe = || cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"]);
    let check_warning = |selector: &str, line: u64, message: &str, epoch: &str| -> io::Result<()> {
        let v = validate()?;
        assert_success(&v);
        let report: Value = serde_json::from_slice(&v.stdout)?;
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == "warning"
                    && d["code"] == "satellite_propagation"
                    && d["line"] == line
                    && d["path"].as_str().unwrap().ends_with(selector)
                    && d["message"].as_str().unwrap().contains(message)
                    && d["message"].as_str().unwrap().contains("NORAD 25544")
                    && d["message"].as_str().unwrap().contains(epoch)),
            "{report}"
        );
        let failure = pipe()?;
        assert_success(&failure);
        assert!(!failure.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&failure.stderr);
        assert!(
            stderr.contains(message) && stderr.contains(epoch) && stderr.contains("NORAD 25544"),
            "{stderr}"
        );
        let out = cli(
            &dir,
            &["--scene", "scene.toml", "--output", "unpublished.png"],
        )?;
        assert_success(&out);
        assert!(dir.0.join("unpublished.png").exists());
        Ok(())
    };
    // Valid TLE at its own epoch.
    let date = "2004-01-05T12:40:00Z";
    fs::write(dir.0.join("scene.toml"), scene(date, "['a-old']"))?;
    assert_success(&validate()?);
    assert_success(&pipe()?);

    let healthy = pipe()?;
    fs::write(
        dir.0.join("a-old"),
        format!("{control}99999 \"\" color=0xE196CE\n"),
    )?;
    let partial = pipe()?;
    assert_success(&partial);
    assert_eq!(rgb(&partial.stdout), rgb(&healthy.stdout));
    let v = validate()?;
    assert_success(&v);
    let report: Value = serde_json::from_slice(&v.stdout)?;
    assert!(report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["severity"] == "warning" && d["code"] == "unknown_satellite" && d["line"] == 2));
    fs::write(dir.0.join("a-old"), control)?;
    fs::write(
        dir.0.join("scene.toml"),
        scene(date, "['a-old','not-yet-published']"),
    )?;
    assert_success(&validate()?);
    assert_eq!(rgb(&pipe()?.stdout), rgb(&healthy.stdout));

    // Ordered duplicate catalog IDs must resolve exactly as the renderer.
    let old_date = "1995-06-11T23:12:35Z";
    fs::write(
        dir.0.join("scene.toml"),
        scene(old_date, "['z-current','a-old']"),
    )?;
    assert_success(&validate()?);
    assert_success(&pipe()?);
    fs::write(
        dir.0.join("scene.toml"),
        scene(old_date, "['a-old','z-current']"),
    )?;
    check_warning(
        "a-old",
        1,
        "Cannot propagate satellite at trail start",
        "Jun 11 23:02:35 1995",
    )?;

    // Synthetic drag produces a valid current OMM orbit, but a later trail
    // sample fails. Successfully sampled data, including healthy rows, remains visible.
    fs::write(dir.0.join("scene.toml"), scene(date, "['z-current']"))?;
    fs::write(
        dir.0.join("z-current.omm.csv"),
        omm("2004-01-05T12:28:09.630624Z", "0.01"),
    )?;
    assert_success(&validate()?);
    let valid = pipe()?;
    assert_success(&valid);
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "scene.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header_bytes = [0; 16];
    output.read_exact(&mut header_bytes)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut length = [0; 4];
        output.read_exact(&mut length)?;
        let mut frame = vec![0; u32::from_be_bytes(length) as usize];
        output.read_exact(&mut frame)?;
        Ok(frame)
    };
    assert_eq!(rgb(&frame()?), rgb(&valid.stdout));
    fs::write(
        dir.0.join("z-current"),
        format!("{control}25544 \"\" trail={{ground,0,50000,50000}}\n"),
    )?;
    check_warning(
        "z-current",
        2,
        "Cannot propagate satellite trail sample",
        "Feb  9 06:00:00 2004",
    )?;
    assert!(!frame()?.is_empty());
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            date,
            "2004-01-05T12:41:00Z",
            "60",
            "--output-dir",
            "unpublished-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert_success(&timeline);
    assert!(dir.0.join("unpublished-timeline/frame-00001.png").exists());
    fs::write(dir.0.join("z-current"), control)?;
    assert_eq!(rgb(&frame()?), rgb(&valid.stdout));
    drop(input);
    assert!(worker.wait()?.success());
    // The failed sample can instead be the current marker: an earlier
    // orbit-mode start still propagates but today's marker does not.
    fs::write(
        dir.0.join("scene.toml"),
        scene("2004-02-09T06:00:00Z", "['z-current']"),
    )?;
    fs::write(
        dir.0.join("z-current"),
        "25544 \"\" trail={orbit,-50000,-50000,50000}\n",
    )?;
    check_warning(
        "z-current",
        1,
        "Cannot propagate satellite at render time",
        "Feb  9 06:00:00 2004",
    )?;
    Ok(())
}

#[test]
fn authored_marker_arc_errors_keep_physical_file_line_and_record_field() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    let date = DATE;
    for (layer, valid, wrong, field) in [
        (
            "markers",
            "-22 31 color=0xFF0000",
            "9000 9000 position=absolute opacity=broken",
            "opacity",
        ),
        (
            "arcs",
            "-22 31 25 -17 color=0x00FF00",
            "-22 31 25 -17 radius=1 radius=1 radius=2",
            "radius",
        ),
        (
            "sky_arcs",
            "-22 2 25 3 color=0x00FF00",
            "-22 2 25 3 spacing=broken",
            "spacing",
        ),
    ] {
        let path = dir.0.join("rows");
        let scene = dir.0.join("scene.toml");
        fs::write(&scene,format!("schema_version=1\n[camera]\nprojection='globe'\n[clock]\nutc='{date}'\n[maps]\nsolid_rgb=[32,48,72]\n[layers]\nstar_frequency=0\n{layer}=['rows']\n[output]\nwidth=128\nheight=96\n"))?;
        fs::write(&path, format!("{valid}\n"))?;
        let render = || cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"]);
        let validate = || cli(&dir, &["--validate", "--scene", "scene.toml"]);
        assert_success(&validate()?);
        let reference = render()?;
        assert_success(&reference);
        let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(["--frame-worker", "128x96", "--scene", "scene.toml"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = worker.stdin.take().unwrap();
        let mut output = worker.stdout.take().unwrap();
        let mut hello = [0; 16];
        output.read_exact(&mut hello)?;
        let mut frame = || -> io::Result<Vec<u8>> {
            input.write_all(b"F")?;
            let mut size = [0; 4];
            output.read_exact(&mut size)?;
            let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
            output.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        assert_eq!(rgb(&frame()?), rgb(&reference.stdout));
        let check = |bytes: Vec<u8>, key: Option<&str>| -> io::Result<()> {
            fs::write(&path, bytes)?;
            let rejected = validate()?;
            assert!(!rejected.status.success(), "{layer}");
            let json: Value = serde_json::from_slice(&rejected.stdout)?;
            let issue = json["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["severity"] == "error")
                .expect("error diagnostic");
            assert_eq!(issue["code"], "invalid_annotation");
            assert_eq!(issue["line"], 3);
            assert!(issue["path"].as_str().unwrap().ends_with("rows"), "{issue}");
            if let Some(key) = key {
                assert_eq!(issue["record_field"], key, "{issue}");
            }
            let failure = render()?;
            assert!(
                !failure.status.success() && failure.stdout.is_empty(),
                "{layer}"
            );
            assert!(
                String::from_utf8_lossy(&failure.stderr).contains("rows:3:"),
                "{:?}",
                failure
            );
            Ok(())
        };
        check(
            format!("# comment\r\n\r\n{wrong}\r\n").into_bytes(),
            Some(field),
        )?;
        assert!(frame()?.is_empty());
        check(b"# comment\n\n\xff\n".to_vec(), None)?;
        assert!(frame()?.is_empty());
        check(
            format!("# comment\n\n{}\n", "x".repeat(512)).into_bytes(),
            None,
        )?;
        assert!(frame()?.is_empty());
        let target = format!("{layer}-bad.png");
        let file = cli(&dir, &["--scene", "scene.toml", "--output", &target])?;
        assert!(!file.status.success() && !dir.0.join(&target).exists());
        let folder = format!("{layer}-bad-timeline");
        let timeline = cli(
            &dir,
            &[
                "--timeline",
                date,
                "2026-12-04T04:02:00Z",
                "3600",
                "--output-dir",
                &folder,
                "--warm",
                "--",
                "--scene",
                "scene.toml",
            ],
        )?;
        assert!(!timeline.status.success());
        assert!(!dir.0.join(folder).join("frame-00001.png").exists());
        fs::write(&path, format!("{valid}\n"))?;
        assert_eq!(rgb(&frame()?), rgb(&reference.stdout));
        drop(input);
        assert!(worker.wait()?.success());
    }
    Ok(())
}

#[test]
fn authored_marker_asset_failures_are_located_and_visibility_independent() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    assets(&dir)?;
    fs::write(dir.0.join("scene.toml"), format!(
        "schema_version=1\n[camera]\nprojection='globe'\n[clock]\nutc='{DATE}'\n[maps]\nsolid_rgb=[32,48,72]\n[layers]\nstar_frequency=0\nmarkers=['assets/pins']\n[output]\nwidth=128\nheight=96\n"
    ))?;
    let marker = dir.0.join("assets/pins");
    let valid = "40 20 image=assets/pin.png\n";
    fs::write(&marker, valid)?;
    let render = || cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"]);
    let validate = || cli(&dir, &["--validate", "--scene", "scene.toml"]);
    assert_success(&validate()?);
    let reference = render()?;
    assert_success(&reference);
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "scene.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut hello = [0; 16];
    output.read_exact(&mut hello)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut size = [0; 4];
        output.read_exact(&mut size)?;
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut bytes)?;
        Ok(bytes)
    };
    assert_eq!(rgb(&frame()?), rgb(&reference.stdout));
    fs::write(dir.0.join("assets/broken.png"), b"not an image")?;
    fs::write(dir.0.join("assets/bad.ttf"), b"not a font")?;
    fs::write(&marker, format!("{valid}40 20 image=assets/broken.png\n"))?;
    let partial = validate()?;
    assert_success(&partial);
    let report: Value = serde_json::from_slice(&partial.stdout)?;
    assert!(report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["severity"] == "warning" && d["line"] == 2 && d["record_field"] == "image"));
    let partial = render()?;
    assert_success(&partial);
    assert_eq!(rgb(&partial.stdout), rgb(&reference.stdout));
    assert!(String::from_utf8_lossy(&partial.stderr).contains("pins:2:"));
    assert_eq!(rgb(&frame()?), rgb(&reference.stdout));
    let mut cases = vec![
        ("image=assets/missing.png", "image"),
        ("image=../escape.png", "image"),
    ];
    #[cfg(unix)]
    let _outside = {
        let outside = Scratch::new()?;
        fs::copy(dir.0.join("assets/pin.png"), outside.0.join("external.png"))?;
        std::os::unix::fs::symlink(
            outside.0.join("external.png"),
            dir.0.join("assets/linked.png"),
        )?;
        cases.push(("image=assets/linked.png", "image"));
        outside
    };
    #[cfg(feature = "freetype-text")]
    cases.extend([
        ("{test} image=none font=assets/missing.ttf", "font"),
        ("{test} image=none font=assets/bad.ttf", "font"),
        ("{test} image=none font=../escape.ttf", "font"),
        ("{%H:%M} image=none timezone=Not/AZone", "timezone"),
    ]);
    #[cfg(not(feature = "freetype-text"))]
    cases.push(("{test} image=none", "title"));
    for (index, (row, field)) in cases.into_iter().enumerate() {
        // Tiny globe and off-canvas anchor: both the body-size filter and
        // location visibility must not hide an invalid dependency.
        fs::write(
            &marker,
            format!("# first\r\n\r\n9000 9000 position=absolute {row}\r\n"),
        )?;
        let result = validate()?;
        assert!(!result.status.success(), "{result:?}");
        let json: Value = serde_json::from_slice(&result.stdout)?;
        let issue = json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["severity"] == "error")
            .expect("error diagnostic");
        assert_eq!(issue["code"], "invalid_annotation");
        assert_eq!(issue["field"], "earth.marker_file");
        assert_eq!(issue["record_field"], field);
        assert_eq!(issue["line"], 3);
        assert!(std::path::Path::new(issue["path"].as_str().unwrap()).ends_with("assets/pins"));
        let rejected = render()?;
        assert!(
            !rejected.status.success() && rejected.stdout.is_empty(),
            "{rejected:?}"
        );
        let msg = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            msg.contains("pins:3:") && msg.contains(&format!("field {field}")),
            "{msg}"
        );
        assert!(frame()?.is_empty());
        let target = format!("asset-failure-{index}.png");
        let file = cli(&dir, &["--scene", "scene.toml", "--output", &target])?;
        assert!(!file.status.success() && !dir.0.join(&target).exists());
        let folder = format!("asset-failure-timeline-{index}");
        let timeline = cli(
            &dir,
            &[
                "--timeline",
                DATE,
                "2026-12-04T04:02:00Z",
                "3600",
                "--output-dir",
                &folder,
                "--warm",
                "--",
                "--scene",
                "scene.toml",
            ],
        )?;
        assert!(!timeline.status.success());
        assert!(!dir.0.join(folder).join("frame-00001.png").exists());
    }
    // The projected-map path also warns for a broken hidden icon.
    let scene = dir.0.join("scene.toml");
    let globe = fs::read_to_string(&scene)?;
    fs::write(
        &scene,
        globe.replace("projection='globe'", "projection='lambert'"),
    )?;
    fs::write(&marker, "# first\n\n-90 180 image=assets/broken.png\n")?;
    let projected = render()?;
    assert_success(&projected);
    assert!(String::from_utf8_lossy(&projected.stderr).contains("pins:3:"));
    fs::write(&scene, globe)?;
    fs::write(&marker, valid)?;
    assert_eq!(rgb(&frame()?), rgb(&reference.stdout));
    drop(input);
    assert!(worker.wait()?.success());
    Ok(())
}

#[test]
fn authored_satellite_and_arc_v2_aliases_preserve_visible_canonical_pixels() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::write(
        dir.0.join("iss.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n"
        ),
    )?;
    let scene = dir.0.join("scene.toml");
    let source = "schema_version=1\n[camera]\nprojection='rectangular'\n[clock]\nutc='2004-01-05T12:40:00Z'\n[maps]\nsolid_rgb=[40,50,60]\n[layers]\nstar_frequency=0\nsatellites=['iss']\narcs=['tracks']\n[output]\nwidth=128\nheight=96\n";
    fs::write(&scene, source)?;
    let sat = dir.0.join("iss");
    let arc = dir.0.join("tracks");
    let render = || -> io::Result<Vec<u8>> {
        let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
        assert_success(&v);
        let frame = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
        assert_success(&frame);
        Ok(rgb(&frame.stdout))
    };
    fs::write(
        &sat,
        "25544 \"\" color=0xFF00FF thickness=3 trail={orbit,-10,0,2} altcirc=10 altcirc=-30\n",
    )?;
    fs::write(
        &arc,
        "9 -6 25 52 color=0x00FFFF thickness=3 radius=1 radius=1.1\n",
    )?;
    let canonical = render()?;
    fs::write(
        &sat,
        "circle=10 arc_thickness=3 {} color=0xFF00FF trail={orbit,-10,0,2} 25544 altcirc=-30\n",
    )?;
    fs::write(
        &arc,
        "color=0x00FFFF 9 radius=1 -6 arc_thickness=3 25 radius=1.1 52\n",
    )?;
    let aliases = render()?;
    assert_eq!(aliases, canonical);
    // Removing circles must visibly change this case, not just compare two no-ops.
    fs::write(
        &sat,
        "25544 {} color=0xFF00FF thickness=3 trail={orbit,-10,0,2}\n",
    )?;
    let no_circles = render()?;
    assert_ne!(no_circles, canonical);
    // Ground trail deliberately uses radius 1: the contour degenerates.
    fs::write(
        &sat,
        "25544 {} color=0xFF00FF thickness=3 trail={ground,-10,0,2}\n",
    )?;
    let ground = render()?;
    fs::write(
        &sat,
        "circle=-30 25544 {} color=0xFF00FF arc_thickness=3 trail={ground,-10,0,2}\n",
    )?;
    assert_eq!(ground, render()?);
    fs::write(&sat, "25544 {}\n")?;
    fs::write(&arc, "9 -6 25 52 thickness=3 arc_thickness=4\n")?;
    let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
    assert!(!v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout).contains("arc_thickness"));
    Ok(())
}

#[test]
fn authored_marker_v2_radius_limits_order_and_language_are_shared() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    let marker = dir.0.join("pins");
    let scene = dir.0.join("scene.toml");
    let source = "schema_version=1\n[camera]\nprojection='globe'\nlatitude_deg=13\nlongitude_deg=25\nradius_percent=50\n[clock]\nutc='2026-12-04T03:02:00Z'\n[maps]\nsolid_rgb=[40,50,60]\n[layers]\nstar_frequency=0\nmarkers=['pins']\n[output]\nwidth=128\nheight=96\n";
    fs::write(&scene, source)?;
    let render = || -> io::Result<Vec<u8>> {
        let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
        assert_success(&v);
        let frame = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
        assert_success(&frame);
        Ok(rgb(&frame.stdout))
    };
    fs::write(&marker, "")?;
    let bare = render()?;
    fs::write(&marker, "27 41 color=0xFF00FF symbolsize=5\n")?;
    let surface = render()?;
    assert_ne!(bare, surface);
    fs::write(&marker, "27 41 color=0xFF00FF symbolsize=5 radius=1\n")?;
    assert_eq!(surface, render()?);
    fs::write(&marker, "radius=1.4 27 color=0xFF00FF 41 symbolsize=5\n")?;
    let lifted = render()?;
    assert_ne!(surface, lifted);
    assert_ne!(bare, lifted);
    // Pixel anchors obey body-size limits but their radius does not move them.
    fs::write(
        &marker,
        "20 25 position=absolute color=0xFF00FF symbolsize=5\n",
    )?;
    let pixels = render()?;
    fs::write(
        &marker,
        "radius=3 20 position=absolute color=0xFF00FF 25 symbolsize=5\n",
    )?;
    assert_eq!(pixels, render()?);
    fs::write(
        &marker,
        "20 25 min_radius_for_markers=0.51 position=absolute color=0xFF00FF symbolsize=5\n",
    )?;
    assert_eq!(bare, render()?);
    fs::write(
        &marker,
        "20 25 max_radius=0.49 position=absolute color=0xFF00FF symbolsize=5\n",
    )?;
    assert_eq!(bare, render()?);
    fs::write(
        &scene,
        source
            .replace("projection='globe'", "projection='rectangular'")
            .replace("radius_percent=50\n", ""),
    )?;
    fs::write(&marker, "27 41 color=0xFF00FF symbolsize=5\n")?;
    let projected = render()?;
    fs::write(
        &marker,
        "radius=3 27 min_radius=0.45 color=0xFF00FF 41 max_radius=0.45 symbolsize=5\n",
    )?;
    assert_eq!(projected, render()?);
    // Language warning applies to a hidden row too, and never changes pixels.
    fs::write(
        &marker,
        "# first\n\n27 41 min_radius=0.6 lang=C color=0xFF00FF\n",
    )?;
    let valid = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
    assert_success(&valid);
    let diagnostics: Value = serde_json::from_slice(&valid.stdout)?;
    assert!(diagnostics["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["severity"] == "warning"
            && d["line"] == 3
            && d["record_field"] == "lang"
            && d["code"] == "unsupported_marker_language"));
    let warned = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
    assert_success(&warned);
    assert!(
        String::from_utf8_lossy(&warned.stderr).contains("pins:3: [unsupported_marker_language]")
    );
    fs::write(&marker, "27 41 min_radius=0.6 color=0xFF00FF\n")?;
    assert_eq!(rgb(&warned.stdout), render()?);
    let expected = render()?;
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "scene.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut size = [0; 4];
        output.read_exact(&mut size)?;
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut bytes)?;
        Ok(bytes)
    };
    assert_eq!(rgb(&frame()?), expected);
    for (row, field) in [
        ("radius=NaN 27 41", "radius"),
        ("27 41 radius=-1", "radius"),
        ("27 41 radius=1000001", "radius"),
        (
            "27 41 min_radius=0.5 min_radius_for_markers=0.3",
            "min_radius_for_markers",
        ),
        ("27 41 min_radius=0.6 max_radius=0.5", "max_radius"),
        ("27 41 lang=", "lang"),
    ] {
        fs::write(&marker, format!("# first\n\n{row}\n"))?;
        let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
        assert!(!v.status.success());
        let d: Value = serde_json::from_slice(&v.stdout)?;
        assert!(d["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == "error" && d["line"] == 3 && d["record_field"] == field));
        let frame = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
        assert!(!frame.status.success() && frame.stdout.is_empty());
        assert!(String::from_utf8_lossy(&frame.stderr).contains("pins:3:"));
    }
    assert!(frame()?.is_empty());
    let file = cli(&dir, &["--scene", "scene.toml", "--output", "bad.png"])?;
    assert!(!file.status.success() && !dir.0.join("bad.png").exists());
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            DATE,
            "2026-12-04T04:02:00Z",
            "3600",
            "--output-dir",
            "bad-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert!(!timeline.status.success());
    assert!(!dir.0.join("bad-timeline/frame-00001.png").exists());
    fs::write(&marker, "27 41 min_radius=0.6 color=0xFF00FF\n")?;
    assert_eq!(rgb(&frame()?), expected);
    drop(input);
    assert!(worker.wait()?.success());
    Ok(())
}

#[test]
fn authored_named_marker_positions_are_preflighted_at_each_epoch() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    let marker = dir.0.join("pins");
    let source = "schema_version=1\n[camera]\nprojection='rectangular'\n[clock]\nutc='2026-12-04T03:02:00Z'\n[maps]\nsolid_rgb=[40,50,60]\n[layers]\nstar_frequency=0\nmarkers=['pins']\n[output]\nwidth=128\nheight=96\n";
    let scene = dir.0.join("scene.toml");
    fs::write(&scene, source)?;
    let render = || -> io::Result<Vec<u8>> {
        let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
        assert_success(&v);
        let frame = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
        assert_success(&frame);
        Ok(rgb(&frame.stdout))
    };
    fs::write(&marker, "")?;
    let bare = render()?;
    fs::write(&marker, "position=Sun color=0xFF00FF symbolsize=5\n")?;
    let sun = render()?;
    assert_ne!(bare, sun);
    fs::write(
        &marker,
        "symbolsize=5 position=sun color=0xFF00FF radius=1\n",
    )?;
    assert_eq!(sun, render()?);
    fs::write(&marker, "position=moon color=0xFF00FF symbolsize=5\n")?;
    assert_ne!(sun, render()?);
    fs::write(&marker, "27 41 color=0xFF00FF symbolsize=5\n")?;
    let coords = render()?;
    fs::write(
        &marker,
        "27 position=earth color=0xFF00FF 41 symbolsize=5\n",
    )?;
    assert_eq!(coords, render()?);
    fs::write(&marker, "position=sun color=0xFF00FF symbolsize=5\n")?;
    let before = render()?;
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "scene.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut size = [0; 4];
        output.read_exact(&mut size)?;
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut bytes)?;
        Ok(bytes)
    };
    assert_eq!(before, rgb(&frame()?));
    for (row, hint) in [
        ("position=earth", "same host body"),
        ("10 20 position=sun", "omit explicit coordinates"),
        ("position=random", "full catalogue body name"),
        ("position=naif399", "full catalogue body name"),
        ("position=above", "full catalogue body name"),
        ("position=su", "full catalogue body name"),
    ] {
        fs::write(&marker, format!("# first\n\n{row}\n"))?;
        let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
        assert!(!v.status.success());
        let d: Value = serde_json::from_slice(&v.stdout)?;
        assert!(
            d["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == "error"
                    && d["line"] == 3
                    && d["record_field"] == "position"
                    && d["message"].as_str().unwrap().contains(hint)),
            "{d}"
        );
        let rejected = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
        assert!(!rejected.status.success() && rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("pins:3:"));
        assert!(frame()?.is_empty());
    }
    let file = cli(&dir, &["--scene", "scene.toml", "--output", "bad.png"])?;
    assert!(!file.status.success() && !dir.0.join("bad.png").exists());
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            DATE,
            "2026-12-04T04:02:00Z",
            "3600",
            "--output-dir",
            "bad-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert!(!timeline.status.success());
    assert!(!dir.0.join("bad-timeline/frame-00001.png").exists());
    fs::write(&marker, "position=sun color=0xFF00FF symbolsize=5\n")?;
    assert_eq!(before, rgb(&frame()?));
    drop(input);
    assert!(worker.wait()?.success());
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            DATE,
            "2026-12-04T04:02:00Z",
            "3600",
            "--output-dir",
            "good-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert_success(&timeline);
    assert_eq!(
        before,
        rgb(&fs::read(dir.0.join("good-timeline/frame-00001.png"))?)
    );
    fs::write(&scene, source.replace(DATE, "2026-12-04T04:02:00Z"))?;
    let after = render()?;
    assert_ne!(before, after);
    assert_eq!(
        after,
        rgb(&fs::read(dir.0.join("good-timeline/frame-00002.png"))?)
    );
    fs::write(&scene, source.replace(DATE, "2200-01-01T00:00:00Z"))?;
    fs::write(&marker, "# first\n\nposition=pluto\n")?;
    let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
    assert!(!v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout)
        .contains("no ephemeris geometry for named marker body Pluto"));
    let bad = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
    assert!(!bad.status.success() && bad.stdout.is_empty());
    fs::write(
        &scene,
        source.replace(
            "projection='rectangular'",
            "projection='globe'\nlight_time=true",
        ),
    )?;
    fs::write(&marker, "# first\n\nposition=sun\n")?;
    let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
    assert_success(&v);
    let retarded = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
    assert_success(&retarded);
    assert!(!retarded.stdout.is_empty());
    fs::write(
        &scene,
        source.replace(
            "projection='rectangular'",
            "projection='mercator'\nlight_time=true",
        ),
    )?;
    let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
    assert_success(&v);
    assert_success(&cli(
        &dir,
        &["--frame-pipe", "scene", "--scene", "scene.toml"],
    )?);
    fs::write(&scene,source.replace("projection='rectangular'","projection='globe'\nobserver_body='moon'\naim_along_path=true\npath_relative_to='earth'\nlight_time=true"))?;
    let v = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
    assert!(!v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout)
        .contains("named-body marker positions with camera.light_time"));
    let bad = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
    assert!(!bad.status.success() && bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("pins:3:"));
    Ok(())
}

#[test]
fn authored_body_appearance_inherits_only_supported_fields_and_checks_hidden_assets(
) -> io::Result<()> {
    let dir = Scratch::new()?;
    assets(&dir)?;
    let root = dir.0.canonicalize()?;
    let doc_path = root.join("scene.toml");
    let base = "schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='globe'\nobserver_body='neptune'\nnorth='orbit'\nradius_percent=20\n[clock]\nutc='2003-12-02T00:00:00Z'\n[maps]\nsolid_rgb=[51,85,119]\n[layers]\nstar_frequency=0\n[output]\nwidth=960\nheight=540\n[system.defaults]\nmagnify=18\n[system.bodies.moon]\nmagnify=24\ncolor_rgb=[204,204,153]\n";
    let scene = |extra: &str| SceneDocument::from_toml(&format!("{base}{extra}"), &doc_path);
    let pixels = |frame: SceneFrame| match frame {
        SceneFrame::Rgb(img) => img.rgb_bytes().to_vec(),
        SceneFrame::Rgba(img) => img.rgba_bytes().to_vec(),
    };
    let solid = scene("[system.bodies.moon.maps]\nno_default_map=true\n")?;
    let explicit = scene("[system.bodies.moon.maps]\nday='assets/day # map.png'\nnight='assets/night.png'\n[system.bodies.moon.lighting]\nnight_shade_percent=45\ntwilight_deg=8\n")?;
    let request = explicit.request()?;
    let expected = pixels(request.render()?);
    assert_ne!(expected, pixels(solid.request()?.render()?));
    let mut warm = xplanet_renderer::WarmRenderer::default();
    assert_eq!(expected, pixels(warm.render(&request)?));
    let inventory = serde_json::to_value(explicit.dependency_inventory()?)?;
    let entries = inventory["entries"].as_array().unwrap();
    assert!(entries.iter().any(|e| e["role"] == "system.moon.day"
        && e["path"] == "assets/day # map.png"
        && e["sha256"].is_string()));
    assert!(entries
        .iter()
        .any(|e| e["role"] == "system.moon.night" && e["sha256"].is_string()));
    let solid_inventory = serde_json::to_value(solid.dependency_inventory()?)?;
    assert!(!solid_inventory["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["role"] == "system.moon.day"));
    let implicit = scene("")?;
    let mut report = Vec::new();
    assert!(implicit.validate(&mut report)?);
    let before = serde_json::to_value(implicit.dependency_inventory()?)?;
    fs::write(root.join("moon.jpg"), b"corrupt implicit map")?;
    report.clear();
    assert!(!implicit.validate(&mut report)?);
    assert!(String::from_utf8_lossy(&report).contains("system.bodies.moon.maps.day"));
    assert_ne!(
        before,
        serde_json::to_value(implicit.dependency_inventory()?)?
    );
    report.clear();
    assert!(solid.validate(&mut report)?);
    assert_eq!(
        pixels(solid.request()?.render()?),
        pixels(warm.render(&solid.request()?)?)
    );
    fs::remove_file(root.join("moon.jpg"))?;
    fs::write(root.join("broken.png"), b"not an image")?;
    let hidden = scene("[system.bodies.pluto.maps]\nday='broken.png'\n")?;
    report.clear();
    assert!(!hidden.validate(&mut report)?);
    assert!(String::from_utf8_lossy(&report).contains("system.bodies.pluto.maps.day"));
    for field in [
        "day='assets/day # map.png'",
        "night='assets/night.png'",
        "specular='assets/night.png'",
        "no_default_map=true",
    ] {
        assert!(scene(&format!("[system.defaults.maps]\n{field}\n")).is_err());
    }
    assert!(scene("[system.bodies.earth.maps]\nno_default_map=true\n").is_err());
    assert!(
        scene("[system.bodies.moon.maps]\nday='assets/day # map.png'\nno_default_map=true\n")
            .is_err()
    );
    assert!(scene("[system.bodies.moon.lighting.rayleigh]\nscale=1\n").is_err()); // reserved pending joint atmosphere qualification
                                                                                  // A nested target is an alternative, not a second override layer.
    let nested = base.replace("[maps]\nsolid_rgb=[51,85,119]\n", "");
    let nested = format!("{nested}[system.bodies.earth]\ncolor_rgb=[51,85,119]\n[system.bodies.earth.maps]\nno_default_map=true\n[system.bodies.moon.maps]\nno_default_map=true\n");
    let nested = SceneDocument::from_toml(&nested, &doc_path)?;
    assert_eq!(
        pixels(nested.request()?.render()?),
        pixels(solid.request()?.render()?)
    );
    let checker = (0..64 * 32)
        .flat_map(|i| {
            if (i + i / 64) % 2 == 0 {
                [255, 10, 20]
            } else {
                [20, 220, 255]
            }
        })
        .collect();
    png_codec::write_rgb8(
        fs::File::create(root.join("checker.png"))?,
        &RgbImage::from_rgb_bytes(64, 32, checker).unwrap(),
    )?;
    let nested = base.replace("[maps]\nsolid_rgb=[51,85,119]\n", "");
    let nested = format!("{nested}[system.bodies.earth]\ncolor_rgb=[51,85,119]\n[system.bodies.earth.maps]\nno_default_map=true\n[system.bodies.moon.maps]\nday='checker.png'\n");
    let render_quality = |quality: &str| -> io::Result<Vec<u8>> {
        Ok(pixels(
            SceneDocument::from_toml(&format!("{nested}{quality}"), &doc_path)?
                .request()?
                .render()?,
        ))
    };
    let default = render_quality("")?;
    assert_eq!(default, render_quality("[maps]\nquality='legacy'\n")?);
    assert_ne!(default, render_quality("[maps]\nquality='linear'\n")?);
    assert!(render_quality("[maps]\nquality='linear'\nsolid_rgb=[1,2,3]\n").is_err());
    Ok(())
}

#[path = "support/rayleigh.rs"]
mod rayleigh_fixture;

#[test]
fn authored_rayleigh_preflights_every_phase_and_preserves_compatibility() -> io::Result<()> {
    let dir = Scratch::new()?;
    rayleigh_fixture::fixture(&dir.0)?;
    let base = format!("schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='globe'\nlatitude_deg=13\nlongitude_deg=25\n[clock]\nutc='{DATE}'\n[maps]\nsolid_rgb=[40,50,60]\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n");
    let air = "\n[lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=1.2\nlimb_scale=1.5\nemission_weight=0.3\n";
    for (name, scene) in [
        ("control.toml", base.clone()),
        ("air.toml", format!("{base}{air}")),
        (
            "zero.toml",
            format!("{base}{}", air.replace("scale=1.2", "scale=0.0")),
        ),
    ] {
        fs::write(dir.0.join(name), scene)?;
        assert_success(&cli(&dir, &["--validate", "--scene", name])?);
    }
    let render = |name| -> io::Result<Vec<u8>> {
        let p = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&p);
        Ok(rgb(&p.stdout))
    };
    let control = render("control.toml")?;
    assert_eq!(control, render("zero.toml")?);
    let active = render("air.toml")?;
    assert_ne!(control, active);
    let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", "air.toml"])?;
    assert_success(&pipe);
    assert_eq!(active, rgb(&pipe.stdout));
    assert_success(&cli(&dir, &["--scene", "air.toml", "--output", "air.png"])?);
    assert_eq!(active, rgb(&fs::read(dir.0.join("air.png"))?));
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(dir.0.join("legacy.conf"), "[earth]\nmap=none\ncolor=0x28323C\nrayleigh_file=earth.recipe\nrayleigh_scale=1.2\nrayleigh_limb_scale=1.5\nrayleigh_emission_weight=0.3\n")?;
        let p = cli(
            &dir,
            &[
                "--frame-pipe",
                "128x96",
                "-config",
                "legacy.conf",
                "-target",
                "earth",
                "-latitude",
                "13",
                "-longitude",
                "25",
                "-date",
                "20261204.030200",
                "-starfreq",
                "0",
            ],
        )?;
        assert_success(&p);
        assert_eq!(active, rgb(&p.stdout));
    }
    fs::write(
        dir.0.join("alpha.toml"),
        format!("{base}transparent=true\n{air}"),
    )?;
    let alpha = cli(&dir, &["--scene", "alpha.toml", "--output", "-"])?;
    assert_success(&alpha);
    let alpha_pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", "alpha.toml"])?;
    assert_success(&alpha_pipe);
    let decoded = |p: Vec<u8>| {
        png_codec::read_rgba8(Cursor::new(p), 512 * 1024).map(|p| p.rgba_bytes().to_vec())
    };
    let alpha = decoded(alpha.stdout)?;
    // The display pipe deliberately emits an opaque frame; alpha belongs to exports.
    assert_eq!(active, rgb(&alpha_pipe.stdout));
    assert_success(&cli(
        &dir,
        &["--scene", "alpha.toml", "--output", "alpha.png"],
    )?);
    assert_eq!(alpha, decoded(fs::read(dir.0.join("alpha.png"))?)?);
    assert!(alpha.iter().skip(3).step_by(4).any(|a| *a > 0 && *a < 255));

    // Warm worker uses the same authored tables; two independent requests.
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "air.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    worker.stdin.take().unwrap().write_all(b"FF")?;
    let result = worker.wait_with_output()?;
    assert_success(&result);
    let mut frames = &result.stdout[16..];
    for _ in 0..2 {
        let size = u32::from_be_bytes(frames[..4].try_into().unwrap()) as usize;
        assert_eq!(active, rgb(&frames[4..4 + size]));
        frames = &frames[4 + size..];
    }
    assert!(frames.is_empty());

    let phase = dir.0.join("scattering/disk091.bin");
    let good = fs::read(&phase)?;
    let reject = || -> io::Result<()> {
        for args in [
            &["--validate", "--scene", "air.toml"][..],
            &["--scene", "air.toml", "--output", "-"][..],
        ] {
            let result = cli(&dir, args)?;
            assert!(!result.status.success());
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("Rayleigh")
                    || String::from_utf8_lossy(&result.stdout).contains("Rayleigh")
            );
        }
        Ok(())
    };
    fs::remove_file(&phase)?;
    reject()?;
    fs::write(&phase, rayleigh_fixture::binary_phase(f64::NAN))?;
    reject()?;
    fs::write(&phase, [&good[..], b"x"].concat())?;
    reject()?;
    fs::write(&phase, &good)?;
    #[cfg(unix)]
    {
        fs::remove_file(&phase)?;
        fs::write(dir.0.join("phase-copy.bin"), &good)?;
        std::os::unix::fs::symlink("../phase-copy.bin", &phase)?;
        assert_success(&cli(&dir, &["--validate", "--scene", "air.toml"])?);
        assert_eq!(active, render("air.toml")?);
        fs::remove_file(&phase)?;
        std::os::unix::fs::symlink("missing.bin", &phase)?;
        reject()?;
        fs::remove_file(&phase)?;
        std::os::unix::fs::symlink("disk091.bin", &phase)?;
        reject()?;
        fs::remove_file(&phase)?;
        let outside = Scratch::new()?;
        fs::write(outside.0.join("phase.bin"), &good)?;
        std::os::unix::fs::symlink(outside.0.join("phase.bin"), &phase)?;
        reject()?;
        fs::remove_file(&phase)?;
        fs::write(&phase, &good)?;
    }
    for bad in [
        format!("{}{air}", base.replace("globe", "orthographic")),
        format!("{}{air}", base.replace("earth", "jupiter")),
        format!("{base}{}", air.replace("scale=1.2", "scale=-1")),
        format!(
            "{base}{}",
            air.replace("scattering/earth.recipe", "../earth.recipe")
        ),
    ] {
        fs::write(dir.0.join("bad.toml"), bad)?;
        assert!(!cli(&dir, &["--validate", "--scene", "bad.toml"])?
            .status
            .success());
    }
    Ok(())
}

#[test]
fn authored_rayleigh_png_snapshot_is_immutable_and_dimension_checked() -> io::Result<()> {
    let dir = Scratch::new()?;
    rayleigh_fixture::fixture(&dir.0)?;
    let folder = dir.0.join("scattering");
    let recipe = folder.join("earth.recipe");
    fs::write(
        &recipe,
        fs::read_to_string(&recipe)?.replace(".bin", ".png"),
    )?;
    let image = RgbaImage::from_rgba(3, 9, [100, 30, 50, 45].repeat(27)).unwrap();
    let mut png = Vec::new();
    png_codec::write_rgba8(&mut png, &image)?;
    for (family, end) in [("disk", 91), ("limb", 180)] {
        for phase in 0..=end {
            fs::write(folder.join(format!("{family}{phase:03}.png")), &png)?;
        }
    }
    let scene = format!("schema_version=1\n[target]\nbody='earth'\n[clock]\nutc='{DATE}'\n[maps]\nsolid_rgb=[40,50,60]\n[output]\nwidth=128\nheight=96\n[lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=1\n");
    let path = dir.0.join("air.toml");
    fs::write(&path, scene)?;
    let doc = SceneDocument::load(&path)?;
    let pixels = |frame: SceneFrame| match frame {
        SceneFrame::Rgb(img) => img.rgb_bytes().to_vec(),
        SceneFrame::Rgba(img) => img.rgba_bytes().to_vec(),
    };
    let original = pixels(doc.request()?.render()?);
    let broken = folder.join("limb180.png");
    let mut wrong = Vec::new();
    png_codec::write_rgba8(
        &mut wrong,
        &RgbaImage::from_rgba(1, 1, vec![0, 0, 0, 255]).unwrap(),
    )?;
    fs::write(&broken, wrong)?;
    assert_eq!(original, pixels(doc.request()?.render()?));
    assert!(SceneDocument::load(&path).is_err());
    fs::write(&broken, &png)?;
    fs::write(folder.join("limb181.png"), &png)?;
    assert!(SceneDocument::load(&path).is_ok());
    Ok(())
}

#[test]
fn authored_companion_atmosphere_halo_and_inheritance_are_visible() -> io::Result<()> {
    let dir = Scratch::new()?;
    rayleigh_fixture::fixture(&dir.0)?;
    let recipe = dir.0.join("scattering/earth.recipe");
    fs::write(
        &recipe,
        fs::read_to_string(&recipe)?.replace("0 1000 2000", "0 10000 20000"),
    )?;
    let base = format!("schema_version=1\n[target]\nbody='jupiter'\n[camera]\nprojection='globe'\nobserver_body='earth'\nfield_of_view_deg=0.1\n[clock]\nutc='{DATE}'\n[maps]\nsolid_rgb=[51,85,119]\n[layers]\nstar_frequency=0\n[output]\nwidth=960\nheight=540\n[system.bodies.io]\ncolor_rgb=[170,170,153]\nmagnify=2\n[system.bodies.io.maps]\nno_default_map=true\n");
    let air = "\n[system.bodies.io.lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=1.2\nlimb_scale=1.5\nemission_weight=0.3\n";
    for (name, text) in [
        ("air.toml", format!("{base}{air}")),
        ("off.toml", base.clone()),
        ("zero.toml", format!("{base}{}", air.replace("scale=1.2","scale=0"))),
        ("alpha.toml", format!("{}{air}", base.replace("[output]","[output]\ntransparent=true"))),
        ("alpha-off.toml", base.replace("[output]","[output]\ntransparent=true")),
        ("inherited.toml", format!("{base}\n[system.defaults.lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=1.2\nlimb_scale=1.5\nemission_weight=0.3\n[lighting.rayleigh]\nscale=0\n[system.bodies.saturn.lighting.rayleigh]\nscale=0\n")),
    ] {
        fs::write(dir.0.join(name), text)?;
        assert_success(&cli(&dir, &["--validate", "--scene", name])?);
    }
    let render = |name| -> io::Result<Vec<u8>> {
        let p = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&p);
        let img = png_codec::read_rgb8(Cursor::new(p.stdout), 4 * 1024 * 1024)?;
        assert_eq!(img.dimensions(), (960, 540));
        Ok(img.rgb_bytes().to_vec())
    };
    let air = render("air.toml")?;
    let off = render("off.toml")?;
    assert_eq!(off, render("zero.toml")?);
    let count = (0..air.len())
        .step_by(3)
        .filter(|i| off[*i..*i + 3] == [0, 0, 0] && air[*i..*i + 3] != off[*i..*i + 3])
        .count();
    assert!(
        count > 100,
        "expected visible halo outside the companion disk, got {count}"
    );
    let inherited = render("inherited.toml")?;
    assert_ne!(inherited, off);
    let alpha = |name| -> io::Result<Vec<u8>> {
        let p = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&p);
        Ok(
            png_codec::read_rgba8(Cursor::new(p.stdout), 4 * 1024 * 1024)?
                .rgba_bytes()
                .to_vec(),
        )
    };
    let alpha_air = alpha("alpha.toml")?;
    let alpha_off = alpha("alpha-off.toml")?;
    assert!(
        alpha_air
            .iter()
            .skip(3)
            .step_by(4)
            .zip(alpha_off.iter().skip(3).step_by(4))
            .filter(|(a, b)| **a > 0 && **a < 255 && **b == 0)
            .count()
            > 100
    );
    // An effective inherited positive scale on a flattened body must fail,
    // rather than being silently ignored.
    let bad = fs::read_to_string(dir.0.join("inherited.toml"))?
        .replace("[system.bodies.saturn.lighting.rayleigh]\nscale=0\n", "");
    fs::write(dir.0.join("bad.toml"), bad)?;
    let result = cli(&dir, &["--validate", "--scene", "bad.toml"])?;
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("flattened")
            || String::from_utf8_lossy(&result.stderr).contains("flattened")
    );
    Ok(())
}

#[test]
fn authored_norad_camera_observer_and_aim_match_compatibility_and_workers() -> io::Result<()> {
    use std::io::Read;
    let dir = Scratch::new()?;
    let pixels = (0..64 * 32)
        .flat_map(|i| [((i % 64) * 3) as u8, ((i / 64) * 7) as u8, (i % 255) as u8])
        .collect();
    let day = RgbImage::from_rgb_bytes(64, 32, pixels).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("day.png"))?, &day)?;
    let catalog = concat!(
        "ISS (ZARYA)\n",
        "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
        "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n",
    );
    fs::write(dir.0.join("iss.tle"), catalog)?;
    fs::write(dir.0.join("malformed.tle"), "1 broken\n")?;
    fs::write(dir.0.join("duplicate.tle"), format!("{catalog}{catalog}"))?;
    fs::write(
        dir.0.join("iss.omm.csv"),
        concat!(
        "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,",
        "RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n",
        "Test object,25544,2004-01-05T12:28:00Z,15.66405366,0.0006431,",
        "51.6297,78.4979,344.6528,119.5204,0,0,0\n",
        "Second object,12345,2004-01-05T12:28:00Z,15.66405366,0.0006431,",
        "51.6297,78.4979,344.6528,219.5204,0,0,0\n",
    ),
    )?;
    let base = "schema_version = 1\n[target]\nbody = \"earth\"\n[camera]\nprojection = \"globe\"\n";
    let tail = "\n[clock]\nutc = \"2004-01-05T12:28:00Z\"\n[maps]\nday = \"day.png\"\n[layers]\nstar_frequency = 0\n[output]\nwidth = 128\nheight = 96\n";
    let normal = "norad_catalog = \"iss.tle\"\n";
    let write = |name: &str, body: &str, camera: &str| {
        fs::write(dir.0.join(name), format!("{body}{camera}{tail}"))
    };
    let render = |name: &str| -> io::Result<Vec<u8>> {
        let checked = cli(&dir, &["--validate", "--scene", name])?;
        assert!(
            checked.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&checked.stdout)
        );
        let result = cli(&dir, &["--scene", name, "--output", "-"])?;
        assert_success(&result);
        Ok(rgb(&result.stdout))
    };
    write("default.toml", base, "")?;
    let default = render("default.toml")?;
    for (name, control) in [
        ("observer", "observer_norad_id = 25544\n"),
        (
            "aim",
            "aim_norad_id = 25544\nobserver_body = \"moon\"\nfield_of_view_deg = 1.0\n",
        ),
    ] {
        let scene = format!("{name}.toml");
        write(&scene, base, &format!("{normal}{control}"))?;
        let expected = render(&scene)?;
        assert!(expected != default, "{name} camera had no visible effect");
        let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", &scene])?;
        assert_success(&pipe);
        assert!(expected == rgb(&pipe.stdout), "{name} pipe differed");
        assert_success(&cli(&dir, &["--scene", &scene, "--output", "frame.png"])?);
        assert!(
            expected == rgb(&fs::read(dir.0.join("frame.png"))?),
            "{name} file differed"
        );
        let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(["--frame-worker", "128x96", "--scene", &scene])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        worker.stdin.take().unwrap().write_all(b"FF")?;
        let result = worker.wait_with_output()?;
        assert_success(&result);
        assert_eq!(&result.stdout[..16], b"XPW1\x01\0\0\0\0\0\0\x80\0\0\0\x60");
        let mut rest = &result.stdout[16..];
        for _ in 0..2 {
            let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            assert!(
                expected == rgb(&rest[4..4 + size]),
                "{name} worker differed"
            );
            rest = &rest[4 + size..];
        }
        assert!(rest.is_empty());
        #[cfg(not(feature = "toml-runtime"))]
        {
            fs::write(dir.0.join("iss"), "# intentionally no visible markers\n")?;
            fs::write(
                dir.0.join("legacy.conf"),
                "[earth]\nmap=day.png\nsatellite_file=iss\n",
            )?;
            let mut args = vec![
                "--frame-pipe",
                "128x96",
                "-config",
                "legacy.conf",
                "-date",
                "20040105.122800",
                "-starfreq",
                "0",
            ];
            if name == "observer" {
                args.extend(["-target", "earth", "-origin", "norad25544"]);
            } else {
                args.extend(["-target", "norad25544", "-origin", "moon", "-fov", "1"]);
            }
            let compatibility = cli(&dir, &args)?;
            assert_success(&compatibility);
            assert!(
                expected == rgb(&compatibility.stdout),
                "{name} compatibility differed"
            );
        }
    }
    write(
        "moon.toml",
        &base.replace("earth", "moon"),
        &format!("{normal}observer_norad_id = 25544\nfield_of_view_deg = 1.0\n"),
    )?;
    let moon = render("moon.toml")?;
    #[cfg(not(feature = "toml-runtime"))]
    {
        fs::write(
            dir.0.join("legacy-moon.conf"),
            "[earth]\nmap=none\nsatellite_file=iss\n[moon]\nmap=day.png\n",
        )?;
        let compatibility = cli(
            &dir,
            &[
                "--frame-pipe",
                "128x96",
                "-config",
                "legacy-moon.conf",
                "-date",
                "20040105.122800",
                "-starfreq",
                "0",
                "-target",
                "moon",
                "-origin",
                "norad25544",
                "-fov",
                "1",
            ],
        )?;
        assert_success(&compatibility);
        assert!(
            moon == rgb(&compatibility.stdout),
            "moon camera compatibility differed"
        );
    }
    assert!(moon.iter().any(|&v| v != 0));
    for (name, geometric) in [("moon", moon.clone()), ("aim", render("aim.toml")?)] {
        let source = fs::read_to_string(dir.0.join(format!("{name}.toml")))?;
        let file = format!("apparent-{name}.toml");
        fs::write(
            dir.0.join(&file),
            source.replace("[camera]", "[camera]\nlight_time=true"),
        )?;
        let apparent = render(&file)?;
        assert_ne!(apparent, geometric, "apparent {name} must move visibly");
        let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", &file])?;
        assert_success(&pipe);
        assert_eq!(apparent, rgb(&pipe.stdout));
        let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(["--frame-worker", "128x96", "--scene", &file])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        worker.stdin.take().unwrap().write_all(b"FF")?;
        let result = worker.wait_with_output()?;
        assert_success(&result);
        let mut rest = &result.stdout[16..];
        for _ in 0..2 {
            let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            assert_eq!(apparent, rgb(&rest[4..4 + size]));
            rest = &rest[4 + size..];
        }
        assert!(rest.is_empty());
        let folder = format!("apparent-{name}-timeline");
        let timeline = cli(
            &dir,
            &[
                "--timeline",
                "2004-01-05T12:28:00Z",
                "2004-01-05T12:58:00Z",
                "900",
                "--output-dir",
                &folder,
                "--warm",
                "--",
                "--scene",
                &file,
            ],
        )?;
        assert_success(&timeline);
        assert_eq!(
            apparent,
            rgb(&fs::read(dir.0.join(&folder).join("frame-00001.png"))?)
        );
        let later = "later-apparent.toml";
        fs::write(
            dir.0.join(later),
            fs::read_to_string(dir.0.join(&file))?
                .replace("2004-01-05T12:28:00Z", "2004-01-05T12:43:00Z"),
        )?;
        assert_eq!(
            render(later)?,
            rgb(&fs::read(dir.0.join(&folder).join("frame-00002.png"))?)
        );
    }
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            "2004-01-05T12:28:00Z",
            "2004-01-05T12:58:00Z",
            "900",
            "--output-dir",
            "good-timeline",
            "--warm",
            "--",
            "--scene",
            "observer.toml",
        ],
    )?;
    assert_success(&timeline);
    let first = rgb(&fs::read(dir.0.join("good-timeline/frame-00001.png"))?);
    let second = rgb(&fs::read(dir.0.join("good-timeline/frame-00002.png"))?);
    assert_eq!(first, render("observer.toml")?);
    assert_ne!(first, second, "NORAD observer must move across epochs");
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "128x96", "--scene", "observer.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut size = [0; 4];
        output.read_exact(&mut size)?;
        let mut data = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut data)?;
        Ok(data)
    };
    assert_eq!(first, rgb(&frame()?));
    fs::write(dir.0.join("iss.tle"), "1 malformed\n")?;
    assert!(frame()?.is_empty());
    let rejected = cli(&dir, &["--validate", "--scene", "observer.toml"])?;
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("camera.norad_catalog"));
    fs::write(dir.0.join("iss.tle"), catalog)?;
    assert_eq!(first, rgb(&frame()?));
    drop(input);
    assert!(worker.wait()?.success());

    write(
        "omm.toml",
        base,
        "observer_norad_id = 25544\nnorad_catalog = \"iss.omm.csv\"\n",
    )?;
    assert!(render("omm.toml")? != default);
    write(
        "two.toml",
        base,
        "observer_norad_id = 25544\naim_norad_id = 12345\nnorad_catalog = \"iss.omm.csv\"\n",
    )?;
    render("two.toml")?;
    for projection in ["rectangular", "orthographic", "mercator", "bonne"] {
        let scene = format!("numeric-{projection}.toml");
        write(
            &scene,
            &base.replace("globe", projection),
            &format!("{normal}observer_norad_id=25544\n"),
        )?;
        let actual = render(&scene)?;
        assert!(actual.iter().any(|&v| v != 0));
        let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", &scene])?;
        assert_success(&pipe);
        assert_eq!(actual, rgb(&pipe.stdout));
    }
    for (name, camera) in [
        ("path-reference",format!("{normal}observer_body='moon'\npath_relative_norad_id=25544\nnorth='path'\n")),
        ("path-observer",format!("{normal}observer_norad_id=25544\npath_relative_to='earth'\nnorth='path'\n")),
        ("path-aim",format!("{normal}observer_norad_id=25544\npath_relative_to='earth'\naim_along_path=true\nfield_of_view_deg=120\n")),
    ] {
        let scene=format!("{name}.toml");
        for light in [false,true] {
            write(&scene,base,&format!("{camera}light_time={light}\n"))?;
            let actual=render(&scene)?;
            let pipe=cli(&dir,&["--frame-pipe","scene","--scene",&scene])?;
            assert_success(&pipe);
            assert_eq!(actual,rgb(&pipe.stdout));
            let deps=cli(&dir,&["--scene-dependencies-v1","--scene",&scene,"--project-root","."])?;
            assert_success(&deps);
            assert!(String::from_utf8_lossy(&deps.stdout).contains("camera.norad_catalog"));
        }
    }
    write(
        "path-missing.toml",
        base,
        &format!("{normal}observer_body='moon'\npath_relative_norad_id=12345\nnorth='path'\n"),
    )?;
    let bad = cli(&dir, &["--validate", "--scene", "path-missing.toml"])?;
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stdout).contains("camera.path_relative_norad_id"));
    for (bad_base, control, expected) in [
        (base.to_owned(), "observer_norad_id=0\nnorad_catalog='iss.tle'\n", "positive decimal catalog IDs"),
        (base.to_owned(), "observer_norad_id=1000000000\nnorad_catalog='iss.tle'\n", "positive decimal catalog IDs"),
        (base.to_owned(), "observer_norad_id=25544\n", "norad_catalog is required exactly"),
        (base.to_owned(), normal, "norad_catalog is required exactly"),
        (base.to_owned(), "observer_norad_id=25544\nobserver_naif_id=-32\nnorad_catalog='iss.tle'\n", "choose either camera.observer_naif_id or camera.observer_norad_id"),
        (base.to_owned(), "aim_norad_id=25544\naim_naif_id=-32\nobserver_body='moon'\nfield_of_view_deg=1\nnorad_catalog='iss.tle'\n", "choose either camera.aim_naif_id or camera.aim_norad_id"),
        (base.to_owned(), "observer_norad_id=12345\nnorad_catalog='iss.tle'\n", "orbital record for NORAD 12345"),
        (base.to_owned(), "observer_norad_id=25544\nnorad_catalog='missing.tle'\n", "missing.tle"),
        (base.to_owned(), "observer_norad_id=25544\nnorad_catalog='malformed.tle'\n", "camera.norad_catalog line"),
        (base.to_owned(), "observer_norad_id=25544\nnorad_catalog='duplicate.tle'\n", "unique IDs"),
        (base.to_owned(), "observer_norad_id=25544\nnorad_catalog='../iss.tle'\n", "camera.norad_catalog"),
        (base.to_owned(), "observer_norad_id=25544\nnorad_catalog='iss.tle'\nlatitude_deg=13\n", "NORAD camera excludes"),
        (base.to_owned(), "observer_norad_id=25544\nnorad_catalog='iss.tle'\nobserver_body='moon'\n", "choose either camera.observer_norad_id or camera.observer_body"),
        (base.to_owned(), "observer_norad_id=25544\naim_norad_id=25544\nnorad_catalog='iss.tle'\nfield_of_view_deg=1\n", "observer and aim must differ"),
        // Change just the radius of an otherwise valid indirect aim.
        (base.to_owned(), "aim_norad_id=25544\nobserver_body='moon'\nnorad_catalog='iss.tle'\nradius_percent=30\n", "instead of radius_percent"),
        (base.replace("globe","rectangular"), "observer_body='moon'\naim_norad_id=25544\nnorad_catalog='iss.tle'\n", "aim_norad_id requires globe projection"),
        // A good indirect aim on Earth has the same observer, FOV and catalog;
        // changing only the anchor makes the authored camera invalid.
        (base.replace("earth","moon"), "aim_norad_id=25544\nobserver_body='earth'\nnorad_catalog='iss.tle'\nfield_of_view_deg=1\n", "requires the Earth/default anchor"),
        (base.to_owned(), "aim_norad_id=25544\nnorad_catalog='iss.tle'\nfield_of_view_deg=1\n", "explicit observer"),
    ] {
        write("bad.toml", &bad_base, control)?;
        let checked = cli(&dir, &["--validate", "--scene", "bad.toml"])?;
        assert!(!checked.status.success(), "{control}");
        let validation = format!("{} {}", String::from_utf8_lossy(&checked.stdout), String::from_utf8_lossy(&checked.stderr));
        assert!(validation.to_ascii_lowercase().contains(&expected.to_ascii_lowercase()), "{control}: {validation}");
        let result = cli(&dir, &["--scene", "bad.toml", "--output", "-"])?;
        assert!(!result.status.success(), "{control}");
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).to_ascii_lowercase().contains(&expected.to_ascii_lowercase()), "{control}: {result:?}");
    }
    Ok(())
}

#[test]
fn named_lighttime_changes_marker_direction_and_matches_warm_transport() -> io::Result<()> {
    use std::{collections::BTreeSet, io::Read};
    let dir = Scratch::new()?;
    let marker = dir.0.join("pins");
    let scene = dir.0.join("scene.toml");
    let source = "schema_version=1\n[camera]\nprojection='rectangular'\nobserver_body='neptune'\n[clock]\nutc='2026-12-04T03:02:00Z'\nseed=1\n[maps]\nsolid_rgb=[40,50,60]\n[layers]\nstar_frequency=0\nmarkers=['pins']\n[output]\nwidth=720\nheight=360\n";
    let decode = |bytes: &[u8]| {
        let img = png_codec::read_rgb8(Cursor::new(bytes), 720 * 360 * 4).unwrap();
        assert_eq!(img.dimensions(), (720, 360));
        img.rgb_bytes().to_vec()
    };
    let render = || -> io::Result<Vec<u8>> {
        assert_success(&cli(&dir, &["--validate", "--scene", "scene.toml"])?);
        let result = cli(&dir, &["--scene", "scene.toml", "--output", "-"])?;
        assert_success(&result);
        Ok(decode(&result.stdout))
    };
    let mut deltas = Vec::new();
    let mut named = Vec::new();
    for retarded in [false, true] {
        fs::write(
            &scene,
            if retarded {
                source.replace(
                    "observer_body='neptune'",
                    "observer_body='neptune'\nlight_time=true",
                )
            } else {
                source.to_owned()
            },
        )?;
        fs::write(&marker, "")?;
        let bare = render()?;
        fs::write(&marker, "position=moon color=0xFF00FF symbolsize=5\n")?;
        named = render()?;
        let delta: BTreeSet<_> = bare
            .as_chunks::<3>()
            .0
            .iter()
            .zip(named.as_chunks::<3>().0)
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(i))
            .collect();
        assert!(!delta.is_empty());
        deltas.push(delta);
    }
    assert_ne!(deltas[0], deltas[1], "retarded direction must visibly move the named marker, not only change surface illumination");
    let pipe = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
    assert_success(&pipe);
    assert_eq!(named, decode(&pipe.stdout));
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args(["--frame-worker", "720x360", "--scene", "scene.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    input.write_all(b"F")?;
    let mut length = [0; 4];
    output.read_exact(&mut length)?;
    let mut bytes = vec![0; u32::from_be_bytes(length) as usize];
    output.read_exact(&mut bytes)?;
    assert_eq!(named, decode(&bytes));
    drop(input);
    assert!(worker.wait()?.success());
    let timeline = cli(
        &dir,
        &[
            "--timeline",
            "2026-12-04T03:02:00Z",
            "2026-12-04T04:02:00Z",
            "3600",
            "--output-dir",
            "retarded-timeline",
            "--warm",
            "--",
            "--scene",
            "scene.toml",
        ],
    )?;
    assert_success(&timeline);
    assert_eq!(
        named,
        decode(&fs::read(dir.0.join("retarded-timeline/frame-00001.png"))?)
    );
    let updated =
        fs::read_to_string(&scene)?.replace("2026-12-04T03:02:00Z", "2026-12-04T04:02:00Z");
    fs::write(&scene, updated)?;
    let after = render()?;
    assert_ne!(after, named);
    assert_eq!(
        after,
        decode(&fs::read(dir.0.join("retarded-timeline/frame-00002.png"))?)
    );
    Ok(())
}

#[test]
fn authored_body_grids_validate_hidden_settings_and_preserve_target_shorthand() -> io::Result<()> {
    let bundle = Scratch::new()?;
    let source = r#"schema_version=1
[target]
body='earth'
[camera]
projection='orthographic'
[clock]
utc='2026-12-04T03:02:00Z'
[maps]
solid_rgb=[50,70,90]
[output]
width=128
height=96
"#;
    let path = bundle.0.join("scene.toml");
    let frame = |setting: &str| -> io::Result<Vec<u8>> {
        fs::write(&path, format!("{source}{setting}"))?;
        assert_success(&cli(&bundle, &["--validate", "--scene", "scene.toml"])?);
        let output = cli(&bundle, &["--scene", "scene.toml", "--output", "-"])?;
        assert_success(&output);
        Ok(output.stdout)
    };
    let bare = frame("")?;
    let shorthand = frame("[layers.grid]\nmajor=3\nminor=5\ncolor=[4,120,250]\n")?;
    assert_ne!(bare, shorthand);
    let inherited =
        "[system.defaults.layers.grid]\nenabled=true\nmajor=3\nminor=5\ncolor=[4,120,250]\n";
    assert_eq!(frame(inherited)?, shorthand);
    assert_eq!(frame("[system.bodies.earth.layers.grid]\nenabled=true\nmajor=3\nminor=5\ncolor=[4,120,250]\n")?,shorthand);
    assert_eq!(
        frame(&format!(
            "{inherited}[system.bodies.earth.layers.grid]\nenabled=false\n"
        ))?,
        bare
    );
    assert_eq!(
        frame(
            "[system.bodies.moon.layers.grid]\nenabled=true\nmajor=3\nminor=5\ncolor=[4,120,250]\n"
        )?,
        bare
    );
    for (setting, hint) in [
        ("[system.bodies.moon.layers.grid]\nmajor=91\n", "system.bodies.moon.layers.grid.major"),
        ("[system.defaults.layers.grid]\nmajor=90\nminor=-1\n", "minor"),
        ("[layers.grid]\nmajor=3\nminor=5\ncolor=[4,120,250]\n[system.bodies.earth.layers.grid]\nenabled=false\n", "not both"),
    ] {
        fs::write(&path, format!("{source}{setting}"))?;
        let out=cli(&bundle,&["--validate","--scene","scene.toml"])?;
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&[out.stdout,out.stderr].concat()).contains(hint),"{hint}");
    }
    Ok(())
}

#[test]
fn scoped_satellites_validate_hidden_selectors_and_preserve_earth_shorthand() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::write(
        dir.0.join("iss.tle"),
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n"
        ),
    )?;
    let selector = dir.0.join("iss");
    fs::write(
        &selector,
        "25544 \"\" color=0xE196CE trail={ground,-10,0,5}\n",
    )?;
    let base = "schema_version=1\n[camera]\nbody='earth'\nprojection='rectangular'\n[clock]\nutc='2004-01-05T12:40:00Z'\n[maps]\nsolid_rgb=[0,0,48]\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n";
    let render = |text: &str| -> io::Result<_> {
        fs::write(dir.0.join("scene.toml"), text)?;
        cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])
    };
    let top = base.replace("star_frequency=0", "star_frequency=0\nsatellites=['iss']");
    let expected = render(&top)?;
    assert_success(&expected);
    for nested in ["[system.defaults.layers]", "[system.bodies.earth.layers]"] {
        let scoped = format!("{base}\n{nested}\nsatellites=['iss']\n");
        let actual = render(&scoped)?;
        assert_success(&actual);
        assert_eq!(rgb(&actual.stdout), rgb(&expected.stdout));
    }
    assert!(!render(&format!(
        "{top}\n[system.bodies.earth.layers]\nsatellites=['iss']\n"
    ))?
    .status
    .success());
    assert!(!render(&format!(
        "{base}\n[system.bodies.moon.layers]\nsatellites=['iss']\n"
    ))?
    .status
    .success());
    let companion = format!(
        "{}\n[system.bodies.earth.layers]\nsatellites=['iss']\n",
        base.replace("body='earth'", "body='moon'")
    );
    assert_success(&render(&companion)?);
    fs::write(&selector, "25544 \"\" thickness=invalid\n")?;
    assert!(!render(&companion)?.status.success());
    assert!(!cli(&dir, &["--validate", "--scene", "scene.toml"])?
        .status
        .success());
    fs::write(&selector, "25544 \"\" thickness=3\n")?;
    fs::remove_file(dir.0.join("iss.tle"))?;
    assert_success(&render(&companion)?);
    Ok(())
}

#[test]
fn companion_named_markers_use_actual_host_and_preflight_invisible_rows() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::create_dir(dir.0.join("images"))?;
    png_codec::write_rgb8(
        fs::File::create(dir.0.join("images/pin.png"))?,
        &xplanet_renderer::raster::RgbImage::from_rgb_bytes(5, 5, [128, 128, 128].repeat(25))
            .unwrap(),
    )?;
    let selector = dir.0.join("names");
    fs::write(&selector, "position=saturn image=pin.png\n")?;
    let base = "schema_version=1\n[target]\nbody='moon'\n[camera]\nprojection='globe'\nobserver_body='mars'\n[clock]\nutc='2004-01-05T12:40:00Z'\n[maps]\nsolid_rgb=[204,204,153]\n[layers]\nstar_frequency=0\n[output]\nwidth=128\nheight=96\n[system.defaults]\nmagnify=18\n";
    let scene = format!("{base}\n[system.bodies.earth.layers]\nmarkers=['names']\n");
    let run = |text: &str| -> io::Result<_> {
        fs::write(dir.0.join("scene.toml"), text)?;
        cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])
    };
    assert_success(&run(&scene)?);
    assert_success(&cli(&dir, &["--validate", "--scene", "scene.toml"])?);
    let lt = scene.replace("projection='globe'", "projection='globe'\nlight_time=true");
    assert_success(&run(&lt)?);
    assert_success(&cli(&dir, &["--validate", "--scene", "scene.toml"])?);
    fs::write(
        dir.0.join("observer.txt"),
        "20040105.110000 2 13 25\n20040105.140000 3 -20 80\n",
    )?;
    for mode in ["latest", "interpolated"] {
        let tracked = lt.replace(
            "observer_body='mars'",
            &format!(
                "observer_body='mars'\nobserver_track='observer.txt'\nobserver_track_mode='{mode}'"
            ),
        );
        assert_success(&run(&tracked)?);
        assert_success(&cli(&dir, &["--validate", "--scene", "scene.toml"])?);
        assert_success(&cli(
            &dir,
            &[
                "--scene-dependencies-v1",
                "--scene",
                "scene.toml",
                "--project-root",
                dir.0.to_str().unwrap(),
            ],
        )?);
    }
    let step = lt.replace(
        "observer_body='mars'",
        "observer_body='mars'\nobserver_track='observer.txt'\nobserver_track_mode='step'",
    );
    assert!(!run(&step)?.status.success());
    let opposite = lt.replace("observer_body='mars'", "observer_opposite_body='mars'");
    let result = run(&opposite)?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("companion named positions with camera.light_time"));
    fs::write(&selector, "position=earth image=pin.png\n")?;
    let result = run(&scene)?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("same host body"));
    fs::write(&selector, "25 45 position=earth image=pin.png\n")?;
    assert_success(&run(&scene)?);
    let primary = scene.replace("system.bodies.earth.layers", "system.bodies.moon.layers");
    fs::write(&selector, "position=saturn image=pin.png\n")?;
    assert_success(&run(&primary)?);
    assert_success(&run(&primary
        .replace("markers=['names']", "")
        .replace("[layers]", "[layers]\nmarkers=['names']"))?);
    Ok(())
}

#[test]
fn inherited_named_markers_refuse_undefined_same_host_and_ambiguous_other_host() -> io::Result<()> {
    let dir = Scratch::new()?;
    let scene = "schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='globe'\n[clock]\nutc='2026-12-04T03:02:00Z'\n[maps]\nsolid_rgb=[40,50,60]\n[output]\nwidth=128\nheight=96\n[system.defaults.layers]\nmarkers=['names']\n";
    fs::write(dir.0.join("scene.toml"), scene)?;
    for (row, message) in [
        (
            "position=sun color=0xff0000 symbolsize=5\n",
            "same host body",
        ),
        (
            "25 45 position=sun color=0xff0000 symbolsize=5\n",
            "omit explicit coordinates",
        ),
    ] {
        fs::write(dir.0.join("names"), row)?;
        let result = cli(&dir, &["--validate", "--scene", "scene.toml"])?;
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(message),
            "{result:?}"
        );
        let result = cli(&dir, &["--frame-pipe", "scene", "--scene", "scene.toml"])?;
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{result:?}"
        );
    }
    Ok(())
}

#[test]
fn body_layer_refusals_and_hidden_preflight() -> io::Result<()> {
    let bundle = Scratch::new()?;
    assets(&bundle)?;
    let wire = r#"schema_version=1
[target]
body="earth"
[camera]
projection="orthographic"
[clock]
utc="2026-12-04T03:02:00Z"
[maps]
solid_rgb=[80,100,130]
[output]
width=128
height=96
[system.bodies.moon.layers]
markers=["assets/pins"]
arcs=["assets/arc"]
"#;
    let path = bundle.0.join("scene.toml");
    fs::write(&path, wire)?;
    fs::write(bundle.0.join("assets/arc"), "0 0 0 20 color=0xff0000\n")?;
    assert_success(&cli(&bundle, &["--validate", "--scene", "scene.toml"])?);
    assert_success(&cli(&bundle, &["--scene", "scene.toml", "--output", "-"])?);
    fs::write(bundle.0.join("assets/arc"), "# first\ninvalid row\n")?;
    for args in [
        ["--validate", "--scene", "scene.toml"].as_slice(),
        ["--scene", "scene.toml", "--output", "-"].as_slice(),
    ] {
        let out = cli(&bundle, args)?;
        assert!(!out.status.success());
        let diagnostic = format!(
            "{} {}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            diagnostic.contains("arc:2:") || diagnostic.contains("\"line\":2"),
            "{diagnostic}"
        );
    }
    fs::write(bundle.0.join("assets/arc"), "0 0 0 20 color=0xff0000\n")?;
    fs::write(
        bundle.0.join("assets/pins"),
        "# hidden companion\nposition=sun color=0xff0000\n",
    )?;
    for args in [
        vec!["--validate", "--scene", "scene.toml"],
        vec!["--scene", "scene.toml", "--output", "-"],
        vec![
            "--scene-dependencies-v1",
            "--scene",
            "scene.toml",
            "--project-root",
            bundle.0.to_str().unwrap(),
        ],
    ] {
        let out = cli(&bundle, &args)?;
        assert!(!out.status.success());
        let diagnostic = format!(
            "{} {}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            diagnostic.contains("companion ground layers"),
            "{diagnostic}"
        );
    }
    fs::write(
        bundle.0.join("assets/pins"),
        "0 0 color=0xff0000 symbolsize=4\n",
    )?;
    assert_success(&cli(&bundle, &["--scene", "scene.toml", "--output", "-"])?);
    for bad in [
        wire.replace("assets/pins", "../pins"),
        wire.replace("arcs=[\"assets/arc\"]", "satellites=[\"assets/sat\"]"),
        wire.replace("system.bodies.moon", "system.bodies.earth")
            + "\n[layers]\nmarkers=['assets/pins']\n",
    ] {
        fs::write(&path, bad)?;
        let out = cli(&bundle, &["--scene", "scene.toml", "--output", "-"])?;
        assert!(!out.status.success());
    }
    Ok(())
}

#[test]
fn body_annotation_style_rejects_bad_ranges_hidden_fonts_and_unsupported_fields() -> io::Result<()>
{
    let bundle = Scratch::new()?;
    assets(&bundle)?;
    let wire = r#"schema_version=1
[target]
body="earth"
[camera]
projection="orthographic"
[clock]
utc="2026-12-04T03:02:00Z"
[maps]
solid_rgb=[80,100,130]
[output]
width=128
height=96
[system.defaults.annotation]
body_label_max_radius_px=0
[system.bodies.moon.annotation]
marker_color_rgb=[1,2,3]
marker_font_size=12
arc_color_rgb=[4,5,6]
arc_thickness=3
min_radius_for_markers_px=0
"#;
    let path = bundle.0.join("scene.toml");
    fs::write(&path, wire)?;
    assert_success(&cli(&bundle, &["--validate", "--scene", "scene.toml"])?);
    assert_success(&cli(&bundle, &["--scene", "scene.toml", "--output", "-"])?);
    fs::write(bundle.0.join("assets/broken.ttf"), b"not a font")?;
    for (bad, needle) in [
        (
            wire.replace("marker_font_size=12", "marker_font_size=0"),
            "marker_font_size",
        ),
        (
            wire.replace("arc_thickness=3", "arc_thickness=129"),
            "arc_thickness",
        ),
        (
            wire.replace(
                "min_radius_for_markers_px=0",
                "min_radius_for_markers_px=-1",
            ),
            "min_radius_for_markers_px",
        ),
        (
            wire.replace(
                "body_label_max_radius_px=0",
                "body_label_max_radius_px=100001",
            ),
            "body_label_max_radius_px",
        ),
        (
            wire.to_owned() + "marker_font='assets/missing.ttf'\n",
            "marker_font",
        ),
        (
            wire.to_owned() + "marker_font='assets/broken.ttf'\n",
            "marker_font",
        ),
        (
            wire.to_owned() + "marker_font='../outside.ttf'\n",
            "marker_font",
        ),
        (wire.to_owned() + "grid=true\n", "grid"),
    ] {
        fs::write(&path, bad)?;
        for args in [
            ["--validate", "--scene", "scene.toml"].as_slice(),
            ["--scene", "scene.toml", "--output", "-"].as_slice(),
        ] {
            let out = cli(&bundle, args)?;
            assert!(!out.status.success());
            let diagnostic = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stderr),
                String::from_utf8_lossy(&out.stdout)
            );
            assert!(diagnostic.contains(needle), "{diagnostic}");
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn png_output_cannot_alias_the_source_document() -> io::Result<()> {
    let dir = Scratch::new()?;
    let mut scene = document();
    scene["maps"] = json!({"solid_rgb":[80,100,130]});
    scene["layers"] = json!({});
    let source = scene.to_string();
    fs::write(dir.0.join("scene.json"), &source)?;
    std::os::unix::fs::symlink("scene.json", dir.0.join("alias.png"))?;
    assert_success(&cli(&dir, &["--scene", "scene.json", "--output", "-"])?);
    let refused = cli(&dir, &["--scene", "scene.json", "--output", "alias.png"])?;
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("PNG output cannot replace its scene document"),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(dir.0.join("scene.json"))?, source);
    assert!(fs::symlink_metadata(dir.0.join("alias.png"))?.is_symlink());
    Ok(())
}
