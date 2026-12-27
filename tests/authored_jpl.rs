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
    png_codec::read_rgb8(Cursor::new(bytes), 64 * 64 * 4)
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
    assert!(SceneDocument::load(&f.0.join("jpl.toml")).is_err());
    for value in [
        "../escape.bin",
        "/absolute.bin",
        "ephemeris/../de.bin",
        "ephemeris\\\\de.bin",
    ] {
        f.put(
            "jpl.toml",
            format!("{SCENE}\n[ephemeris]\njpl_file='{value}'\n"),
        )?;
        assert!(
            SceneDocument::load(&f.0.join("jpl.toml")).is_err(),
            "{value}"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        f.put("real.bin", kernel(false, START, END, false))?;
        symlink(f.0.join("real.bin"), f.0.join("ephemeris/de.bin"))?;
        f.put("jpl.toml", format!("{SCENE}{SELECTED}"))?;
        assert!(SceneDocument::load(&f.0.join("jpl.toml")).is_err());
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

#[test]
fn review_binds_jpl_contents_and_identity() -> io::Result<()> {
    let f = Scratch::new("receipt")?;
    f.put("config/xplanet.toml", SCENE)?;
    f.put("config/reviewed.toml", format!("{SCENE}{SELECTED}"))?;
    f.put("ephemeris/de.bin", kernel(false, START, END, false))?;
    let root = f.0.to_str().unwrap();
    let review = good(f.run(&["--toml-handoff-v1", "review", root, "config/reviewed.toml"])?);
    let data: serde_json::Value = serde_json::from_slice(&review)?;
    assert_eq!(data["schema"], 4);
    assert_eq!(data["dependencies"]["sha256"].as_str().unwrap().len(), 64);
    let report: serde_json::Value = serde_json::from_slice(&good(f.run(&[
        "--toml-handoff-v1",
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
    good(f.run(&["--toml-handoff-v1", "verify", root])?);
    f.put("ephemeris/de.bin", kernel(true, START, END, false))?;
    let stale = f.run(&["--toml-handoff-v1", "verify", root])?;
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
