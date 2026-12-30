//! Exercise the exact CLI protocol, independent of the launcher/runtime.
use std::{
    fs,
    path::{Path, PathBuf},
    io::Write,
    process::{Command, Output, Stdio},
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
        self.protocol(bin, "--toml-handoff-v2", mode, args)
    }
    fn protocol(&self, bin: &Path, protocol: &str, mode: &str, args: &[&str]) -> Output {
        support::output_after_copy(
            Command::new(bin)
                .arg(protocol)
                .arg(mode)
                .arg(&self.0)
                .args(args),
        )
        .unwrap()
    }
    fn verify_review(&self, bin: &Path, protocol: &str, raw: &[u8]) -> Output {
        let mut child = Command::new(bin)
            .args([protocol, "verify-review"])
            .arg(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(raw).unwrap();
        child.wait_with_output().unwrap()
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
    let partial = reviewed(&f);
    assert_ne!(partial, saved);
    rendered(&f);
}

#[test]
fn six_digit_omm_and_missing_dangling_companion_refuse_without_replacement() {
    let f = Fixture::new("native-six-digit");
    satellite_scene(&f, 123456);
    let omm_path = f.0.join("satellites/iss.omm.csv");
    let tle_path = f.0.join("satellites/iss.tle");
    let missing = report(&f);
    assert_eq!(
        missing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["role"] == "satellite.catalog" && e["sha256"].is_null())
            .count(),
        2
    );
    let partial = reviewed(&f);
    f.publish(&partial);
    rendered(&f);
    fs::write(&omm_path, omm(123456, "179.5204")).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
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
    assert_ne!(reviewed(&f), saved);
    fs::remove_file(&tle_path).unwrap();
    #[cfg(unix)]
    {
        let omm_frame = rendered(&f);
        std::os::unix::fs::symlink("missing.tle", &tle_path).unwrap();
        assert_eq!(rendered(&f), omm_frame);
        refused(
            f.mode(binary(), "review", &["config/reviewed.toml"]),
            "higher-priority satellite companion",
        );
        fs::remove_file(&tle_path).unwrap();
    }
    fs::write(&omm_path, "corrupt\n").unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        saved
    );
}

const V1: &str = "--toml-handoff-v1";
const V2: &str = "--toml-handoff-v2";

#[cfg(feature = "cspice")]
#[test]
fn v1_receipt_refuses_changed_explicit_spice_kernel() {
    let f = Fixture::new("v1-kernel");
    let kernel = f.0.join("target.bsp");
    let original = include_bytes!("fixtures/spice-annotation-target.bsp");
    fs::write(&kernel, original).unwrap();
    // Exercise a real explicitly loaded kernel using the synthetic annotation
    // fixture and its covered epoch, with no external download.
    fs::write(
        f.0.join("annotation.txt"),
        "-32 {} relative_to=399 color=0xff0000 symbolsize=4\n",
    )
    .unwrap();
    let scene = SCENE
        .replace("2026-12-05T00:00:00Z", "2000-01-01T12:00:00Z")
        .replace("projection=\"orthographic\"", "projection=\"rectangular\"")
        + "\n[layers]\nspice_annotations=['annotation.txt']\n[spice]\nkernels=['target.bsp']\nbodies=[]\n";
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let review = f.protocol(binary(), V1, "review", &["config/reviewed.toml"]);
    assert!(review.status.success(), "{review:?}");
    let receipt: serde_json::Value = serde_json::from_slice(&review.stdout).unwrap();
    assert_eq!(receipt["schema"], 3);
    assert_eq!(receipt["kernels"].as_array().unwrap().len(), 1);
    f.publish(&review.stdout);
    assert!(f.protocol(binary(), V1, "verify", &[]).status.success());
    assert!(f
        .verify_review(binary(), V1, &review.stdout)
        .status
        .success());
    // Change the bytes of a still-present ordinary file after review.
    let mut changed = original.to_vec();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    fs::write(&kernel, &changed).unwrap();
    refused(f.protocol(binary(), V1, "verify", &[]), "review");
    refused(f.verify_review(binary(), V1, &review.stdout), "review");
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        review.stdout
    );
}

