use super::*;

#[test]
fn selector_capture_enforces_exact_size_boundary_before_decode() {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = std::env::temp_dir().join(format!("xp-handoff-boundary-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let scratch = Scratch(root.canonicalize().unwrap());
    let selector = scratch.0.join("desktop-v2.scene");
    let mut valid_json = br#"{"schema":3,"root":"/fixture"}"#.to_vec();
    valid_json.resize(RECEIPT_LIMIT as usize, b' ');
    assert!(serde_json::from_slice::<serde_json::Value>(&valid_json).is_ok());
    fs::write(&selector, &valid_json).unwrap();
    let (_, actual) = capture(&selector, RECEIPT_LIMIT, true).unwrap();
    assert_eq!(actual, valid_json);
    valid_json.push(b' ');
    assert!(serde_json::from_slice::<serde_json::Value>(&valid_json).is_ok());
    fs::write(&selector, &valid_json).unwrap();
    for keep in [false, true] {
        let error = capture(&selector, RECEIPT_LIMIT, keep).err().unwrap();
        assert!(
            error.to_string().contains("exceeds its size limit"),
            "{error}"
        );
    }
}

#[test]
fn verified_selector_replacement_between_capture_and_recheck_refuses() {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = std::env::temp_dir().join(format!("xp-selector-recheck-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let scratch = Scratch(root.canonicalize().unwrap());
    let config = scratch.0.join("config");
    fs::create_dir(&config).unwrap();
    fs::write(
        config.join("xplanet.toml"),
        r#"schema_version = 1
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
"#,
    )
    .unwrap();
    let mut receipt = Vec::new();
    run(
        Protocol::Legacy,
        &[
            "review".into(),
            scratch.0.to_str().unwrap().into(),
            "config/xplanet.toml".into(),
        ],
        &mut receipt,
    )
    .unwrap();
    let selector = scratch.0.join(SELECTOR);
    fs::write(&selector, &receipt).unwrap();
    let binary = env::current_exe().unwrap().canonicalize().unwrap();
    let (scene, digest) = resolve_selection(&scratch.0, &binary).unwrap();
    assert_eq!(scene, config.join("xplanet.toml"));
    assert_eq!(digest, format!("{:x}", Sha256::digest(&receipt)));
    // Mutate after the exact initial capture, before the captured receipt's
    // verification. This makes the recheck test deterministic without a race
    // harness or changing the production resolver.
    let issue = verify_selection(&scratch.0, &binary, |raw| {
        assert_eq!(raw, receipt);
        fs::write(&selector, b"changed during verification")?;
        Ok(Protocol::Legacy)
    })
    .unwrap_err();
    assert_eq!(review_reason(&issue), "selection_changed");
}
