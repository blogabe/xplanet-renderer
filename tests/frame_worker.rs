#![cfg(feature = "png-codec")]
#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep the existing Rust API floor."
)]

use std::io::{Read, Write};
use std::process::{Command, Stdio};

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn worker_matches_one_shot_and_recovers_after_missing_config() {
    let directory = std::env::temp_dir().join(format!("xp-worker-fixture-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    let config = directory.join("earth.conf");
    std::fs::write(&config, "[earth]\ncolor=0x123448\n").unwrap();
    let options = [
        "80x40",
        "-target",
        "earth",
        "-config",
        "earth.conf",
        "-date",
        "20261204.034200",
        "-starfreq",
        "0",
        "-projection",
        "lambert",
    ];
    let fresh = |mode| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xplanet"));
        command.arg(mode).args(options).current_dir(&directory);
        command
    };
    let cold = fresh("--frame-pipe").output().unwrap();
    assert!(
        cold.status.success(),
        "{}",
        String::from_utf8_lossy(&cold.stderr)
    );
    assert!(cold.stdout.starts_with(b"\x89PNG\r\n\x1a\n"));
    let mut p = fresh("--frame-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = p.stdin.take().unwrap();
    let mut output = p.stdout.take().unwrap();
    let mut hello = [0; 16];
    output.read_exact(&mut hello).unwrap();
    assert_eq!(&hello, b"XPW1\x01\0\0\0\0\0\0\x50\0\0\0\x28");
    let mut header = [0; 4];
    let mut frame = || {
        input.write_all(b"F").unwrap();
        output.read_exact(&mut header).unwrap();
        let mut png = vec![0; u32::from_be_bytes(header) as usize];
        output.read_exact(&mut png).unwrap();
        png
    };
    assert_eq!(frame(), cold.stdout);
    std::fs::remove_file(&config).unwrap();
    assert!(frame().is_empty());
    std::fs::write(&config, "[earth]\ncolor=0x123448\n").unwrap();
    assert_eq!(frame(), cold.stdout);
    drop(input);
    assert!(p.wait().unwrap().success());
    let rejected = fresh("--frame-worker")
        .args(["-output", "never.png"])
        .output()
        .unwrap();
    assert!(!rejected.status.success() && rejected.stdout.is_empty());
    assert!(!directory.join("never.png").exists());
    let mut raw = fresh("--frame-worker-rgbx")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    raw.stdin.take().unwrap().write_all(b"F").unwrap();
    let result = raw.wait_with_output().unwrap();
    assert!(result.status.success());
    assert_eq!(&result.stdout[..16], b"XPW1\x02\0\0\0\0\0\0\x50\0\0\0\x28");
    let raw_len = u32::from_be_bytes(result.stdout[16..20].try_into().unwrap()) as usize;
    assert_eq!(raw_len, 80 * 40 * 4);
    let png =
        xplanet_renderer::png_codec::read_rgb8(std::io::Cursor::new(cold.stdout), 80 * 40 * 3)
            .unwrap();
    let mut compared = 0;
    for (rgb, raw) in png
        .rgb_bytes()
        .chunks_exact(3)
        .zip(result.stdout[20..].chunks_exact(4))
    {
        assert_eq!(rgb, &raw[..3]);
        assert_eq!(raw[3], 255);
        compared += 1;
    }
    assert_eq!(compared, 80 * 40);
    let oversize = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .args(["--frame-worker-rgbx", "5120x4000", "-target", "earth"])
        .current_dir(directory)
        .output()
        .unwrap();
    assert!(!oversize.status.success() && oversize.stdout.is_empty());
}

#[test]
fn authored_worker_supports_png_and_rgbx_and_never_reuses_changed_map_bytes() {
    use std::{fs, io::Cursor};
    use xplanet_renderer::{png_codec, raster::RgbImage};

    let root =
        std::env::temp_dir().join(format!("xp-authored-worker-fixture-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    fs::create_dir(root.join("scenes")).unwrap();
    let path = root.join("scenes/test.toml");
    let scene = r#"
schema_version = 1
[target]
body = "earth"
[camera]
projection = "rectangular"
latitude_deg = 0
longitude_deg = 0
[clock]
utc = "2026-12-04T03:02:00Z"
[maps]
day = "surface.png"
[layers]
star_frequency = 0
[output]
width = 120
height = 80
"#;
    fs::write(&path, scene).unwrap();
    let write_texture = |name: &str, color: [u8; 3]| {
        let image = RgbImage::from_rgb_bytes(64, 32, color.repeat(64 * 32)).unwrap();
        let mut bytes = Vec::new();
        png_codec::write_rgb8(&mut bytes, &image).unwrap();
        // Keep the byte count identical, regardless of PNG compressor behavior.
        bytes.resize(16 * 1024, 0);
        fs::write(root.join(name), bytes).unwrap();
    };
    write_texture("surface.png", [188, 77, 30]);
    let command = |mode: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xplanet"));
        command.current_dir(&root).arg(mode);
        command
    };
    let capabilities = command("-version").output().unwrap();
    assert!(String::from_utf8_lossy(&capabilities.stdout).contains("Authored frame worker: 1"));
    let options = [
        "80x40",
        "--scene",
        "scenes/test.toml",
        "--project-root",
        ".",
        "--at",
        "2026-12-04T07:08:00Z",
    ];
    let cold = || {
        let result = command("--frame-pipe").args(options).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        decode(&result.stdout)
    };
    fn decode(raw: &[u8]) -> Vec<u8> {
        let raster = png_codec::read_rgb8(Cursor::new(raw), 80 * 40 * 3).unwrap();
        assert_eq!(raster.dimensions(), (80, 40));
        raster.rgb_bytes().to_vec()
    }
    let baseline = cold();
    let mut p = command("--frame-worker")
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = p.stdin.take().unwrap();
    let mut output = p.stdout.take().unwrap();
    let mut hello = [0; 16];
    output.read_exact(&mut hello).unwrap();
    assert_eq!(&hello, b"XPW1\x01\0\0\0\0\0\0\x50\0\0\0\x28");
    let mut request = || {
        input.write_all(b"F").unwrap();
        let mut header = [0; 4];
        output.read_exact(&mut header).unwrap();
        let mut png = vec![0; u32::from_be_bytes(header) as usize];
        output.read_exact(&mut png).unwrap();
        png
    };
    assert_eq!(decode(&request()), baseline);
    assert_eq!(decode(&request()), baseline);
    let before = fs::metadata(root.join("surface.png")).unwrap();
    write_texture("replacement.png", [30, 177, 188]);
    fs::File::options()
        .write(true)
        .open(root.join("replacement.png"))
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(before.modified().unwrap()))
        .unwrap();
    fs::rename(root.join("replacement.png"), root.join("surface.png")).unwrap();
    let replaced = fs::metadata(root.join("surface.png")).unwrap();
    assert_eq!(replaced.len(), before.len());
    assert_eq!(replaced.modified().unwrap(), before.modified().unwrap());
    let changed = cold();
    assert_ne!(baseline, changed, "cold positive control");
    assert_eq!(decode(&request()), changed);
    fs::remove_file(&path).unwrap();
    assert!(
        request().is_empty(),
        "a missing scene must withhold the frame"
    );
    fs::write(&path, scene).unwrap();
    assert_eq!(decode(&request()), changed);
    drop(input);
    assert!(p.wait().unwrap().success());

    let mut raw = command("--frame-worker-rgbx")
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    raw.stdin.take().unwrap().write_all(b"F").unwrap();
    let result = raw.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(&result.stdout[..16], b"XPW1\x02\0\0\0\0\0\0\x50\0\0\0\x28");
    assert_eq!(&result.stdout[16..20], &(80u32 * 40 * 4).to_be_bytes());
    assert_eq!(result.stdout.len(), 20 + 80 * 40 * 4);
    for (pixel, rgb) in result.stdout[20..]
        .chunks_exact(4)
        .zip(changed.chunks_exact(3))
    {
        assert_eq!(&pixel[..3], rgb);
        assert_eq!(pixel[3], 255);
    }
    let invalid = command("--frame-worker")
        .args([
            "scene",
            "--scene",
            "scenes/test.toml",
            "--project-root",
            ".",
        ])
        .output()
        .unwrap();
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
}

#[test]
fn launcher_policy_validates_optional_transport_before_emitting_rows() {
    let root = std::env::temp_dir().join(format!("xp-policy-fixture-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    std::fs::create_dir(root.join("config")).unwrap();
    let policy = root.join("config/launcher.toml");
    let read = |mode| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .arg(mode)
            .arg(&root)
            .output()
            .unwrap()
    };
    let defaults = read("--launcher-policy");
    let versioned = read("--launcher-policy-v1");
    assert!(versioned.status.success());
    assert_eq!(
        versioned.stdout.strip_prefix(b"policy\t1\n"),
        Some(defaults.stdout.as_slice())
    );
    assert!(defaults.status.success());
    assert!(!String::from_utf8_lossy(&defaults.stdout).contains("transport"));
    for mode in ["one-shot", "warm-png", "warm-rgbx"] {
        std::fs::write(
            &policy,
            format!("schema_version = 1\n[desktop]\ntransport = \"{mode}\"\n"),
        )
        .unwrap();
        let result = read("--launcher-policy-v1");
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout).contains(&format!("transport\t{mode}\n")));
    }
    std::fs::write(
        &policy,
        "schema_version = 1\n[desktop]\ntransport = \"invalid\"\n",
    )
    .unwrap();
    for mode in ["--launcher-policy", "--launcher-policy-v1"] {
        let rejected = read(mode);
        assert!(!rejected.status.success() && rejected.stdout.is_empty());
    }

    for mode in ["--launcher-policy", "--launcher-policy-v1"] {
        std::fs::write(
            &policy,
            "schema_version = 1\n[desktop]\nfit = \"contain\"\ntransport = \"warm-png\"\n",
        )
        .unwrap();
        let accepted = read(mode);
        assert!(accepted.status.success(), "{accepted:?}");
        let rows = String::from_utf8_lossy(&accepted.stdout);
        assert!(rows.contains("fit\tcontain\n"));
        assert!(rows.contains("transport\twarm-png\n"));
        for invalid in [
            "fit = \"cover\"",
            "fit = \"contain\"\nplacement = \"+0+0\"",
            "fit = \"contain\"\nreactive_policy = \"reactive.toml\"",
        ] {
            std::fs::write(
                &policy,
                format!("schema_version = 1\n[desktop]\n{invalid}\n"),
            )
            .unwrap();
            let rejected = read(mode);
            assert!(!rejected.status.success() && rejected.stdout.is_empty());
        }
    }
}

#[test]
fn launcher_policy_validates_all_authored_paths_and_limits() {
    let root = std::env::temp_dir().join(format!("xp-policy-fields-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    std::fs::create_dir(root.join("config")).unwrap();
    let policy = root.join("config/launcher.toml");
    let read = |contents: &str| {
        std::fs::write(&policy, contents).unwrap();
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .arg("--launcher-policy-v1")
            .arg(&root)
            .output()
            .unwrap()
    };
    let absolute = std::env::current_dir().unwrap().join("renderer path");
    let absolute = absolute.to_str().unwrap();
    let good = format!(
        "schema_version=1\n[desktop]\nscene='custom/earth.toml'\nlive=false\nplacement='+32768-32768'\nwatch=['maps/day.png','markers/out']\n[maps]\nmonthly_set='world.topo'\n[renderer]\npath='{absolute}'\n"
    );
    let result = read(&good);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout), format!(
        "policy\t1\nscene\tcustom/earth.toml\nlive\tfalse\nplacement\t+32768-32768\nmonthly_set\tworld.topo\nwatch\tmaps/day.png\nwatch\tmarkers/out\nrenderer\t{absolute}\n"
    ));
    let reactive = read("schema_version=1\n[desktop]\nreactive_policy='config/reactive.toml'\n");
    assert!(reactive.status.success(), "{reactive:?}");
    assert!(String::from_utf8_lossy(&reactive.stdout).contains("reactive\tconfig/reactive.toml\n"));
    let max = (0..64)
        .map(|i| format!("'watch/{i}'"))
        .collect::<Vec<_>>()
        .join(",");
    let result = read(&format!("schema_version=1\n[desktop]\nwatch=[{max}]\n"));
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stdout)
            .matches("watch\t")
            .count(),
        64
    );
    let next = format!("{max},'watch/64'");
    let too_long_watch = "a".repeat(1025);
    let too_long_map = "a".repeat(65);
    let invalid = [
        ("schema_version=2".into(), "schema_version"),
        ("[desktop]\nscene='/outside.toml'".into(), "desktop.scene"),
        ("[desktop]\nscene='map.json'".into(), "desktop.scene"),
        ("[desktop]\nscene='../outside.toml'".into(), "desktop.scene"),
        ("[desktop]\nscene='a//b.toml'".into(), "desktop.scene"),
        ("[desktop]\nscene='a:b.toml'".into(), "desktop.scene"),
        ("[desktop]\nscene='a\\b.toml'".into(), "desktop.scene"),
        (
            "[desktop]\nreactive_policy='/outside.toml'".into(),
            "desktop.reactive_policy",
        ),
        (
            "[desktop]\nreactive_policy='a.json'".into(),
            "desktop.reactive_policy",
        ),
        (
            "[desktop]\nreactive_policy='a.toml'\nlive=false".into(),
            "live desktop clock",
        ),
        (
            "[desktop]\nreactive_policy='a.toml'\nplacement='+2+2'".into(),
            "desktop.placement",
        ),
        (
            "[desktop]\nplacement='+32769-1'".into(),
            "desktop.placement",
        ),
        (
            "[desktop]\nplacement='+1-32769'".into(),
            "desktop.placement",
        ),
        ("[desktop]\nplacement='1+2'".into(), "desktop.placement"),
        ("[desktop]\nplacement='+1+2+3'".into(), "desktop.placement"),
        ("[desktop]\nplacement='+x+1'".into(), "desktop.placement"),
        ("[maps]\nmonthly_set='stock'".into(), "maps.monthly_set"),
        ("[maps]\nmonthly_set='a/b'".into(), "maps.monthly_set"),
        ("[maps]\nmonthly_set='_world'".into(), "maps.monthly_set"),
        (
            format!("[maps]\nmonthly_set='{too_long_map}'"),
            "maps.monthly_set",
        ),
        ("[desktop]\nwatch=['a','a']".into(), "desktop.watch"),
        ("[desktop]\nwatch=['a b']".into(), "desktop.watch"),
        ("[desktop]\nwatch=['../a']".into(), "desktop.watch"),
        (format!("[desktop]\nwatch=[{next}]"), "desktop.watch"),
        (
            format!("[desktop]\nwatch=['{too_long_watch}']"),
            "desktop.watch",
        ),
        ("[renderer]\npath='relative'".into(), "renderer.path"),
    ];
    for (fields, diagnostic) in invalid {
        let contents = if fields.starts_with("schema_version") {
            fields
        } else {
            format!("schema_version=1\n{fields}\n")
        };
        let result = read(&contents);
        assert!(
            !result.status.success() && result.stdout.is_empty(),
            "{contents}: {result:?}"
        );
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{contents}: {result:?}"
        );
    }
    let oversized = read(&format!("schema_version=1\n#{}", "x".repeat(16384)));
    assert!(!oversized.status.success() && oversized.stdout.is_empty());
    assert!(String::from_utf8_lossy(&oversized.stderr).contains("16 KiB"));
}