#[test]
fn separate_protocols_never_downgrade_and_only_v2_binds_mutable_assets() {
    let f = Fixture::new("native-old-optional");
    let scene = SCENE.replace(
        "[output]",
        "[layers]\noptional_markers=['generated']\n[output]",
    );
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let report = report(&f);
    assert!(selected(&report, "layers.optional_markers")["sha256"].is_null());
    let legacy = f.protocol(binary(), V1, "review", &["config/reviewed.toml"]);
    assert!(legacy.status.success(), "{legacy:?}");
    let json: serde_json::Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(json["schema"], 3);
    assert!(json.get("dependencies").is_none());
    assert!(json["source"].get("identity").is_none());
    let native = reviewed(&f);
    for (protocol, receipt, other) in [(V1, &legacy.stdout, V2), (V2, &native, V1)] {
        f.publish(receipt);
        assert!(f
            .protocol(binary(), protocol, "verify", &[])
            .status
            .success());
        assert!(f
            .verify_review(binary(), protocol, receipt)
            .status
            .success());
        refused(
            f.protocol(binary(), other, "verify", &[]),
            "Invalid TOML handoff receipt",
        );
        refused(
            f.verify_review(binary(), other, receipt),
            "Invalid TOML handoff receipt",
        );
    }
    refused(
        f.protocol(binary(), V1, "dependencies", &["config/reviewed.toml"]),
        "expected --toml-handoff-v1",
    );
    fs::write(f.0.join("generated"), "# now present\n").unwrap();
    f.publish(&native);
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    refused(
        f.verify_review(binary(), V2, &native),
        "Native dependencies changed",
    );
    f.publish(&legacy.stdout);
    assert!(f.protocol(binary(), V1, "verify", &[]).status.success());
    assert!(f
        .verify_review(binary(), V1, &legacy.stdout)
        .status
        .success());
    fs::remove_file(f.0.join("generated")).unwrap();
    assert!(f.verify_review(binary(), V2, &native).status.success());
    // A caller may not remove v2's digest to gain a weaker verification.
    let mut unbound: serde_json::Value = serde_json::from_slice(&native).unwrap();
    unbound.as_object_mut().unwrap().remove("dependencies");
    let mut raw = serde_json::to_vec(&unbound).unwrap();
    raw.push(b'\n');
    refused(
        f.verify_review(binary(), V2, &raw),
        "Invalid TOML handoff receipt",
    );
}

#[test]
fn v1_schema_three_works_with_real_maps_and_does_not_bind_map_bytes() {
    let f = Fixture::new("legacy-assets");
    fs::create_dir(f.0.join("images")).unwrap();
    let write = |color: [u8; 3]| {
        let image =
            xplanet_renderer::raster::RgbImage::from_rgb_bytes(16, 8, color.repeat(128)).unwrap();
        xplanet_renderer::png_codec::write_rgb8(
            fs::File::create(f.0.join("images/earth.png")).unwrap(),
            &image,
        )
        .unwrap();
    };
    write([80, 100, 130]);
    fs::write(
        f.0.join("config/reviewed.toml"),
        SCENE.replace("solid_rgb=[80,100,130]", "day='images/earth.png'"),
    )
    .unwrap();
    let legacy = f.protocol(binary(), V1, "review", &["config/reviewed.toml"]);
    assert!(legacy.status.success(), "{legacy:?}");
    let native = reviewed(&f);
    write([81, 100, 130]);
    f.publish(&legacy.stdout);
    assert!(f.protocol(binary(), V1, "verify", &[]).status.success());
    assert!(f
        .verify_review(binary(), V1, &legacy.stdout)
        .status
        .success());
    refused(
        f.verify_review(binary(), V2, &native),
        "Native dependencies changed",
    );
    fs::write(f.0.join("config/reviewed.toml"), SCENE).unwrap();
    refused(
        f.protocol(binary(), V1, "verify", &[]),
        "Stale TOML Configurator review",
    );
}

#[cfg(unix)]
#[test]
fn legacy_protocol_preserves_deployed_linked_map_review() {
    let f = Fixture::new("legacy-linked-assets");
    fs::create_dir(f.0.join("images")).unwrap();
    let image =
        xplanet_renderer::raster::RgbImage::from_rgb_bytes(16, 8, [80, 100, 130].repeat(128))
            .unwrap();
    xplanet_renderer::png_codec::write_rgb8(
        fs::File::create(f.0.join("images/day.png")).unwrap(),
        &image,
    )
    .unwrap();
    std::os::unix::fs::symlink("day.png", f.0.join("images/alias.png")).unwrap();
    fs::write(
        f.0.join("config/reviewed.toml"),
        SCENE.replace("solid_rgb=[80,100,130]", "day='images/alias.png'"),
    )
    .unwrap();
    let legacy = f.protocol(binary(), V1, "review", &["config/reviewed.toml"]);
    assert!(legacy.status.success(), "{legacy:?}");
    f.publish(&legacy.stdout);
    assert!(f.protocol(binary(), V1, "verify", &[]).status.success());
    assert!(f
        .verify_review(binary(), V1, &legacy.stdout)
        .status
        .success());
}

