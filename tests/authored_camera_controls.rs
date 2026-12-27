#![cfg(feature = "png-codec")]

use std::{
    fs,
    io::{self, Cursor},
    path::PathBuf,
    process::{Command, Output},
};
use xplanet_renderer::{png_codec, raster::RgbImage};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> io::Result<Self> {
        let root = std::env::temp_dir().join(format!(
            "xp-authored-camera-controls-{name}-{}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let pixels = (0..64)
            .flat_map(|y| {
                (0..128).flat_map(move |x| {
                    [(2 * x + y) as u8, (x + 3 * y) as u8, (3 * x + 2 * y) as u8]
                })
            })
            .collect();
        let map = RgbImage::from_rgb_bytes(128, 64, pixels).unwrap();
        png_codec::write_rgb8(fs::File::create(root.join("day.png"))?, &map)?;
        fs::write(
            root.join("scene.conf"),
            "[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\n",
        )?;
        Ok(Self(root))
    }
    fn command(&self, args: &[&str]) -> io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .args(args)
            .output()
    }
    fn scene(&self, projection: &str, camera: &str) -> io::Result<()> {
        fs::write(self.0.join("scene.toml"), format!("schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='{projection}'\n{camera}\n[clock]\nutc='2026-12-04T03:02:00Z'\nseed=1\n[maps]\nday='day.png'\n[layers]\nstar_frequency=0\n[system.defaults.annotation]\nbody_label_max_radius_px=0\n[output]\nwidth=180\nheight=120\n"))
    }
    fn frame(&self, path: &str) -> io::Result<Vec<u8>> {
        let direct = self.command(&["--scene", path, "--output", "-"])?;
        assert!(
            direct.status.success(),
            "{}",
            String::from_utf8_lossy(&direct.stderr)
        );
        let pipe = self.command(&["--frame-pipe", "scene", "--scene", path])?;
        assert!(
            pipe.status.success(),
            "{}",
            String::from_utf8_lossy(&pipe.stderr)
        );
        let rgb = |bytes| -> io::Result<Vec<u8>> {
            Ok(png_codec::read_rgba8(Cursor::new(bytes), 1024 * 1024)?
                .rgba_bytes()
                .to_vec())
        };
        let pixels = rgb(direct.stdout)?;
        assert!(pixels == rgb(pipe.stdout)?);
        Ok(pixels)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn camera_controls_are_visible_strict_and_importable() -> io::Result<()> {
    let f = Fixture::new("controls")?;
    let caps = f.command(&["--capabilities"])?;
    assert!(caps.status.success());
    let report: serde_json::Value = serde_json::from_slice(&caps.stdout)?;
    for key in [
        "camera.center_px",
        "camera.projection_latitude_deg",
        "camera.observer_opposite_body",
        "camera.observer_orbital_plane",
        "camera.path_relative_to",
        "camera.aim_along_path",
        "camera.separation_body",
        "camera.separation_deg",
        "camera.observer_track_mode",
        "camera.observer_track_clamp",
    ] {
        assert!(report["scene_features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id.as_str() == Some(key)));
    }
    for (projection, base, camera, legacy, field) in [
        (
            "globe",
            "latitude_deg=13\nlongitude_deg=25",
            "latitude_deg=13\nlongitude_deg=25\ncenter_px=[-10,40]",
            vec!["-latitude", "13", "-longitude", "25", "-center", "-10+40"],
            "center_px",
        ),
        (
            "gnomonic",
            "latitude_deg=13\nlongitude_deg=25",
            "latitude_deg=13\nlongitude_deg=25\nprojection_latitude_deg=-37",
            vec![
                "-latitude",
                "13",
                "-longitude",
                "25",
                "-projection",
                "gnomonic",
                "-proj_param",
                "-37",
            ],
            "projection_latitude_deg",
        ),
        (
            "rectangular",
            "observer_body='sun'",
            "observer_opposite_body='sun'",
            vec!["-projection", "rectangular", "-origin", "-sun"],
            "observer_opposite_body",
        ),
    ] {
        f.scene(projection, base)?;
        let plain = f.frame("scene.toml")?;
        f.scene(projection, camera)?;
        let valid = f.command(&["--validate", "--scene", "scene.toml"])?;
        assert!(valid.status.success(), "{valid:?}");
        let selected = f.frame("scene.toml")?;
        assert!(plain != selected, "inert {field}");
        let target = format!("{field}.toml");
        let mut args = vec![
            "--import-legacy",
            "scene.conf",
            "--write",
            &target,
            "--",
            "-date",
            "20261204.030200",
            "-geometry",
            "180x120",
            "-starfreq",
            "0",
        ];
        args.extend(legacy);
        let imported = f.command(&args)?;
        assert!(
            imported.status.success(),
            "{}",
            String::from_utf8_lossy(&imported.stderr)
        );
        assert!(fs::read_to_string(f.0.join(&target))?.contains(field));
        assert!(selected == f.frame(&target)?);
    }
    for (base, selected, legacy, field) in [
        ("observer_body='moon'", "observer_body='moon'\nnorth='path'\npath_relative_to='earth'", vec!["-origin","moon","-north","path","-path_relative_to","earth"], "path_relative_to"),
        ("observer_body='moon'\nfield_of_view_deg=150\naim_along_path=true\npath_relative_to='earth'", "observer_body='moon'\nfield_of_view_deg=150\naim_along_path=true\npath_relative_to='sun'", vec!["-target","path","-origin","moon","-fov","150","-path_relative_to","sun"], "aim_along_path"),
        ("latitude_deg=13\nlongitude_deg=25\nrange_body_radii=1000", "latitude_deg=13\nlongitude_deg=25\nrange_body_radii=1000\nseparation_body='sun'\nseparation_deg=30\nnorth='separation'", vec!["-latitude","13","-longitude","25","-range","1000","-separation","sun:30","-north","separation"], "separation_body"),
    ] {
        f.scene("globe", base)?;
        let plain=f.frame("scene.toml")?;
        f.scene("globe",selected)?;
        let valid=f.command(&["--validate","--scene","scene.toml"])?;
        assert!(valid.status.success(), "{valid:?}");
        let pixels=f.frame("scene.toml")?;
        assert!(plain!=pixels,"inert {field}");
        let target=format!("{field}.toml");
        let mut args=vec!["--import-legacy","scene.conf","--write",&target,"--","-date","20261204.030200","-geometry","180x120","-starfreq","0"];
        args.extend(legacy);
        let imported=f.command(&args)?;
        assert!(imported.status.success(),"{}",String::from_utf8_lossy(&imported.stderr));
        assert!(fs::read_to_string(f.0.join(&target))?.contains(field));
        assert!(pixels==f.frame(&target)?);
    }
    f.scene("rectangular", "")?;
    let normal = f.frame("scene.toml")?;
    for side in ["above", "below"] {
        f.scene("rectangular", &format!("observer_orbital_plane='{side}'"))?;
        let orbital = f.frame("scene.toml")?;
        assert_ne!(orbital, normal);
        let target = format!("orbital-{side}.toml");
        let imported = f.command(&[
            "--import-legacy",
            "scene.conf",
            "--write",
            &target,
            "--",
            "-date",
            "20261204.030200",
            "-geometry",
            "180x120",
            "-starfreq",
            "0",
            "-projection",
            "rectangular",
            "-origin",
            side,
        ])?;
        assert!(
            imported.status.success(),
            "{}",
            String::from_utf8_lossy(&imported.stderr)
        );
        assert!(fs::read_to_string(f.0.join(&target))?.contains("observer_orbital_plane"));
        assert_eq!(orbital, f.frame(&target)?);
        f.scene("rectangular",&format!("observer_orbital_plane='{side}'\nlight_time=true\nrange_body_radii=3\nfield_of_view_deg=120"))?;
        let bare = f.frame("scene.toml")?;
        fs::write(
            f.0.join("orbital-pins"),
            "position=moon color=0xFF00FF symbolsize=5\nposition=sun color=0xFFFF00 symbolsize=5\n",
        )?;
        let scene = f.0.join("scene.toml");
        let text =
            fs::read_to_string(&scene)?.replace("[layers]", "[layers]\nmarkers=['orbital-pins']");
        fs::write(&scene, text)?;
        let marked = f.frame("scene.toml")?;
        assert_ne!(bare, marked);
        f.scene(
            "globe",
            &format!("observer_orbital_plane='{side}'\nlight_time=true"),
        )?;
        let text =
            fs::read_to_string(&scene)?.replace("[layers]", "[layers]\nmarkers=['orbital-pins']");
        fs::write(&scene, text)?;
        let refused = f.command(&["--validate", "--scene", "scene.toml"])?;
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stdout).contains("globe orbital-plane origins"));
    }
    for (projection, camera, field) in [
        (
            "globe",
            "observer_body='moon'\nnorth='path'",
            "path_relative_to",
        ),
        (
            "globe",
            "observer_body='moon'\npath_relative_to='sun'",
            "path_relative_to",
        ),
        (
            "globe",
            "observer_body='moon'\nnorth='path'\npath_relative_to='moon'",
            "path_relative_to",
        ),
        (
            "globe",
            "north='path'\npath_relative_to='sun'",
            "path_relative_to",
        ),
        (
            "globe",
            "aim_along_path=true\npath_relative_to='sun'",
            "path_relative_to",
        ),
        (
            "globe",
            "observer_body='moon'\naim_along_path=true\npath_relative_to='sun'\nradius_percent=40",
            "aim_along_path",
        ),
        (
            "rectangular",
            "observer_body='moon'\naim_along_path=true\npath_relative_to='sun'",
            "aim_along_path",
        ),
        ("globe", "north='separation'", "separation_body"),
        ("globe", "separation_body='sun'", "separation_deg"),
        (
            "globe",
            "separation_body='earth'\nseparation_deg=30",
            "separation_body",
        ),
        (
            "globe",
            "separation_body='sun'\nseparation_deg=181",
            "separation_deg",
        ),
        (
            "globe",
            "observer_orbital_plane='above'\nobserver_body='moon'",
            "observer_orbital_plane",
        ),
        (
            "globe",
            "observer_orbital_plane='above'\nlatitude_deg=12",
            "observer_orbital_plane",
        ),
        (
            "globe",
            "observer_orbital_plane='below'\nrange_body_radii=3\nfield_of_view_deg=120",
            "observer_orbital_plane",
        ),
        (
            "globe",
            "observer_orbital_plane='above'\nrange_body_radii=3\nradius_percent=40",
            "observer_orbital_plane",
        ),
        (
            "globe",
            "observer_orbital_plane='above'\nseparation_body='sun'\nseparation_deg=10",
            "observer_orbital_plane",
        ),
        ("peters", "center_px=[10,20]", "center_px"),
        ("mercator", "center_px=[10,20]", "center_px"),
        ("rectangular", "center_px=[10,20]", "center_px"),
        ("lambert", "center_px=[10,20]", "center_px"),
        ("globe", "center_px=[32769,20]", "center_px"),
        ("globe", "center_px=[1.5,20]", "center_px"),
        (
            "globe",
            "projection_latitude_deg=30",
            "projection_latitude_deg",
        ),
        (
            "bonne",
            "projection_latitude_deg=90",
            "projection_latitude_deg",
        ),
        (
            "mercator",
            "projection_latitude_deg=0",
            "projection_latitude_deg",
        ),
        (
            "gnomonic",
            "projection_latitude_deg=0",
            "projection_latitude_deg",
        ),
        (
            "globe",
            "observer_opposite_body='earth'",
            "observer_opposite_body",
        ),
        (
            "globe",
            "observer_opposite_body='sun'\nobserver_body='moon'",
            "observer_opposite_body",
        ),
        (
            "globe",
            "observer_opposite_body='sun'\nlatitude_deg=13",
            "observer_opposite_body",
        ),
        (
            "globe",
            "observer_opposite_body='bogus'",
            "observer_opposite_body",
        ),
    ] {
        f.scene(projection, camera)?;
        for args in [
            ["--validate", "--scene", "scene.toml"].as_slice(),
            ["--scene", "scene.toml", "--output", "-"].as_slice(),
            ["--frame-pipe", "scene", "--scene", "scene.toml"].as_slice(),
        ] {
            let out = f.command(args)?;
            assert!(
                !out.status.success(),
                "{projection} {camera} should refuse {args:?}"
            );
            assert!(format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
            .contains(field));
        }
    }
    for body in ["jupiter", "saturn", "uranus", "neptune"] {
        for side in ["above", "below"] {
            for range in [5, 5_000, 50_000, 200_000] {
                f.scene(
                    "globe",
                    &format!("observer_orbital_plane='{side}'\nrange_body_radii={range}"),
                )?;
                let scene = f.0.join("scene.toml");
                let source =
                    fs::read_to_string(&scene)?.replace("body='earth'", &format!("body='{body}'"));
                fs::write(
                    &scene,
                    if range == 200_000 {
                        source.replace("projection='globe'\n", "")
                    } else {
                        source
                    },
                )?;
                for args in [
                    ["--validate", "--scene", "scene.toml"].as_slice(),
                    ["--scene", "scene.toml", "--output", "-"].as_slice(),
                    ["--frame-pipe", "scene", "--scene", "scene.toml"].as_slice(),
                ] {
                    let refused = f.command(args)?;
                    let diagnostic = format!(
                        "{} {}",
                        String::from_utf8_lossy(&refused.stdout),
                        String::from_utf8_lossy(&refused.stderr)
                    );
                    assert!(!refused.status.success(), "{body} {side} {range} {args:?}");
                    assert!(
                        diagnostic.contains("camera.observer_orbital_plane does not support camera.range_body_radii in globe projection"),
                        "{body} {side} {range} {args:?}: {diagnostic}"
                    );
                }
            }
        }
    }
    fs::write(
        f.0.join("track.txt"),
        "20261204 2 13 25\n20261204.060000 3 -20 80\n20261204.120000 4 25 110\n",
    )?;
    let track = "observer_body='earth'\nobserver_track='track.txt'";
    f.scene("globe", track)?;
    let interpolated = f.frame("scene.toml")?;
    f.scene(
        "globe",
        &format!("{track}\nobserver_track_mode='interpolated'"),
    )?;
    assert_eq!(interpolated, f.frame("scene.toml")?);
    f.scene("globe", &format!("{track}\nobserver_track_mode='step'"))?;
    let stepped = f.frame("scene.toml")?;
    assert_ne!(stepped, interpolated);
    f.scene("globe", &format!("{track}\nobserver_track_mode='latest'"))?;
    let latest = f.frame("scene.toml")?;
    assert_ne!(latest, interpolated);
    assert_ne!(latest, stepped);
    let imported = f.command(&[
        "--import-legacy",
        "scene.conf",
        "--write",
        "latest.toml",
        "--",
        "-date",
        "20261204.030200",
        "-geometry",
        "180x120",
        "-starfreq",
        "0",
        "-origin",
        "earth",
        "-dynamic_origin",
        "track.txt",
    ])?;
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert_eq!(latest, f.frame("latest.toml")?);
    let scene = f.0.join("scene.toml");
    let previous = "2026-12-03T23:00:00Z";
    for mode in ["interpolated", "step"] {
        f.scene("globe", &format!("{track}\nobserver_track_mode='{mode}'"))?;
        let source = fs::read_to_string(&scene)?.replace("2026-12-04T03:02:00Z", previous);
        fs::write(&scene, &source)?;
        let refused = f.command(&["--scene", "scene.toml", "--output", "-"])?;
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr)
            .contains("outside the authored observer track"));
        fs::write(
            &scene,
            source.replace(
                &format!("observer_track_mode='{mode}'"),
                &format!("observer_track_mode='{mode}'\nobserver_track_clamp=true"),
            ),
        )?;
        let before = f.frame("scene.toml")?;
        assert_ne!(before, latest);
        let source = fs::read_to_string(&scene)?;
        fs::write(&scene, source.replace(previous, "2026-12-04T13:00:00Z"))?;
        let after = f.frame("scene.toml")?;
        assert_ne!(before, after);
    }
    for (camera, field) in [
        ("observer_track_mode='step'".to_string(), "observer_track"),
        ("observer_track_clamp=true".to_string(), "observer_track"),
        (
            format!("{track}\nobserver_track_mode='unknown'"),
            "unknown variant",
        ),
        (
            format!("{track}\nobserver_track_mode='latest'\nobserver_track_clamp=true"),
            "observer_track_clamp",
        ),
        (
            format!("{track}\nobserver_track_mode='step'\nlight_time=true"),
            "observer_track_mode",
        ),
    ] {
        f.scene("globe", &camera)?;
        let refused = f.command(&["--validate", "--scene", "scene.toml"])?;
        assert!(!refused.status.success());
        assert!(format!(
            "{} {}",
            String::from_utf8_lossy(&refused.stdout),
            String::from_utf8_lossy(&refused.stderr)
        )
        .contains(field));
    }
    fs::write(
        f.0.join("pins"),
        "position=sun color=0xFF00FF symbolsize=5\nposition=moon color=0xFFFF00 symbolsize=5\n",
    )?;
    for mode in ["interpolated", "latest"] {
        f.scene(
            "globe",
            &format!("{track}\nobserver_track_mode='{mode}'\nlight_time=true"),
        )?;
        let source = fs::read_to_string(&scene)?;
        let bare = f.frame("scene.toml")?;
        fs::write(
            &scene,
            source.replace("[layers]", "[layers]\nmarkers=['pins']"),
        )?;
        let accepted = f.command(&["--validate", "--scene", "scene.toml"])?;
        assert!(accepted.status.success(), "{accepted:?}");
        let marked = f.frame("scene.toml")?;
        assert_ne!(bare, marked);
        let deps = f.command(&[
            "--scene-dependencies-v1",
            "--scene",
            "scene.toml",
            "--project-root",
            ".",
        ])?;
        assert!(deps.status.success(), "{deps:?}");
        assert!(String::from_utf8_lossy(&deps.stdout).contains("camera.observer_track"));
    }
    // Latest is file order, not chronologically newest, and accepts a single
    // complete position. Date-only and short legacy time tokens are supported.
    fs::write(
        f.0.join("track.txt"),
        "20261204.120000 4 25 110\n20261204.200 2 13 25\n",
    )?;
    f.scene("globe", &format!("{track}\nobserver_track_mode='latest'"))?;
    let latest_unsorted = f.frame("scene.toml")?;
    fs::write(f.0.join("track.txt"), "20261204.000200 2 13 25\n")?;
    assert_eq!(latest_unsorted, f.frame("scene.toml")?);
    fs::write(f.0.join("track.txt"), "20261204\n")?;
    let refused = f.command(&["--validate", "--scene", "scene.toml"])?;
    assert!(!refused.status.success());
    f.scene("globe", "observer_orbital_plane='above'")?;
    let source = fs::read_to_string(&scene)?.replace("body='earth'", "body='sun'");
    fs::write(&scene, source)?;
    let bad = f.command(&["--validate", "--scene", "scene.toml"])?;
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stdout).contains("observer_orbital_plane"));
    Ok(())
}

