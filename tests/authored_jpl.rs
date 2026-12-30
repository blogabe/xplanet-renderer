#![cfg(feature = "png-codec")]

use std::{
    fs,
    io::{self, Cursor},
    path::PathBuf,
    process::{Command, Output},
};
use xplanet_renderer::{jpl_ephemeris::JplEphemeris, projection::Rounding, png_codec, SceneDocument};

const SCENE: &str = "schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0\n[clock]\nutc='2026-12-05T00:00:00Z'\nseed=91\n[maps]\nsolid_rgb=[80,100,130]\n[layers]\nstar_frequency=0.0\n[output]\nwidth=64\nheight=64\n";
const SELECTED: &str = "\n[ephemeris]\njpl_file='ephemeris/de.bin'\n";
const START: f64 = 2450000.5;
const END: f64 = 2470000.5;
const TERMS: usize = 18;
const WORDS: usize = 2 + 11 * 3 * TERMS;
const RECORD: usize = WORDS * 8;

// A deliberately artificial direct-access DE fixture with constant Chebyshev
// coefficients, distinct nonzero Sun, Earth barycentre and geocentric Moon.
// This proves engine selection and file layout, not physical DE accuracy.
fn kernel(big: bool, start: f64, end: f64, corrupt: bool) -> Vec<u8> {
    let mut raw = vec![0; 3 * RECORD];
    let f = |out: &mut [u8], offset, n: f64| {
        let bytes = if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        };
        out[offset..offset + 8].copy_from_slice(&bytes);
    };
    let u = |out: &mut [u8], offset, n: u32| {
        let bytes = if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        };
        out[offset..offset + 4].copy_from_slice(&bytes);
    };
    let h = &mut raw[2652..2856];
    f(h, 0, start);
    f(h, 8, end);
    f(h, 16, end - start);
    u(h, 24, 1);
    f(h, 28, 1.0);
    f(h, 36, 81.0);
    for i in 0..11 {
        u(h, 44 + 12 * i, (3 + 3 * TERMS * i) as u32);
        u(h, 48 + 12 * i, TERMS as u32);
        u(h, 52 + 12 * i, 1);
    }
    u(h, 188, 405);
    let r = &mut raw[2 * RECORD..];
    f(r, 0, start);
    f(r, 8, end);
    for i in 0..11 {
        let p = match i {
            2 => [1.01, 0.10, 0.02],
            9 => [0.002, 0.003, 0.001],
            10 => [0.01, 0.02, 0.03],
            _ => [0.3 + i as f64, 0.1 + i as f64 * 0.2, 0.05],
        };
        for (axis, value) in p.into_iter().enumerate() {
            f(r, 8 * (2 + 3 * TERMS * i + axis * TERMS), value);
        }
    }
    if corrupt {
        f(r, 8 * (2 + 3 * TERMS * 2), f64::NAN);
    }
    raw
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let root =
            std::env::temp_dir().join(format!("xp-authored-jpl-{name}-{}", std::process::id()));
        fs::create_dir(&root)?;
        let root = root.canonicalize()?;
        fs::create_dir(root.join("ephemeris"))?;
        fs::create_dir(root.join("config"))?;
        Ok(Self(root))
    }
    fn put(&self, path: &str, data: impl AsRef<[u8]>) -> io::Result<()> {
        fs::write(self.0.join(path), data)
    }
    fn run(&self, args: &[&str]) -> io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .args(args)
            .output()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn good(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    out.stdout
}
fn rgb(bytes: &[u8]) -> Vec<u8> {
    png_codec::read_rgb8(Cursor::new(bytes), 320 * 256 * 4)
        .unwrap()
        .rgb_bytes()
        .to_vec()
}

#[test]
fn authored_de_selects_engine_and_matches_file_pipe_and_legacy() -> io::Result<()> {
    let f = Scratch::new("positive")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    f.put("default.toml", SCENE)?;
    f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
    let doc = SceneDocument::load(&f.0.join("jpl.toml"))?;
    assert_eq!(doc.jpl_path(), Some(f.0.join("ephemeris/de.bin").as_path()));
    let mut jpl = JplEphemeris::open(doc.jpl_path().unwrap())?;
    let earth = jpl.heliocentric_au(3, START + 1.0, Rounding::Shipping)?;
    let moon = jpl.heliocentric_au(10, START + 1.0, Rounding::Shipping)?;
    for (i, (b, s, m)) in [
        (1.01, 0.01, 0.002),
        (0.10, 0.02, 0.003),
        (0.02, 0.03, 0.001),
    ]
    .into_iter()
    .enumerate()
    {
        assert!((earth[i] - (b - s - m / 82.0)).abs() < 1e-14);
        assert!((moon[i] - earth[i] - m).abs() < 1e-14);
    }
    good(f.run(&["--validate", "--scene", "jpl.toml"])?);
    let a = rgb(&good(f.run(&[
        "--scene",
        "default.toml",
        "--output",
        "-",
    ])?));
    let b = rgb(&good(f.run(&["--scene", "jpl.toml", "--output", "-"])?));
    assert_ne!(a, b, "JPL must materially alter the scene");
    let p = rgb(&good(f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "jpl.toml",
    ])?));
    assert_eq!(p, b);
    good(f.run(&["--scene", "jpl.toml", "--output", "frame.png"])?);
    assert_eq!(rgb(&fs::read(f.0.join("frame.png"))?), b);
    f.put("ephemeris/de.bin", kernel(true, START, END, false))?;
    assert_eq!(
        rgb(&good(f.run(&["--scene", "jpl.toml", "--output", "-"])?)),
        b
    );
    f.put("legacy.conf", "[earth]\nmap=none\ncolor=0x506482\n")?;
    // Importer itself performs an independent legacy-vs-authored pixel check.
    let imported = good(f.run(&[
        "--import-legacy",
        "legacy.conf",
        "--write",
        "imported.toml",
        "--",
        "-date",
        "20261205.000000",
        "-geometry",
        "64x64",
        "-target",
        "earth",
        "-projection",
        "orthographic",
        "-latitude",
        "13",
        "-longitude",
        "25",
        "-starfreq",
        "0",
        "-ephemeris_file",
        "de.bin",
    ])?);
    assert!(String::from_utf8_lossy(&imported).contains("jpl_file"));
    assert_eq!(
        SceneDocument::load(&f.0.join("imported.toml"))?.jpl_path(),
        doc.jpl_path()
    );
    Ok(())
}

