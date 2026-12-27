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
    assert_eq!(json["schema"], 4);
    assert_eq!(json["dependencies"]["schema_version"], 1);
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

const ISS: &str = "ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643\n";
fn omm(id: u32, anomaly: &str) -> String {
    format!("OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\nTest satellite,{id},2004-01-05T12:40:00Z,15.66405366,0.0006431,51.6297,78.4979,344.6528,{anomaly},0,0,0\n")
}
fn satellite_scene(f: &Fixture, id: u32) {
    fs::create_dir(f.0.join("satellites")).unwrap();
    fs::create_dir(f.0.join("images")).unwrap();
    let scene = SCENE
        .replace("orthographic", "rectangular")
        .replace("2026-12-05T00:00:00Z", "2004-01-05T12:40:00Z")
        .replace(
            "[output]",
            "[layers]\nsatellites=['satellites/iss']\n[output]",
        )
        .replace("width=64", "width=192")
        .replace("height=64", "height=128");
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    fs::write(
        f.0.join("satellites/iss"),
        format!("{id} \"\" image=sat.png trail={{ground,-5,10,2}}\n"),
    )
    .unwrap();
    write_icon(f, [255, 0, 0]);
}
fn write_icon(f: &Fixture, color: [u8; 3]) {
    let image = xplanet_renderer::raster::RgbImage::from_rgb_bytes(5, 5, color.repeat(25)).unwrap();
    xplanet_renderer::png_codec::write_rgb8(
        fs::File::create(f.0.join("images/sat.png")).unwrap(),
        &image,
    )
    .unwrap();
}
fn report(f: &Fixture) -> serde_json::Value {
    let result = f.mode(binary(), "dependencies", &["config/reviewed.toml"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!String::from_utf8_lossy(&result.stdout).contains(f.0.to_str().unwrap()));
    serde_json::from_slice(&result.stdout).unwrap()
}
fn reviewed(f: &Fixture) -> Vec<u8> {
    let result = f.mode(binary(), "review", &["config/reviewed.toml"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}
fn rendered(f: &Fixture) -> Vec<u8> {
    let result = Command::new(binary())
        .arg("--scene")
        .arg(f.0.join("config/reviewed.toml"))
        .arg("--project-root")
        .arg(&f.0)
        .args(["--output", "-"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}
fn selected(r: &serde_json::Value, role: &str) -> serde_json::Value {
    r["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["role"] == role)
        .unwrap()
        .clone()
}

#[test]
fn native_review_binds_selected_catalog_and_icon_not_just_selector() {
    let f = Fixture::new("native-catalog");
    satellite_scene(&f, 25544);
    let omm_path = f.0.join("satellites/iss.omm.csv");
    let tle_path = f.0.join("satellites/iss.tle");
    fs::write(&omm_path, omm(25544, "179.5204")).unwrap();
    let before = report(&f);
    assert_eq!(
        selected(&before, "satellite.catalog")["path"],
        "satellites/iss.omm.csv"
    );
    assert_eq!(
        selected(&before, "satellite.selector")["path"],
        "satellites/iss"
    );
    assert_eq!(
        selected(&before, "satellite.image")["path"],
        "images/sat.png"
    );
    let saved = reviewed(&f);
    f.publish(&saved);
    let receipt: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(receipt["dependencies"]["sha256"], before["sha256"]);
    let frame = rendered(&f);
    fs::write(&tle_path, ISS).unwrap();
    let after = report(&f);
    assert_eq!(
        selected(&after, "satellite.catalog")["path"],
        "satellites/iss.tle"
    );
    assert_eq!(
        selected(&before, "satellite.selector"),
        selected(&after, "satellite.selector")
    );
    assert_ne!(frame, rendered(&f));
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    // Unselected OMM is not part of this selection (TLE wins).
    let tle_review = reviewed(&f);
    f.publish(&tle_review);
    fs::write(&omm_path, omm(25544, "181.5204")).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::remove_file(&tle_path).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    // Restoring the original actual selection and bytes restores its review.
    fs::write(&omm_path, omm(25544, "179.5204")).unwrap();
    f.publish(&saved);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    write_icon(&f, [0, 255, 0]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    assert_ne!(frame, rendered(&f));
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        saved
    );
    fs::write(f.0.join("images/sat.png"), "not an image").unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "unsupported or disabled map codec",
    );
}

#[test]
fn six_digit_omm_and_missing_dangling_companion_refuse_without_replacement() {
    let f = Fixture::new("native-six-digit");
    satellite_scene(&f, 123456);
    let omm_path = f.0.join("satellites/iss.omm.csv");
    let tle_path = f.0.join("satellites/iss.tle");
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "missing satellite",
    );
    fs::write(&omm_path, omm(123456, "179.5204")).unwrap();
    let saved = reviewed(&f);
    f.publish(&saved);
    let frame = rendered(&f);
    fs::write(&omm_path, omm(123456, "239.5204")).unwrap();
    assert_ne!(frame, rendered(&f));
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::write(&tle_path, ISS).unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "satellite selector line 1",
    );
    fs::remove_file(&tle_path).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("missing.tle", &tle_path).unwrap();
        refused(
            f.mode(binary(), "review", &["config/reviewed.toml"]),
            "higher-priority satellite companion",
        );
        fs::remove_file(&tle_path).unwrap();
    }
    fs::write(&omm_path, "corrupt\n").unwrap();
    refused(f.mode(binary(), "verify", &[]), "native dependencies");
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        saved
    );
}

fn legacy_receipt(receipt: &[u8]) -> Vec<u8> {
    let raw = std::str::from_utf8(receipt).unwrap();
    let before = raw.split_once(",\"dependencies\":").unwrap().0;
    format!("{}}}\n", before.replace("\"schema\":4", "\"schema\":3")).into_bytes()
}

#[test]
fn old_receipt_without_assets_remains_valid_but_missing_optional_is_bound() {
    let f = Fixture::new("native-old-optional");
    let original = reviewed(&f);
    f.publish(&legacy_receipt(&original));
    assert!(f.mode(binary(), "verify", &[]).status.success());
    let scene = SCENE.replace(
        "[output]",
        "[layers]\noptional_markers=['generated']\n[output]",
    );
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let report = report(&f);
    assert!(selected(&report, "layers.optional_markers")["sha256"].is_null());
    let saved = reviewed(&f);
    f.publish(&legacy_receipt(&saved));
    refused(
        f.mode(binary(), "verify", &[]),
        "legacy receipt does not bind native dependencies",
    );
    f.publish(&saved);
    fs::write(f.0.join("generated"), "# now present\n").unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::remove_file(f.0.join("generated")).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
}

#[test]
fn direct_map_palette_arc_and_nested_marker_icon_are_independently_bound() {
    let f = Fixture::new("native-direct");
    fs::create_dir(f.0.join("images")).unwrap();
    write_icon(&f, [255, 0, 0]);
    fs::write(f.0.join("colors.txt"), "0 220 0 CustomGreen\n").unwrap();
    fs::write(f.0.join("pins"), "0 0 image=sat.png\n").unwrap();
    fs::write(
        f.0.join("arcs"),
        "18 20 61 46 color=CustomGreen thickness=4 spacing=2\n",
    )
    .unwrap();
    let image =
        xplanet_renderer::raster::RgbImage::from_rgb_bytes(16, 8, [80, 60, 130].repeat(128))
            .unwrap();
    xplanet_renderer::png_codec::write_rgb8(fs::File::create(f.0.join("day.png")).unwrap(), &image)
        .unwrap();
    let scene = SCENE
        .replace("[target]", "palette='colors.txt'\n[target]")
        .replace(
            "solid_rgb=[80,100,130]",
            "day='day.png'\n[ layers ]\nmarkers=['pins']\narcs=['arcs']",
        );
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let r = report(&f);
    for (role, path) in [
        ("maps.day", "day.png"),
        ("palette", "colors.txt"),
        ("layers.arcs", "arcs"),
        ("layers.markers", "pins"),
        ("marker.image", "images/sat.png"),
    ] {
        assert_eq!(selected(&r, role)["path"], path);
    }
    let saved = reviewed(&f);
    f.publish(&saved);
    let baseline = rendered(&f);
    fs::write(f.0.join("colors.txt"), "220 0 0 CustomGreen\n").unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    assert_ne!(baseline, rendered(&f));
    fs::write(f.0.join("colors.txt"), "0 220 0 CustomGreen\n").unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    let day = fs::read(f.0.join("day.png")).unwrap();
    fs::write(f.0.join("day.png"), "invalid").unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "Renderer rejected TOML scene",
    );
    fs::write(f.0.join("day.png"), day).unwrap();
    fs::write(
        f.0.join("arcs"),
        "18 20 61 46 color=CustomGreen thickness=2 spacing=2\n",
    )
    .unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}

