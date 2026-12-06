//! Exercise the exact CLI protocol, independent of the launcher/runtime.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

mod support;

const SCENE: &str = "schema_version=1\n[target]\nbody=\"earth\"\n[camera]\nprojection=\"orthographic\"\n[clock]\nutc=\"2026-12-05T00:00:00Z\"\n[maps]\nsolid_rgb=[80,100,130]\n[output]\nwidth=64\nheight=64\n";

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("xp-toml-receipt-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("config")).unwrap();
        fs::write(path.join("config/xplanet.toml"), SCENE).unwrap();
        fs::write(path.join("config/reviewed.toml"), SCENE).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn mode(&self, bin: &Path, mode: &str, args: &[&str]) -> Output {
        support::output_after_copy(
            Command::new(bin)
                .arg("--toml-handoff-v1")
                .arg(mode)
                .arg(&self.0)
                .args(args),
        )
        .unwrap()
    }
    fn publish(&self, raw: &[u8]) {
        fs::write(self.0.join("config/desktop-v2.scene"), raw).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_xplanet"))
}

fn refused(result: Output, text: &str) {
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(diagnostic.contains(text), "{diagnostic}");
}

#[test]
fn review_and_verify_reject_stale_or_legacy_receipts() {
    let f = Fixture::new("receipt");
    let good = f.mode(binary(), "review", &["config/reviewed.toml"]);
    assert!(good.status.success(), "{good:?}");
    assert!(!f.0.join("config/desktop-v2.scene").exists());
    let json: serde_json::Value = serde_json::from_slice(&good.stdout).unwrap();
    assert_eq!(json["schema"], 3);
    assert!(json["source"].get("identity").is_none());
    assert_eq!(json["source"]["sha256"].as_str().unwrap().len(), 64);
    f.publish(&good.stdout);
    let verified = f.mode(binary(), "verify", &[]);
    assert!(verified.status.success(), "{verified:?}");
    assert_eq!(
        verified.stdout,
        format!("{}\n", f.0.join("config/reviewed.toml").display()).into_bytes()
    );
    fs::write(
        f.0.join("config/reviewed.toml"),
        format!("{SCENE}# changed\n"),
    )
    .unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Stale TOML Configurator review",
    );
    fs::remove_file(f.0.join("config/reviewed.toml")).unwrap();
    let missing = f.mode(binary(), "verify", &[]);
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Stale TOML Configurator review"));
    refused(missing, "Could not verify the saved scene path");
    f.publish(br#"{"schema":1}"#);
    refused(
        f.mode(binary(), "verify", &[]),
        "Invalid TOML handoff receipt",
    );
    f.publish(&vec![b'x'; 16 * 1024 + 1]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Invalid TOML handoff receipt",
    );
}

#[test]
fn atomic_scene_save_preserves_review_only_for_identical_bytes() {
    let f = Fixture::new("atomic-scene-save");
    let receipt = f.mode(binary(), "review", &["config/reviewed.toml"]);
    assert!(receipt.status.success(), "{receipt:?}");
    f.publish(&receipt.stdout);
    let scene = f.0.join("config/reviewed.toml");
    let temp = f.0.join("config/draft.toml");
    fs::write(&temp, SCENE).unwrap();
    fs::rename(&temp, &scene).unwrap();
    let verified = f.mode(binary(), "verify", &[]);
    assert!(verified.status.success(), "{verified:?}");
    // Same path and byte count, but a different hash.
    fs::write(&temp, SCENE.replace("80,100,130", "81,100,130")).unwrap();
    fs::rename(&temp, &scene).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Stale TOML Configurator review",
    );
}

#[test]
fn same_bytes_reinstalled_at_same_path_invalidate_review() {
    let f = Fixture::new("reinstalled");
    let path = f.0.join(if cfg!(windows) {
        "renderer.exe"
    } else {
        "renderer"
    });
    fs::copy(binary(), &path).unwrap();
    let receipt = f.mode(&path, "review", &["config/reviewed.toml"]);
    assert!(receipt.status.success(), "{receipt:?}");
    f.publish(&receipt.stdout);
    assert!(f.mode(&path, "verify", &[]).status.success());
    let old = path.with_extension("old");
    fs::rename(&path, &old).unwrap();
    fs::copy(&old, &path).unwrap();
    refused(
        f.mode(&path, "verify", &[]),
        "Stale TOML Configurator review",
    );
}

#[test]
fn review_refuses_scene_outside_the_validated_tree() {
    let f = Fixture::new("invalid");
    for name in [
        "../outside.toml",
        "config/../outside.toml",
        ".state/secret.toml",
        "config/launcher.toml",
    ] {
        refused(
            f.mode(binary(), "review", &[name]),
            "saved checkout TOML scene",
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            f.0.join("config/reviewed.toml"),
            f.0.join("config/alias.toml"),
        )
        .unwrap();
        refused(
            f.mode(binary(), "review", &["config/alias.toml"]),
            "linked or noncanonical",
        );
    }
    fs::write(
        f.0.join("config/reviewed.toml"),
        SCENE.replace("schema_version=1", "schema_version=9"),
    )
    .unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "unsupported scene schema_version",
    );
}
