#![cfg(feature = "png-codec")]

use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    process::{Command, Output},
};
use xplanet_renderer::{
    png_codec::{read_rgb8, write_rgb8},
    raster::RgbImage,
};

struct Fixture(PathBuf);

impl Fixture {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("xp-import-{tag}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("images")).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("TZ", "UTC")
            .args(args)
            .output()
            .unwrap()
    }

    fn put(&self, path: &str, data: impl AsRef<[u8]>) {
        fs::write(self.0.join(path), data).unwrap();
    }

    fn image(&self, name: &str, lights: bool) {
        let pixels = (0..64 * 32)
            .flat_map(|i| {
                let r = ((i % 64) * 3) as u8;
                let g = ((i / 64) * 7) as u8;
                if lights {
                    [r / 5, g / 3, 11]
                } else {
                    [r, g, r ^ g]
                }
            })
            .collect();
        let image = RgbImage::from_rgb_bytes(64, 32, pixels).unwrap();
        write_rgb8(fs::File::create(self.0.join(name)).unwrap(), &image).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn refusal(output: Output, expected: &str) {
    assert!(
        !output.status.success(),
        "the importer unexpectedly accepted"
    );
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains(expected), "{message}");
    assert!(output.stdout.is_empty());
}

#[test]
fn earth_moon_and_saturn_import_and_render() {
    let fixture = Fixture::new("roundtrip");
    fixture.image("images/day.png", false);
    fixture.image("images/night.png", true);
    for (body, projection, config, detail) in [
        (
            "earth",
            Some("orthographic"),
            "[earth]\nshade=24\ngrid=true\ngrid1=3\ngrid_color=12,230,90\nmap=day.png\nnight_map=night.png\ntwilight=8\ngrid2=9\n",
            vec!["-latitude", "18", "-longitude", "-70"],
        ),
        (
            "moon",
            None,
            "[moon]\nimage=day.png\n",
            vec!["-origin", "earth", "-range", "6"],
        ),
        (
            "saturn",
            None,
            "[saturn]\nmap=day.png\n",
            vec!["-latitude", "-22", "-longitude", "24", "-range", "12"],
        ),
    ] {
        let source = format!("{body}.conf");
        let target = format!("{body}.scene.toml");
        fixture.put(&source, config);
        let mut settings = vec![
            "-target",
            body,
            "-date",
            "20261204.034200",
            "-geometry",
            "192x128",
            "-starfreq",
            "0",
        ];
        if let Some(projection) = projection {
            settings.extend(["-projection", projection]);
        }
        settings.extend(detail);

        let mut preview = vec!["--import-legacy", &source, "--"];
        preview.extend(&settings);
        let scene = success(fixture.run(&preview));
        assert!(!fixture.0.join("candidate.scene.toml").exists());
        assert!(!fixture.0.join(&target).exists());
        let parsed: toml::Table = toml::from_str(std::str::from_utf8(&scene).unwrap()).unwrap();
        assert_eq!(parsed["target"]["body"].as_str(), Some(body));
        assert_eq!(parsed["maps"]["day"].as_str(), Some("images/day.png"));
        if body == "earth" {
            assert_eq!(parsed["layers"]["grid"]["major"].as_integer(), Some(3));
            assert_eq!(parsed["layers"]["grid"]["minor"].as_integer(), Some(9));
        } else {
            assert!(parsed["layers"].get("grid").is_none());
        }

        let mut save = vec!["--import-legacy", &source, "--write", &target, "--"];
        save.extend(&settings);
        assert_eq!(success(fixture.run(&save)), scene);
        assert_eq!(fs::read(fixture.0.join(&target)).unwrap(), scene);
        refusal(fixture.run(&save), "destination already exists");
        assert_eq!(fs::read_to_string(fixture.0.join(&source)).unwrap(), config);

        let migrated = success(fixture.run(&["--scene", &target, "--output", "-"]));
        let new = read_rgb8(Cursor::new(migrated), 128 * 1024).unwrap();
        assert_eq!(new.dimensions(), (192, 128));
        assert!(new.rgb_bytes().iter().copied().max().unwrap() > 10);

        #[cfg(not(feature = "toml-runtime"))]
        {
            let mut original = vec![
                "-config", &source, "-output", "legacy.png", "-num_times", "1",
            ];
            original.extend(&settings);
            let path = fixture.0.join("legacy.png");
            if path.exists() {
                fs::remove_file(&path).unwrap();
            }
            success(fixture.run(&original));
            let old = read_rgb8(Cursor::new(fs::read(path).unwrap()), 128 * 1024).unwrap();
            assert!(old.rgb_bytes() == new.rgb_bytes(), "{body} rendered differently");
        }
    }
}

#[test]
fn refuses_unmapped_settings_shell_files_and_nonlocal_output() {
    let fixture = Fixture::new("refusal");
    let flags = ["--", "-date", "20261204.034200", "-geometry", "96x64"];
    let attempt = |conf: &str, dest: &str| {
        let mut args = vec!["--import-legacy", conf, "--write", dest];
        args.extend(flags);
        fixture.run(&args)
    };
    fixture.put("xp.def", "touch should-not-exist\n");
    refusal(attempt("xp.def", "new.json"), "not xp.def");
    assert!(!fixture.0.join("should-not-exist").exists());

    let config = "[earth]\nmap=none\ngrid=maybe\nmarker_fontsize=13\n[moon]\nmap=moon.png\n";
    fixture.put("scene.conf", config);
    let output = attempt("scene.conf", "new.json");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let message = String::from_utf8_lossy(&output.stderr);
    for issue in ["line 3: grid", "line 4: marker_fontsize"] {
        assert!(message.contains(issue), "{message}");
    }
    assert!(!fixture.0.join("new.json").exists());

    fixture.put("scene.conf", "[earth]\nmap=none\n");
    refusal(
        attempt("scene.conf", "../outside.json"),
        "new .toml or .json filename",
    );
    let mut hook = vec!["--import-legacy", "scene.conf"];
    hook.extend(flags);
    hook.extend(["-post_command", "touch should-not-exist"]);
    refusal(fixture.run(&hook), "-post_command");
    assert!(!fixture.0.join("should-not-exist").exists());
}

#[test]
fn importer_reports_independent_refusals_without_writing_either_file() {
    let fixture = Fixture::new("actionable");
    let conf = "[earth]\nmap=none\ntwilight=-5\ncloud_ssec=maybe\nrailegh_scale=4\n";
    fixture.put("scene.conf", conf);
    let flags = [
        "--import-legacy",
        "scene.conf",
        "--write",
        "new.toml",
        "--",
        "-geometry",
        "-date",
        "not-a-date",
        "-target",
        "earth",
        "-body",
        "moon",
        "-fork",
        "-unrecognized_switch",
        "ignored-value",
    ];
    let output = fixture.run(&flags);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let messages = String::from_utf8_lossy(&output.stderr);
    for expected in [
        "-geometry: missing value",
        "-date: invalid value",
        "-body: repeated option",
        "-fork: unsupported by the importer",
        "-unrecognized_switch: unknown import option",
        "line 3: twilight: invalid value",
        "line 4: cloud_ssec: invalid value",
        "line 5: railegh_scale: unknown setting",
        "stay on Xplanet 1.6.2",
        "retry",
    ] {
        assert!(
            messages.contains(expected),
            "missing {expected:?} in {messages}"
        );
    }
    assert!(!messages.contains("ignored-value"));
    assert_eq!(
        fs::read(fixture.0.join("scene.conf")).unwrap(),
        conf.as_bytes()
    );
    assert!(!fixture.0.join("new.toml").exists());

    let existing = "do not replace this file\n";
    fixture.put("new.toml", existing);
    refusal(fixture.run(&flags), "destination already exists");
    assert_eq!(
        fs::read(fixture.0.join("new.toml")).unwrap(),
        existing.as_bytes()
    );
    assert_eq!(
        fs::read(fixture.0.join("scene.conf")).unwrap(),
        conf.as_bytes()
    );
}

#[test]
fn importer_distinguishes_missing_option_from_bad_geometry_and_keeps_signed_values() {
    let fixture = Fixture::new("signed-options");
    fixture.put("scene.conf", "[earth]\nmap=none\n");
    refusal(
        fixture.run(&["--import-legacy", "scene.conf", "--", "-geometry", "0x64"]),
        "-geometry: invalid value",
    );
    refusal(
        fixture.run(&["--import-legacy", "scene.conf", "--", "-geometry", "96x64"]),
        "-date: required option",
    );
    success(fixture.run(&[
        "--import-legacy",
        "scene.conf",
        "--",
        "-geometry",
        "96x64",
        "-date",
        "20261204.034200",
        "-longitude",
        "-70",
        "-latitude",
        "-12",
    ]));
}

#[cfg(unix)]
#[test]
fn rejects_external_map_symlink_before_render_or_save() {
    let outer = Fixture::new("external-target");
    outer.image("images/day.png", false);
    let inner = Fixture::new("external-link");
    std::os::unix::fs::symlink(
        outer.0.join("images/day.png"),
        inner.0.join("images/day.png"),
    )
    .unwrap();
    inner.put("scene.conf", "[earth]\nmap=day.png\n");
    refusal(
        inner.run(&[
            "--import-legacy",
            "scene.conf",
            "--write",
            "new.json",
            "--",
            "-date",
            "20261204.034200",
            "-geometry",
            "96x64",
        ]),
        "inside the scene directory",
    );
    assert!(!inner.0.join("new.json").exists());
}

#[test]
fn resolves_and_preserves_ordered_local_arc_records() {
    let fixture = Fixture::new("arcs");
    fs::create_dir(fixture.0.join("arcs")).unwrap();
    fixture.put("arcs/inherited", "5 -10 21 12 color=0xFF00FF thickness=3\n");
    fixture.put("arcs/local", "-12 -10 8 10 color=0x00FFFF thickness=3\n");
    let flags = [
        "--import-legacy",
        "earth.conf",
        "--write",
        "arcs.json",
        "--",
        "-date",
        "20261204.034200",
        "-geometry",
        "192x128",
        "-projection",
        "orthographic",
        "-starfreq",
        "0",
    ];
    let base = "[earth]\nmap=none\ncolor=0x777777\n";
    fixture.put(
        "earth.conf",
        format!("{base}arc_file=inherited\narc_file=local\n"),
    );
    let json: serde_json::Value = serde_json::from_slice(&success(fixture.run(&flags))).unwrap();
    assert_eq!(
        json["layers"]["arcs"],
        serde_json::json!(["arcs/inherited", "arcs/local"])
    );
    let rendered = success(fixture.run(&["--scene", "arcs.json", "--output", "-"]));
    let mut toml_flags = flags;
    toml_flags[3] = "arcs.scene.toml";
    success(fixture.run(&toml_flags));
    assert_eq!(
        rendered,
        success(fixture.run(&["--scene", "arcs.scene.toml", "--output", "-"]))
    );
    let image = read_rgb8(Cursor::new(rendered), 128 * 1024).unwrap();
    for omitted in 0..2 {
        let mut control = json.clone();
        control["layers"]["arcs"]
            .as_array_mut()
            .unwrap()
            .remove(omitted);
        fixture.put("control.json", serde_json::to_vec(&control).unwrap());
        let rendered = success(fixture.run(&["--scene", "control.json", "--output", "-"]));
        let other = read_rgb8(Cursor::new(rendered), 128 * 1024).unwrap();
        assert!(
            image.rgb_bytes() != other.rgb_bytes(),
            "arc {omitted} did not draw"
        );
    }

    let mut missing = flags;
    missing[3] = "missing.json";
    fixture.put("earth.conf", format!("{base}arc_file=missing\n"));
    refusal(fixture.run(&missing), "cannot resolve");
    assert!(!fixture.0.join("missing.json").exists());
}

#[test]
fn imports_visible_markers_and_refuses_unbundled_assets() {
    let fixture = Fixture::new("markers");
    fs::create_dir(fixture.0.join("markers")).unwrap();
    fixture.image("images/test.png", false);
    fixture.put(
        "earth.conf",
        "[earth]\nmap=none\ncolor=0x777777\nmarker_file=local\n",
    );
    fixture.put("markers/local", "radius=3 35 image=test.png 48 position=absolute min_radius_for_markers=0.4\n40 color=0x00FF00 100 position=absolute lang=C symbolsize=5\n");
    let mut flags = [
        "--import-legacy",
        "earth.conf",
        "--write",
        "markers.json",
        "--",
        "-date",
        "20261204.034200",
        "-geometry",
        "192x128",
        "-projection",
        "orthographic",
        "-starfreq",
        "0",
    ];
    let mut doc: serde_json::Value = serde_json::from_slice(&success(fixture.run(&flags))).unwrap();
    assert_eq!(
        doc["layers"]["markers"],
        serde_json::json!(["markers/local"])
    );
    let shown = success(fixture.run(&["--scene", "markers.json", "--output", "-"]));
    flags[3] = "markers.scene.toml";
    success(fixture.run(&flags));
    assert_eq!(
        shown,
        success(fixture.run(&["--scene", "markers.scene.toml", "--output", "-"]))
    );
    doc["layers"]["markers"] = serde_json::json!([]);
    fixture.put("no-markers.json", serde_json::to_vec(&doc).unwrap());
    let bare = success(fixture.run(&["--scene", "no-markers.json", "--output", "-"]));
    let rgb = |png| read_rgb8(Cursor::new(png), 128 * 1024).unwrap();
    assert!(rgb(shown).rgb_bytes() != rgb(bare).rgb_bytes());
    flags[3] = "named.scene.toml";
    fixture.put("markers/local", "position=sun color=0xFF00FF symbolsize=5\n27 position=earth color=0x00FFFF 41 symbolsize=5\n");
    success(fixture.run(&flags));
    flags[3] = "refused.json";
    fixture.put(
        "markers/local",
        "# first\n\n27 position=sun 41 color=0xFF00FF\n",
    );
    refusal(fixture.run(&flags), "omit explicit coordinates");
    assert!(!fixture.0.join("refused.json").exists());
    fixture.put(
        "markers/local",
        "# first\n\n40 100 position=absolute {%H:%M} timezone=UTC lang=C image=none\n",
    );
    refusal(
        fixture.run(&flags),
        // The importer reports a canonical native path. Keep filename,
        // physical line, and diagnostic fixed without requiring Unix separators.
        "local:3: marker lang cannot be applied",
    );
    assert!(!fixture.0.join("refused.json").exists());
    fixture.put(
        "markers/local",
        "35 48 position=absolute image=../outside.png\n",
    );
    refusal(fixture.run(&flags), "portable relative");
    fixture.put(
        "markers/local",
        "35 48 position=absolute image=missing.png\n",
    );
    refusal(fixture.run(&flags), "cannot resolve marker asset");
    assert!(!fixture.0.join("refused.json").exists());
}

#[test]
fn imports_satellites_with_local_tle_and_omm_but_never_trail_reports() {
    let fixture = Fixture::new("satellites");
    fs::create_dir(fixture.0.join("satellites")).unwrap();
    fixture.put(
        "satellites/iss.tle",
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n",
        ),
    );
    fixture.put(
        "satellites/omm.omm.csv",
        concat!(
        "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,",
        "RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n",
        "Local test satellite,12345,2004-01-05T12:40:00Z,15.66405366,0.0006431,",
        "51.6297,78.4979,344.6528,179.5204,0,0,0\n",
    ),
    );
    let base = "[earth]\nmap=none\ncolor=0x777777\n";
    for (name, id) in [("iss", "25544"), ("omm", "12345")] {
        let selector = format!("satellites/{name}");
        let output = format!("{name}.json");
        fixture.put(
            &selector,
            format!("color={{255,0,255}} arc_thickness=3 {id} {{}} trail={{ground,-5,10,2}} circle=-15\n"),
        );
        fixture.put("earth.conf", format!("{base}satellite_file={name}\n"));
        let mut flags = [
            "--import-legacy",
            "earth.conf",
            "--write",
            &output,
            "--",
            "-date",
            "20040105.124000",
            "-geometry",
            "192x128",
            "-projection",
            "rectangular",
            "-starfreq",
            "0",
        ];
        let mut doc: serde_json::Value =
            serde_json::from_slice(&success(fixture.run(&flags))).unwrap();
        assert_eq!(doc["layers"]["satellites"], serde_json::json!([selector]));
        let shown = success(fixture.run(&["--scene", &output, "--output", "-"]));
        let toml_output = format!("{name}.scene.toml");
        flags[3] = &toml_output;
        success(fixture.run(&flags));
        assert_eq!(
            shown,
            success(fixture.run(&["--scene", &toml_output, "--output", "-"]))
        );
        doc["layers"]["satellites"] = serde_json::json!([]);
        fixture.put("no-satellites.json", serde_json::to_vec(&doc).unwrap());
        let bare = success(fixture.run(&["--scene", "no-satellites.json", "--output", "-"]));
        let rgb = |png| read_rgb8(Cursor::new(png), 128 * 1024).unwrap();
        assert!(rgb(shown).rgb_bytes() != rgb(bare).rgb_bytes());
        flags[3] = "refused.json";
        fixture.put(&selector, format!("{{}} {id} image=none\n"));
        refusal(
            fixture.run(&flags),
            "empty title before a satellite ID changes semantics",
        );
        assert!(!fixture.0.join("refused.json").exists());
        assert_eq!(
            fs::read_to_string(fixture.0.join(&selector)).unwrap(),
            format!("{{}} {id} image=none\n")
        );
        fixture.put(
            &selector,
            format!("{id} \"\" trail={{ground,-5,10,2}} trail_output=report.txt\n"),
        );
        refusal(fixture.run(&flags), "trail_output cannot be imported");
        assert!(!fixture.0.join("refused.json").exists());
        assert!(!fixture.0.join("report.txt").exists());
    }
}

