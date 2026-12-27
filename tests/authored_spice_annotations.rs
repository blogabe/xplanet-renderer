#![cfg(feature = "png-codec")]

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use xplanet_renderer::SceneDocument;

const BASE: &str = r#"schema_version = 1
[target]
body = "earth"
[camera]
projection = "rectangular"
[clock]
utc = "2000-01-01T12:00:00Z"
seed = 1
[maps]
solid_rgb = [80,100,130]
[output]
width = 64
height = 32
[layers]
star_frequency = 0.0
"#;
const ANNOTATION: &str =
    "spice_annotations=[\"annotation.txt\"]\n[spice]\nkernels=[\"target.bsp\"]\nbodies=[]\n";
#[cfg(feature = "cspice")]
const START: &str = "2000-01-01T12:00:00Z";

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("xp-authored-spice-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn scene(&self, source: &str) -> std::io::Result<SceneDocument> {
        SceneDocument::read(source.as_bytes(), &self.0.join("scene.toml"))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn explicit_spice_selection_required_and_no_silent_import() {
    let dir = Scratch::new("capability");
    let source = format!("{BASE}spice_annotations=[\"annotation.txt\"]\n");
    let error = dir.scene(&source).err().unwrap().to_string();
    assert!(error.contains("explicit [spice]"), "{error}");
    #[cfg(not(feature = "cspice"))]
    {
        let error = dir
            .scene(&format!("{BASE}{ANNOTATION}"))
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("cspice feature"), "{error}");
    }
    fs::write(dir.0.join("earth.conf"), "[earth]\nmap=none\n").unwrap();
    let rejected = dir.run(&[
        "--import-legacy",
        "earth.conf",
        "--write",
        "imported.toml",
        "--",
        "-spice_file",
        "spice/trajectory",
    ]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("layers.spice_annotations"));
    assert!(!dir.0.join("imported.toml").exists());
}

