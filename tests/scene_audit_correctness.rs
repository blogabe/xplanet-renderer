#![cfg(feature = "png-codec")]

use std::{
    fs,
    io::{self, Cursor},
    path::PathBuf,
    process::{Command, Output},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("xplanet-correctness-{name}-{}", std::process::id()));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }

    fn scene(&self, source: &str) -> io::Result<()> {
        fs::write(self.0.join("scene.toml"), source)
    }

    fn run(&self, args: &[&str]) -> io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .args(args)
            .output()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn a_small_off_axis_moon_has_no_black_center_pixel() -> io::Result<()> {
    let fixture = Fixture::new("off-axis")?;
    let scene = r#"
schema_version = 1
[target]
body = "earth"
[camera]
projection = "globe"
field_of_view_deg = 150
range_body_radii = 80
longitude_deg = 132
latitude_deg = 20
[clock]
utc = "2026-12-04T03:02:00Z"
seed = 1
[maps]
solid_rgb = [255, 255, 255]
[system.bodies.moon]
magnify = 2.0
color_rgb = [255, 255, 255]
[output]
width = 1280
height = 720
transparent = TRANSPARENT
"#;
    for transparent in ["true", "false"] {
        fixture.scene(&scene.replace("TRANSPARENT", transparent))?;
        let out = fixture.run(&["--scene", "scene.toml", "--output", "-"])?;
        assert!(out.status.success(), "{}", stderr(&out));
        let img =
            xplanet_renderer::png_codec::read_rgba8(Cursor::new(out.stdout), 8 * 1024 * 1024)?;
        assert_eq!(img.dimensions(), (1280, 720));
        let offset = (560 * 1280 + 170) * 4;
        let pixel = &img.rgba_bytes()[offset..offset + 3];
        assert!(pixel.iter().all(|&c| c >= 240), "got {pixel:?}");
    }
    Ok(())
}

#[test]
fn validation_and_render_refuse_uncovered_analytic_pluto_and_charon() -> io::Result<()> {
    let fixture = Fixture::new("pluto-range")?;
    let scene = r#"
schema_version = 1
[target]
body = "BODY"
[clock]
utc = "YEAR-01-01T00:00:00Z"
[maps]
solid_rgb = [255, 255, 255]
[output]
width = 64
height = 32
"#;
    for body in ["pluto", "charon"] {
        let scene = scene.replace("BODY", body);
        for year in ["1699", "2500"] {
            fixture.scene(&scene.replace("YEAR", year))?;
            for args in [
                ["--validate", "--scene", "scene.toml"].as_slice(),
                ["--scene", "scene.toml", "--output", "-"].as_slice(),
            ] {
                let out = fixture.run(args)?;
                assert!(!out.status.success(), "{body} {year} {args:?}");
                let combined = format!("{} {}", stderr(&out), String::from_utf8_lossy(&out.stdout));
                assert!(
                    combined.contains("analytic Pluto ephemeris range"),
                    "{combined}"
                );
            }
        }
        fixture.scene(&scene.replace("YEAR", "2000"))?;
        let out = fixture.run(&["--validate", "--scene", "scene.toml"])?;
        assert!(out.status.success(), "{out:?}");
        let out = fixture.run(&["--scene", "scene.toml", "--output", "-"])?;
        assert!(out.status.success(), "{}", stderr(&out));
    }
    Ok(())
}

#[test]
fn a_projected_earth_map_does_not_require_unused_pluto_geometry() -> io::Result<()> {
    let fixture = Fixture::new("pluto-unused")?;
    let scene = r#"
schema_version = 1
[target]
body = "earth"
[camera]
projection = "rectangular"
[clock]
utc = "2500-01-01T00:00:00Z"
seed = 1
[maps]
solid_rgb = [80, 100, 120]
[output]
width = 96
height = 64
"#;
    fixture.scene(scene)?;
    let baseline = fixture.run(&["--scene", "scene.toml", "--output", "-"])?;
    assert!(baseline.status.success(), "{}", stderr(&baseline));
    fixture.scene(&format!("{scene}\n[system.bodies.pluto]\nname = 'Pluto'\n"))?;
    let checked = fixture.run(&["--validate", "--scene", "scene.toml"])?;
    assert!(checked.status.success(), "{checked:?}");
    let rendered = fixture.run(&["--scene", "scene.toml", "--output", "-"])?;
    assert!(rendered.status.success(), "{}", stderr(&rendered));
    assert_eq!(rendered.stdout, baseline.stdout);
    Ok(())
}

