#![cfg(feature = "png-codec")]
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use xplanet_renderer::SceneDocument;

const HEAD: &str = "schema_version=1\n[target]\nbody=\"earth\"\n[camera]\n";
const TAIL: &str = "[clock]\nutc=\"2000-01-01T12:00:00Z\"\nseed=1\n[maps]\nsolid_rgb=[80,100,130]\n[output]\nwidth=64\nheight=32\n[layers]\nstar_frequency=0.0\n";
const KERNEL: &str = "[spice]\nkernels=[\"reference.bsp\"]\nbodies=[]\n";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        Self::named("contract")
    }
    fn named(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("xp-naif-camera-{name}-{}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p.canonicalize().unwrap())
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn read(&self, camera: &str, kernel: &str) -> std::io::Result<SceneDocument> {
        SceneDocument::read(
            format!("{HEAD}{camera}{TAIL}{kernel}").as_bytes(),
            &self.0.join("scene.toml"),
        )
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn explicit_naif_camera_contract_and_coverage() {
    let d = Scratch::new();
    #[cfg(not(feature = "cspice"))]
    for camera in [
        "observer_naif_id=-32\n",
        "observer_body=\"earth\"\naim_naif_id=-32\n",
    ] {
        assert!(d
            .read(camera, KERNEL)
            .err()
            .unwrap()
            .to_string()
            .contains("cspice feature"));
    }
    #[cfg(feature = "cspice")]
    {
        fs::write(
            d.0.join("reference.bsp"),
            include_bytes!("fixtures/spice-annotation-reference.bsp"),
        )
        .unwrap();
        fs::write(
            d.0.join("target.bsp"),
            include_bytes!("fixtures/spice-annotation-target.bsp"),
        )
        .unwrap();
        for (camera, kernel, needle) in [
            ("observer_naif_id=-32\n", "", "explicit [spice]"),
            (
                "observer_naif_id=399\n",
                KERNEL,
                "coincides with the target",
            ),
            (
                "observer_naif_id=399\nlight_time=true\n",
                KERNEL,
                "coincides with the target",
            ),
            (
                "observer_naif_id=-32\nobserver_body=\"mars\"\n",
                KERNEL,
                "choose either",
            ),
            ("observer_naif_id=-32\nlatitude_deg=0\n", KERNEL, "excludes"),
            (
                "observer_naif_id=-32\nrange_body_radii=2\n",
                KERNEL,
                "excludes",
            ),
            ("aim_naif_id=-32\n", KERNEL, "explicit observer"),
            (
                "observer_naif_id=-32\naim_naif_id=-32\n",
                KERNEL,
                "must differ",
            ),
            (
                "projection=\"rectangular\"\nobserver_body=\"earth\"\naim_naif_id=-32\n",
                KERNEL,
                "globe projection",
            ),
            ("observer_naif_id=-2147483649\n", KERNEL, "invalid"),
        ] {
            let error = d.read(camera, kernel).err().unwrap().to_string();
            assert!(error.contains(needle), "{camera}: {error}");
        }
        for (body, id) in [("earth", 399), ("mercury", 1), ("venus", 2), ("venus", 299)] {
            for light_time in [false, true] {
                let head = HEAD.replace("body=\"earth\"", &format!("body=\"{body}\""));
                fs::write(
                    d.0.join("singular.toml"),
                    format!("{head}observer_naif_id={id}\nlight_time={light_time}\n{TAIL}{KERNEL}"),
                )
                .unwrap();
                for command in [
                    vec!["--validate", "--scene", "singular.toml"],
                    vec!["--scene", "singular.toml", "--output", "-"],
                    vec![
                        "--scene-dependencies-v1",
                        "--scene",
                        "singular.toml",
                        "--project-root",
                        ".",
                    ],
                ] {
                    let result = d.run(&command);
                    assert!(!result.status.success());
                    let text = format!(
                        "{} {}",
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    );
                    assert!(
                        text.contains("camera.observer_naif_id coincides with the target"),
                        "{text}"
                    );
                    assert!(!result.stdout.starts_with(b"\x89PNG"));
                }
            }
        }
        fs::write(d.0.join("iss.omm.csv"), concat!(
            "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,",
            "RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\n",
            "Synthetic LEO,25544,2000-01-01T12:00:00Z,15.66405366,0.0006431,",
            "51.6297,78.4979,344.6528,119.5204,0,0,0\n",
        )).unwrap();
        for camera in [
            "projection='orthographic'\nobserver_naif_id=-32\n",
            "projection='mercator'\nobserver_naif_id=-32\n",
            "observer_naif_id=-32\naim_norad_id=25544\nnorad_catalog='iss.omm.csv'\nfield_of_view_deg=30\n",
            "observer_norad_id=25544\naim_naif_id=-32\nnorad_catalog='iss.omm.csv'\nfield_of_view_deg=90\n",
        ] {
            for light in [false,true] {
                fs::write(d.0.join("mixed.toml"),format!("{HEAD}{camera}light_time={light}\n{TAIL}{KERNEL}")).unwrap();
                let accepted=d.run(&["--validate","--scene","mixed.toml"]);
                assert!(accepted.status.success(),"{camera} {light}: {accepted:?}");
                let actual=d.run(&["--scene","mixed.toml","--output","-"]);
                assert!(actual.status.success(),"{camera} {light}: {actual:?}");
                let pipe=d.run(&["--frame-pipe","scene","--scene","mixed.toml"]);
                assert!(pipe.status.success(),"{camera}: {pipe:?}");
                let decoded = |out: &[u8]| xplanet_renderer::png_codec::read_rgb8(std::io::Cursor::new(out), 128 * 1024).unwrap().rgb_bytes().to_vec();
                assert_eq!(decoded(&actual.stdout), decoded(&pipe.stdout));
            }
        }
        for camera in [
            "observer_naif_id=-32\nobserver_norad_id=25544\nnorad_catalog='iss.omm.csv'\n",
            "observer_body='moon'\naim_norad_id=25544\naim_naif_id=-32\nnorad_catalog='iss.omm.csv'\n",
        ] {
            assert!(d.read(camera,KERNEL).err().unwrap().to_string().contains("choose either"));
        }
        fs::create_dir(d.0.join("config")).unwrap();
        fs::write(d.0.join("config/xplanet.toml"), format!("{HEAD}{TAIL}")).unwrap();
        let scene = |camera: &str, kernel: &str| {
            fs::write(
                d.0.join("config/scene.toml"),
                format!("{HEAD}{camera}{TAIL}{kernel}"),
            )
            .unwrap()
        };
        for camera in [
            "observer_norad_id=25544\npath_relative_naif_id=-32\nnorth='path'\nnorad_catalog='iss.omm.csv'\n",
            "observer_naif_id=-32\npath_relative_norad_id=25544\nnorth='path'\nnorad_catalog='iss.omm.csv'\n",
        ] {
            scene(&format!("{camera}light_time=true\n"), KERNEL);
            let accepted=d.run(&["--validate","--scene","config/scene.toml","--project-root","."]);
            assert!(accepted.status.success(),"{camera} {accepted:?}");
            let actual=d.run(&["--scene","config/scene.toml","--project-root",".","--output","-"]);
            assert!(actual.status.success(),"{camera} {actual:?}");
            let deps=d.run(&["--toml-handoff-v2","dependencies",".","config/scene.toml"]);
            assert!(deps.status.success(),"{camera} {deps:?}");
            let report=String::from_utf8_lossy(&deps.stdout);
            assert!(report.contains("spice.kernels") && report.contains("camera.norad_catalog"));
            let review=d.run(&["--toml-handoff-v2","review",".","config/scene.toml"]);
            assert!(review.status.success(),"{camera} {review:?}");
            fs::write(d.0.join("config/desktop-v2.scene"),review.stdout).unwrap();
            assert!(d.run(&["--toml-handoff-v2","verify","."]).status.success());
        }
        let same = "observer_naif_id=-32\npath_relative_naif_id=-32\nnorth='path'\n";
        assert!(d
            .read(same, KERNEL)
            .err()
            .unwrap()
            .to_string()
            .contains("must differ"));
        let valid = || {
            d.run(&[
                "--validate",
                "--scene",
                "config/scene.toml",
                "--project-root",
                ".",
            ])
        };
        let frame = || {
            d.run(&[
                "--scene",
                "config/scene.toml",
                "--project-root",
                ".",
                "--output",
                "-",
            ])
        };
        let pixels = |raw: &[u8]| {
            xplanet_renderer::png_codec::read_rgb8(std::io::Cursor::new(raw), 128 * 1024)
                .unwrap()
                .rgb_bytes()
                .to_vec()
        };
        let control = "projection=\"rectangular\"\n";
        scene(control, "");
        let control = frame();
        assert!(control.status.success(), "{control:?}");
        for camera in [
            "projection=\"rectangular\"\nobserver_naif_id=-32\n",
            "observer_body=\"earth\"\naim_naif_id=-32\nfield_of_view_deg=30\n",
        ] {
            scene(camera, KERNEL);
            let accepted = valid();
            assert!(accepted.status.success(), "{accepted:?}");
            let actual = frame();
            assert!(
                actual.status.success(),
                "{}",
                String::from_utf8_lossy(&actual.stderr)
            );
            let rgb = pixels(&actual.stdout);
            assert_ne!(pixels(&control.stdout), rgb);
            let pipe = d.run(&[
                "--frame-pipe",
                "scene",
                "--scene",
                "config/scene.toml",
                "--project-root",
                ".",
                "--at",
                "2000-01-01T12:00:00Z",
            ]);
            assert!(pipe.status.success(), "{pipe:?}");
            assert_eq!(pixels(&pipe.stdout), rgb);
            let deps = d.run(&[
                "--toml-handoff-v2",
                "dependencies",
                ".",
                "config/scene.toml",
            ]);
            assert!(deps.status.success(), "{deps:?}");
            assert!(String::from_utf8_lossy(&deps.stdout).contains("spice.kernels"));
            let review = d.run(&["--toml-handoff-v2", "review", ".", "config/scene.toml"]);
            assert!(review.status.success(), "{review:?}");
            fs::write(d.0.join("config/desktop-v2.scene"), review.stdout).unwrap();
            let verify = || d.run(&["--toml-handoff-v2", "verify", "."]);
            assert!(verify().status.success());
            let reference = d.0.join("reference.bsp");
            let original = fs::read(&reference).unwrap();
            let mut mutated = original.clone();
            mutated.push(0);
            fs::write(&reference, mutated).unwrap();
            assert!(!verify().status.success());
            fs::write(&reference, original).unwrap();
            // The older kernel stamp also binds file metadata. Explicitly
            // re-review the restored bytes rather than reusing a stale stamp.
            let restored = d.run(&["--toml-handoff-v2", "review", ".", "config/scene.toml"]);
            assert!(restored.status.success(), "{restored:?}");
            fs::write(d.0.join("config/desktop-v2.scene"), restored.stdout).unwrap();
            assert!(verify().status.success());
            let mut worker = Command::new(env!("CARGO_BIN_EXE_xplanet"))
                .current_dir(&d.0)
                .args([
                    "--frame-worker",
                    "64x32",
                    "--scene",
                    "config/scene.toml",
                    "--project-root",
                    ".",
                ])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            use std::io::{Read, Write};
            let mut input = worker.stdin.take().unwrap();
            let mut output = worker.stdout.take().unwrap();
            let mut header = [0; 16];
            output.read_exact(&mut header).unwrap();
            assert_eq!(&header[..4], b"XPW1");
            let mut one = || {
                input.write_all(b"F").unwrap();
                let mut size = [0; 4];
                output.read_exact(&mut size).unwrap();
                let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
                output.read_exact(&mut bytes).unwrap();
                bytes
            };
            assert_eq!(pixels(&one()), rgb);
            scene(camera, &KERNEL.replace("reference.bsp", "target.bsp"));
            assert!(one().is_empty());
            scene(camera, KERNEL);
            assert_eq!(pixels(&one()), rgb);
            drop(input);
            assert!(worker.wait().unwrap().success());
            let dir = if camera.contains("aim_naif") {
                "aim-timeline"
            } else {
                "origin-timeline"
            };
            let timeline = d.run(&[
                "--timeline",
                "2000-01-01T12:00:00Z",
                "2000-01-02T12:00:00Z",
                "86400",
                "--output-dir",
                dir,
                "--",
                "--scene",
                "config/scene.toml",
                "--project-root",
                ".",
            ]);
            assert!(!timeline.status.success());
            assert!(d.0.join(dir).join("frame-00001.png").exists());
            assert!(!d.0.join(dir).join("frame-00002.png").exists());
            assert!(!d.0.join(dir).join("index.tsv").exists());
            scene(camera, &KERNEL.replace("reference.bsp", "target.bsp"));
            let missing = valid();
            assert!(!missing.status.success(), "{missing:?}");
            let message = String::from_utf8_lossy(&missing.stdout);
            assert!(
                message.contains("camera.observer_naif_id")
                    || message.contains("camera.aim_naif_id"),
                "{message}"
            );
            let failed = frame();
            assert!(
                !failed.status.success() && failed.stdout.is_empty(),
                "{failed:?}"
            );
        }
    }
    fs::write(d.0.join("scene.conf"), "[earth]\nmap=none\n").unwrap();
    let rejected = d.run(&[
        "--import-legacy",
        "scene.conf",
        "--write",
        "imported.toml",
        "--",
        "-origin",
        "naif-32",
        "-spice_file",
        "camera",
    ]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("[spice].kernels"));
    assert!(!d.0.join("imported.toml").exists());
}

#[cfg(all(unix, feature = "cspice"))]
#[test]
fn contained_spk_alias_preserves_camera_and_binds_native_target() {
    use std::os::unix::fs::symlink;
    let d = Scratch::named("kernel-link");
    let outside = Scratch::named("kernel-outside");
    let data = include_bytes!("fixtures/spice-annotation-reference.bsp");
    fs::write(d.0.join("real.bsp"), data).unwrap();
    fs::write(d.0.join("other.bsp"), data).unwrap();
    fs::write(outside.0.join("outside.bsp"), data).unwrap();
    fs::create_dir(d.0.join("config")).unwrap();
    fs::write(d.0.join("config/xplanet.toml"), HEAD).unwrap();
    let scene = format!("{HEAD}projection='rectangular'\nobserver_naif_id=-32\n{TAIL}{KERNEL}");
    let alias = scene.replace("reference.bsp", "alias.bsp");
    fs::write(
        d.0.join("config/reviewed.toml"),
        scene.replace("reference.bsp", "real.bsp"),
    )
    .unwrap();
    let frame = || {
        d.run(&[
            "--scene",
            "config/reviewed.toml",
            "--project-root",
            ".",
            "--output",
            "-",
        ])
    };
    let direct = frame();
    assert!(direct.status.success(), "{direct:?}");
    let link = d.0.join("alias.bsp");
    symlink("real.bsp", &link).unwrap();
    fs::write(d.0.join("config/reviewed.toml"), &alias).unwrap();
    let actual = frame();
    assert!(actual.status.success(), "{actual:?}");
    assert_eq!(direct.stdout, actual.stdout);
    assert!(d
        .run(&[
            "--validate",
            "--scene",
            "config/reviewed.toml",
            "--project-root",
            "."
        ])
        .status
        .success());
    let report = d.run(&[
        "--scene-dependencies-v1",
        "--scene",
        "config/reviewed.toml",
        "--project-root",
        ".",
    ]);
    assert!(report.status.success(), "{report:?}");
    let json: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    let row = json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "spice.kernels")
        .unwrap();
    assert_eq!(row["path"], "alias.bsp");
    assert_eq!(row["resolved_path"], "real.bsp");
    let review = d.run(&["--toml-handoff-v2", "review", ".", "config/reviewed.toml"]);
    assert!(review.status.success(), "{review:?}");
    fs::write(d.0.join("config/desktop-v2.scene"), review.stdout).unwrap();
    assert!(d
        .run(&["--toml-handoff-v2", "verify", "."])
        .status
        .success());
    fs::remove_file(&link).unwrap();
    symlink("other.bsp", &link).unwrap();
    assert!(!d
        .run(&["--toml-handoff-v2", "verify", "."])
        .status
        .success());
    assert_eq!(direct.stdout, frame().stdout);
    fs::write(d.0.join("other.bsp"), b"bad SPK").unwrap();
    assert!(!frame().status.success());
    fs::remove_file(&link).unwrap();
    symlink(outside.0.join("outside.bsp"), link).unwrap();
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
        vec!["--toml-handoff-v2", "review", ".", "config/reviewed.toml"],
    ] {
        let result = d.run(&args);
        assert!(!result.status.success(), "{args:?}");
        if args[0] != "--validate" {
            assert!(result.stdout.is_empty());
        }
    }
}