#[test]
fn companion_named_marker_receipt_preflights_host_and_binds_image() {
    let f = Fixture::new("companion-named-marker");
    fs::create_dir(f.0.join("images")).unwrap();
    write_icon(&f, [128, 128, 128]);
    fs::write(f.0.join("named"), "position=saturn image=sat.png\n").unwrap();
    let scene = SCENE.replace("orthographic", "globe")
        + "\n[system.bodies.moon.layers]\nmarkers=['named']\n";
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let before = report(&f);
    assert_eq!(
        selected(&before, "system.moon.layers.markers")["path"],
        "named"
    );
    assert_eq!(selected(&before, "marker.image")["path"], "images/sat.png");
    f.publish(&reviewed(&f));
    write_icon(&f, [64, 192, 128]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Stale TOML Configurator review",
    );
    fs::write(f.0.join("named"), "position=moon image=sat.png\n").unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "same host body",
    );
}

#[cfg(feature = "freetype-text")]
#[test]
#[ignore = "requires original FreeMonoBold.ttf; set XP_REFERENCE_FONT to the pinned reference font"]
fn sky_marker_text_inherits_status_font_and_binds_selected_bytes() {
    let f = Fixture::new("sky-label-status-font");
    fs::create_dir(f.0.join("fonts")).unwrap();
    let font =
        fs::read(std::env::var_os("XP_REFERENCE_FONT").expect("pinned original FreeMonoBold.ttf"))
            .unwrap();
    use sha2::{Digest, Sha256};
    assert_eq!(
        format!("{:x}", Sha256::digest(&font)),
        "16e5f1b5f769bb438800e293ed303e16bde830a0ee760a547206e999420704af"
    );
    fs::write(f.0.join("fonts/FreeMonoBold.ttf"), &font).unwrap();
    let selector = f.0.join("sky");
    let row = "40 30 position=absolute image=none {Sky label} color=0xff5500";
    // A native status font is stored as a resolved path. The row must not
    // reinterpret that renderer-owned path as an explicit absolute asset.
    let scene=SCENE.replace("orthographic","globe").replace("width=64","width=320").replace("height=64","height=200") + "\n[layers]\nstar_frequency=0\nsky_markers=['sky']\n[label]\nfont='fonts/FreeMonoBold.ttf'\noffset='+1+1'\ncolor_rgb=[255,255,255]\nsize=12\ndate_format='%Y-%m-%d'\n";
    let scene_path = f.0.join("config/reviewed.toml");
    fs::write(&scene_path, scene).unwrap();
    fs::write(&selector, format!("{row}\n")).unwrap();
    let validate = || {
        Command::new(binary())
            .args(["--validate", "--scene"])
            .arg(&scene_path)
            .arg("--project-root")
            .arg(&f.0)
            .output()
            .unwrap()
    };
    assert!(validate().status.success());
    let bound = report(&f);
    assert_eq!(
        selected(&bound, "marker.font")["path"],
        "fonts/FreeMonoBold.ttf"
    );
    let inherited = rendered(&f);
    fs::write(&selector, format!("{row} font=fonts/FreeMonoBold.ttf\n")).unwrap();
    assert_eq!(rendered(&f), inherited);
    fs::write(&selector, "# omitted marker\n").unwrap();
    assert_ne!(rendered(&f), inherited);
    fs::write(&selector, format!("{row}\n")).unwrap();
    f.publish(&reviewed(&f));
    let mut changed = font;
    changed.push(0);
    fs::write(f.0.join("fonts/FreeMonoBold.ttf"), changed).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}

#[test]
fn sky_marker_receipt_binds_selector_and_icon() {
    let f = Fixture::new("sky-marker");
    fs::create_dir(f.0.join("images")).unwrap();
    write_icon(&f, [255, 0, 0]);
    fs::write(f.0.join("sky"), "20 30 position=absolute image=sat.png\n").unwrap();
    let scene = SCENE.replace("orthographic", "globe") + "\n[layers]\nsky_markers=['sky']\n";
    fs::write(f.0.join("config/reviewed.toml"), scene).unwrap();
    let bound = report(&f);
    assert_eq!(selected(&bound, "layers.sky_markers")["path"], "sky");
    assert_eq!(selected(&bound, "marker.image")["path"], "images/sat.png");
    f.publish(&reviewed(&f));
    write_icon(&f, [0, 255, 0]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Stale TOML Configurator review",
    );
}

#[test]
fn companion_satellite_dependencies_are_bound_and_invalidated() {
    let f = Fixture::new("companion-satellite");
    satellite_scene(&f, 25544);
    fs::write(f.0.join("satellites/iss.tle"), ISS).unwrap();
    let scene = f.0.join("config/reviewed.toml");
    let content = fs::read_to_string(&scene)
        .unwrap()
        .replace("body=\"earth\"", "body=\"moon\"")
        .replace("[layers]\nsatellites=['satellites/iss']\n", "")
        + "\n[system.bodies.earth.layers]\nsatellites=['satellites/iss']\n";
    fs::write(scene, content).unwrap();
    let bound = report(&f);
    assert_eq!(
        selected(&bound, "satellite.selector")["path"],
        "satellites/iss"
    );
    assert_eq!(
        selected(&bound, "satellite.catalog")["path"],
        "satellites/iss.tle"
    );
    assert_eq!(
        selected(&bound, "satellite.image")["path"],
        "images/sat.png"
    );
    f.publish(&reviewed(&f));
    write_icon(&f, [0, 255, 0]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Stale TOML Configurator review",
    );
}