#[cfg(feature = "cspice")]
#[test]
fn synthetic_annotation_transport_coverage_and_dependency_receipt() {
    use std::{
        io::{Read, Write},
        process::Stdio,
    };
    let dir = Scratch::new("synthetic");
    fs::create_dir(dir.0.join("config")).unwrap();
    fs::write(dir.0.join("config/xplanet.toml"), BASE).unwrap();
    let kernel = dir.0.join("target.bsp");
    fs::write(
        &kernel,
        include_bytes!("fixtures/spice-annotation-target.bsp"),
    )
    .unwrap();
    let scene = format!("{BASE}{ANNOTATION}");
    fs::write(dir.0.join("config/scene.toml"), &scene).unwrap();
    let annotation = dir.0.join("annotation.txt");
    // An empty title *after* the id suppresses its default label as in 1.6.2,
    // allowing the synthetic tests to run without FreeType.
    let row = "-32 {} relative_to=399 color=0xff0000 symbolsize=4\n";
    fs::write(&annotation, row).unwrap();
    fs::write(
        dir.0.join("annotation.txt.krn"),
        "must-not-be-discovered.bsp\n",
    )
    .unwrap();
    let validate = || {
        dir.run(&[
            "--validate",
            "--scene",
            "config/scene.toml",
            "--project-root",
            ".",
        ])
    };
    let valid = validate();
    assert!(valid.status.success(), "{valid:?}");
    let frame = || {
        dir.run(&[
            "--scene",
            "config/scene.toml",
            "--project-root",
            ".",
            "--output",
            "-",
        ])
    };
    let initial = frame();
    assert!(initial.status.success(), "{initial:?}");
    fs::write(dir.0.join("control.toml"), BASE).unwrap();
    let ctrl = dir.run(&["--scene", "control.toml", "--output", "-"]);
    assert!(ctrl.status.success(), "{ctrl:?}");
    fn pixels(raw: &[u8]) -> Vec<u8> {
        xplanet_renderer::png_codec::read_rgb8(std::io::Cursor::new(raw), 128 * 1024)
            .unwrap()
            .rgb_bytes()
            .to_vec()
    }
    assert_ne!(pixels(&initial.stdout), pixels(&ctrl.stdout));
    let still = dir.run(&[
        "--scene",
        "config/scene.toml",
        "--project-root",
        ".",
        "--output",
        "still.png",
    ]);
    assert!(still.status.success(), "{still:?}");
    let still_bytes = fs::read(dir.0.join("still.png")).unwrap();
    assert_eq!(pixels(&initial.stdout), pixels(&still_bytes));
    let pipe = || {
        dir.run(&[
            "--frame-pipe",
            "scene",
            "--scene",
            "config/scene.toml",
            "--project-root",
            ".",
            "--at",
            START,
        ])
    };
    assert_eq!(pixels(&pipe().stdout), pixels(&initial.stdout));
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&dir.0)
        .args([
            "--frame-worker",
            "64x32",
            "--scene",
            "config/scene.toml",
            "--project-root",
            ".",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut hello = [0; 16];
    output.read_exact(&mut hello).unwrap();
    assert_eq!(&hello[..4], b"XPW1");
    let mut worker_frame = || {
        input.write_all(b"F").unwrap();
        let mut size = [0; 4];
        output.read_exact(&mut size).unwrap();
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut bytes).unwrap();
        bytes
    };
    assert_eq!(pixels(&worker_frame()), pixels(&initial.stdout));
    let partial = "-32 {} relative_to=399 trail={0,1,0.25}\n";
    fs::write(&annotation, partial).unwrap();
    let covered = frame();
    assert!(covered.status.success(), "{covered:?}");
    assert!(String::from_utf8_lossy(&covered.stderr).contains("SPICE trajectory omitted"));
    assert_eq!(pixels(&pipe().stdout), pixels(&covered.stdout));
    assert_eq!(pixels(&worker_frame()), pixels(&covered.stdout));
    let checked = validate();
    assert!(checked.status.success());
    let text = String::from_utf8_lossy(&checked.stdout);
    assert!(
        text.contains("spice_annotation_coverage")
            && text.contains("trail")
            && text.contains("annotation.txt"),
        "{text}"
    );
    fs::write(&annotation, "-32 {} relative_to=399 trail={0,0.5,0.25}\n").unwrap();
    assert_eq!(pixels(&frame().stdout), pixels(&covered.stdout));
    fs::write(&annotation, "-32 {} relative_to=399 trail={0,1,0}\n").unwrap();
    let fail = frame();
    assert!(!fail.status.success() && fail.stdout.is_empty(), "{fail:?}");
    let fail = pipe();
    assert!(!fail.status.success() && fail.stdout.is_empty(), "{fail:?}");
    assert!(worker_frame().is_empty());
    let rejected = dir.run(&[
        "--scene",
        "config/scene.toml",
        "--project-root",
        ".",
        "--output",
        "still.png",
    ]);
    assert!(!rejected.status.success());
    assert_eq!(still_bytes, fs::read(dir.0.join("still.png")).unwrap());
    fs::write(&annotation, row).unwrap();
    assert_eq!(pixels(&worker_frame()), pixels(&initial.stdout));
    drop(input);
    assert!(worker.wait().unwrap().success());
    let replay = dir.run(&[
        "--timeline",
        START,
        "2000-01-01T12:10:00Z",
        "600",
        "--output-dir",
        "timeline",
        "--",
        "--scene",
        "config/scene.toml",
        "--project-root",
        ".",
    ]);
    assert!(replay.status.success(), "{replay:?}");
    assert_eq!(
        pixels(&initial.stdout),
        pixels(&fs::read(dir.0.join("timeline/frame-00001.png")).unwrap())
    );
    let replay = dir.run(&[
        "--timeline",
        START,
        "2000-01-02T12:00:00Z",
        "86400",
        "--output-dir",
        "partial",
        "--",
        "--scene",
        "config/scene.toml",
        "--project-root",
        ".",
    ]);
    assert!(replay.status.success(), "{replay:?}");
    assert!(dir.0.join("partial/frame-00001.png").exists());
    assert!(dir.0.join("partial/frame-00002.png").exists());
    assert!(dir.0.join("partial/index.tsv").exists());

    let deps = dir.run(&[
        "--toml-handoff-v2",
        "dependencies",
        ".",
        "config/scene.toml",
    ]);
    assert!(deps.status.success(), "{deps:?}");
    let report: serde_json::Value = serde_json::from_slice(&deps.stdout).unwrap();
    let rows = report["entries"].as_array().unwrap();
    for role in ["spice.kernels", "layers.spice_annotations"] {
        assert!(
            rows.iter()
                .any(|e| e["role"] == role && e["sha256"].is_string()),
            "{rows:?}"
        );
    }
    let review = dir.run(&["--toml-handoff-v2", "review", ".", "config/scene.toml"]);
    assert!(review.status.success(), "{review:?}");
    fs::write(dir.0.join("config/desktop-v2.scene"), review.stdout).unwrap();
    assert!(dir
        .run(&["--toml-handoff-v2", "verify", "."])
        .status
        .success());
    fs::write(&annotation, row.replace("symbolsize=4", "symbolsize=5")).unwrap();
    assert!(!dir
        .run(&["--toml-handoff-v2", "verify", "."])
        .status
        .success());
    fs::write(&annotation, row).unwrap();
    fs::create_dir(dir.0.join("images")).unwrap();
    let icon = dir.0.join("images/dot.png");
    let glyph =
        xplanet_renderer::raster::RgbImage::from_rgb_bytes(4, 4, [255, 0, 0].repeat(16)).unwrap();
    xplanet_renderer::png_codec::write_rgb8(fs::File::create(&icon).unwrap(), &glyph).unwrap();
    fs::write(&annotation, "-32 {} relative_to=399 image=dot.png\n").unwrap();
    let deps = dir.run(&[
        "--toml-handoff-v2",
        "dependencies",
        ".",
        "config/scene.toml",
    ]);
    assert!(deps.status.success(), "{deps:?}");
    let report: serde_json::Value = serde_json::from_slice(&deps.stdout).unwrap();
    assert!(
        report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["role"] == "spice_annotation.image" && entry["sha256"].is_string()),
        "{report}"
    );
    let review = dir.run(&["--toml-handoff-v2", "review", ".", "config/scene.toml"]);
    assert!(review.status.success(), "{review:?}");
    fs::write(dir.0.join("config/desktop-v2.scene"), review.stdout).unwrap();
    fs::write(&icon, b"not a PNG").unwrap();
    assert!(!dir
        .run(&["--toml-handoff-v2", "verify", "."])
        .status
        .success());
    let bad = validate();
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stdout).contains("image"));
    assert!(!frame().status.success());
    // A missing optional position does not excuse a malformed explicit asset.
    fs::write(&annotation, "-31 {} relative_to=399 image=dot.png\n").unwrap();
    let bad = validate();
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stdout).contains("\"record_field\":\"image\""));
    assert!(!frame().status.success());
    // A suppressed label never resolves a font, even if an old record also
    // names one. The native inventory and renderer must agree on actual use.
    fs::write(&annotation, "-32 {} relative_to=399 font=unused.ttf\n").unwrap();
    assert!(validate().status.success());
    assert!(frame().status.success());
    let deps = dir.run(&[
        "--toml-handoff-v2",
        "dependencies",
        ".",
        "config/scene.toml",
    ]);
    assert!(deps.status.success(), "{deps:?}");
    let report: serde_json::Value = serde_json::from_slice(&deps.stdout).unwrap();
    assert!(
        !report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["role"] == "spice_annotation.font"),
        "{report}"
    );
    fs::write(&annotation, row).unwrap();
    fs::remove_file(&kernel).unwrap();
    assert!(!validate().status.success());
}

