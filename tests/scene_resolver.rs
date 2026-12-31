//! Exercise the selected executable's read-only machine protocol.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

mod support;

const SCENE: &str = r#"schema_version = 1
[target]
body = "earth"
[camera]
projection = "orthographic"
[clock]
utc = "2026-12-05T00:00:00Z"
[maps]
solid_rgb = [80, 100, 130]
[output]
width = 64
height = 64
"#;

fn binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_xplanet"))
}

struct Fixture(PathBuf);
impl Fixture {
    fn new(case: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("xp-scene-resolver-{case}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("config")).unwrap();
        fs::write(path.join("config/xplanet.toml"), SCENE).unwrap();
        fs::write(path.join("config/reviewed.toml"), SCENE).unwrap();
        fs::write(path.join("config/reactive.toml"), "# policy input\n").unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn call(&self, bin: &Path, mode: &str, args: &[&str]) -> Output {
        support::output_after_copy(
            Command::new(bin)
                .arg(mode)
                .arg(&self.0)
                .args(args)
                .current_dir(&self.0),
        )
        .unwrap()
    }

    fn resolve(&self, args: &[&str]) -> Output {
        self.call(binary(), "--resolve-scene-v1", args)
    }

    fn review(&self, bin: &Path, protocol: &str) -> Vec<u8> {
        let result = support::output_after_copy(
            Command::new(bin)
                .args([protocol, "review"])
                .arg(&self.0)
                .arg("config/reviewed.toml"),
        )
        .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    }

    fn publish(&self, receipt: &[u8]) {
        fs::write(self.0.join("config/desktop-v2.scene"), receipt).unwrap();
    }

    fn snapshot(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn walk(dir: &Path, tree: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    tree.insert(path.clone(), None);
                    walk(&path, tree);
                } else {
                    tree.insert(path.clone(), Some(fs::read(path).unwrap()));
                }
            }
        }
        let mut tree = BTreeMap::new();
        walk(&self.0, &mut tree);
        tree
    }