#[cfg(unix)]
#[test]
fn live_satellite_links_follow_deployed_behavior_but_static_review_refuses() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("legacy-live-satellite-links");
    let outside = Fixture::new("outside-satellite-links");
    satellite_scene(&f, 25544);
    let scene = f.0.join("config/reviewed.toml");
    let content = fs::read_to_string(&scene).unwrap().replace(
        "satellites=['satellites/iss']",
        "satellites=['satellites/iss']\narcs=['arcs/line']",
    );
    fs::create_dir(f.0.join("arcs")).unwrap();
    fs::write(f.0.join("arcs/line"), "0 0 0 45 color=0xff0000\n").unwrap();
    fs::write(&scene, &content).unwrap();
    let selector = f.0.join("satellites/iss");
    let catalog = f.0.join("satellites/iss.tle");
    let external_selector = outside.0.join("selector");
    let external_catalog = outside.0.join("catalog");
    fs::write(&catalog, ISS).unwrap();
    fs::copy(&selector, &external_selector).unwrap();
    fs::copy(&catalog, &external_catalog).unwrap();
    let active = rendered(&f);
    let saved = reviewed(&f);
    f.publish(&saved);
    let live_validation = || {
        let result = Command::new(binary())
            .args(["--validate", "--scene"])
            .arg(&scene)
            .arg("--project-root")
            .arg(&f.0)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result
    };
    // Native static review must still permit contained satellite aliases and
    // bind their resolved paths, without changing the live selection.
    fs::create_dir(f.0.join("feed")).unwrap();
    for (logical, real) in [(&selector, "selector"), (&catalog, "catalog")] {
        let local = f.0.join("feed").join(real);
        fs::copy(logical, &local).unwrap();
        fs::remove_file(logical).unwrap();
        symlink(&local, logical).unwrap();
    }
    let bound = report(&f);
    assert_eq!(
        selected(&bound, "satellite.selector")["resolved_path"],
        "feed/selector"
    );
    assert_eq!(
        selected(&bound, "satellite.catalog")["resolved_path"],
        "feed/catalog"
    );
    reviewed(&f);
    live_validation();
    assert_eq!(rendered(&f), active);
    // Independently link the selector and orbital catalog, then both.
    for (selector_link, catalog_link) in [(true, false), (false, true), (true, true)] {
        for (linked, logical, external) in [
            (selector_link, &selector, &external_selector),
            (catalog_link, &catalog, &external_catalog),
        ] {
            fs::remove_file(logical).unwrap();
            if linked {
                symlink(external, logical).unwrap();
            } else {
                fs::copy(external, logical).unwrap();
            }
        }
        live_validation();
        assert_eq!(rendered(&f), active);
        let legacy = f.protocol(binary(), V1, "review", &["config/reviewed.toml"]);
        assert!(legacy.status.success(), "{legacy:?}");
        assert!(f
            .verify_review(binary(), V1, &legacy.stdout)
            .status
            .success());
        for mode in ["dependencies", "review"] {
            refused(
                f.mode(binary(), mode, &["config/reviewed.toml"]),
                "outside its declared root",
            );
        }
        refused(
            f.mode(binary(), "verify", &[]),
            "Could not verify native dependencies",
        );
    }
    fs::remove_file(&selector).unwrap();
    fs::copy(&external_selector, &selector).unwrap();
    fs::remove_file(&catalog).unwrap();
    let absent = rendered(&f);
    assert_ne!(absent, active, "satellite layer must visibly contribute");
    symlink(outside.0.join("missing.tle"), &catalog).unwrap();
    let result = live_validation();
    assert!(String::from_utf8_lossy(&result.stdout).contains("Cannot find TLE or OMM"));
    let partial = Command::new(binary())
        .args(["--scene"])
        .arg(&scene)
        .arg("--project-root")
        .arg(&f.0)
        .args(["--output", "-"])
        .output()
        .unwrap();
    assert!(partial.status.success(), "{partial:?}");
    assert_eq!(partial.stdout, absent);
    assert!(String::from_utf8_lossy(&partial.stderr).contains("Can't load TLE or OMM"));
    assert!(f
        .protocol(binary(), V1, "review", &["config/reviewed.toml"])
        .status
        .success());
    for mode in ["dependencies", "review"] {
        refused(
            f.mode(binary(), mode, &["config/reviewed.toml"]),
            "dangling, cyclic or unresolved",
        );
    }
    refused(
        f.mode(binary(), "verify", &[]),
        "Could not verify native dependencies",
    );
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        saved
    );
}