#[test]
fn multi_body_import_keeps_a_visible_companion_and_its_orbit() {
    let fixture = Fixture::new("multi-body");
    let scene = concat!(
        "[default]\nmagnify=18\n",
        "[earth]\n\"Our Earth\"\ncolor=0x335577\n",
        "[moon]\n\"Companion\"\ncolor=0xCCCC99\nmagnify=24\n",
        "draw_orbit=true\norbit={-.55,.5,2}\norbit_color=0x44DD88\n",
    );
    fixture.put("system.conf", scene);
    let settings = [
        "-date",
        "20031202.000000",
        "-north",
        "orbit",
        "-radius",
        "20",
        "-origin",
        "neptune",
        "-geometry",
        "960x540",
        "-starfreq",
        "0",
    ];
    let mut cmd = vec![
        "--import-legacy",
        "system.conf",
        "--write",
        "system.json",
        "--",
    ];
    cmd.extend(settings);
    let raw = success(fixture.run(&cmd));
    let doc: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(doc["system"]["bodies"]["moon"]["name"], "Companion");
    assert_eq!(doc["system"]["bodies"]["moon"]["magnify"], 24.0);
    assert_eq!(doc["system"]["defaults"]["magnify"], 18.0);

    let rgb = |data| read_rgb8(Cursor::new(data), 2 * 1024 * 1024).unwrap();
    let render = |file| rgb(success(fixture.run(&["--scene", file, "--output", "-"])));
    let migrated = render("system.json");
    cmd[3] = "system.scene.toml";
    success(fixture.run(&cmd));
    assert!(migrated.rgb_bytes() == render("system.scene.toml").rgb_bytes());

    #[cfg(not(feature = "toml-runtime"))]
    {
        let mut legacy = vec![
            "-config",
            "system.conf",
            "-num_times",
            "1",
            "-output",
            "baseline.png",
        ];
        legacy.extend(settings);
        success(fixture.run(&legacy));
        let baseline = rgb(fs::read(fixture.0.join("baseline.png")).unwrap());
        assert!(baseline.rgb_bytes() == migrated.rgb_bytes());
    }

    for (key, alternate) in [
        ("draw_orbit", serde_json::json!(false)),
        ("magnify", serde_json::json!(6.0)),
    ] {
        let mut probe = doc.clone();
        probe["system"]["bodies"]["moon"][key] = alternate;
        fixture.put("control.json", serde_json::to_vec(&probe).unwrap());
        assert!(
            migrated.rgb_bytes() != render("control.json").rgb_bytes(),
            "lost {key}"
        );
    }
}