    /// Build a miniature, private package with the exact selected executable.
    fn copy_binary(&self, subdir: &str) -> PathBuf {
        let parent = self.0.join(subdir);
        fs::create_dir_all(&parent).unwrap();
        let executable = parent.join(binary().file_name().unwrap());
        fs::copy(binary(), &executable).unwrap();
        executable.canonicalize().unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn report(result: Output, success: bool, state: &str) -> Value {
    assert_eq!(result.status.success(), success, "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    let doc: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["status"], state);
    doc
}

fn assert_path(value: &Value, path: &Path) {
    // Check exact decoded wire text, not Path's component-wise equality.
    let actual = value.as_str().unwrap();
    assert_eq!(actual, path.to_str().unwrap(), "{value:?}");
    #[cfg(windows)]
    {
        assert!(actual.starts_with(r"\\?\"), "{value:?}");
        assert!(!actual.contains('/'), "{value:?}");
    }
}

#[test]
fn authored_and_reactive_clock_precedence_is_read_only() {
    let f = Fixture::new("authored");
    let before = f.snapshot();
    let scene = f.0.join("config/xplanet.toml");
    let live = report(
        f.resolve(&["--scene", "config/xplanet.toml", "--clock", "live"]),
        true,
        "resolved",
    );
    assert_eq!(live["kind"], "authored");
    assert_path(&live["scene"], &scene);
    assert_path(&live["project_root"], &f.0);
    assert_eq!(live["clock"], json!({"mode":"live"}));
    assert!(live["selection_sha256"].is_null());
    let fixed = report(
        f.resolve(&["--scene", "config/xplanet.toml", "--clock", "scene"]),
        true,
        "resolved",
    );
    assert_eq!(fixed["clock"], json!({"mode":"scene"}));
    let utc = "2026-12-28T15:22:13Z";
    let at = report(
        f.resolve(&[
            "--scene",
            "config/xplanet.toml",
            "--clock",
            "live",
            "--at",
            utc,
        ]),
        true,
        "resolved",
    );
    assert_eq!(at["clock"], json!({"mode":"at", "utc":utc}));
    // Reactive playback has no fixed effective event scene at startup. The
    // policy is evaluated only by the actual frame renderer.
    let reactive_args = [
        "--scene",
        "config/xplanet.toml",
        "--clock",
        "live",
        "--reactive",
        "config/reactive.toml",
    ];
    let reactive = report(f.resolve(&reactive_args), true, "resolved");
    assert_eq!(reactive["kind"], "reactive");
    assert!(reactive["scene"].is_null());
    assert_path(
        &reactive["reactive_policy"],
        &f.0.join("config/reactive.toml"),
    );
    assert_path(&reactive["base_scene"], &scene);
    assert_eq!(reactive["clock"], json!({"mode":"live"}));
    let missing_base = report(
        f.resolve(&[
            "--scene",
            "config/missing.toml",
            "--clock",
            "live",
            "--reactive",
            "config/reactive.toml",
        ]),
        true,
        "resolved",
    );
    assert_path(
        &missing_base["base_scene"],
        &f.0.join("config/missing.toml"),
    );
    let explicit = report(
        f.resolve(&[reactive_args.as_slice(), &["--at", utc]].concat()),
        true,
        "resolved",
    );
    assert_eq!(explicit["clock"], json!({"mode":"at", "utc":utc}));
    assert_eq!(before, f.snapshot());
}

#[test]
fn chosen_binary_and_exact_receipt_schema_are_authoritative() {
    let f = Fixture::new("receipt");
    let selected = f.copy_binary("package/bin");
    fs::write(f.0.join("config/launcher.toml"),
        format!("schema_version=1\n[desktop]\nscene='config/xplanet.toml'\nlive=true\n[renderer]\npath={}\n", serde_json::to_string(selected.to_str().unwrap()).unwrap())
    ).unwrap();
    // Bound reader is not the selected renderer. It emits the validated v1
    // policy unchanged; the selector must be verified by the latter.
    let rows = f.call(binary(), "--launcher-policy-v1", &[]);
    assert!(rows.status.success(), "{rows:?}");
    let rows = String::from_utf8(rows.stdout).unwrap();
    assert!(rows.starts_with("policy\t1\nscene\tconfig/xplanet.toml\nlive\ttrue\n"));
    assert!(rows
        .lines()
        .any(|line| line == format!("renderer\t{}", selected.display())));
    let args = [
        "--scene",
        "config/xplanet.toml",
        "--clock",
        "live",
        "--reactive",
        "config/missing.toml",
    ];
    for protocol in ["--toml-handoff-v1", "--toml-handoff-v2"] {
        let receipt = f.review(&selected, protocol);
        f.publish(&receipt);
        let before = f.snapshot();
        let valid = report(
            f.call(&selected, "--resolve-scene-v1", &args),
            true,
            "resolved",
        );
        assert_eq!(valid["kind"], "reviewed");
        assert_path(&valid["project_root"], &f.0);
        assert_path(&valid["scene"], &f.0.join("config/reviewed.toml"));
        assert!(valid["reactive_policy"].is_null());
        assert_eq!(valid["clock"], json!({"mode":"scene"}));
        assert_eq!(
            valid["selection_sha256"],
            format!("{:x}", Sha256::digest(&receipt))
        );
        // A receipt overrides reactive mode, its missing file and live clock;
        // an explicit preview instant still overrides that fixed clock.
        let overridden = report(
            f.call(
                &selected,
                "--resolve-scene-v1",
                &[args.as_slice(), &["--at", "2026-12-25T02:03:04Z"]].concat(),
            ),
            true,
            "resolved",
        );
        assert_eq!(
            overridden["clock"],
            json!({"mode":"at","utc":"2026-12-25T02:03:04Z"})
        );
        assert_eq!(valid["selection_sha256"], overridden["selection_sha256"]);
        let refused = report(f.resolve(&args), false, "refused");
        assert_eq!(refused["reason"], "stale_review");
        assert!(refused.get("scene").is_none());
        let again = report(
            f.call(&selected, "--resolve-scene-v1", &args),
            true,
            "resolved",
        );
        assert_eq!(valid, again);
        assert_eq!(before, f.snapshot());

        // The preexisting receipt commands still accept precisely the
        // negotiated schema and publish only the verified path.
        let old = support::output_after_copy(
            Command::new(&selected).args([protocol, "verify"]).arg(&f.0),
        )
        .unwrap();
        assert!(old.status.success(), "{old:?}");
        assert_eq!(
            old.stdout,
            format!("{}\n", f.0.join("config/reviewed.toml").display()).as_bytes()
        );
        let other = if protocol.ends_with("v1") {
            "--toml-handoff-v2"
        } else {
            "--toml-handoff-v1"
        };
        let wrong =
            support::output_after_copy(Command::new(&selected).args([other, "verify"]).arg(&f.0))
                .unwrap();
        assert!(
            !wrong.status.success() && wrong.stdout.is_empty(),
            "{wrong:?}"
        );
    }
}

#[test]
fn replacing_a_valid_selection_changes_its_exact_recheck_identity() {
    let f = Fixture::new("identity");
    let args = ["--scene", "config/xplanet.toml", "--clock", "live"];
    let receipt = f.review(binary(), "--toml-handoff-v1");
    f.publish(&receipt);
    let first = report(f.resolve(&args), true, "resolved");
    let alternative = support::output_after_copy(
        Command::new(binary())
            .args(["--toml-handoff-v1", "review"])
            .arg(&f.0)
            .arg("config/xplanet.toml"),
    )
    .unwrap();
    assert!(alternative.status.success(), "{alternative:?}");
    f.publish(&alternative.stdout);
    let before = f.snapshot();
    let second = report(f.resolve(&args), true, "resolved");
    assert_ne!(first["selection_sha256"], second["selection_sha256"]);
    assert_eq!(
        second["selection_sha256"],
        format!("{:x}", Sha256::digest(&alternative.stdout))
    );
    assert_path(&second["scene"], &f.0.join("config/xplanet.toml"));
    assert_eq!(before, f.snapshot());
}

#[test]
fn stale_and_untrusted_receipts_refuse_or_offer_only_unreviewed_draft() {
    let f = Fixture::new("recovery");
    let args = ["--scene", "config/xplanet.toml", "--clock", "live"];
    let review = f.review(binary(), "--toml-handoff-v1");
    f.publish(&review);
    fs::write(
        f.0.join("config/reviewed.toml"),
        format!("{SCENE}# changed\n"),
    )
    .unwrap();
    let stale = report(f.resolve(&args), false, "refused");
    assert_eq!(stale["reason"], "stale_review");
    assert!(stale.get("scene").is_none());
    let recovery = || {
        report(
            f.resolve(&[args.as_slice(), &["--configurator"]].concat()),
            true,
            "recovery",
        )
    };
    let draft = recovery();
    assert_path(&draft["project_root"], &f.0);
    assert_path(&draft["draft_scene"], &f.0.join("config/xplanet.toml"));
    assert!(draft.get("scene").is_none());
    assert!(draft.get("selection_sha256").is_none());
    // Unverified receipt metadata must not become an editor, renderer, or
    // fallback location, even when it resembles a supported schema.
    f.publish(br#"{"schema":4,"scene":"../../outside.toml"}"#);
    let broken = report(f.resolve(&args), false, "refused");
    assert_eq!(broken["reason"], "invalid_receipt");
    assert_eq!(recovery()["reason"], "invalid_receipt");
    fs::remove_file(f.0.join("config/xplanet.toml")).unwrap();
    let before = f.snapshot();
    assert_path(
        &recovery()["draft_scene"],
        &f.0.join("config/configurator-start.scene.toml"),
    );
    assert_eq!(before, f.snapshot());
}

#[test]
fn stock_uses_selected_executable_package_in_both_layouts() {
    let f = Fixture::new("stock");
    for (subdir, parent) in [("unix/bin", "unix"), ("flat", "flat")] {
        let selected = f.copy_binary(subdir);
        let share = f.0.join(parent).join("share/xplanet");
        fs::create_dir_all(&share).unwrap();
        fs::write(share.join("default.scene.toml"), SCENE).unwrap();
        let args = ["--scene", "stock", "--clock", "live"];
        let before = f.snapshot();
        let stock = report(
            f.call(&selected, "--resolve-scene-v1", &args),
            true,
            "resolved",
        );
        assert_eq!(stock["kind"], "stock");
        assert_path(&stock["project_root"], &share);
        assert_path(&stock["scene"], &share.join("default.scene.toml"));
        assert_eq!(stock["clock"], json!({"mode":"live"}));
        assert_eq!(before, f.snapshot());
        fs::remove_file(share.join("default.scene.toml")).unwrap();
        assert_eq!(
            report(
                f.call(&selected, "--resolve-scene-v1", &args),
                false,
                "refused"
            )["reason"],
            "stock_scene"
        );
    }
}

#[test]
fn malformed_policy_inputs_and_legacy_selection_fail_closed() {
    let f = Fixture::new("malformed");
    let before = f.snapshot();
    for args in [
        vec!["--scene", "../escape.toml", "--clock", "live"],
        vec!["--scene", "config//xplanet.toml", "--clock", "live"],
        vec!["--scene", "config/xplanet.toml", "--clock", "unknown"],
        vec!["--scene", "stock", "--clock", "scene"],
        vec![
            "--scene",
            "stock",
            "--clock",
            "live",
            "--reactive",
            "config/reactive.toml",
        ],
        vec![
            "--scene",
            "config/xplanet.toml",
            "--clock",
            "scene",
            "--reactive",
            "config/reactive.toml",
        ],
        vec![
            "--scene",
            "config/xplanet.toml",
            "--clock",
            "live",
            "--at",
            "2026-12-25T02:03:04+00:00",
        ],
        vec![
            "--scene",
            "config/xplanet.toml",
            "--clock",
            "live",
            "--at",
            "2026-12-25T02:03:04Z",
            "--configurator",
        ],
        vec![
            "--scene",
            "config/xplanet.toml",
            "--clock",
            "live",
            "--unknown",
        ],
    ] {
        let bad = f.resolve(&args);
        assert!(
            !bad.status.success() && bad.stdout.is_empty(),
            "{args:?} {bad:?}"
        );
        assert!(!bad.stderr.is_empty());
    }
    assert_eq!(before, f.snapshot());
    for (args, reason) in [
        (
            vec!["--scene", "config/missing.toml", "--clock", "live"],
            "scene_path",
        ),
        (
            vec![
                "--scene",
                "config/xplanet.toml",
                "--clock",
                "live",
                "--reactive",
                "config/missing.toml",
            ],
            "reactive_policy",
        ),
    ] {
        assert_eq!(report(f.resolve(&args), false, "refused")["reason"], reason);
    }
    fs::write(f.0.join("config/desktop.scene"), "old selection").unwrap();
    assert_eq!(
        report(
            f.resolve(&[
                "--scene",
                "config/xplanet.toml",
                "--clock",
                "live",
                "--configurator"
            ]),
            false,
            "refused"
        )["reason"],
        "legacy_selection"
    );
}

// The exact decoded native paths must work as argv inputs, even in a
// project with spaces, Unicode and a long scene path. On Windows the input
// root is deliberately ordinary drive or UNC spelling where applicable.
#[test]
fn native_path_text_round_trips_through_renderer() {
    let f = Fixture::new("wire paths café");
    let root = f.0.to_str().unwrap();
    #[cfg(windows)]
    let input_root = match root.strip_prefix(r"\\?\UNC\") {
        Some(unc) => format!(r"\\{unc}"),
        None => {
            let tail = root.strip_prefix(r"\\?\").unwrap();
            if tail.as_bytes().get(1..3) == Some(b":\\") {
                tail.to_owned()
            } else {
                root.to_owned()
            }
        }
    };
    #[cfg(not(windows))]
    let input_root = root.to_owned();
    let nested = "long path é".repeat(5);
    let relative = format!("config/{nested}/{nested}/{nested}/{nested}/{nested}/scene.toml");
    let scene = f.0.join(&relative);
    fs::create_dir_all(scene.parent().unwrap()).unwrap();
    fs::write(&scene, SCENE).unwrap();
    let before = f.snapshot();

    // Build expected text from the canonical filesystem root and the literal
    // portable path components, independently of Path equality or join.
    let expected = format!(
        "{root}{}{}",
        std::path::MAIN_SEPARATOR,
        relative.replace('/', std::path::MAIN_SEPARATOR_STR)
    );
    #[cfg(windows)]
    assert!(expected.encode_utf16().count() > 260);
    let resolved = report(
        Command::new(binary())
            .args([
                "--resolve-scene-v1",
                &input_root,
                "--scene",
                &relative,
                "--clock",
                "scene",
            ])
            .output()
            .unwrap(),
        true,
        "resolved",
    );
    assert_eq!(resolved["project_root"].as_str().unwrap(), root);
    assert_eq!(resolved["scene"].as_str().unwrap(), expected);
    assert!(fs::metadata(resolved["scene"].as_str().unwrap())
        .unwrap()
        .is_file());

    // Pass the exact wire values back to the proper selected executable.
    let validation = Command::new(binary())
        .args([
            "--validate",
            "--scene",
            resolved["scene"].as_str().unwrap(),
            "--project-root",
            resolved["project_root"].as_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(validation.status.success(), "{validation:?}");
    assert_eq!(before, f.snapshot());
    let authored_frame = render_resolved_frame(binary(), &resolved);

    // The selected executable, package and project each have a native path
    // with a space and non-ASCII text. Exercise the default packaged scene
    // and both reviewed selector schemas using their actual rendered frames.
    let selected = f.copy_binary("package café/bin");
    let share = f.0.join("package café/share/xplanet");
    fs::create_dir_all(&share).unwrap();
    fs::write(share.join("default.scene.toml"), SCENE).unwrap();
    let stock = report(
        f.call(
            &selected,
            "--resolve-scene-v1",
            &[
                "--scene",
                "stock",
                "--clock",
                "live",
                "--at",
                "2026-12-05T00:00:00Z",
            ],
        ),
        true,
        "resolved",
    );
    assert_eq!(stock["kind"], "stock");
    assert_path(&stock["project_root"], &share);
    assert_path(&stock["scene"], &share.join("default.scene.toml"));
    assert_eq!(render_resolved_frame(&selected, &stock), authored_frame);

    for protocol in ["--toml-handoff-v1", "--toml-handoff-v2"] {
        f.publish(&f.review(&selected, protocol));
        let reviewed = report(
            f.call(
                &selected,
                "--resolve-scene-v1",
                &["--scene", "config/xplanet.toml", "--clock", "live"],
            ),
            true,
            "resolved",
        );
        assert_eq!(reviewed["kind"], "reviewed");
        assert_path(&reviewed["project_root"], &f.0);
        assert_path(&reviewed["scene"], &f.0.join("config/reviewed.toml"));
        assert_eq!(render_resolved_frame(&selected, &reviewed), authored_frame);
    }
}

fn render_resolved_frame(bin: &Path, doc: &Value) -> Vec<u8> {
    let mut command = Command::new(bin);
    command.args([
        "--frame-pipe",
        "scene",
        "--scene",
        doc["scene"].as_str().unwrap(),
        "--project-root",
        doc["project_root"].as_str().unwrap(),
    ]);
    match doc["clock"]["mode"].as_str().unwrap() {
        "scene" => {}
        "live" => {
            command.arg("--live");
        }
        "at" => {
            command.args(["--at", doc["clock"]["utc"].as_str().unwrap()]);
        }
        mode => panic!("unexpected clock mode {mode}"),
    }
    let result = support::output_after_copy(&mut command).unwrap();
    assert!(result.status.success(), "{result:?}");
    let bytes = result.stdout;
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 64);
    assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 64);
    bytes
}

#[cfg(unix)]
#[test]
fn links_never_become_a_selected_scene_or_receipt() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("links");
    let scene = f.0.join("config/xplanet.toml");
    let link = f.0.join("config/linked.toml");
    symlink(&scene, &link).unwrap();
    assert_eq!(
        report(
            f.resolve(&["--scene", "config/linked.toml", "--clock", "live"]),
            false,
            "refused"
        )["reason"],
        "scene_path"
    );
    symlink("missing.scene", f.0.join("config/desktop-v2.scene")).unwrap();
    assert_eq!(
        report(
            f.resolve(&["--scene", "config/xplanet.toml", "--clock", "live"]),
            false,
            "refused"
        )["reason"],
        "invalid_receipt"
    );
    fs::remove_file(f.0.join("config/desktop-v2.scene")).unwrap();
    symlink("missing.scene", f.0.join("config/desktop.scene")).unwrap();
    assert_eq!(
        report(
            f.resolve(&["--scene", "config/xplanet.toml", "--clock", "live"]),
            false,
            "refused"
        )["reason"],
        "legacy_selection"
    );
}
