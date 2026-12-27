#![cfg(feature = "png-codec")]

use std::{
    fs,
    io::{self, Cursor},
    path::PathBuf,
    process::{Command, Output},
};
use xplanet_renderer::{png_codec, raster::RgbImage};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> io::Result<Self> {
        let path =
            std::env::temp_dir().join(format!("xp-authored-appearance-{}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    fn cli(&self, args: &[&str]) -> io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&self.0)
            .env("TZ", "UTC")
            .args(args)
            .output()
    }

    fn scene(&self, camera: &str, layers: &str, label: &str) -> io::Result<()> {
        fs::write(
            self.0.join("scene.toml"),
            format!(
                "schema_version=1\n[camera]\n{camera}\n[clock]\nutc='2004-01-05T12:28:10Z'\n[maps]\nday='day.png'\n[layers]\nstar_frequency=0\n{layers}\n[output]\nwidth=160\nheight=120\n{label}"
            ),
        )
    }

    fn render(&self, camera: &str, layers: &str) -> io::Result<Vec<u8>> {
        self.scene(camera, layers, "")?;
        let report = self.cli(&["--validate", "--scene", "scene.toml"])?;
        assert!(report.status.success(), "{report:?}");
        let result = self.cli(&["--scene", "scene.toml", "--output", "-"])?;
        assert!(result.status.success(), "{result:?}");
        Ok(png_codec::read_rgb8(Cursor::new(result.stdout), 1 << 20)?
            .rgb_bytes()
            .to_vec())
    }

    fn refuse(&self, camera: &str, layers: &str, label: &str, field: &str) -> io::Result<()> {
        self.scene(camera, layers, label)?;
        let result = self.cli(&["--validate", "--scene", "scene.toml"])?;
        assert!(!result.status.success(), "{field}: {result:?}");
        let report = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            report.contains(field) || stderr.contains(field),
            "{field}: {result:?}"
        );
        let result = self.cli(&["--scene", "scene.toml", "--output", "bad.png"])?;
        assert!(!result.status.success(), "{field}: {result:?}");
        assert!(!self.0.join("bad.png").exists());
        Ok(())
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn authored_appearance_controls_are_visible_default_preserving_and_strict() -> io::Result<()> {
    let dir = Scratch::new()?;
    let pixels = (0..128 * 64)
        .flat_map(|i| {
            let x = (i % 128) as u8;
            let y = (i / 128) as u8;
            [80 + x, 70 + y * 2, x + y]
        })
        .collect();
    png_codec::write_rgb8(
        fs::File::create(dir.0.join("day.png"))?,
        &RgbImage::from_rgb_bytes(128, 64, pixels).unwrap(),
    )?;
    let mut stars = String::new();
    for dec in (-75..=75).step_by(15) {
        for ra in 0..24 {
            stars.push_str(&format!("{dec} {ra} {}\n", 1 + ra % 8));
        }
    }
    fs::write(dir.0.join("stars.txt"), stars)?;

    let sun = "body='sun'\nlatitude_deg=13\nlongitude_deg=25\nradius_percent=8";
    let normal = dir.render(sun, "")?;
    assert_eq!(normal, dir.render(sun, "sun_glare_ratio=28")?);
    assert_ne!(normal, dir.render(sun, "sun_glare_ratio=0")?);
    let jupiter = "body='jupiter'\nlatitude_deg=13\nlongitude_deg=25";
    let normal = dir.render(jupiter, "")?;
    assert_ne!(
        normal,
        dir.render(&format!("{jupiter}\ngrs_longitude_deg=0"), "")?
    );
    assert_ne!(
        normal,
        dir.render(&format!("{jupiter}\ngrs_longitude_deg=90"), "")?
    );
    let earth = "body='earth'\nlatitude_deg=13\nlongitude_deg=25\nfield_of_view_deg=80";
    let normal = dir.render(earth, "stars='stars.txt'")?;
    assert_eq!(
        normal,
        dir.render(
            earth,
            "stars='stars.txt'\nstar_base_magnitude=10\nstar_log_step=0.4"
        )?
    );
    assert_ne!(
        normal,
        dir.render(earth, "stars='stars.txt'\nstar_base_magnitude=4")?
    );
    assert_ne!(
        normal,
        dir.render(earth, "stars='stars.txt'\nstar_log_step=0.2")?
    );

    for (camera, layers, field) in [
        ("grs_longitude_deg=361", "", "camera.grs_longitude_deg"),
        ("grs_longitude_deg=nan", "", "camera.grs_longitude_deg"),
        ("", "sun_glare_ratio=-1", "layers.sun_glare_ratio"),
        ("", "sun_glare_ratio=inf", "layers.sun_glare_ratio"),
        ("", "star_base_magnitude=nan", "layers.star_base_magnitude"),
        ("", "star_log_step=inf", "layers.star_log_step"),
    ] {
        dir.refuse(camera, layers, "", field)?;
    }
    // A readable font path alone cannot make a no-FreeType build validate a
    // scene that the same binary is incapable of rendering.
    if !cfg!(feature = "freetype-text") {
        fs::write(dir.0.join("readable.ttf"), b"readable font path")?;
        dir.refuse(
            "",
            "",
            "[label]\nfont='readable.ttf'\noffset='+5+5'\ncolor_rgb=[1,2,3]\ntitle='Test'\nbody='moon'\naltitude=true\nutc=true",
            "freetype-text",
        )?;
        let _ = dir.render("", "")?;
    }
    // Document validation must reject malformed values before a font check.
    let label = "[label]\nfont='missing.ttf'\noffset='+5+5'\ncolor_rgb=[1,2,3]\n";
    for (setting, field) in [
        ("body='eu'", "label.body"),
        ("title='bad\u{7}'", "title"),
        ("altitude='true'", "altitude"),
        ("utc=1", "utc"),
    ] {
        dir.refuse("", "", &format!("{label}{setting}"), field)?;
    }
    Ok(())
}