#[test]
fn authored_toml_target_magnification_renders_and_conflicts_are_rejected() {
    let fixture = Fixture::new("authored-toml");
    let source = r#"
schema_version = 1
[target]
body = "earth"
magnify = 1.2
[camera]
projection = "globe"
latitude_deg = 18
longitude_deg = -70
[clock]
utc = "2026-12-04T03:42:00Z"
[maps]
solid_rgb = [100, 210, 80]
[output]
width = 128
height = 96
"#;
    fixture.put("handwritten.scene.toml", source);
    fixture.put("default.scene.toml", source.replace("magnify = 1.2", ""));
    let validated = success(fixture.run(&["--validate", "--scene", "handwritten.scene.toml"]));
    let validated: serde_json::Value = serde_json::from_slice(&validated).unwrap();
    assert_eq!(validated["valid"], true);
    let draw = |name| success(fixture.run(&["--scene", name, "--output", "-"]));
    assert_ne!(draw("handwritten.scene.toml"), draw("default.scene.toml"));
    fixture.put(
        "conflict.toml",
        source.replace("[camera]", "[camera]\nbody = \"earth\""),
    );
    refusal(
        fixture.run(&["--scene", "conflict.toml", "--output", "-"]),
        "not both",
    );
    fixture.put(
        "unknown.toml",
        source.replace("[target]", "[target]\ntypo = true"),
    );
    refusal(
        fixture.run(&["--scene", "unknown.toml", "--output", "-"]),
        "unknown field",
    );
}