#[cfg(all(feature = "cspice", feature = "freetype-text"))]
#[test]
#[ignore = "requires original FreeMonoBold.ttf; set XP_REFERENCE_FONT to the pinned reference font"]
fn visible_annotation_actual_font_is_bound_and_validated() {
    use sha2::{Digest, Sha256};
    let d = Scratch::new("native-font");
    fs::create_dir(d.0.join("config")).unwrap();
    fs::create_dir(d.0.join("fonts")).unwrap();
    fs::write(d.0.join("config/xplanet.toml"), BASE).unwrap();
    fs::write(d.0.join("config/scene.toml"), format!("{BASE}{ANNOTATION}")).unwrap();
    fs::write(
        d.0.join("target.bsp"),
        include_bytes!("fixtures/spice-annotation-target.bsp"),
    )
    .unwrap();
    fs::write(
        d.0.join("annotation.txt"),
        "-32 {Voyager 2} relative_to=399\n",
    )
    .unwrap();
    let font =
        fs::read(std::env::var_os("XP_REFERENCE_FONT").expect("pinned original FreeMonoBold.ttf"))
            .unwrap();
    let digest = "16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af";
    assert_eq!(format!("{:x}", Sha256::digest(&font)), digest);
    let path = d.0.join("fonts/FreeMonoBold.ttf");
    fs::write(&path, &font).unwrap();
    let handoff = |mode: &str| d.run(&["--toml-handoff-v2", mode, ".", "config/scene.toml"]);
    let deps = handoff("dependencies");
    assert!(deps.status.success(), "{deps:?}");
    let report: serde_json::Value = serde_json::from_slice(&deps.stdout).unwrap();
    assert!(
        report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["role"] == "spice_annotation.font"
                && e["path"] == "fonts/FreeMonoBold.ttf"
                && e["sha256"] == digest),
        "{report}"
    );
    let reviewed = handoff("review");
    assert!(reviewed.status.success(), "{reviewed:?}");
    fs::write(d.0.join("config/desktop-v2.scene"), reviewed.stdout).unwrap();
    let verify = || d.run(&["--toml-handoff-v2", "verify", "."]);
    assert!(verify().status.success());
    let mut changed = font.clone();
    changed.push(0);
    fs::write(&path, changed).unwrap();
    assert!(!verify().status.success());
    fs::write(&path, font).unwrap();
    assert!(verify().status.success());
    fs::write(&path, "invalid font").unwrap();
    let invalid = d.run(&[
        "--validate",
        "--scene",
        "config/scene.toml",
        "--project-root",
        ".",
    ]);
    assert!(!invalid.status.success());
    let report: serde_json::Value = serde_json::from_slice(&invalid.stdout).unwrap();
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["record_field"] == "font" && d["line"] == 1),
        "{report}"
    );
}

