#![cfg(feature = "png-codec")]

use serde_json::Value;
use std::{collections::BTreeSet, io, process::Command};
use xplanet_renderer::earth_geometry::SceneBody;

#[test]
fn executable_exports_the_checked_reference() -> io::Result<()> {
    let invoke = |arg: &str| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .arg(arg)
            .output()
    };
    let schema = invoke("--dump-schema")?;
    assert!(schema.status.success());
    assert!(schema.stderr.is_empty());
    assert_eq!(schema.stdout, include_bytes!("../docs/xplanet.schema.json"));
    let man = invoke("--generate-man")?;
    assert!(man.status.success());
    assert!(man.stderr.is_empty());
    assert_eq!(man.stdout, include_bytes!("../docs/man/xplanet.1"));
    let data: Value = serde_json::from_slice(&schema.stdout)?;
    assert_eq!(data["schema_version"], 1);
    let names: BTreeSet<_> = data["named_values"]["body_names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        SceneBody::all()
            .map(|body| body.name().to_ascii_lowercase())
            .collect()
    );
    assert_eq!(
        data["named_values"]["legacy_projection_prefixes"]["g"],
        "gnomonic"
    );
    Ok(())
}

#[cfg(not(feature = "toml-runtime"))]
#[test]
fn retired_cli_options_are_refused_by_the_binary() -> io::Result<()> {
    let data: Value = serde_json::from_str(include_str!("../docs/xplanet.schema.json"))?;
    let groups = &data["groups"]["legacy"];
    let mut checked = 0;
    for entry in groups.as_array().unwrap() {
        if entry["status"] != "retired" {
            continue;
        }
        let name = entry["name"].as_str().unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .args([name, "1"])
            .output()?;
        assert!(!run.status.success(), "{name} unexpectedly accepted");
        let diagnostic = String::from_utf8_lossy(&run.stderr);
        assert!(
            diagnostic.contains("unsupported argument") || diagnostic.contains("is unavailable"),
            "{name}: {diagnostic}"
        );
        checked += 1;
    }
    assert!(checked >= 13, "legacy retired table went missing");
    Ok(())
}