#[cfg(unix)]
#[test]
fn monthly_day_map_keeps_its_managed_link() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new("monthly-alias");
    fixture.image("images/month-one.png", false);
    fixture.image("images/month-two.png", true);
    let alias = fixture.0.join("images/earth.png");
    symlink("month-one.png", &alias).unwrap();
    fixture.put("earth.conf", "[earth]\nmap=earth.png\n");
    let scene = success(fixture.run(&[
        "--import-legacy",
        "earth.conf",
        "--write",
        "earth.scene.toml",
        "--",
        "-date",
        "20261204.034200",
        "-geometry",
        "128x96",
        "-starfreq",
        "0",
    ]));
    let document: toml::Table = toml::from_str(std::str::from_utf8(&scene).unwrap()).unwrap();
    assert_eq!(document["maps"]["day"].as_str(), Some("images/earth.png"));
    let frame = || success(fixture.run(&["--scene", "earth.scene.toml", "--output", "-"]));
    let before = frame();
    fs::remove_file(&alias).unwrap();
    symlink("month-two.png", &alias).unwrap();
    assert_ne!(
        before,
        frame(),
        "the imported scene did not follow the managed link"
    );
}

#[test]
fn importer_preserves_explicit_map_quality() {
    let fixture = Fixture::new("map-quality");
    fixture.image("images/day.png", false);
    fixture.put("earth.conf", "[earth]\nmap=day.png\n");
    for profile in ["legacy", "linear"] {
        let output = success(fixture.run(&[
            "--import-legacy",
            "earth.conf",
            "--",
            "-date",
            "20261204.034200",
            "-target",
            "earth",
            "-geometry",
            "192x96",
            "-projection",
            "lambert",
            "-starfreq",
            "0",
            "--map-quality",
            profile,
        ]));
        let table: toml::Table = toml::from_str(std::str::from_utf8(&output).unwrap()).unwrap();
        assert_eq!(table["maps"]["quality"].as_str(), Some(profile));
    }
    let invalid = fixture.run(&[
        "--import-legacy",
        "earth.conf",
        "--",
        "-date",
        "20261204.034200",
        "-geometry",
        "192x96",
        "--map-quality",
        "area",
    ]);
    refusal(invalid, "map-quality");
}