#[cfg(feature = "cspice")]
#[test]
fn distant_planet_dot_suppresses_marker_but_near_disk_does_not() {
    let dir = Scratch::new("planet-dot");
    fs::write(
        dir.0.join("target.bsp"),
        include_bytes!("fixtures/spice-annotation-target.bsp"),
    )
    .unwrap();
    let annotation = dir.0.join("annotation.txt");
    let render = |source: &str, record: &str| {
        fs::write(&annotation, record).unwrap();
        fs::write(dir.0.join("scene.toml"), source).unwrap();
        let out = dir.run(&["--scene", "scene.toml", "--output", "-"]);
        assert!(out.status.success(), "{out:?}");
        xplanet_renderer::png_codec::read_rgb8(std::io::Cursor::new(out.stdout), 1024 * 1024)
            .unwrap()
            .rgb_bytes()
            .to_vec()
    };
    for apparent in [false, true] {
        let scene = format!("{BASE}{ANNOTATION}")
            .replace("projection = \"rectangular\"", &format!("projection = \"globe\"\nobserver_body = \"mars\"\nfield_of_view_deg = 30\nlight_time = {apparent}"))
            .replace("width = 64", "width = 720")
            .replace("height = 32", "height = 360")
            .replace("2000-01-01T12:00:00Z", "1981-08-25T18:00:00Z");
        let row = "399 {} relative_to=399 color=0xff0000 symbolsize=12\n";
        assert_eq!(render(&scene, ""), render(&scene, row));
        let near = scene.replace("field_of_view_deg = 30", "field_of_view_deg = 0.1");
        assert_ne!(render(&near, ""), render(&near, row));
    }
}