#[test]
fn legacy_satellite_receipt_remains_valid_after_catalog_refresh() {
    let f = Fixture::new("legacy-catalog");
    satellite_scene(&f, 25544);
    fs::write(f.0.join("satellites/iss.tle"), ISS).unwrap();
    let legacy = f.protocol(binary(), V1, "review", &["config/reviewed.toml"]);
    assert!(legacy.status.success(), "{legacy:?}");
    let native = reviewed(&f);
    fs::write(
        f.0.join("satellites/iss.tle"),
        ISS.replace("ISS (ZARYA)", "NEW STATION"),
    )
    .unwrap();
    f.publish(&legacy.stdout);
    assert!(f.protocol(binary(), V1, "verify", &[]).status.success());
    assert!(f
        .verify_review(binary(), V1, &legacy.stdout)
        .status
        .success());
    refused(
        f.verify_review(binary(), V2, &native),
        "Native dependencies changed",
    );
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
    // The damaged data is stamped, draws no icon, and invalidates the old
    // review. A fresh review accepts the genuinely available partial frame.
    fs::write(f.0.join("images/sat.png"), b"not an image").unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    assert_ne!(reviewed(&f), previous);
    assert_ne!(report(&f), before);
    rendered(&f);
    // Missing required data remains a located refusal, even hidden.
    fs::remove_file(f.0.join("images/sat.png")).unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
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
fn native_optional_missing_icons_and_selectors_are_bound() {
    let f = Fixture::new("missing-live-overlays");
    satellite_scene(&f, 25544);
    fs::remove_file(f.0.join("satellites/iss")).unwrap();
    fs::remove_file(f.0.join("images/sat.png")).unwrap();
    fs::create_dir(f.0.join("markers")).unwrap();
    fs::write(f.0.join("markers/live"), "20 40 image=sat.png\n").unwrap();
    let path = f.0.join("config/reviewed.toml");
    let scene = fs::read_to_string(&path)
        .unwrap()
        .replace("[layers]", "[layers]\noptional_markers=['markers/live']");
    fs::write(&path, scene).unwrap();
    let entries = report(&f)["entries"].as_array().unwrap().clone();
    for (role, count) in [
        ("marker.image", 2),
        ("satellite.selector", 1),
        ("satellite.catalog", 2),
    ] {
        assert_eq!(
            entries
                .iter()
                .filter(|e| e["role"] == role && e["sha256"].is_null())
                .count(),
            count
        );
    }
    let receipt = reviewed(&f);
    f.publish(&receipt);
    rendered(&f);
    write_icon(&f, [255, 0, 0]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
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

#[cfg(unix)]
#[test]
fn rayleigh_receipt_binds_linked_recipe_parent_table_and_optional_phase() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("linked-rayleigh");
    rayleigh_fixture::fixture(&f.0).unwrap();
    let scene = SCENE.replace("orthographic", "globe")
        + "\n[lighting.rayleigh]\nrecipe='air/earth.recipe'\nscale=1\n";
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    fs::rename(f.0.join("scattering/earth.recipe"), f.0.join("recipe-copy")).unwrap();
    symlink("../recipe-copy", f.0.join("scattering/earth.recipe")).unwrap();
    symlink("scattering", f.0.join("air")).unwrap();
    let phase = f.0.join("scattering/disk091.bin");
    let original = fs::read(&phase).unwrap();
    fs::rename(&phase, f.0.join("phase-copy")).unwrap();
    symlink("../phase-copy", &phase).unwrap();
    let entries = report(&f)["entries"].as_array().unwrap().clone();
    for (logical, resolved) in [
        ("air/earth.recipe", "recipe-copy"),
        ("air/disk091.bin", "phase-copy"),
        ("air/limb181.bin", "scattering/limb181.bin"),
    ] {
        let entry = entries.iter().find(|e| e["path"] == logical).unwrap();
        assert_eq!(entry["resolved_path"], resolved);
        assert_eq!(entry["sha256"].is_null(), logical.ends_with("limb181.bin"));
    }
    f.publish(&reviewed(&f));
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::write(f.0.join("phase-other"), &original).unwrap();
    fs::remove_file(&phase).unwrap();
    symlink("../phase-other", &phase).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::remove_file(&phase).unwrap();
    symlink("../phase-copy", &phase).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    let optional = f.0.join("scattering/limb181.bin");
    symlink("missing", &optional).unwrap();
    assert!(!f.mode(binary(), "verify", &[]).status.success());
    fs::remove_file(&optional).unwrap();
    fs::write(&optional, &original).unwrap();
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
        "observer_norad_id=25544\nnorad_catalog=\"iss.omm.csv\"\nlight_time=true\n[clock]",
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

#[cfg(unix)]
#[test]
fn contained_camera_catalog_alias_uses_declared_format_and_binds_target() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("camera-catalog-link");
    let outside = Fixture::new("camera-catalog-outside");
    let scene = SCENE.replace("orthographic", "globe").replace(
        "[clock]",
        "observer_norad_id=25544\nnorad_catalog='selected.omm.csv'\n[clock]",
    );
    let catalog = omm(25544, "119.5204").replace("2004-01-05T12:40:00Z", "2026-12-05T00:00:00Z");
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    fs::write(f.0.join("selected.omm.csv"), &catalog).unwrap();
    let direct = rendered(&f);
    fs::rename(f.0.join("selected.omm.csv"), f.0.join("actual-data")).unwrap();
    fs::write(f.0.join("other-data"), &catalog).unwrap();
    fs::write(outside.0.join("outside"), &catalog).unwrap();
    let link = f.0.join("selected.omm.csv");
    symlink("actual-data", &link).unwrap();
    assert_eq!(direct, rendered(&f));
    let manifest = report(&f);
    let entry = selected(&manifest, "camera.norad_catalog");
    assert_eq!(entry["path"], "selected.omm.csv");
    assert_eq!(entry["resolved_path"], "actual-data");
    let saved = reviewed(&f);
    f.publish(&saved);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::remove_file(&link).unwrap();
    symlink("other-data", &link).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    assert_eq!(direct, rendered(&f));
    fs::write(f.0.join("other-data"), "bad catalog").unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "camera.norad_catalog",
    );
    fs::remove_file(&link).unwrap();
    symlink(outside.0.join("outside"), link).unwrap();
    for op in ["review", "dependencies"] {
        refused(
            f.mode(binary(), op, &["config/reviewed.toml"]),
            "camera.norad_catalog",
        );
    }
    let out = Command::new(binary())
        .args(["--scene"])
        .arg(f.0.join("config/reviewed.toml"))
        .args(["--project-root"])
        .arg(&f.0)
        .args(["--output", "-"])
        .output()
        .unwrap();
    refused(out, "camera.norad_catalog");
}

#[cfg(unix)]
#[test]
fn contained_sky_arc_alias_snapshot_binds_compiled_bytes_and_absence() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("sky-arc-link");
    let scene = SCENE.replace("orthographic", "globe").replace(
        "[output]",
        "[layers]\nstars='empty-stars'\nstar_frequency=0\nsky_arcs=['sky-link']\n[output]",
    );
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    fs::write(f.0.join("empty-stars"), "").unwrap();
    let rows = "0 1 0 2 color=0xFF00FF\n";
    fs::write(f.0.join("sky-one"), rows).unwrap();
    fs::write(f.0.join("sky-two"), rows).unwrap();
    let link = f.0.join("sky-link");
    symlink("sky-one", &link).unwrap();
    let doc =
        xplanet_renderer::SceneDocument::load_in_project(&f.0.join("config/reviewed.toml"), &f.0)
            .unwrap();
    let request = doc.request().unwrap();
    let report1 = report(&f);
    let entry = selected(&report1, "layers.sky_arcs");
    assert_eq!(entry["path"], "sky-link");
    assert_eq!(entry["resolved_path"], "sky-one");
    let saved = reviewed(&f);
    f.publish(&saved);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::remove_file(&link).unwrap();
    symlink("sky-two", &link).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    assert!(request.render().is_err());
    assert!(doc.dependency_inventory().is_err());
    let fresh =
        xplanet_renderer::SceneDocument::load_in_project(&f.0.join("config/reviewed.toml"), &f.0)
            .unwrap();
    let request = fresh.request().unwrap();
    fs::write(f.0.join("sky-two"), rows.replace("0xFF00FF", "0x00FFFF")).unwrap();
    assert!(request.render().is_err());
    assert!(fresh.dependency_inventory().is_err());
    fs::remove_file(&link).unwrap();
    symlink("missing-file", &link).unwrap();
    refused(
        f.mode(binary(), "review", &["config/reviewed.toml"]),
        "layers.sky_arcs",
    );
    fs::remove_file(&link).unwrap();
    let absent = report(&f);
    assert!(selected(&absent, "layers.sky_arcs")["sha256"].is_null());
    let absent_receipt = reviewed(&f);
    f.publish(&absent_receipt);
    symlink("sky-one", &link).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}