#[test]
fn separation_north_uses_original_zero_sign_and_true_secondary_epoch() -> io::Result<()> {
    let f = Fixture::new("separation-north")?;
    fs::write(
        f.0.join("scene.conf"),
        "[default]\nmax_radius_for_label=0\n[earth]\nmap=day.png\n[moon]\nmap=none\n",
    )?;
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../reference/receipts/camera-separation-north-1.6.2.json"
    ))?;
    for (body, angle) in [
        ("sun", "0"),
        ("sun", "0.001"),
        ("moon", "-10"),
        ("mars", "30"),
        ("mercury", "-179.99"),
    ] {
        let angle_arg = format!("{body}:{angle}");
        let result = f.command(&[
            "--import-legacy",
            "scene.conf",
            "--write",
            "separation.toml",
            "--",
            "-target",
            "earth",
            "-date",
            "20261204.030200",
            "-geometry",
            "180x120",
            "-starfreq",
            "0",
            "-latitude",
            "13",
            "-longitude",
            "25",
            "-range",
            "1000",
            "-north",
            "separation",
            "-separation",
            &angle_arg,
        ])?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let path = f.0.join("separation.toml");
        let geometric = fs::read_to_string(&path)?;
        let mut bare = None;
        for (light_time, suffix) in [(false, "geometric"), (true, "retarded")] {
            let scene = if light_time {
                geometric.replace("[camera]", "[camera]\nlight_time=true")
            } else {
                geometric.clone()
            };
            fs::write(&path, scene)?;
            let valid = f.command(&["--validate", "--scene", "separation.toml"])?;
            assert!(valid.status.success(), "{valid:?}");
            let pixels = f.frame("separation.toml")?;
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                use sha2::{Digest, Sha256};
                let rgb: Vec<u8> = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| p[..3].iter().copied())
                    .collect();
                let digest = format!("{:x}", Sha256::digest(&rgb));
                let name = format!("{body}-{angle}-{suffix}");
                assert_eq!(
                    expected["expected"][&name].as_str(),
                    Some(digest.as_str()),
                    "{name}"
                );
            }
            // Every platform must render both requests and see the requested retarded epoch.
            if light_time {
                assert_ne!(bare.as_ref().unwrap(), &pixels, "{body}-{angle}-{suffix}");
            } else {
                bare = Some(pixels);
            }
        }
        fs::remove_file(path)?;
    }
    Ok(())
}