#[cfg(feature = "freetype-text")]
#[test]
#[ignore = "requires original FreeMonoBold.ttf; set XP_REFERENCE_FONT to the pinned reference font"]
fn native_real_font_bytes_and_selection_are_bound() {
    let f = Fixture::new("native-font");
    satellite_scene(&f, 25544);
    fs::write(f.0.join("satellites/iss.tle"), ISS).unwrap();
    fs::create_dir(f.0.join("fonts")).unwrap();
    let source = std::env::var_os("XP_REFERENCE_FONT").expect("pinned original FreeMonoBold.ttf");
    let font = fs::read(source).unwrap();
    use sha2::{Digest, Sha256};
    assert_eq!(
        format!("{:x}", Sha256::digest(&font)),
        "16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af"
    );
    let local = f.0.join("fonts/FreeMonoBold.ttf");
    fs::write(&local, &font).unwrap();
    fs::write(
        f.0.join("satellites/iss"),
        "25544 \"ISS\" image=sat.png font=FreeMonoBold.ttf fontsize=12\n",
    )
    .unwrap();
    let report = report(&f);
    assert_eq!(
        selected(&report, "satellite.font")["path"],
        "fonts/FreeMonoBold.ttf"
    );
    let saved = reviewed(&f);
    f.publish(&saved);
    assert!(!rendered(&f).is_empty());
    let mut modified = font.clone();
    modified.push(0);
    fs::write(&local, modified).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::write(&local, font).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::write(&local, "not a font").unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "font",
    );
}