#[test]
fn body_ground_layers_bind_hidden_sources_and_row_assets() {
    let f = Fixture::new("body-ground-layers");
    fs::create_dir(f.0.join("images")).unwrap();
    fs::create_dir(f.0.join("markers")).unwrap();
    let scene = format!("{SCENE}\n[system.bodies.moon.layers]\nmarkers=['markers/pins','markers/absent']\narcs=['markers/arc']\n");
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    let pins = f.0.join("markers/pins");
    let arc = f.0.join("markers/arc");
    fs::write(&pins, "# comment\n13 25 image=sat.png\n").unwrap();
    fs::write(&arc, "18 20 61 46 color=0xff0000\n").unwrap();
    write_icon(&f, [255, 0, 0]);
    let inventory = report(&f);
    let entries = inventory["entries"].as_array().unwrap();
    for (role, path) in [
        ("system.moon.layers.markers", "markers/pins"),
        ("system.moon.layers.arcs", "markers/arc"),
        ("marker.image", "images/sat.png"),
    ] {
        assert!(entries.iter().any(|entry| entry["role"] == role
            && entry["path"] == path
            && entry["sha256"].is_string()));
    }
    assert!(entries
        .iter()
        .any(|entry| entry["role"] == "system.moon.layers.markers"
            && entry["path"] == "markers/absent"
            && entry["sha256"].is_null()));
    let previous = reviewed(&f);
    f.publish(&previous);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::write(f.0.join("markers/absent"), "13 25 image=sat.png\n").unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::remove_file(f.0.join("markers/absent")).unwrap();
    write_icon(&f, [0, 0, 255]);
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    write_icon(&f, [255, 0, 0]);
    fs::write(&pins, "# comment\n13 25 image=missing.png\n").unwrap();
    for mode in ["dependencies", "review"] {
        refused(f.mode(binary(), mode, &["config/reviewed.toml"]), "pins:2:");
    }
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        previous
    );
    fs::write(f.0.join("scene.toml"), &scene).unwrap();
    let out = Command::new(binary())
        .args(["--scene"])
        .arg(f.0.join("scene.toml"))
        .args(["--output", "-"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("pins:2:"));
}