#[test]
fn cloud_and_bump_settings_import_and_change_the_frame() {
    let fixture = Fixture::new("cloud-bump");
    for (path, kind) in [
        ("images/day.png", false),
        ("images/cloud.png", false),
        ("images/bump.png", false),
        ("images/night.png", true),
    ] {
        fixture.image(path, kind);
    }
    fixture.put(
        "earth.conf",
        "[default]\ncloud_threshold=45\ncloud_gamma=.75\n[earth]\nmap=day.png\nnight_map=night.png\ncloud_map=cloud.png\nbump_map=bump.png\nbump_scale=2\nbump_shade=30\n",
    );
    let imported = success(fixture.run(&[
        "--import-legacy",
        "earth.conf",
        "--write",
        "tuned.toml",
        "--",
        "-date",
        "20261205.220515",
        "-target",
        "earth",
        "-geometry",
        "192x96",
        "-projection",
        "lambert",
        "-starfreq",
        "0",
    ]));
    let table: toml::Table = toml::from_str(std::str::from_utf8(&imported).unwrap()).unwrap();
    assert_eq!(table["maps"]["cloud_threshold"].as_integer(), Some(45));
    assert_eq!(table["maps"]["cloud_gamma"].as_float(), Some(0.75));
    assert_eq!(table["maps"]["bump_scale"].as_float(), Some(2.0));
    assert_eq!(table["maps"]["bump_shade"].as_integer(), Some(30));

    let render = |name| {
        let png = success(fixture.run(&["--scene", name, "--output", "-"]));
        read_rgb8(Cursor::new(png), 256 * 1024).unwrap()
    };
    let tuned = render("tuned.toml");
    for field in ["cloud_threshold", "cloud_gamma", "bump_scale", "bump_shade"] {
        let mut without = table.clone();
        without
            .get_mut("maps")
            .unwrap()
            .as_table_mut()
            .unwrap()
            .remove(field);
        if let Some(default_maps) = without
            .get_mut("system")
            .and_then(|v| v.get_mut("defaults"))
            .and_then(|v| v.get_mut("maps"))
            .and_then(toml::Value::as_table_mut)
        {
            default_maps.remove(field);
        }
        fixture.put("control.toml", toml::to_string(&without).unwrap());
        assert!(
            render("control.toml").rgb_bytes() != tuned.rgb_bytes(),
            "{field}"
        );
    }

    #[cfg(not(feature = "toml-runtime"))]
    {
        success(fixture.run(&[
            "-config",
            "earth.conf",
            "-output",
            "legacy.png",
            "-num_times",
            "1",
            "-date",
            "20261205.220515",
            "-target",
            "earth",
            "-geometry",
            "192x96",
            "-projection",
            "lambert",
            "-starfreq",
            "0",
        ]));
        let legacy = read_rgb8(
            Cursor::new(fs::read(fixture.0.join("legacy.png")).unwrap()),
            256 * 1024,
        )
        .unwrap();
        assert_eq!(legacy.rgb_bytes(), tuned.rgb_bytes());
    }
}