#[test]
fn centered_observer_body_does_not_draw_its_ground_annotations() -> io::Result<()> {
    // drawMultipleBodies.cpp visits orbit tracks before skipping dist == 0;
    // the projection must omit only the observer body's arcs and markers.
    let fixture = Fixture::new("observer-annotations")?;
    fs::write(fixture.0.join("empty-stars"), "# no stars\n")?;
    let pin = xplanet_renderer::raster::RgbImage::from_rgb_bytes(5, 5, vec![255; 75]).unwrap();
    xplanet_renderer::png_codec::write_rgb8(fs::File::create(fixture.0.join("pin.png"))?, &pin)?;
    let mut markers = String::new();
    let mut arcs = String::new();
    for lat in (-80..=80).step_by(20) {
        for lon in (0..360).step_by(20) {
            markers.push_str(&format!("{lat} {lon} image=pin.png symbolsize=5\n"));
            if lat <= 40 {
                arcs.push_str(&format!(
                    "{lat} {lon} {} {} spacing=2 color={{255,0,255}} thickness=3\n",
                    lat + 35,
                    (lon + 60) % 360
                ));
            }
        }
    }
    markers.push_str("10 10 image=pin.png position=absolute symbolsize=5\n");
    fs::write(fixture.0.join("pins"), markers)?;
    fs::write(fixture.0.join("arcs"), arcs)?;
    for (observer, target, fov) in [("io", "jupiter", 20), ("earth", "moon", 20)] {
        for transparent in [false, true] {
            let base = format!(
                "schema_version=1\n[target]\nbody='{target}'\n[camera]\nprojection='globe'\nobserver_body='{observer}'\nfield_of_view_deg={fov}\n[clock]\nutc='2026-12-04T03:02:00Z'\nseed=1\n[maps]\nsolid_rgb=[51,85,119]\n[layers]\nstar_frequency=0\nOUTPUT_LAYERS\n[output]\nwidth=180\nheight=120\ntransparent={transparent}\n[system.defaults.annotation]\nmin_radius_for_markers_px=0\n[system.bodies.{observer}]\ncolor_rgb=[51,85,119]\n[system.bodies.{observer}.maps]\nno_default_map=true\n"
            );
            let render = |scene_base: &str,
                          target_layers: &str,
                          observer_layers: &str|
             -> io::Result<Vec<u8>> {
                let mut scene = scene_base.replace("OUTPUT_LAYERS", target_layers);
                if !observer_layers.is_empty() {
                    scene.push_str(&format!(
                        "[system.bodies.{observer}.layers]\n{observer_layers}\n"
                    ));
                }
                fixture.scene(&scene)?;
                let validation = fixture.run(&["--validate", "--scene", "scene.toml"])?;
                assert!(validation.status.success(), "{validation:?}");
                let out = fixture.run(&["--scene", "scene.toml", "--output", "-"])?;
                assert!(out.status.success(), "{}", stderr(&out));
                let img =
                    xplanet_renderer::png_codec::read_rgba8(Cursor::new(out.stdout), 1024 * 1024)?;
                assert_eq!(img.dimensions(), (180, 120));
                Ok(img.rgba_bytes().to_vec())
            };
            let control = render(&base, "", "")?;
            for layer in ["markers=['pins']", "arcs=['arcs']"] {
                assert!(
                    control == render(&base, "", layer)?,
                    "{observer} own {layer}"
                );
                let other = render(&base, layer, "")?;
                assert!(control != other, "{target} other {layer} is inert");
                assert!(
                    other == render(&base, layer, layer)?,
                    "{observer} own {layer}"
                );
            }
            // A wide view gives the observer's own orbit positive coverage,
            // even though its ground annotations must still be omitted.
            let wide = base.replace(&format!("field_of_view_deg={fov}"), "field_of_view_deg=170");
            let orbit = wide.replace(
                &format!("[system.bodies.{observer}]"),
                &format!(
                    "[system.bodies.{observer}]\ndraw_orbit=true\norbit_window=[-1.0,1.0,2.0]"
                ),
            );
            let no_orbit = render(&wide, "", "")?;
            let with_orbit = render(&orbit, "", "")?;
            assert!(no_orbit != with_orbit, "{observer} own orbit is inert");
            assert!(with_orbit == render(&orbit, "", "markers=['pins']\narcs=['arcs']")?);

            // Invisible rows still have to pass authored validation.
            for (file, row, field) in [
                ("bad-pins", "10 10 image=pin.png bogus=1\n", "markers"),
                ("bad-arcs", "10 10 20 20 bogus=1\n", "arcs"),
            ] {
                fs::write(fixture.0.join(file), row)?;
                fixture.scene(&format!(
                    "{}[system.bodies.{observer}.layers]\n{field}=['{file}']\n",
                    base.replace("OUTPUT_LAYERS", "")
                ))?;
                let v = fixture.run(&["--validate", "--scene", "scene.toml"])?;
                assert!(!v.status.success(), "malformed own-body {field} validated");
                assert!(String::from_utf8_lossy(&v.stdout).contains("bogus"));
                let out = fixture.run(&["--scene", "scene.toml", "--output", "-"])?;
                assert!(!out.status.success() && out.stdout.is_empty());
                assert!(stderr(&out).contains("bogus"));
            }
        }
    }
    Ok(())
}
