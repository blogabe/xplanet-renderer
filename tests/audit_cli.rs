#![cfg(feature = "png-codec")]

use std::process::Command;

#[test]
fn version_names_the_release_and_profile_without_changing_capabilities() {
    let run = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(run.status.success());
    let text = String::from_utf8(run.stdout).unwrap();
    assert!(text.starts_with(concat!("Xplanet ", env!("CARGO_PKG_VERSION"), " ")));
    assert!(text.contains("Frame pipe: 1\nAuthored frame worker: 1"));
    let profile = if cfg!(feature = "toml-runtime") {
        "TOML runtime"
    } else {
        "development compatibility build"
    };
    assert!(text.lines().next().unwrap().contains(profile));
}

#[test]
fn profile_reports_actionable_option_errors() {
    let options = if cfg!(feature = "toml-runtime") {
        ["--output", "new.png", "--scene", "scene.toml"]
    } else {
        ["-fork", "-num_times", "1", "-label"]
    };
    let run = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .args(options)
        .output()
        .unwrap();
    assert!(!run.status.success());
    let message = String::from_utf8(run.stderr).unwrap();
    if cfg!(feature = "toml-runtime") {
        assert!(message.contains("put --scene first"), "{message}");
    } else {
        assert!(message.contains("unsupported argument: -fork"), "{message}");
        assert!(!message.contains("-num_times"), "{message}");
    }
}

#[test]
fn missing_scene_diagnostic_identifies_the_file() {
    let missing = "xplanet-audit-nonexistent-4a690c.scene.toml";
    let run = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .args(["--validate", "--scene", missing, "--project-root", "."])
        .output()
        .unwrap();
    assert!(!run.status.success());
    let message = String::from_utf8(run.stdout).unwrap();
    assert!(message.contains(&format!("scene {missing}:")), "{message}");
}

#[test]
fn importer_migrates_body_as_target_and_refuses_a_duplicate_alias() {
    let root = std::env::temp_dir().join(format!("xp-audit-import-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("old.conf"), "[saturn]\ncolor=0xCDAF78\n").unwrap();
    let run = |body| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xplanet"));
        command.current_dir(&root).args([
            "--import-legacy",
            "old.conf",
            "--",
            "-date",
            "20261205.220515",
            "-geometry",
            "32x16",
            "-body",
            "saturn",
        ]);
        if body {
            command.args(["-target", "earth"]);
        }
        command.output().unwrap()
    };
    let accepted = run(false);
    let rejected = run(true);
    std::fs::remove_file(root.join("old.conf")).unwrap();
    std::fs::remove_dir(root).unwrap();
    assert!(accepted.status.success(), "{:?}", accepted);
    let authored: toml::Value =
        toml::from_str(std::str::from_utf8(&accepted.stdout).unwrap()).unwrap();
    assert_eq!(authored["target"]["body"].as_str(), Some("saturn"));
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("-target"));
}

#[cfg(feature = "toml-runtime")]
#[test]
fn strict_legacy_timeline_is_refused_before_creating_output() {
    let destination =
        std::env::temp_dir().join(format!("xp-audit-timeline-{}", std::process::id()));
    assert!(!destination.exists());
    let run = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .args([
            "--timeline",
            "2026-12-05T22:05:15Z",
            "2026-12-05T22:05:16Z",
            "1",
            "--output-dir",
        ])
        .arg(&destination)
        .args(["--", "-geometry", "32x16"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(run.stdout.is_empty());
    assert!(String::from_utf8_lossy(&run.stderr).contains("legacy timeline options"));
    assert!(!destination.exists());
}

#[cfg(feature = "toml-runtime")]
#[test]
fn strict_cli_separates_missing_operands_unknown_and_legacy_options() {
    for (args, hint) in [
        (&["--validate"][..], "expected --validate --scene"),
        (&["--frame-pipe", "64x48"][..], "expected --frame-pipe"),
        (
            &["--scene", "scene.toml", "--output"][..],
            "--output FILE.png",
        ),
        (&["--no-such-option"][..], "unknown command or option"),
        (&["-config", "old.conf"][..], "legacy runtime option"),
        (
            &["--validate", "-config", "old.conf"][..],
            "--import-legacy",
        ),
        (
            &["--frame-pipe", "64x48", "-config", "old.conf"][..],
            "--import-legacy",
        ),
        (
            &["--frame-worker", "64x48", "-config", "old.conf"][..],
            "--import-legacy",
        ),
    ] {
        let run = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .args(args)
            .output()
            .unwrap();
        let message = String::from_utf8(run.stderr).unwrap();
        assert!(!run.status.success());
        assert!(message.contains(hint), "{args:?}: {message}");
        assert_eq!(
            message.contains("--import-legacy"),
            args.contains(&"-config")
        );
    }
}