#[test]
fn import_reports_the_solid_fallback_and_frozen_clock_without_changing_stdout_format() {
    let fixture = Fixture::new("import-notices");
    fixture.put("earth.conf", "[earth]\nmap=none\n");
    let out = fixture.run(&[
        "--import-legacy",
        "earth.conf",
        "--",
        "-date",
        "20261204.034200",
        "-geometry",
        "96x64",
    ]);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("maps.solid_rgb")
            && text.contains("fixed clock.utc")
            && text.contains("Apply keeps that UTC")
            && text.contains("use --live"),
        "{text}"
    );
    let toml: toml::Table = toml::from_str(std::str::from_utf8(&out.stdout).unwrap()).unwrap();
    assert!(toml["maps"]["solid_rgb"].is_array());
}

#[test]
fn importer_preserves_primary_regional_and_ssec_controls() {
    let fixture = Fixture::new("regional-ssec");
    fixture.image("images/day.png", false);
    let pixels = (0..640 * 350)
        .flat_map(|i| {
            let v = ((i / 640 * 17 + i % 640 * 7) % 256) as u8;
            if i % 37 == 0 {
                [255, 0, 255]
            } else {
                [v; 3]
            }
        })
        .collect();
    let cloud = RgbImage::from_rgb_bytes(640, 350, pixels).unwrap();
    write_rgb8(
        fs::File::create(fixture.0.join("images/cloud.png")).unwrap(),
        &cloud,
    )
    .unwrap();
    let import = |config: &str| {
        fixture.put("earth.conf", config);
        fixture.run(&[
            "--import-legacy",
            "earth.conf",
            "--",
            "-date",
            "20261204.034200",
            "-target",
            "earth",
            "-geometry",
            "192x96",
            "-starfreq",
            "0",
            "-latitude",
            "13",
            "-longitude",
            "25",
        ])
    };
    let base = "[earth]\nmap=day.png\ncloud_map=cloud.png\n";
    for (config, bounds, ssec) in [
        (format!("[default]\ncloud_ssec=true\n{base}map_bounds={{60,-90,-20,45}}\ncolor=0x14283c\n"), [60., -90., -20., 45.], true),
        (format!("[default]\ncloud_ssec=true\n{base}mapbounds={{30,-40,-15,75}}\ncolor=0x14283c\ncloud_ssec=false\n"), [30., -40., -15., 75.], false),
    ] {
        let scene = success(import(&config));
        let table: toml::Table = toml::from_str(std::str::from_utf8(&scene).unwrap()).unwrap();
        let maps = &table["maps"];
        let found: Vec<_> = maps["bounds_deg"].as_array().unwrap().iter().map(|v| v.as_float().unwrap()).collect();
        assert_eq!(found, bounds);
        assert_eq!(maps["bounds_fallback_rgb"].as_array().unwrap().iter().map(|v| v.as_integer().unwrap()).collect::<Vec<_>>(), [20, 40, 60]);
        assert_eq!(maps.get("cloud_ssec").and_then(toml::Value::as_bool).unwrap_or(false), ssec);
    }
    for config in [
        format!("{base}map_bounds={{60,-90,-20,400}}\n"),
        format!("{base}cloud_ssec=maybe\n"),
        format!("{base}[moon]\ncloud_ssec=true\n"),
        "[earth]\nmap=day.png\ncloud_ssec=true\n".to_owned(),
    ] {
        assert!(!import(&config).status.success(), "{config}");
    }
}