#[cfg(feature = "freetype-text")]
#[test]
#[ignore = "requires original FreeMonoBold.ttf; set XP_REFERENCE_FONT to the pinned reference font"]
fn body_annotation_font_review_binds_hidden_owner_and_actual_marker_font() {
    let f = Fixture::new("hidden-body-font");
    fs::create_dir(f.0.join("fonts")).unwrap();
    fs::create_dir(f.0.join("markers")).unwrap();
    let font = std::env::var_os("XP_REFERENCE_FONT").expect("pinned original FreeMonoBold.ttf");
    let file = f.0.join("fonts/body.ttf");
    fs::copy(font, &file).unwrap();
    let scene=format!("{SCENE}\n[system.defaults.annotation]\nbody_label_max_radius_px=0\n[system.bodies.moon.annotation]\nmarker_font='fonts/body.ttf'\nmarker_font_size=18\n[system.bodies.moon.layers]\nmarkers=['markers/pins']\n");
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    fs::write(f.0.join("markers/pins"), "13 25 \"Hidden\"\n").unwrap();
    let inventory = report(&f);
    assert_eq!(
        selected(&inventory, "system.moon.annotation.marker_font")["path"],
        "fonts/body.ttf"
    );
    assert_eq!(
        selected(&inventory, "marker.font")["path"],
        "fonts/body.ttf"
    );
    let previous = reviewed(&f);
    f.publish(&previous);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    let saved = fs::read(&file).unwrap();
    fs::write(&file, b"broken font").unwrap();
    for mode in ["dependencies", "review"] {
        refused(
            f.mode(binary(), mode, &["config/reviewed.toml"]),
            "marker_font",
        );
    }
    refused(f.mode(binary(), "verify", &[]), "marker_font");
    fs::write(&file, saved).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
}