#[test]
fn invalid_or_uncovered_jpl_refuses_before_output() -> io::Result<()> {
    let f = Scratch::new("negative")?;
    f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
    for bytes in [
        b"DAF/SPK ".to_vec(),
        kernel(false, START, START + 1.0, false),
        kernel(false, START, END, true),
    ] {
        f.put("ephemeris/de.bin", bytes)?;
        for args in [
            vec!["--validate", "--scene", "jpl.toml"],
            vec!["--scene", "jpl.toml", "--output", "must-not-exist.png"],
            vec!["--frame-pipe", "scene", "--scene", "jpl.toml"],
        ] {
            let out = f.run(&args)?;
            assert!(!out.status.success(), "unexpected success: {args:?}");
            if args[0] == "--frame-pipe" {
                assert!(out.stdout.is_empty());
            }
            assert!(!f.0.join("must-not-exist.png").exists());
        }
    }
    fs::remove_file(f.0.join("ephemeris/de.bin"))?;
    let missing = SceneDocument::load(&f.0.join("jpl.toml"))
        .err()
        .expect("missing declared JPL file must refuse");
    assert!(
        missing.to_string().contains("ephemeris/de.bin"),
        "{missing}"
    );
    // Existing, valid data outside the bundle must not turn a path refusal
    // into an ordinary missing-file diagnostic.
    let outside = Scratch::new("outside-jpl")?;
    outside.put("outside.bin", kernel(false, START, END, false))?;
    f.put("de.bin", kernel(false, START, END, false))?;
    let absolute = outside
        .0
        .join("outside.bin")
        .to_string_lossy()
        .replace('\\', "/");
    for value in [
        format!(
            "../{}/outside.bin",
            outside.0.file_name().unwrap().to_string_lossy()
        ),
        absolute,
        "ephemeris/../de.bin".into(),
        "ephemeris\\\\de.bin".into(),
    ] {
        f.put(
            "jpl.toml",
            format!("{SCENE}\n[ephemeris]\njpl_file='{value}'\n"),
        )?;
        let error = SceneDocument::load(&f.0.join("jpl.toml"))
            .err()
            .expect("unsafe JPL path");
        assert!(error.to_string().contains("jpl_file"), "{value}: {error}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        f.put("real.bin", kernel(false, START, END, false))?;
        symlink(f.0.join("real.bin"), f.0.join("ephemeris/de.bin"))?;
        f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
        assert!(SceneDocument::load(&f.0.join("jpl.toml")).is_ok());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn contained_jpl_alias_binds_selected_target_and_refuses_escape() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let f = Scratch::new("jpl-contained-link")?;
    let outside = Scratch::new("jpl-contained-outside")?;
    let bytes = kernel(false, START, END, false);
    for path in ["real.bin", "other.bin"] {
        f.put(path, &bytes)?;
    }
    outside.put("outside.bin", &bytes)?;
    f.put("config/xplanet.toml", SCENE)?;
    f.put("config/reviewed.toml", format!("{SCENE}{SELECTED}"))?;
    f.put(
        "direct.toml",
        format!(
            "{SCENE}{}",
            SELECTED.replace("ephemeris/de.bin", "real.bin")
        ),
    )?;
    let link = f.0.join("ephemeris/de.bin");
    symlink("../real.bin", &link)?;
    let scene = f.0.join("config/reviewed.toml");
    let direct = good(f.run(&["--scene", "direct.toml", "--output", "-"])?);
    let render = || {
        f.run(&[
            "--scene",
            "config/reviewed.toml",
            "--project-root",
            ".",
            "--output",
            "-",
        ])
    };
    good(f.run(&[
        "--validate",
        "--scene",
        "config/reviewed.toml",
        "--project-root",
        ".",
    ])?);
    assert_eq!(rgb(&direct), rgb(&good(render()?)));
    let doc = SceneDocument::load_in_project(&scene, &f.0)?;
    let req = doc.request()?;
    let report = good(f.run(&[
        "--scene-dependencies-v1",
        "--scene",
        "config/reviewed.toml",
        "--project-root",
        ".",
    ])?);
    let report: serde_json::Value = serde_json::from_slice(&report)?;
    let row = report["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "ephemeris.jpl_file")
        .unwrap();
    assert_eq!(row["path"], "ephemeris/de.bin");
    assert_eq!(row["resolved_path"], "real.bin");
    let root = f.0.to_str().unwrap();
    let review = good(f.run(&["--toml-handoff-v2", "review", root, "config/reviewed.toml"])?);
    f.put("config/desktop-v2.scene", &review)?;
    good(f.run(&["--toml-handoff-v2", "verify", root])?);
    fs::remove_file(&link)?;
    symlink("../other.bin", &link)?;
    assert!(req.render().is_err());
    assert!(!f
        .run(&["--toml-handoff-v2", "verify", root])?
        .status
        .success());
    assert_eq!(rgb(&direct), rgb(&good(render()?))); // fresh contained link, same contents
    f.put("other.bin", b"bad DE")?;
    assert!(!render()?.status.success());
    fs::remove_file(&link)?;
    symlink(outside.0.join("outside.bin"), &link)?;
    for args in [
        vec![
            "--validate",
            "--scene",
            "config/reviewed.toml",
            "--project-root",
            ".",
        ],
        vec![
            "--scene",
            "config/reviewed.toml",
            "--project-root",
            ".",
            "--output",
            "-",
        ],
        vec![
            "--scene-dependencies-v1",
            "--scene",
            "config/reviewed.toml",
            "--project-root",
            ".",
        ],
        vec!["--toml-handoff-v2", "review", root, "config/reviewed.toml"],
    ] {
        let out = f.run(&args)?;
        assert!(!out.status.success(), "{args:?}");
        if args[0] != "--validate" {
            assert!(out.stdout.is_empty());
        }
    }
    Ok(())
}

#[test]
fn strict_coverage_includes_retarded_geometry_and_orbits() -> io::Result<()> {
    let f = Scratch::new("geometry-coverage")?;
    let utc = xplanet_renderer::clock::SceneTime::parse_iso_utc("2026-12-05T00:00:00Z").unwrap();
    let start = utc.julian_day();
    f.put("ephemeris/de.bin", kernel(false, start, start + 2.0, false))?;
    let globe = SCENE.replace(
        "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
        "projection='globe'\nobserver_body='mars'",
    );
    f.put("geometric.toml", format!("{globe}{SELECTED}"))?;
    good(f.run(&["--validate", "--scene", "geometric.toml"])?);
    let retarded = globe.replace(
        "observer_body='mars'",
        "observer_body='mars'\nlight_time=true",
    );
    f.put("retarded.toml", format!("{retarded}{SELECTED}"))?;
    let orbit = format!(
        "{globe}{SELECTED}\n[system.bodies.earth]\ndraw_orbit=true\norbit_window=[-0.01,0.01,2.0]\n"
    );
    f.put("orbit.toml", orbit)?;
    for name in ["retarded.toml", "orbit.toml"] {
        let check = f.run(&["--validate", "--scene", name])?;
        assert!(
            !check.status.success(),
            "{name} validated despite insufficient DE coverage"
        );
        let diagnostic: serde_json::Value = serde_json::from_slice(&check.stdout)?;
        assert!(diagnostic["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "jpl_ephemeris"));
        let frame = f.run(&["--frame-pipe", "scene", "--scene", name])?;
        assert!(
            !frame.status.success(),
            "{name} rendered despite insufficient DE coverage"
        );
        assert!(frame.stdout.is_empty());
    }
    let outside = f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "geometric.toml",
        "--at",
        "2026-12-08T00:00:00Z",
    ])?;
    assert!(!outside.status.success());
    assert!(outside.stdout.is_empty());
    Ok(())
}

#[test]
fn ephemeris_size_and_output_alias_are_rejected() -> io::Result<()> {
    let f = Scratch::new("alias")?;
    let bytes = kernel(false, START, END, false);
    f.put("ephemeris/de.png", &bytes)?;
    f.put(
        "jpl.toml",
        format!("{SCENE}{}", SELECTED.replace("de.bin", "de.png")),
    )?;
    let result = f.run(&["--scene", "jpl.toml", "--output", "ephemeris/de.png"])?;
    assert!(!result.status.success());
    assert_eq!(fs::read(f.0.join("ephemeris/de.png"))?, bytes);
    fs::OpenOptions::new()
        .write(true)
        .open(f.0.join("ephemeris/de.png"))?
        .set_len(SceneDocument::JPL_FILE_LIMIT + 1)?;
    let check = f.run(&["--validate", "--scene", "jpl.toml"])?;
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stdout).contains("at most 1 GiB"));
    Ok(())
}

#[test]
#[ignore = "requires official pinned classic packed DE200/405/406 and JPL testpo references"]
fn real_classic_de_vectors_and_authored_render() -> io::Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let fixtures = [
        (
            200,
            42_958_608,
            "6124297876b248a186a79fbb7b638a3654923a1622a86d5174bb224c5abfa5f0",
            vec![(
                "XPLANET_TEST_DE200_TESTPO",
                2424,
                "61dd09e1505de4b82f1753899a48fab26c528d5cd2bfd21fac071909cc22eb55",
            )],
        ),
        (
            405,
            55_900_416,
            "7ec77287b6fddd3d7adabb87709ee5e926e3d1123fbae5d1485a42913cf175e7",
            vec![(
                "XPLANET_TEST_DE405_TESTPO",
                2235,
                "9264740866d649ac69136044cfabc4fa02c7141cb8cc360d4260cccd9ac37346",
            )],
        ),
        (
            406,
            199_437_056,
            "b23009e208d625c5e830c4cb67e6313d7f9eadeffe17292a7471f33250c9342d",
            vec![
                (
                    "XPLANET_TEST_DE406_TESTPO",
                    12566,
                    "b9eced29396b0767233ab71d2e90ea6fd17be694b0f1ee0926e797bbb14f3c4c",
                ),
                (
                    "XPLANET_TEST_DE406_TESTPO_LINUX",
                    12776,
                    "6a42b1c1cffcba6234cf01b812af5da4650a4774759cd979a5fda24cf6c02bf5",
                ),
            ],
        ),
    ];
    for (version, size, expected_hash, references) in fixtures {
        let env = format!("XPLANET_TEST_DE{version}");
        let original = std::env::var_os(&env).unwrap_or_else(|| panic!("provide {env}"));
        let mut input = fs::File::open(&original)?;
        assert_eq!(input.metadata()?.len(), size);
        let mut hash = Sha256::new();
        let mut block = [0; 32 * 1024];
        loop {
            let n = input.read(&mut block)?;
            if n == 0 {
                break;
            }
            hash.update(&block[..n]);
        }
        assert_eq!(format!("{:x}", hash.finalize()), expected_hash);
        let f = Scratch::new(&format!("real-{version}"))?;
        fs::copy(original, f.0.join("ephemeris/de.bin"))?;
        f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
        good(f.run(&["--validate", "--scene", "jpl.toml"])?);
        let frame = rgb(&good(f.run(&["--scene", "jpl.toml", "--output", "-"])?));
        assert_eq!(
            frame,
            rgb(&good(f.run(&[
                "--frame-pipe",
                "scene",
                "--scene",
                "jpl.toml"
            ])?))
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(frame)),
            "f2a85560fedc2bd29b92794ab0b27af42967dc41252904eb9091b50e0b6b90fb"
        );
        let mut de = JplEphemeris::open(&f.0.join("ephemeris/de.bin"))?;
        assert_eq!(de.version(), version);
        let (lo, hi) = de.range();
        for (reference_env, expected_count, expected_digest) in references {
            let testpo = fs::read(
                std::env::var_os(reference_env)
                    .unwrap_or_else(|| panic!("provide {reference_env}")),
            )?;
            assert_eq!(format!("{:x}", Sha256::digest(&testpo)), expected_digest);
            let text = std::str::from_utf8(&testpo).map_err(io::Error::other)?;
            let mut checked = 0;
            let mut maximum = 0.0_f64;
            for line in text.lines() {
                let fields: Vec<_> = line.split_whitespace().collect();
                if fields.len() != 7 || fields[0] != version.to_string() {
                    continue;
                }
                let jd = fields[2].parse::<f64>().unwrap();
                let target = fields[3].parse::<u8>().unwrap();
                let centre = fields[4].parse::<u8>().unwrap();
                let axis = fields[5].parse::<usize>().unwrap();
                if !(1..=11).contains(&target)
                    || !(1..=11).contains(&centre)
                    || !(1..=3).contains(&axis)
                {
                    continue;
                }
                assert!(
                    (lo..=hi).contains(&jd),
                    "published vector outside packed coverage"
                );
                let reference = fields[6].parse::<f64>().unwrap();
                let target = de.heliocentric_au(target, jd, Rounding::Shipping)?;
                let centre = de.heliocentric_au(centre, jd, Rounding::Shipping)?;
                let error = ((target[axis - 1] - centre[axis - 1]) - reference).abs();
                maximum = maximum.max(error);
                assert!(
                    error < 2e-12,
                    "DE{version} {reference_env} mismatch at {line}: {error} AU"
                );
                checked += 1;
            }
            assert_eq!(checked, expected_count);
            eprintln!("DE{version} {reference_env}: {checked} position components, maximum absolute error {maximum:.3e} AU");
        }
        for body in 1..=10 {
            for epoch in [lo, lo + 0.125, hi - 0.125, hi] {
                assert!(de
                    .heliocentric_au(body, epoch, Rounding::Shipping)?
                    .into_iter()
                    .all(f64::is_finite));
            }
            assert!(de
                .heliocentric_au(body, lo - 0.125, Rounding::Shipping)
                .is_err());
            assert!(de
                .heliocentric_au(body, hi + 0.125, Rounding::Shipping)
                .is_err());
        }
    }
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
#[ignore = "requires official DE440s SPK at XPLANET_TEST_DE440S"]
fn mixed_jpl_and_spice_keeps_selected_body_precedence() -> io::Result<()> {
    let f = Scratch::new("mixed")?;
    fs::copy(
        std::env::var_os("XPLANET_TEST_DE440S").expect("provide DE440s.bsp"),
        f.0.join("ephemeris/de440s.bsp"),
    )?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    let spice = "\n[spice]\nkernels=['ephemeris/de440s.bsp']\nbodies=['earth','moon']\n";
    let render = |name| -> io::Result<Vec<u8>> {
        Ok(rgb(&good(f.run(&["--scene", name, "--output", "-"])?)))
    };
    f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
    f.put("spice.toml", format!("{SCENE}{spice}"))?;
    f.put("both.toml", format!("{SCENE}{SELECTED}{spice}"))?;
    good(f.run(&["--validate", "--scene", "both.toml"])?);
    let jpl = render("jpl.toml")?;
    let spice_only = render("spice.toml")?;
    assert!(
        jpl != spice_only,
        "synthetic JPL must be observably distinct"
    );
    assert!(
        render("both.toml")? == spice_only,
        "SPICE-selected Earth and Moon must take precedence"
    );
    let mars = SCENE.replace("body='earth'", "body='mars'");
    f.put("mars-jpl.toml", format!("{mars}{SELECTED}"))?;
    f.put("mars-both.toml", format!("{mars}{SELECTED}{spice}"))?;
    assert!(
        render("mars-both.toml")? == render("mars-jpl.toml")?,
        "unselected Mars must retain JPL source"
    );
    // DE440s does not cover 1600; a valid native DE must not hide a
    // selected SPICE body's unavailable state by silently falling back.
    f.put("ephemeris/de.bin", kernel(false, 2290000.5, END, false))?;
    let early = SCENE.replace("2026-12-05", "1600-12-05");
    f.put("early-jpl.toml", format!("{early}{SELECTED}"))?;
    f.put("early-both.toml", format!("{early}{SELECTED}{spice}"))?;
    good(f.run(&["--validate", "--scene", "early-jpl.toml"])?);
    assert!(!f
        .run(&["--validate", "--scene", "early-both.toml"])?
        .status
        .success());
    assert!(!f
        .run(&["--scene", "early-both.toml", "--output", "no-fallback.png"])?
        .status
        .success());
    assert!(!f.0.join("no-fallback.png").exists());
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
fn mixed_jpl_native_annotation_binds_both_sources_and_checks_rows() -> io::Result<()> {
    let f = Scratch::new("jpl-spice-annotation")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    f.put(
        "ephemeris/target.bsp",
        include_bytes!("fixtures/spice-annotation-target.bsp"),
    )?;
    f.put(
        "annotation.txt",
        "-32 {} relative_to=399 color=0xff0000 symbolsize=4\n",
    )?;
    let base = SCENE
        .replace("2026-12-05T00:00:00Z", "2000-01-01T12:00:00Z")
        .replace(
            "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
            "projection='rectangular'",
        );
    let overlay = base.replace(
        "star_frequency=0.0",
        "star_frequency=0.0\nspice_annotations=['annotation.txt']",
    );
    let spice = "\n[spice]\nkernels=['ephemeris/target.bsp']\nbodies=[]\n";
    f.put("control.toml", format!("{base}{SELECTED}"))?;
    f.put("mixed.toml", format!("{overlay}{SELECTED}{spice}"))?;
    let control = rgb(&good(f.run(&[
        "--scene",
        "control.toml",
        "--output",
        "-",
    ])?));
    let actual = rgb(&good(f.run(&["--scene", "mixed.toml", "--output", "-"])?));
    assert_ne!(
        control, actual,
        "native annotation must visibly affect the JPL scene"
    );
    let v = good(f.run(&["--validate", "--scene", "mixed.toml"])?);
    assert!(String::from_utf8_lossy(&v).contains("jpl_source"));
    f.put("config/xplanet.toml", &base)?;
    f.put("config/mixed.toml", format!("{overlay}{SELECTED}{spice}"))?;
    let report: serde_json::Value = serde_json::from_slice(&good(f.run(&[
        "--toml-handoff-v2",
        "dependencies",
        f.0.to_str().unwrap(),
        "config/mixed.toml",
    ])?))?;
    for path in ["ephemeris/de.bin", "ephemeris/target.bsp", "annotation.txt"] {
        assert!(
            report["entries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["path"] == path),
            "missing {path}"
        );
    }
    let receipt = good(f.run(&[
        "--toml-handoff-v2",
        "review",
        f.0.to_str().unwrap(),
        "config/mixed.toml",
    ])?);
    f.put("config/desktop-v2.scene", receipt)?;
    good(f.run(&["--toml-handoff-v2", "verify", f.0.to_str().unwrap()])?);
    // The JPL file remains valid, but the SPICE annotation record must fail
    // both actual rendering and validation with its original located error.
    f.put(
        "annotation.txt",
        "-32 {} relative_to=399 unknown_option=2\n",
    )?;
    let bad = f.run(&["--validate", "--scene", "mixed.toml"])?;
    assert!(!bad.status.success());
    let report: serde_json::Value = serde_json::from_slice(&bad.stdout)?;
    assert!(report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["line"] == 1 && e["field"] == "layers.spice_annotations"));
    assert!(!f
        .run(&["--scene", "mixed.toml", "--output", "must-not-exist.png"])?
        .status
        .success());
    assert!(!f.0.join("must-not-exist.png").exists());
    assert!(!f
        .run(&["--toml-handoff-v2", "verify", f.0.to_str().unwrap()])?
        .status
        .success());
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
fn mixed_jpl_native_naif_camera_preflight_and_named_marker_light_time() -> io::Result<()> {
    let f = Scratch::new("jpl-naif-camera")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    f.put(
        "ephemeris/reference.bsp",
        include_bytes!("fixtures/spice-annotation-reference.bsp"),
    )?;
    f.put(
        "ephemeris/target.bsp",
        include_bytes!("fixtures/spice-annotation-target.bsp"),
    )?;
    let camera = SCENE
        .replace("2026-12-05T00:00:00Z", "2000-01-01T12:00:00Z")
        .replace(
            "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
            "projection='rectangular'\nobserver_naif_id=-32",
        );
    let spice =
        "\n[spice]\nkernels=['ephemeris/reference.bsp','ephemeris/target.bsp']\nbodies=[]\n";
    f.put("camera.toml", format!("{camera}{SELECTED}{spice}"))?;
    let frame = rgb(&good(f.run(&[
        "--scene",
        "camera.toml",
        "--output",
        "-",
    ])?));
    let pipe = rgb(&good(f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "camera.toml",
        "--at",
        "2000-01-01T12:00:00Z",
    ])?));
    assert_eq!(frame, pipe);
    let report = good(f.run(&["--validate", "--scene", "camera.toml"])?);
    assert!(String::from_utf8_lossy(&report).contains("jpl_source"));
    f.put(
        "missing-camera.toml",
        format!(
            "{}{SELECTED}{spice}",
            camera.replace("observer_naif_id=-32", "observer_naif_id=-9876")
        ),
    )?;
    let bad = f.run(&["--validate", "--scene", "missing-camera.toml"])?;
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stdout).contains("camera.observer_naif_id"));
    // Named positions use the selected JPL source alongside the explicit
    // SPICE observer. The mixed retarded path is independently qualified.
    f.put("marker.txt", "position=moon color=0xff0000 symbolsize=5\n")?;
    let named = camera.replace(
        "star_frequency=0.0",
        "star_frequency=0.0\nmarkers=['marker.txt']",
    );
    f.put("named.toml", format!("{named}{SELECTED}{spice}"))?;
    let with_marker = rgb(&good(f.run(&["--scene", "named.toml", "--output", "-"])?));
    assert_ne!(frame, with_marker, "visible named position");
    f.put(
        "named-light.toml",
        format!(
            "{}{SELECTED}{spice}",
            named.replace(
                "observer_naif_id=-32",
                "observer_naif_id=-32\nlight_time=true"
            )
        ),
    )?;
    let report = good(f.run(&["--validate", "--scene", "named-light.toml"])?);
    assert!(String::from_utf8_lossy(&report).contains("jpl_source"));
    let marked_light = rgb(&good(f.run(&[
        "--scene",
        "named-light.toml",
        "--output",
        "-",
    ])?));
    let pipe = rgb(&good(f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "named-light.toml",
        "--at",
        "2000-01-01T12:00:00Z",
    ])?));
    assert_eq!(marked_light, pipe);
    f.put(
        "bare-light.toml",
        format!(
            "{}{SELECTED}{spice}",
            camera.replace(
                "observer_naif_id=-32",
                "observer_naif_id=-32\nlight_time=true"
            )
        ),
    )?;
    let bare_light = rgb(&good(f.run(&[
        "--scene",
        "bare-light.toml",
        "--output",
        "-",
    ])?));
    assert_ne!(marked_light, bare_light, "visible retarded named position");
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
fn mixed_earth_provider_does_not_displace_unselected_jpl_moon_orbit() -> io::Result<()> {
    let f = Scratch::new("mixed-moon-orbit")?;
    let mut de = kernel(false, START, END, false);
    // Synthetic moving lunar geocentric X coefficient. Earth in the tiny
    // SPK is close to the Sun; the JPL Earth is approximately 1 AU away.
    let lunar_x_t1 = 2 * RECORD + 8 * (2 + 3 * TERMS * 9 + 1);
    de[lunar_x_t1..lunar_x_t1 + 8].copy_from_slice(&1.5f64.to_le_bytes());
    f.put("ephemeris/de.bin", de)?;
    f.put(
        "ephemeris/reference.bsp",
        include_bytes!("fixtures/spice-annotation-reference.bsp"),
    )?;
    let moon = SCENE
        .replace("body='earth'", "body='moon'")
        .replace("2026-12-05T00:00:00Z", "2000-01-01T12:00:00Z")
        .replace(
            "projection='orthographic'",
            "projection='globe'\nfield_of_view_deg=20.0",
        )
        .replace("width=64\nheight=64", "width=320\nheight=256");
    let orbit = "\n[system.bodies.moon]\ndraw_orbit=true\norbit_window=[-0.1,0.1,2.0]\norbit_color_rgb=[68,221,136]\n";
    let spice = "\n[spice]\nkernels=['ephemeris/reference.bsp']\nbodies=['earth']\n";
    f.put("no-orbit.toml", format!("{moon}{SELECTED}"))?;
    f.put("jpl-orbit.toml", format!("{moon}{SELECTED}{orbit}"))?;
    f.put(
        "mixed-orbit.toml",
        format!("{moon}{SELECTED}{orbit}{spice}"),
    )?;
    let render = |name| -> io::Result<Vec<u8>> {
        Ok(rgb(&good(f.run(&["--scene", name, "--output", "-"])?)))
    };
    let no_orbit = render("no-orbit.toml")?;
    let jpl_orbit = render("jpl-orbit.toml")?;
    let mixed = render("mixed-orbit.toml")?;
    let visible = no_orbit
        .as_chunks::<3>()
        .0
        .iter()
        .zip(jpl_orbit.as_chunks::<3>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        visible > 0,
        "synthetic Moon trail must visibly alter the frame"
    );
    let differences = mixed
        .as_chunks::<3>()
        .0
        .iter()
        .zip(jpl_orbit.as_chunks::<3>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differences, 0, "selecting Earth only must not relocate unselected JPL Moon trail; {visible} visible control pixels");
    good(f.run(&["--validate", "--scene", "mixed-orbit.toml"])?);
    assert_eq!(
        rgb(&good(f.run(&[
            "--frame-pipe",
            "scene",
            "--scene",
            "mixed-orbit.toml"
        ])?)),
        mixed
    );
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
fn mixed_provider_failures_are_located_and_do_not_fall_back() -> io::Result<()> {
    let f = Scratch::new("mixed-faults")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    f.put(
        "ephemeris/reference.bsp",
        include_bytes!("fixtures/spice-annotation-reference.bsp"),
    )?;
    f.put("ephemeris/invalid.bsp", b"DAF/SPK \x00\x00\x00\x00")?;
    let earth = SCENE.replace("2026-12-05T00:00:00Z", "2000-01-01T12:00:00Z");
    let selected = "\n[spice]\nkernels=['ephemeris/reference.bsp']\nbodies=['earth']\n";
    let naif = earth.replace(
        "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
        "projection='rectangular'\nobserver_naif_id=-9876",
    );
    let no_kernel = naif.replace("-9876", "-32");
    let empty = selected.replace("bodies=['earth']", "bodies=[]");
    let missing_kernel = empty.replace("reference.bsp", "invalid.bsp");
    // The JPL file covers 2000-01-05, but synthetic SPICE Earth does not.
    let early = earth.replace("2000-01-01", "2000-01-05");
    f.put("selected-jpl.toml", format!("{earth}{SELECTED}{selected}"))?;
    good(f.run(&["--validate", "--scene", "selected-jpl.toml"])?);
    f.put("body-fault.toml", format!("{early}{SELECTED}{selected}"))?;
    f.put("camera-fault.toml", format!("{naif}{SELECTED}{empty}"))?;
    f.put(
        "kernel-fault.toml",
        format!("{no_kernel}{SELECTED}{missing_kernel}"),
    )?;
    // Geometric frame epoch is valid; selected Earth orbit extends beyond
    // the narrow SPK coverage. A valid DE must not hide that failure.
    let globe = earth.replace(
        "projection='orthographic'",
        "projection='globe'\nfield_of_view_deg=20.0",
    );
    let orbit = "\n[system.bodies.earth]\ndraw_orbit=true\norbit_window=[-0.01,0.01,2.0]\n";
    f.put(
        "orbit-fault.toml",
        format!("{globe}{SELECTED}{selected}{orbit}"),
    )?;
    for (scene, code, field) in [
        ("body-fault.toml", "spice_ephemeris", "spice.bodies"),
        (
            "camera-fault.toml",
            "spice_camera",
            "camera.observer_naif_id",
        ),
        ("kernel-fault.toml", "spice_ephemeris", "spice.kernels"),
        ("orbit-fault.toml", "spice_ephemeris", "spice.bodies"),
    ] {
        let check = f.run(&["--validate", "--scene", scene])?;
        assert!(!check.status.success(), "{scene} was accepted");
        let report: serde_json::Value = serde_json::from_slice(&check.stdout)?;
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == code && d["field"] == field),
            "{scene}: {report}"
        );
        assert!(
            !report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "jpl_ephemeris"),
            "incorrect DE attribution: {report}"
        );
        let frame = f.run(&["--scene", scene, "--output", "must-not-exist.png"])?;
        assert!(
            !frame.status.success(),
            "{scene} published an invalid frame"
        );
        assert!(!f.0.join("must-not-exist.png").exists());
    }
    Ok(())
}

