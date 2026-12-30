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