#[cfg(unix)]
#[test]
fn native_static_review_binds_internal_leaf_parent_and_absent_link_selections() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("linked-data");
    let real = f.0.join("real-images");
    fs::create_dir(&real).unwrap();
    symlink("real-images", f.0.join("images")).unwrap();
    fs::create_dir(f.0.join("markers")).unwrap();
    fs::create_dir(f.0.join("arcs")).unwrap();
    write_icon(&f, [40, 150, 230]);
    fs::copy(real.join("sat.png"), real.join("day-a.png")).unwrap();
    fs::copy(real.join("sat.png"), real.join("day-b.png")).unwrap();
    fs::copy(real.join("sat.png"), real.join("moon-source.png")).unwrap();
    symlink("day-a.png", real.join("earth.png")).unwrap();
    symlink("moon-source.png", real.join("moon.jpg")).unwrap();
    fs::write(f.0.join("markers/actual"), "13 25 image=images/sat.png\n").unwrap();
    symlink("actual", f.0.join("markers/pins")).unwrap();
    fs::write(f.0.join("arcs/actual"), "0 0 0 15 color=0xff0000\n").unwrap();
    symlink("actual", f.0.join("arcs/line")).unwrap();
    let scene = SCENE
        .replace("orthographic", "globe")
        .replace("solid_rgb=[80,100,130]", "day='images/earth.png'")
        + "\n[layers]\nmarkers=['markers/pins']\narcs=['arcs/line']\nstar_frequency=0\n";
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    let inventory = report(&f);
    for (role, logical, resolved) in [
        ("maps.day", "images/earth.png", "real-images/day-a.png"),
        (
            "system.moon.day",
            "images/moon.jpg",
            "real-images/moon-source.png",
        ),
        ("layers.markers", "markers/pins", "markers/actual"),
        ("layers.arcs", "arcs/line", "arcs/actual"),
        ("marker.image", "images/sat.png", "real-images/sat.png"),
    ] {
        let row = selected(&inventory, role);
        assert_eq!(row["path"], logical);
        assert_eq!(row["resolved_path"], resolved);
        assert!(row["sha256"].is_string());
    }
    let absent = selected(&inventory, "system.mars.day");
    assert_eq!(absent["resolved_path"], "real-images/mars.jpg");
    assert!(absent["sha256"].is_null());
    let previous = reviewed(&f);
    f.publish(&previous);
    assert!(f.mode(binary(), "verify", &[]).status.success());
    // Link retarget changes only the logical-to-resolved selection; bytes
    // are identical. Static review must still become stale.
    fs::remove_file(real.join("earth.png")).unwrap();
    symlink("day-b.png", real.join("earth.png")).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::remove_file(real.join("earth.png")).unwrap();
    symlink("day-a.png", real.join("earth.png")).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    fs::copy(real.join("sat.png"), real.join("mars.jpg")).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
    fs::remove_file(real.join("mars.jpg")).unwrap();
    assert!(f.mode(binary(), "verify", &[]).status.success());
    // Legacy live lookup follows external primary data, but static review
    // does not approve data outside its declared project.
    let outside = Fixture::new("external-linked-data");
    fs::create_dir(outside.0.join("images")).unwrap();
    fs::copy(
        real.join("day-a.png"),
        outside.0.join("images/external.png"),
    )
    .unwrap();
    fs::remove_file(real.join("earth.png")).unwrap();
    symlink(
        outside.0.join("images/external.png"),
        real.join("earth.png"),
    )
    .unwrap();
    let _ = rendered(&f);
    refused(
        f.mode(binary(), "dependencies", &["config/reviewed.toml"]),
        "outside its declared root",
    );
    fs::remove_file(real.join("earth.png")).unwrap();
    symlink("day-a.png", real.join("earth.png")).unwrap();
    // An implicit missing alias is tolerated by 2.2.4 rendering, but an
    // unresolved or cyclic link cannot represent a reviewed snapshot.
    fs::remove_file(real.join("moon.jpg")).unwrap();
    symlink("moon.jpg", real.join("moon.jpg")).unwrap();
    let _ = rendered(&f);
    refused(
        f.mode(binary(), "dependencies", &["config/reviewed.toml"]),
        "dangling, cyclic or unresolved",
    );
    assert_eq!(
        fs::read(f.0.join("config/desktop-v2.scene")).unwrap(),
        previous
    );
}

#[cfg(unix)]
#[test]
fn observer_track_receipt_binds_authored_logical_alias() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("track-link");
    let path = f.0.join("track-a");
    // Match the native interpolated camera grammar (UTC epoch, lat/lon/range).
    let bytes = b"20261204.000000 1000 0 0\n20261206.000000 1000 0 0\n";
    fs::write(&path, bytes).unwrap();
    fs::copy(&path, f.0.join("track-b")).unwrap();
    symlink("track-a", f.0.join("track")).unwrap();
    let scene = SCENE.replace(
        "projection=\"orthographic\"",
        "projection=\"globe\"\nobserver_track='track'",
    );
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    let row = selected(&report(&f), "camera.observer_track");
    assert_eq!(row["path"], "track");
    assert_eq!(row["resolved_path"], "track-a");
    let previous = reviewed(&f);
    f.publish(&previous);
    fs::remove_file(f.0.join("track")).unwrap();
    symlink("track-b", f.0.join("track")).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}

#[cfg(unix)]
#[test]
fn latest_observer_track_receipt_binds_authored_logical_alias() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("track-latest-link");
    let path = f.0.join("track-a");
    // Match the native interpolated camera grammar (UTC epoch, lat/lon/range).
    let bytes = b"20261204.000000 1000 0 0\n20261206.000000 1000 0 0\n";
    fs::write(&path, bytes).unwrap();
    fs::copy(&path, f.0.join("track-b")).unwrap();
    symlink("track-a", f.0.join("track")).unwrap();
    let scene = SCENE.replace(
        "projection=\"orthographic\"",
        "projection=\"globe\"\nobserver_track='track'\nobserver_track_mode='latest'",
    );
    fs::write(f.0.join("config/reviewed.toml"), &scene).unwrap();
    let row = selected(&report(&f), "camera.observer_track");
    assert_eq!(row["path"], "track");
    assert_eq!(row["resolved_path"], "track-a");
    let previous = reviewed(&f);
    f.publish(&previous);
    fs::remove_file(f.0.join("track")).unwrap();
    symlink("track-b", f.0.join("track")).unwrap();
    refused(
        f.mode(binary(), "verify", &[]),
        "Native dependencies changed",
    );
}
