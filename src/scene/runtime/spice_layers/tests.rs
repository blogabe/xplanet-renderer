use super::*;
use crate::records::record_problem;

fn at(line: &str) -> Located<Row> {
    Located {
        line: 7,
        value: parse(line, 7, true).unwrap(),
    }
}

fn options() -> (Options, BodyGeometry) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .canonicalize()
        .unwrap();
    let text = br#"schema_version = 1
[target]
body = "earth"
[camera]
projection = "rectangular"
[clock]
utc = "2000-01-01T12:00:00Z"
seed = 1
[maps]
solid_rgb = [80,100,130]
[output]
width = 64
height = 32
"#;
    let document = super::super::document::SceneDocument::read_in_project(
        &text[..],
        &root.join("synthetic-spice-row.toml"),
        &root,
    )
    .unwrap();
    let opts = document.request().unwrap().options;
    let observer = earth_geometry::body_scene_with_ephemeris(
        SceneBody::Earth,
        opts.scene.clock.date,
        Geographic {
            latitude: 0.,
            longitude: 0.,
        },
        Rounding::Shipping,
        &SceneEphemeris::default(),
    )
    .unwrap();
    (opts, observer)
}

fn field(error: &io::Error, want: &str) {
    let p = record_problem(error).unwrap();
    assert_eq!(p.line, 7);
    assert_eq!(p.field, want, "{error}");
}