#[test]
fn implicit_globe_catalog_appearance_invalidates_static_review() {
    let f = Fixture::new("native-implicit");
    let scene = SCENE.replace("orthographic", "globe");
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let before = report(&f);
    assert!(selected(&before, "layers.stars")["sha256"].is_null());
    let saved = reviewed(&f);
    f.publish(&saved);
    fs::create_dir(f.0.join("stars")).unwrap();
    fs::write(f.0.join("stars/BSC"), "0 0 1\n").unwrap();
    let after = report(&f);
    assert_eq!(selected(&after, "layers.stars")["path"], "stars/BSC");
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}

#[test]
fn native_report_binds_stock_fallback_and_local_shadow() {
    let f = Fixture::new("native-installed");
    let install = Fixture::new("native-installed-package");
    let package = install.0.join("package");
    let bin = package.join("bin");
    let share = package.join("share/xplanet");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&share).unwrap();
    let copy = bin.join(if cfg!(windows) {
        "xplanet.exe"
    } else {
        "xplanet"
    });
    fs::copy(binary(), &copy).unwrap();
    fs::write(share.join("rgb.txt"), "0 220 0 CustomGreen\n").unwrap();
    let scene = SCENE.replace("[target]", "palette='rgb.txt'\n[target]");
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let r = f.mode(&copy, "dependencies", &["config/reviewed.toml"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let r = serde_json::from_slice(&r.stdout).unwrap();
    let palette = selected(&r, "palette");
    assert_eq!(palette["scope"], "installed");
    assert_eq!(palette["path"], "rgb.txt");
    let receipt = f.mode(&copy, "review", &["config/reviewed.toml"]);
    assert!(receipt.status.success());
    f.publish(&receipt.stdout);
    fs::write(f.0.join("rgb.txt"), "0 220 0 CustomGreen\n").unwrap();
    refused(f.mode(&copy, "verify", &[]), "Native dependencies changed");
    fs::remove_file(f.0.join("rgb.txt")).unwrap();
    assert!(f.mode(&copy, "verify", &[]).status.success());
}

#[test]
fn standalone_native_inventory_matches_saved_and_unsaved_drafts_without_desktop_config() {
    use std::{io::Write, process::Stdio};
    let f = Fixture::new("native-portable");
    let scene = f.0.join("config/reviewed.toml");
    let desktop = report(&f);
    fs::remove_file(f.0.join("config/xplanet.toml")).unwrap();
    let run = |path: &Path| {
        let mut command = Command::new(binary());
        command
            .args(["--scene-dependencies-v1", "--scene"])
            .arg(path)
            .arg("--project-root")
            .arg(&f.0);
        command
    };
    let saved = run(&scene).output().unwrap();
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved.stdout).unwrap(),
        desktop
    );
    let json = f.0.join("config/machine.json");
    fs::write(&json, r#"{"schema_version":1,"camera":{"body":"earth","projection":"orthographic"},"clock":{"utc":"2026-12-05T00:00:00Z"},"maps":{"solid_rgb":[80,100,130]},"output":{"width":64,"height":64}}"#).unwrap();
    assert_eq!(run(&json).output().unwrap().stdout, saved.stdout);
    let draft = f.0.join("config/unsaved.toml");
    let mut child = run(&draft)
        .arg("--stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(SCENE.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, saved.stdout);
    assert!(!draft.exists());
}

#[test]
fn native_receipt_and_renderer_share_located_marker_asset_rejection() {
    let f = Fixture::new("located-marker-asset");
    fs::create_dir(f.0.join("images")).unwrap();
    fs::create_dir(f.0.join("markers")).unwrap();
    fs::write(
        f.0.join("config/reviewed.toml"),
        SCENE.replace("[output]", "[layers]\nmarkers=['markers/pins']\n[output]"),
    )
    .unwrap();
    let rows = f.0.join("markers/pins");
    fs::write(
        &rows,
        "# first\n\n9000 9000 position=absolute image=sat.png\n",
    )
    .unwrap();
    write_icon(&f, [255, 0, 0]);
    let before = report(&f);
    assert_eq!(selected(&before, "marker.image")["path"], "images/sat.png");
    let previous = reviewed(&f);
    f.publish(&previous);
    // The row is hidden, but explicit malformed dependencies still invalidate
    // both the existing receipt and a fresh review with source provenance.
    fs::write(f.0.join("images/sat.png"), b"not an image").unwrap();
    refused(f.mode(binary(), "verify", &[]), "pins:3:");
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "pins:3:",
    );
    refused(
        f.mode(binary(), "dependencies", &["config/reviewed.toml"]),
        "pins:3:",
    );
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        previous
    );
    write_icon(&f, [255, 0, 0]);
    assert!(f.mode(binary(), "verify", &[]).status.success());
}