#[test]
fn named_lighttime_preflight_uses_actual_retarded_ephemeris_and_receipt() -> io::Result<()> {
    let f = Scratch::new("named-lighttime")?;
    let time = xplanet_renderer::clock::SceneTime::parse_iso_utc("2026-12-05T00:00:00Z").unwrap();
    let start = time.julian_day() - 0.01;
    f.put("ephemeris/de.bin", kernel(false, start, start + 2.0, false))?;
    f.put(
        "pins",
        "# named marker outside retarded epoch\nposition=pluto color=0xff0000 symbolsize=4\n",
    )?;
    let base = SCENE
        .replace("projection='orthographic'", "projection='rectangular'")
        .replace("star_frequency=0.0", "star_frequency=0.0\nmarkers=['pins']");
    let corrected = base.replace(
        "projection='rectangular'",
        "projection='rectangular'\nlight_time=true",
    );
    // Host and geometric named body are valid, but distant Pluto's actual
    // retarded state precedes the narrow DE coverage. Every path must fail.
    f.put("geometric.toml", format!("{base}{SELECTED}"))?;
    f.put("retarded.toml", format!("{corrected}{SELECTED}"))?;
    f.put("config/xplanet.toml", &base)?;
    f.put("config/scene.toml", format!("{corrected}{SELECTED}"))?;
    good(f.run(&["--validate", "--scene", "geometric.toml"])?);
    let root = f.0.to_str().unwrap();
    let check = f.run(&["--validate", "--scene", "retarded.toml"])?;
    assert!(!check.status.success());
    let report: serde_json::Value = serde_json::from_slice(&check.stdout)?;
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["line"] == 2
                && d["record_field"] == "position"
                && d["message"]
                    .as_str()
                    .is_some_and(|s| s.contains("JPL ephemeris"))),
        "{report}"
    );
    for args in [
        vec!["--scene", "retarded.toml", "--output", "must-not-exist.png"],
        vec!["--frame-pipe", "scene", "--scene", "retarded.toml"],
        vec![
            "--toml-handoff-v2",
            "dependencies",
            root,
            "config/scene.toml",
        ],
        vec!["--toml-handoff-v2", "review", root, "config/scene.toml"],
    ] {
        let output = f.run(&args)?;
        assert!(
            !output.status.success(),
            "{args:?} unexpectedly accepted the unavailable named body"
        );
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("pins:2:"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(!f.0.join("must-not-exist.png").exists());
    // Same scene, now with sufficient coverage, must validate and retain
    // exact still/pipe transport and the actual dependency review seal.
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    good(f.run(&["--validate", "--scene", "retarded.toml"])?);
    let image = rgb(&good(f.run(&[
        "--scene",
        "retarded.toml",
        "--output",
        "-",
    ])?));
    assert_eq!(
        image,
        rgb(&good(f.run(&[
            "--frame-pipe",
            "scene",
            "--scene",
            "retarded.toml"
        ])?))
    );
    let receipt = good(f.run(&["--toml-handoff-v2", "review", root, "config/scene.toml"])?);
    f.put("config/desktop-v2.scene", receipt)?;
    good(f.run(&["--toml-handoff-v2", "verify", root])?);
    Ok(())
}

#[test]
fn implicit_retarded_moon_shadow_is_validated_and_never_approved_without_coverage() -> io::Result<()>
{
    use std::{
        io::{Read, Write},
        process::Stdio,
    };
    let f = Scratch::new("implicit-shadow")?;
    let instant =
        xplanet_renderer::clock::SceneTime::parse_iso_utc("2026-12-05T00:00:00Z").unwrap();
    let start = instant.julian_day() - 0.002;
    let synthetic = |start, stop| {
        let mut de = kernel(false, start, stop, false);
        // Deliberately distant synthetic Moon. Earth is within its retarded
        // frame coverage, but Moon's implicit shadow sample precedes it.
        let moon_x = 2 * RECORD + 8 * (2 + 3 * TERMS * 9);
        de[moon_x..moon_x + 8].copy_from_slice(&2.0f64.to_le_bytes());
        de
    };
    f.put("ephemeris/de.bin", synthetic(start, start + 2.0))?;
    let base = SCENE.replace("projection='orthographic'", "projection='rectangular'");
    let light = base.replace(
        "projection='rectangular'",
        "projection='rectangular'\nlight_time=true",
    );
    f.put("config/xplanet.toml", format!("{base}{SELECTED}"))?;
    f.put("config/scene.toml", format!("{light}{SELECTED}"))?;
    let root = f.0.to_str().unwrap();
    good(f.run(&[
        "--validate",
        "--scene",
        "config/xplanet.toml",
        "--project-root",
        root,
    ])?);
    // The geometric frame with the same data is valid and does produce an
    // image, so this is not a malformed header or inert coverage fixture.
    let geometric = rgb(&good(f.run(&[
        "--scene",
        "config/xplanet.toml",
        "--project-root",
        root,
        "--output",
        "-",
    ])?));
    assert!(!geometric.is_empty());
    let check = f.run(&[
        "--validate",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?;
    assert!(!check.status.success());
    let report: serde_json::Value = serde_json::from_slice(&check.stdout)?;
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "jpl_ephemeris"
                && d["field"] == "ephemeris.jpl_file"
                && d["message"]
                    .as_str()
                    .is_some_and(|s| s.contains("JPL ephemeris body 10"))),
        "{report}"
    );
    // Public inventory API itself must not describe a usable dependency
    // snapshot for an unavailable implicit source sample.
    let doc = SceneDocument::load_in_project(&f.0.join("config/scene.toml"), &f.0)?;
    assert!(doc.dependency_inventory().is_err());
    for args in [
        vec![
            "--scene-dependencies-v1",
            "--scene",
            "config/scene.toml",
            "--project-root",
            root,
        ],
        vec![
            "--toml-handoff-v2",
            "dependencies",
            root,
            "config/scene.toml",
        ],
        vec!["--toml-handoff-v2", "review", root, "config/scene.toml"],
        vec![
            "--scene",
            "config/scene.toml",
            "--project-root",
            root,
            "--output",
            "must-not-exist.png",
        ],
        vec![
            "--frame-pipe",
            "scene",
            "--scene",
            "config/scene.toml",
            "--project-root",
            root,
        ],
    ] {
        let output = f.run(&args)?;
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{args:?} unexpectedly published output"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("JPL ephemeris body 10"),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(!f.0.join("must-not-exist.png").exists());
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&f.0)
        .args([
            "--frame-worker",
            "64x64",
            "--scene",
            "config/scene.toml",
            "--project-root",
            root,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    input.write_all(b"F")?;
    let mut len = [0; 4];
    output.read_exact(&mut len)?;
    assert_eq!(
        u32::from_be_bytes(len),
        0,
        "worker must reject uncovered implicit shadow"
    );
    // Wider coverage makes the exact same scene valid for every transport.
    f.put("ephemeris/de.bin", synthetic(START, END))?;
    good(f.run(&[
        "--validate",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?);
    let frame = rgb(&good(f.run(&[
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
        "--output",
        "-",
    ])?));
    let pipe = rgb(&good(f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?));
    assert_eq!(frame, pipe);
    input.write_all(b"F")?;
    output.read_exact(&mut len)?;
    let mut bytes = vec![0; u32::from_be_bytes(len) as usize];
    output.read_exact(&mut bytes)?;
    assert_eq!(frame, rgb(&bytes));
    drop(input);
    assert!(worker.wait()?.success());
    let inventory = good(f.run(&[
        "--scene-dependencies-v1",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?);
    assert!(String::from_utf8_lossy(&inventory).contains("ephemeris.jpl_file"));
    let receipt = good(f.run(&["--toml-handoff-v2", "review", root, "config/scene.toml"])?);
    f.put("config/desktop-v2.scene", receipt)?;
    good(f.run(&["--toml-handoff-v2", "verify", root])?);
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
fn mixed_implicit_spice_earth_shadow_requires_its_retarded_state() -> io::Result<()> {
    let f = Scratch::new("mixed-shadow")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    f.put(
        "ephemeris/reference.bsp",
        include_bytes!("fixtures/spice-annotation-reference.bsp"),
    )?;
    // Selected SPICE Earth covers J2000 +/-43200 seconds. The current frame
    // is inside but the JPL Moon-fixed observer sees separately selected
    // Earth farther away than the beginning of that coverage permits.
    let base = SCENE
        .replace("body='earth'", "body='moon'")
        .replace("2026-12-05T00:00:00Z", "2000-01-01T00:01:00Z")
        .replace("projection='orthographic'", "projection='rectangular'");
    let light = base.replace(
        "projection='rectangular'",
        "projection='rectangular'\nlight_time=true",
    );
    let spice = "\n[spice]\nkernels=['ephemeris/reference.bsp']\nbodies=['earth']\n";
    f.put("config/xplanet.toml", format!("{base}{SELECTED}{spice}"))?;
    f.put("config/scene.toml", format!("{light}{SELECTED}{spice}"))?;
    let root = f.0.to_str().unwrap();
    good(f.run(&[
        "--validate",
        "--scene",
        "config/xplanet.toml",
        "--project-root",
        root,
    ])?);
    let check = f.run(&[
        "--validate",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?;
    assert!(!check.status.success());
    let report: serde_json::Value = serde_json::from_slice(&check.stdout)?;
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "spice_ephemeris"
                && d["field"] == "spice.bodies"
                && d["message"]
                    .as_str()
                    .is_some_and(|s| s.contains("NAIF body 399"))),
        "{report}"
    );
    assert!(!f
        .run(&["--toml-handoff-v2", "review", root, "config/scene.toml"])?
        .status
        .success());
    let frame = f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?;
    assert!(!frame.status.success() && frame.stdout.is_empty());
    f.put(
        "config/scene.toml",
        format!(
            "{}{SELECTED}{spice}",
            light.replace("00:01:00Z", "12:00:00Z")
        ),
    )?;
    good(f.run(&[
        "--validate",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?);
    let image = good(f.run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "config/scene.toml",
        "--project-root",
        root,
    ])?);
    assert!(!rgb(&image).is_empty());
    Ok(())
}

#[test]
fn review_binds_jpl_contents_and_identity() -> io::Result<()> {
    let f = Scratch::new("receipt")?;
    f.put("config/xplanet.toml", SCENE)?;
    f.put("config/reviewed.toml", format!("{SCENE}{SELECTED}"))?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    let root = f.0.to_str().unwrap();
    let review = good(f.run(&["--toml-handoff-v2", "review", root, "config/reviewed.toml"])?);
    let data: serde_json::Value = serde_json::from_slice(&review)?;
    assert_eq!(data["schema"], 4);
    assert_eq!(data["dependencies"]["sha256"].as_str().unwrap().len(), 64);
    let report: serde_json::Value = serde_json::from_slice(&good(f.run(&[
        "--toml-handoff-v2",
        "dependencies",
        root,
        "config/reviewed.toml",
    ])?))?;
    assert_eq!(report["sha256"], data["dependencies"]["sha256"]);
    assert!(report["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["role"] == "ephemeris.jpl_file" && entry["path"] == "ephemeris/de.bin"));
    f.put("config/desktop-v2.scene", review)?;
    good(f.run(&["--toml-handoff-v2", "verify", root])?);
    f.put("ephemeris/de.bin", kernel(true, START, END, false))?;
    let stale = f.run(&["--toml-handoff-v2", "verify", root])?;
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("Stale TOML Configurator review"));
    Ok(())
}

#[test]
fn unqualified_version_trailing_bytes_and_bad_sample_record_refuse() -> io::Result<()> {
    let f = Scratch::new("strict-layout")?;
    f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
    let mut unknown = kernel(false, START, END, false);
    unknown[2840..2844].copy_from_slice(&440u32.to_le_bytes());
    let mut trailing = kernel(false, START, END, false);
    trailing.push(0);
    let mut interval = kernel(false, START, END, false);
    interval[2 * RECORD..2 * RECORD + 8].copy_from_slice(&(START + 1.).to_le_bytes());
    for data in [unknown, trailing, interval] {
        f.put("ephemeris/de.bin", data)?;
        let validated = f.run(&["--validate", "--scene", "jpl.toml"])?;
        assert!(!validated.status.success(), "bad native DE accepted");
        let frame = f.run(&["--scene", "jpl.toml", "--output", "must-not-exist.png"])?;
        assert!(!frame.status.success());
        assert!(!f.0.join("must-not-exist.png").exists());
    }
    Ok(())
}

#[test]
fn strict_coverage_checks_corrupt_interior_orbit_record_not_only_endpoints() -> io::Result<()> {
    let f = Scratch::new("interior-sample")?;
    let jd = xplanet_renderer::clock::SceneTime::parse_iso_utc("2026-12-05T00:00:00Z")
        .unwrap()
        .julian_day();
    let start = jd - 10.;
    let mut raw = kernel(false, start, start + 20., false);
    // Expand the single synthetic record to 20 one-day records.
    raw[2652 + 16..2652 + 24].copy_from_slice(&1f64.to_le_bytes());
    let one = raw.split_off(2 * RECORD);
    for i in 0..20 {
        let mut block = one.clone();
        let day = start + f64::from(i);
        block[0..8].copy_from_slice(&day.to_le_bytes());
        block[8..16].copy_from_slice(&(day + 1.).to_le_bytes());
        // Forward orbit samples occur about 1.826 and 3.652 days
        // after the central date. Only the first interior sample is corrupt.
        if i == 11 {
            block[8 * (2 + 3 * TERMS * 2)..8 * (3 + 3 * TERMS * 2)]
                .copy_from_slice(&f64::NAN.to_le_bytes());
        }
        raw.extend(block);
    }
    f.put("ephemeris/de.bin", raw)?;
    let globe = SCENE.replace(
        "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
        "projection='globe'\nobserver_body='mars'",
    );
    f.put("geometric.toml", format!("{globe}{SELECTED}"))?;
    good(f.run(&["--validate", "--scene", "geometric.toml"])?);
    f.put("orbit.toml", format!("{globe}{SELECTED}\n[system.bodies.earth]\ndraw_orbit=true\norbit_window=[-0.01,0.01,2.0]\n"))?;
    let result = f.run(&["--validate", "--scene", "orbit.toml"])?;
    assert!(!result.status.success(), "interior corruption missed");
    assert!(String::from_utf8_lossy(&result.stdout).contains("nonfinite position"));
    let frame = f.run(&["--frame-pipe", "scene", "--scene", "orbit.toml"])?;
    assert!(!frame.status.success());
    assert!(frame.stdout.is_empty());
    Ok(())
}

#[path = "support/rayleigh.rs"]
mod rayleigh_fixture;

#[test]
fn authored_jpl_and_shared_body_appearance_bind_the_same_scene() -> io::Result<()> {
    let f = Scratch::new("jpl-rayleigh")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    rayleigh_fixture::fixture(&f.0)?;
    let base = SCENE.replace("orthographic", "globe");
    let air = "\n[lighting.rayleigh]\nrecipe='scattering/earth.recipe'\nscale=1.2\nlimb_scale=1.5\nemission_weight=0.3\n[system.bodies.moon.maps]\nno_default_map=true\n";
    f.put("scene.toml", format!("{base}{SELECTED}{air}"))?;
    good(f.run(&["--validate", "--scene", "scene.toml"])?);
    let frame = rgb(&good(f.run(&["--scene", "scene.toml", "--output", "-"])?));
    assert_eq!(
        frame,
        rgb(&good(f.run(&[
            "--frame-pipe",
            "scene",
            "--scene",
            "scene.toml"
        ])?))
    );
    let report: serde_json::Value = serde_json::from_slice(&good(f.run(&[
        "--scene-dependencies-v1",
        "--scene",
        "scene.toml",
        "--project-root",
        f.0.to_str().unwrap(),
    ])?))
    .map_err(io::Error::other)?;
    let entries = report["entries"].as_array().unwrap();
    assert!(entries.iter().any(|e| e["role"] == "ephemeris.jpl_file"));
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
    f.put(
        "off.toml",
        format!("{base}{SELECTED}{}", air.replace("scale=1.2", "scale=0")),
    )?;
    let off = rgb(&good(f.run(&["--scene", "off.toml", "--output", "-"])?));
    assert_ne!(
        frame, off,
        "Rayleigh must visibly alter the JPL-driven frame"
    );
    f.put("no-jpl.toml", format!("{base}{air}"))?;
    let default = rgb(&good(f.run(&[
        "--scene",
        "no-jpl.toml",
        "--output",
        "-",
    ])?));
    assert_ne!(
        frame, default,
        "the JPL provider must remain selected with active appearance"
    );
    Ok(())
}

#[cfg(feature = "cspice")]
#[test]
fn native_naif_and_annotation_light_time_recheck_retarded_samples() -> io::Result<()> {
    use std::{
        io::{Read, Write},
        process::Stdio,
    };
    let f = Scratch::new("naif-light-time")?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    f.put(
        "ephemeris/reference.bsp",
        include_bytes!("fixtures/spice-annotation-reference.bsp"),
    )?;
    f.put(
        "ephemeris/target.bsp",
        include_bytes!("fixtures/spice-annotation-target.bsp"),
    )?;
    let camera = SCENE
        .replace("2026-12-05T00:00:00Z", "2000-01-01T12:00:00Z")
        .replace(
            "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
            "projection='rectangular'\nobserver_naif_id=-32\nlight_time=true",
        );
    let spice =
        "\n[spice]\nkernels=['ephemeris/reference.bsp','ephemeris/target.bsp']\nbodies=[]\n";
    let apparent = format!("{camera}{SELECTED}{spice}");
    let lower = apparent.replace("2000-01-01T12:00:00Z", "2000-01-01T00:00:00Z");
    f.put("camera.toml", &apparent)?;
    f.put(
        "geometric-lower.toml",
        lower.replace("light_time=true", "light_time=false"),
    )?;
    good(f.run(&["--validate", "--scene", "geometric-lower.toml"])?);
    good(f.run(&["--validate", "--scene", "camera.toml"])?);
    f.put("config/xplanet.toml", &apparent)?;
    f.put("config/reviewed.toml", &apparent)?;
    let receipt = good(f.run(&[
        "--toml-handoff-v2",
        "review",
        f.0.to_str().unwrap(),
        "config/reviewed.toml",
    ])?);
    f.put("config/desktop-v2.scene", receipt)?;
    good(f.run(&["--toml-handoff-v2", "verify", f.0.to_str().unwrap()])?);
    f.put("config/reviewed.toml", &lower)?;
    let bad = f.run(&[
        "--toml-handoff-v2",
        "review",
        f.0.to_str().unwrap(),
        "config/reviewed.toml",
    ])?;
    assert!(!bad.status.success());
    let expected = rgb(&good(f.run(&[
        "--scene",
        "camera.toml",
        "--output",
        "-",
    ])?));
    assert_eq!(
        expected,
        rgb(&good(f.run(&[
            "--frame-pipe",
            "scene",
            "--scene",
            "camera.toml"
        ])?))
    );
    let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .current_dir(&f.0)
        .args(["--frame-worker", "64x64", "--scene", "camera.toml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = worker.stdin.take().unwrap();
    let mut output = worker.stdout.take().unwrap();
    let mut header = [0; 16];
    output.read_exact(&mut header)?;
    let mut frame = || -> io::Result<Vec<u8>> {
        input.write_all(b"F")?;
        let mut size = [0; 4];
        output.read_exact(&mut size)?;
        let mut data = vec![0; u32::from_be_bytes(size) as usize];
        output.read_exact(&mut data)?;
        Ok(data)
    };
    assert_eq!(expected, rgb(&frame()?));
    assert_eq!(expected, rgb(&frame()?));
    f.put("camera.toml", &lower)?;
    let error = f.run(&["--validate", "--scene", "camera.toml"])?;
    assert!(!error.status.success());
    let report = String::from_utf8_lossy(&error.stdout);
    assert!(report.contains("camera.observer_naif_id"), "{report}");
    assert!(report.contains("SPKINSUFFDATA"), "{report}");
    assert!(frame()?.is_empty());
    let file = f.run(&["--scene", "camera.toml", "--output", "bad.png"])?;
    assert!(!file.status.success());
    assert!(!f.0.join("bad.png").exists());
    f.put("camera.toml", &apparent)?;
    assert_eq!(expected, rgb(&frame()?));
    drop(input);
    assert!(worker.wait()?.success());
    // Real coverage of the geometric lower sample is not sufficient for an
    // apparent annotation: native validation must report the actual row.
    f.put(
        "annotation.txt",
        "-32 {} relative_to=399 color=0xff0000 symbolsize=4\n",
    )?;
    let overlay = SCENE
        .replace("2026-12-05T00:00:00Z", "2000-01-01T00:00:00Z")
        .replace(
            "projection='orthographic'\nlatitude_deg=13.0\nlongitude_deg=25.0",
            "projection='rectangular'\nlight_time=true",
        )
        .replace(
            "star_frequency=0.0",
            "star_frequency=0.0\nspice_annotations=['annotation.txt']",
        );
    let overlay_spice = "\n[spice]\nkernels=['ephemeris/target.bsp']\nbodies=[]\n";
    let overlay = format!("{overlay}{SELECTED}{overlay_spice}");
    f.put(
        "annotation-geometric.toml",
        overlay.replace("light_time=true", "light_time=false"),
    )?;
    good(f.run(&["--validate", "--scene", "annotation-geometric.toml"])?);
    f.put("annotation-light.toml", &overlay)?;
    let report = f.run(&["--validate", "--scene", "annotation-light.toml"])?;
    assert!(report.status.success());
    let report: serde_json::Value = serde_json::from_slice(&report.stdout)?;
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["line"] == 1
                && e["field"] == "layers.spice_annotations"
                && e["record_field"] == "id"
                && e["code"] == "spice_annotation_coverage"
                && e["message"].as_str().unwrap().contains("SPKINSUFFDATA")),
        "{report}"
    );
    let pipe = f.run(&["--frame-pipe", "scene", "--scene", "annotation-light.toml"])?;
    assert!(pipe.status.success() && !pipe.stdout.is_empty());
    f.put(
        "annotation-light.toml",
        overlay.replace("2000-01-01T00:00:00Z", "2000-01-01T12:00:00Z"),
    )?;
    good(f.run(&["--validate", "--scene", "annotation-light.toml"])?);
    let positive = rgb(&good(f.run(&[
        "--scene",
        "annotation-light.toml",
        "--output",
        "-",
    ])?));
    assert_eq!(
        positive,
        rgb(&good(f.run(&[
            "--frame-pipe",
            "scene",
            "--scene",
            "annotation-light.toml"
        ])?))
    );
    f.put(
        "unqualified-projection.toml",
        overlay.replace("projection='rectangular'", "projection='lambert'"),
    )?;
    let error = f.run(&["--validate", "--scene", "unqualified-projection.toml"])?;
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stdout)
        .contains("layers.spice_annotations with camera.light_time"));
    Ok(())
}