#[test]
fn importer_preserves_inherited_secondary_bounds_even_when_the_moon_is_out_of_view() {
    let fixture = Fixture::new("secondary-bounds-refused");
    fixture.image("images/day.png", false);
    fixture.image("images/moon.jpg", false);
    let args = [
        "--import-legacy",
        "bounds.conf",
        "--write",
        "scene.toml",
        "--",
        "-target",
        "earth",
        "-latitude",
        "13",
        "-longitude",
        "25",
        "-date",
        "20260320.120000",
        "-geometry",
        "640x400",
        "-starfreq",
        "0",
    ];
    // This local Earth view does not show the Moon. The legacy defaults
    // still apply to the Moon when a consumer later changes the camera.
    for keyword in ["mapbounds", "map_bounds"] {
        fixture.put(
            "bounds.conf",
            format!(
                "[default]\n{keyword}={{60,-90,-20,45}}\n[earth]\nmap=day.png\n[moon]\nmagnify=8\n"
            ),
        );
        let scene = success(fixture.run(&args));
        let table: toml::Table = toml::from_str(std::str::from_utf8(&scene).unwrap()).unwrap();
        assert!(table["system"]["defaults"]["maps"]
            .get("bounds_deg")
            .is_some());
        fs::remove_file(fixture.0.join("scene.toml")).unwrap();
    }
    fixture.put(
        "bounds.conf",
        "[earth]\nmap=day.png\nmapbounds={60,-90,-20,45}\n[moon]\nmagnify=8\n",
    );
    success(fixture.run(&args));
    assert!(fixture.0.join("scene.toml").is_file());
}

#[test]
fn importer_handles_only_provably_unused_inherited_ssec_flag() {
    let fixture = Fixture::new("unused-inherited-ssec");
    fixture.image("images/day.png", false);
    let args = [
        "--import-legacy",
        "cloud.conf",
        "--",
        "-target",
        "earth",
        "-date",
        "20260320.120000",
        "-geometry",
        "640x400",
        "-starfreq",
        "0",
    ];
    fixture.put(
        "cloud.conf",
        "[default]\ncloud_ssec=true\n[earth]\nmap=day.png\n[moon]\nmagnify=8\n",
    );
    let output = fixture.run(&args);
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("preserving it in system.defaults.maps only"));
    let scene = success(output);
    let document: toml::Table = toml::from_str(std::str::from_utf8(&scene).unwrap()).unwrap();
    assert!(document["maps"].get("cloud_ssec").is_none());
    assert_eq!(
        document["system"]["defaults"]["maps"]["cloud_ssec"].as_bool(),
        Some(true)
    );
    fixture.put(
        "cloud.conf",
        "[default]\ncloud_ssec=true\n[earth]\nmap=day.png\n[moon]\ncloud_map=cloud.png\n",
    );
    let output = fixture.run(&args);
    assert!(String::from_utf8_lossy(&output.stderr).contains("[body: moon]"));
    refusal(output, "cloud.png");
    for spelling in ["True", "t", "TRUE", "false-ish"] {
        fixture.put(
            "cloud.conf",
            format!("[default]\ncloud_ssec={spelling}\n[earth]\nmap=day.png\n"),
        );
        refusal(fixture.run(&args), "invalid value; use true or false");
    }
}