#[test]
fn native_receipt_binds_named_marker_rows_and_rechecks_ephemeris() {
    let f = Fixture::new("named-marker-position");
    fs::create_dir(f.0.join("markers")).unwrap();
    let scene = SCENE.replace("[output]", "[layers]\nmarkers=['markers/pins']\n[output]");
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    let rows = f.0.join("markers/pins");
    fs::write(&rows, "position=sun color=0xFF00FF\n").unwrap();
    let before = report(&f);
    assert_eq!(selected(&before, "layers.markers")["path"], "markers/pins");
    let receipt = reviewed(&f);
    f.publish(&receipt);
    fs::write(&rows, "# first\n\nposition=earth\n").unwrap();
    refused(f.mode(binary(), "verify", &[]), "pins:3:");
    refused(
        f.mode(binary(), "dependencies", &["config/reviewed.toml"]),
        "same host body",
    );
    fs::write(&rows, "position=pluto\n").unwrap();
    fs::write(
        f.0.join("config/reviewed.toml"),
        scene.replace("2026-12-05T00:00:00Z", "2200-01-01T00:00:00Z"),
    )
    .unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "no ephemeris geometry",
    );
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        receipt
    );
}

#[path = "support/rayleigh.rs"]
mod rayleigh_fixture;

#[test]
fn native_receipt_binds_active_shared_atmospheres_and_optional_phase() {
    let f = Fixture::new("rayleigh");
    rayleigh_fixture::fixture(&f.0).unwrap();
    let scene = SCENE.replace("orthographic", "globe")
        + "\n[lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=1\n[system.bodies.moon.lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=2\n[system.bodies.mars.lighting.rayleigh]\nrecipe='missing.recipe'\nscale=0\n";
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    let inventory = report(&f);
    let entries = inventory["entries"].as_array().unwrap();
    assert_eq!(
        entries
            .iter()
            .filter(|e| e["role"] == "rayleigh.recipe")
            .count(),
        1
    );
    assert_eq!(
        entries
            .iter()
            .filter(|e| e["role"] == "rayleigh.table")
            .count(),
        274
    );
    let optional = entries
        .iter()
        .find(|e| e["path"] == "scattering/limb181.bin")
        .unwrap();
    assert!(optional["sha256"].is_null());
    assert!(optional["size"].is_null());
    assert!(entries.iter().all(|e| e["path"] != "missing.recipe"));
    f.publish(&reviewed(&f));
    assert!(f.mode(binary(), "verify", &[]).status.success());
    let phase = f.0.join("scattering/disk091.bin");
    let original = fs::read(&phase).unwrap();
    fs::write(&phase, rayleigh_fixture::binary_phase(0.9)).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::write(&phase, &original).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::write(f.0.join("scattering/limb181.bin"), &original).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}

#[test]
fn norad_camera_receipt_is_bound_to_catalog_contents() {
    let f = Fixture::new("camera-catalog");
    let scene = SCENE.replace("orthographic", "globe").replace(
        "[clock]",
        "observer_norad_id=25544\nnorad_catalog=\"iss.omm.csv\"\n[clock]",
    );
    let catalog = concat!(
        "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,",
        "RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n",
        "Test object,25544,2026-12-05T00:00:00Z,15.66405366,0.0006431,",
        "51.6297,78.4979,344.6528,119.5204,0,0,0\n",
    );
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    fs::write(f.0.join("iss.omm.csv"), catalog).unwrap();
    let review = f.mode(binary(), "review", &["config/reviewed.toml"]);
    assert!(review.status.success(), "{review:?}");
    let manifest = report(&f);
    let entry = selected(&manifest, "camera.norad_catalog");
    assert_eq!(entry["path"], "iss.omm.csv");
    assert_eq!(entry["sha256"].as_str().unwrap().len(), 64);
    f.publish(&review.stdout);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::write(
        f.0.join("iss.omm.csv"),
        catalog.replace("119.5204", "129.5204"),
    )
    .unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}