#[test]
fn authored_worker_rejects_an_invalid_scene_before_ready_header() {
    let root = std::env::temp_dir().join(format!("xp-worker-invalid-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    // Valid TOML and frame dimensions, but neither a fixed clock nor --live/--at.
    // Inputs such as missing maps are deliberately checked per frame, not at handshake.
    std::fs::write(root.join("scene.toml"),
        "schema_version=1\n[target]\nbody='earth'\n[maps]\nsolid_rgb=[80,100,130]\n[output]\nwidth=64\nheight=32\n").unwrap();
    for mode in ["--frame-worker", "--frame-worker-rgbx"] {
        let out = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .args([mode, "64x32", "--scene", "scene.toml"])
            .current_dir(&root)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
        assert!(
            out.stdout.is_empty(),
            "bad scene advertised readiness: {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("no fixed clock.utc"),
            "{out:?}"
        );
    }
}

#[test]
fn reactive_frame_pipe_selects_the_active_scene_and_refuses_failed_override() {
    let root = std::env::temp_dir().join(format!("xp-reactive-pipe-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    for (name, color) in [("base.toml", "[80,100,130]"), ("event.toml", "[130,50,80]")] {
        std::fs::write(root.join(name), format!(
            "schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='rectangular'\n[maps]\nsolid_rgb={color}\n[layers]\nstar_frequency=0\n[output]\nwidth=64\nheight=32\n"
        )).unwrap();
    }
    std::fs::write(
        root.join("policy.toml"),
        r#"schema_version = 1
baseline = "base.toml"
[[events]]
id = "test"
kind = "eclipse"
scene = "event.toml"
priority = 1
start_utc = "2026-12-05T00:00:00Z"
end_utc = "2026-12-05T01:00:00Z"
[events.evidence]
state = "verified"
verified_utc = "2026-12-04T00:00:00Z"
expires_utc = "2026-12-06T00:00:00Z"
"#,
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    for (time, selected, other) in [
        ("2026-12-04T23:59:59Z", "base.toml", "event.toml"),
        ("2026-12-05T00:30:00Z", "event.toml", "base.toml"),
        ("2026-12-05T01:00:00Z", "base.toml", "event.toml"),
    ] {
        let actual = run(&[
            "--frame-pipe",
            "64x32",
            "--reactive",
            "policy.toml",
            "--at",
            time,
        ]);
        let control = run(&["--frame-pipe", "64x32", "--scene", selected, "--at", time]);
        let negative = run(&["--frame-pipe", "64x32", "--scene", other, "--at", time]);
        assert!(
            actual.status.success() && control.status.success() && negative.status.success(),
            "{actual:?} {control:?} {negative:?}"
        );
        assert_eq!(actual.stdout, control.stdout);
        assert_ne!(actual.stdout, negative.stdout);
    }
    std::fs::write(root.join("event.toml"), "invalid scene").unwrap();
    let failed = run(&[
        "--frame-pipe",
        "64x32",
        "--reactive",
        "policy.toml",
        "--at",
        "2026-12-05T00:30:00Z",
    ]);
    assert!(
        !failed.status.success() && failed.stdout.is_empty(),
        "{failed:?}"
    );
}