#[test]
fn refuses_unrepresentable_inherited_secondary_overlay_settings_even_offscreen() {
    let fixture = Fixture::new("secondary-inheritance-refusal");
    fixture.image("images/day.png", false);
    for (field, value) in [
        ("grid", "true"),
        ("grid1", "3"),
        ("grid2", "9"),
        ("grid_color", "12,230,90"),
        ("marker_file", "inherited"),
        ("arc_file", "inherited"),
    ] {
        fixture.put(
            "earth.conf",
            format!("[default]\n{field}={value}\n[earth]\nmap=day.png\n"),
        );
        let output = fixture.run(&[
            "--import-legacy",
            "earth.conf",
            "--write",
            "refused.toml",
            "--",
            "-date",
            "20261204.034200",
            "-geometry",
            "192x128",
            "-projection",
            "orthographic",
            "-starfreq",
            "0",
        ]);
        let expected = format!("line 2: {field}: applies to secondary bodies");
        refusal(output, &expected);
        assert!(!fixture.0.join("refused.toml").exists());
    }
}

#[test]
fn import_solid_regional_target_carries_global_map_quality() {
    let fixture = Fixture::new("nested-target-quality");
    fixture.image("images/day.png", false);
    fixture.put("scene.conf", "[default]\nmagnify=18\nmapbounds={80,-170,-70,160}\n[earth]\nmap=none\ncolor=0x335577\n[moon]\nmap=day.png\ncolor=0xCCCC99\nmagnify=24\n");
    let mut rendered = Vec::new();
    for (name, quality) in [
        ("omitted", None),
        ("legacy", Some("legacy")),
        ("linear", Some("linear")),
    ] {
        let destination = format!("{name}.toml");
        let mut args = vec![
            "--import-legacy",
            "scene.conf",
            "--write",
            &destination,
            "--",
            "-target",
            "earth",
            "-date",
            "20031202.000000",
            "-north",
            "orbit",
            "-radius",
            "20",
            "-origin",
            "neptune",
            "-geometry",
            "960x540",
            "-starfreq",
            "0",
        ];
        if let Some(quality) = quality {
            args.extend(["--map-quality", quality]);
        }
        let doc = success(fixture.run(&args));
        let table: toml::Table = toml::from_str(std::str::from_utf8(&doc).unwrap()).unwrap();
        assert_eq!(
            table
                .get("maps")
                .and_then(|v| v.get("quality"))
                .and_then(toml::Value::as_str),
            quality
        );
        assert_eq!(
            table["system"]["bodies"]["earth"]["maps"]["no_default_map"].as_bool(),
            Some(true)
        );
        rendered.push(
            read_rgb8(
                Cursor::new(success(fixture.run(&[
                    "--scene",
                    &destination,
                    "--output",
                    "-",
                ]))),
                2 * 1024 * 1024,
            )
            .unwrap()
            .rgb_bytes()
            .to_vec(),
        );
    }
    assert_eq!(rendered[0], rendered[1]);
    assert_ne!(rendered[0], rendered[2]);
}

#[test]
fn legacy_norad_camera_import_requires_explicit_catalog() {
    let f = Fixture::new("norad-camera");
    f.image("images/day.png", false);
    f.put("iss", "# no visible annotations\n");
    f.put(
        "iss.tle",
        concat!(
            "ISS (ZARYA)\n",
            "1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n",
            "2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405366292649\n",
        ),
    );
    let config = "[earth]\nmap=day.png\nsatellite_file=iss\n";
    f.put("legacy.conf", config);
    let common = [
        "--import-legacy",
        "legacy.conf",
        "--",
        "-date",
        "20040105.122800",
        "-geometry",
        "128x96",
        "-starfreq",
        "0",
    ];
    for (_field, flags) in [
        (
            "observer_norad_id",
            vec!["-target", "earth", "-origin", "norad25544"],
        ),
        (
            "aim_norad_id",
            vec!["-target", "norad25544", "-origin", "moon", "-fov", "1"],
        ),
    ] {
        let mut args = common.to_vec();
        args.extend(flags);
        refusal(
            f.run(&args),
            "NORAD camera migration requires explicit camera.norad_catalog",
        );
    }
}
