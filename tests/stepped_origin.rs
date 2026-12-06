#![cfg(all(feature = "png-codec", not(feature = "toml-runtime")))]

use std::{fs, io, path::PathBuf, process::Command};
use xplanet_renderer::png_codec;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stepped_origin_uses_frame_epoch_for_companion_points() -> io::Result<()> {
    let dir = Scratch(
        std::env::temp_dir().join(format!("xplanet-stepped-origin-{}", std::process::id())),
    );
    fs::create_dir(&dir.0)?;
    let row_date = "20040630.210000";
    fs::write(
        dir.0.join("camera"),
        format!("{row_date} 6.010 -11.477 261.561 9.715\n"),
    )?;
    fs::write(dir.0.join("empty-stars"), "# empty star catalogue\n")?;
    fs::write(
        dir.0.join("scene.conf"),
        concat!(
            "[default]\ncolor={0,0,0}\nmax_radius_for_label=0\n",
            "[saturn]\ncolor={0,0,0}\n",
            "[tethys]\ncolor={0,255,0}\n",
        ),
    )?;

    let has_tethys = |date: &str| -> io::Result<bool> {
        let output = dir.0.join(format!("{date}.png"));
        let child = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .arg("-searchdir")
            .arg(&dir.0)
            .args(["-config", "scene.conf", "-geometry", "400x300"])
            .args(["-starmap", "empty-stars", "-starfreq", "0"])
            .args(["-body", "saturn", "-origin_file", "camera"])
            .args(["-date", date, "-output"])
            .arg(&output)
            .output()?;
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        let image = png_codec::read_map_rgb(
            io::BufReader::new(fs::File::open(output)?),
            None,
            400 * 300 * 3,
        )?;
        Ok(image.rgb_bytes().as_chunks::<3>().0.iter().any(|pixel| {
            pixel[1] > pixel[0].saturating_add(16) && pixel[1] > pixel[2].saturating_add(16)
        }))
    };

    // 1.6.2 sees Tethys with the two dates aligned, but not when only the
    // camera (and not the planet map) is stepped back to the 2004 row.
    assert!(has_tethys(row_date)?);
    assert!(!has_tethys("20261204.030200")?);
    Ok(())
}