#[test]
fn static_spice_rows_parse_signed_ids_and_strict_numeric_fields() {
    let row = at(
        r#"-32 relative_to=399 "V2" color=0xff0000 fontsize=18 align=r symbolsize=4 thickness=2 trail={-1,1,0.25}"#,
    );
    assert_eq!(row.line, 7);
    assert_eq!(row.value.id, -32);
    assert_eq!(row.value.relative, 399);
    assert_eq!(row.value.name, "V2");
    assert_eq!(row.value.font_size, Some(18));
    assert_eq!(row.value.trail, Some([-1., 1., 0.25]));
    let row = at("arc_thickness=3 {Brace label} relative_to=399 -32");
    assert_eq!(row.value.thickness, 3);
    assert_eq!(row.value.name, "Brace label");
    assert!(at("-32 {}").value.label_suppressed);
    assert!(!at("{} -32").value.label_suppressed);
    field(
        &parse("-32 arc_thickness=2 thickness=3", 7, true)
            .err()
            .unwrap(),
        "thickness",
    );
    for (text, want) in [
        ("garbage -32", "id"),
        ("2147483648", "id"),
        ("-2147483649", "id"),
        ("fontsize=18", "id"),
        ("-32 relative_to=399.5", "relative_to"),
        ("-32 relative_to=123456", "relative_to"),
        ("-32 fontsize=0", "fontsize"),
        ("-32 fontsize=257", "fontsize"),
        ("-32 symbolsize=bad", "symbolsize"),
        ("-32 symbolsize=1025", "symbolsize"),
        ("-32 thickness=2junk", "thickness"),
        ("-32 thickness=129", "thickness"),
        ("-32 align=banana", "align"),
        ("-32 trail={0,1,NaN}", "trail"),
        ("-32 trail={-1,inf,0.1}", "trail"),
        ("-32 trail={0,36525,0.0001}", "trail"),
        ("-32 trail={0,1,0}", "trail"),
        ("-32 trail={1,0,1}", "trail"),
        ("-32 trail={0,1,1}}", "trail"),
        ("-32 color=invalid", "color"),
        ("-32 transparent=invalid", "transparent"),
        ("-32 font=\"\"", "font"),
        ("-32 image=\"\"", "image"),
        ("-32 symbolsize=4 symbolsize=5", "symbolsize"),
        ("-32 not_supported=1", "not_supported"),
        (r#"-32 "One" "Two""#, "title"),
    ] {
        field(&parse(text, 7, true).err().unwrap(), want);
    }
    // Compatibility retains last-value, prefix and fallback behavior.
    let legacy = parse(
        "garbage -32 fontsize=0 thickness=2junk symbolsize=bad",
        7,
        false,
    )
    .unwrap();
    assert_eq!(legacy.id, -32);
    assert_eq!(legacy.font_size, None);
    assert_eq!(legacy.symbol, 2);
    assert_eq!(legacy.thickness, 2);
    let legacy = parse("-32 symbolsize=4 symbolsize=5", 7, false).unwrap();
    assert_eq!(legacy.symbol, 5);
}

#[test]
fn strict_spice_file_errors_retain_physical_location() -> io::Result<()> {
    let file = std::env::temp_dir()
        .canonicalize()?
        .join(format!("xp-spice-row-location-{}", std::process::id()));
    // Always remove the synthetic temporary input, including a failed assertion path.
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(file.clone());
    std::fs::write(&file, "# comment\n\n-32 fontsize=0\n")?;
    let error = read_rows(&file, true).err().unwrap();
    let p = record_problem(&error).unwrap();
    assert_eq!(p.path.as_deref(), Some(file.as_path()));
    assert_eq!(p.layer.as_deref(), Some("layers.spice_annotations"));
    assert_eq!(p.line, 3);
    assert_eq!(p.field, "fontsize");
    assert_eq!(read_rows(&file, false)?[0].line, 3);
    std::fs::write(&file, "# comment\n-32 relative_to=399\n")?;
    let (opts, observer) = options();
    let error = Layer::load_paths(
        [file.clone()],
        &opts,
        &SceneEphemeris::default(),
        observer,
        true,
    )
    .err()
    .unwrap();
    let p = record_problem(&error).unwrap();
    assert_eq!(p.path.as_deref(), Some(file.as_path()));
    assert_eq!(p.layer.as_deref(), Some("layers.spice_annotations"));
    assert_eq!(p.line, 2);
    assert_eq!(p.field, "id");
    std::fs::write(&file, b"# comment\n\xff\n")?;
    assert_eq!(
        record_problem(&read_rows(&file, true).err().unwrap())
            .unwrap()
            .line,
        2
    );
    std::fs::write(&file, format!("# comment\n{}\n", "x".repeat(MAX_ROW + 1)))?;
    assert_eq!(
        record_problem(&read_rows(&file, true).err().unwrap())
            .unwrap()
            .line,
        2
    );
    Ok(())
}

#[test]
fn strict_spice_sampling_requires_native_capability_and_kernel_selection() {
    let (opts, observer) = options();
    let row = at("-32 relative_to=399");
    let error = sample_row(&row, &opts, &SceneEphemeris::default(), observer, true)
        .err()
        .unwrap();
    field(&error, "id");
    #[cfg(not(feature = "cspice"))]
    assert!(error.to_string().contains("cspice feature"));
    #[cfg(feature = "cspice")]
    assert!(error.to_string().contains("no CSPICE kernels"));
}

#[cfg(feature = "cspice")]
#[test]
fn synthetic_spk_strict_sampling_checks_target_reference_and_every_selected_sample(
) -> io::Result<()> {
    let (opts, observer) = options();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let target = root.join("spice-annotation-target.bsp");
    let reference = root.join("spice-annotation-reference.bsp");
    {
        let mut source = SceneEphemeris::default();
        source.configure_spice(std::slice::from_ref(&target), &[])?;
        let good = at("-32 relative_to=399 trail={-0.25,0.25,0.25}");
        let sample = sample_row(&good, &opts, &source, observer, true)?;
        assert_eq!(sample.segments.len(), 2);
        assert!(sample.position.unwrap().iter().all(|v| v.is_finite()));
        let missing = at("-31 relative_to=399");
        let unavailable = sample_row(&missing, &opts, &source, observer, true)?;
        assert!(unavailable.position.is_none());
        assert_eq!(unavailable.warnings[0].0, "id");
        let unknown = at("-999999 relative_to=399");
        field(
            &sample_row(&unknown, &opts, &source, observer, true)
                .err()
                .unwrap(),
            "id",
        );
        let partial = at("-32 relative_to=399 trail={0,1,0.25}");
        assert_eq!(
            sample_row(&partial, &opts, &source, observer, false)?
                .segments
                .len(),
            2
        );
        let sample = sample_row(&partial, &opts, &source, observer, true)?;
        assert_eq!(sample.segments.len(), 2);
        assert_eq!(sample.warnings[0].0, "trail");
        assert!(sample.warnings[0].1.contains("at offset"));
        let mut layer = Layer::default();
        layer.add(
            &target,
            at("-32 {} relative_to=399 trail={0,1,0.25}"),
            &opts,
            &source,
            observer,
            true,
        )?;
        assert_eq!(layer.points.len(), 1);
        assert!(layer.points[0].position.is_some());
        assert_eq!(layer.segments.len(), 2);
        assert_eq!(layer.warnings.len(), 1);
    }
    {
        let mut source = SceneEphemeris::default();
        source.configure_spice(std::slice::from_ref(&target), &[399])?;
        let row = at("-32 relative_to=399");
        let sample = sample_row(&row, &opts, &source, observer, true)?;
        assert!(sample.reference.is_none());
        assert_eq!(sample.warnings[0].0, "relative_to");
        source.check_ephemeris_error()?;
    }
    {
        let mut source = SceneEphemeris::default();
        source.configure_spice(&[reference], &[399])?;
        let good = at("-32 relative_to=399 trail={0,0.25,0.25}");
        assert_eq!(
            sample_row(&good, &opts, &source, observer, true)?
                .segments
                .len(),
            1
        );
        let partial = at("-32 relative_to=399 trail={0,1,0.25}");
        // The relative target has wide coverage, but the selected
        // reference provider lacks coverage at a later sampled epoch.
        assert_eq!(
            sample_row(&partial, &opts, &source, observer, false)?
                .segments
                .len(),
            4
        );
        let sample = sample_row(&partial, &opts, &source, observer, true)?;
        assert_eq!(sample.segments.len(), 1);
        assert_eq!(sample.warnings[0].0, "trail");
        source.check_ephemeris_error()?;
    }
    {
        let mut source = SceneEphemeris::default();
        source.configure_spice(&[root.join("spice-annotation-gap.bsp")], &[])?;
        let gap = at("-32 {} relative_to=399 trail={-0.5,0.5,0.25}");
        let sampled = sample_row(&gap, &opts, &source, observer, true)?;
        assert!(sampled.position.is_none());
        assert_eq!(sampled.segments.len(), 2);
        assert!(sampled.warnings.iter().any(|w| w.0 == "id"));
        assert!(sampled.warnings.iter().any(|w| w.0 == "trail"));
    }
    Ok(())
}
