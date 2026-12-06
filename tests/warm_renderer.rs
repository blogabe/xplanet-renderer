#![cfg(feature = "png-codec")]

use std::{
    fs::{self, File, FileTimes},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use xplanet_renderer::{SceneFrame, SceneRequest, WarmRenderer, png_codec, raster::RgbImage};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "xplanet-warm-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_map(path: &Path, base: [u8; 3]) -> io::Result<()> {
    let pixels = (0..64 * 32)
        .flat_map(|i| base.map(|v| v.saturating_add(((i % 64) / 8) as u8)))
        .collect();
    png_codec::write_rgb8(
        File::create(path)?,
        &RgbImage::from_rgb_bytes(64, 32, pixels).unwrap(),
    )
}

fn scene(
    dir: &Path,
    projection: Option<&str>,
    date: &str,
    transparency: bool,
) -> io::Result<SceneRequest> {
    let mut args = vec![
        "-config".into(),
        dir.join("scene.conf").to_str().unwrap().into(),
        "-searchdir".into(),
        dir.to_str().unwrap().into(),
        "-starmap".into(),
        dir.join("empty-stars").to_str().unwrap().into(),
        "-geometry".into(),
        "160x96".into(),
        "-latitude".into(),
        "17".into(),
        "-longitude".into(),
        "42".into(),
        "-starfreq".into(),
        "0".into(),
    ];
    if let Some(projection) = projection {
        args.extend(["-projection".into(), projection.into()]);
    }
    Ok(
        SceneRequest::from_legacy_args(&args, date.parse().unwrap(), 123)?
            .with_transparency(transparency),
    )
}

fn compare(cold: &SceneFrame, warm: &SceneFrame) {
    assert_eq!(cold.dimensions(), warm.dimensions());
    match (cold, warm) {
        (SceneFrame::Rgb(a), SceneFrame::Rgb(b)) => assert!(a.rgb_bytes() == b.rgb_bytes()),
        (SceneFrame::Rgba(a), SceneFrame::Rgba(b)) => assert!(a.rgba_bytes() == b.rgba_bytes()),
        _ => panic!("frame formats differ"),
    }
}

fn pixels(frame: &SceneFrame) -> &[u8] {
    match frame {
        SceneFrame::Rgb(rgb) => rgb.rgb_bytes(),
        SceneFrame::Rgba(rgba) => rgba.rgba_bytes(),
    }
}

fn fixture(dir: &Path) -> io::Result<()> {
    fs::write(dir.join("empty-stars"), "# blank catalogue\n")?;
    fs::write(
        dir.join("scene.conf"),
        "[earth]\nmap=warm-test-earth.png\ncloud_map=warm-test-cloud.png\ncloud_threshold=0\n",
    )?;
    write_map(&dir.join("warm-test-cloud.png"), [45, 45, 45])
}

fn atomic_replace(source: &Path, target: &Path, mtime: std::time::SystemTime) -> io::Result<()> {
    File::options()
        .write(true)
        .open(source)?
        .set_times(FileTimes::new().set_modified(mtime))?;
    fs::rename(source, target)
}

#[test]
fn exact_globe_and_lambert_after_unchanged_inputs_and_equal_metadata_cloud_swap() -> io::Result<()>
{
    for projection in [None, Some("lambert")] {
        let dir = Scratch::new()?;
        let path = &dir.0;
        fixture(path)?;
        write_map(&path.join("warm-test-earth.png"), [154, 60, 20])?;
        let cloud = path.join("warm-test-cloud.png");
        let replacement = path.join("replacement.png");
        write_map(&replacement, [245, 245, 245])?;
        // Use padding after IEND to make different but valid PNGs exactly the
        // same length regardless of encoder output sizes.
        let len = fs::metadata(&cloud)?
            .len()
            .max(fs::metadata(&replacement)?.len());
        for p in [&cloud, &replacement] {
            File::options().write(true).open(p)?.set_len(len)?;
        }
        let requested = scene(path, projection, "20261204.120000", projection.is_none())?;
        let mut warm = WarmRenderer::new(32 * 1024);
        let first = requested.render()?;
        compare(&first, &warm.render(&requested)?);
        assert_eq!(warm.stats().decoded, 2);
        compare(&first, &warm.render(&requested)?);
        assert_eq!(warm.stats().reused, 2);
        // Also prove cached pixels never capture a frame's epoch or lighting.
        let next_time = scene(path, projection, "20261204.180000", projection.is_none())?;
        let at_new_time = next_time.render()?;
        assert!(pixels(&at_new_time) != pixels(&first));
        compare(&at_new_time, &warm.render(&next_time)?);
        assert_eq!(warm.stats().reused, 4);
        let before = fs::metadata(&cloud)?;
        atomic_replace(&replacement, &cloud, before.modified()?)?;
        let after = fs::metadata(&cloud)?;
        assert_eq!(before.len(), after.len());
        assert_eq!(before.modified()?, after.modified()?);
        let changed = requested.render()?;
        assert!(pixels(&first) != pixels(&changed), "cold positive control");
        compare(&changed, &warm.render(&requested)?);
        assert_eq!(warm.stats().decoded, 3);
        assert_eq!(warm.stats().reused, 5);
        assert_eq!(warm.stats().retained_maps, 2);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn exact_globe_and_lambert_after_same_path_monthly_symlink_swap() -> io::Result<()> {
    use std::os::unix::fs::symlink;

    for projection in [None, Some("lambert")] {
        let dir = Scratch::new()?;
        let path = &dir.0;
        fixture(path)?;
        write_map(&path.join("january.png"), [154, 60, 20])?;
        write_map(&path.join("february.png"), [20, 150, 154])?;
        symlink("january.png", path.join("warm-test-earth.png"))?;
        let request = scene(path, projection, "20261204.120000", false)?;
        let mut warm = WarmRenderer::default();
        let first = request.render()?;
        compare(&first, &warm.render(&request)?);
        symlink("february.png", path.join("next-link"))?;
        fs::rename(path.join("next-link"), path.join("warm-test-earth.png"))?;
        let changed = request.render()?;
        assert!(pixels(&first) != pixels(&changed), "cold positive control");
        compare(&changed, &warm.render(&request)?);
        assert_eq!(warm.stats().decoded, 3);
        assert_eq!(warm.stats().reused, 1);
    }
    Ok(())
}

#[test]
fn warm_retention_is_bounded_and_clearing_does_not_change_output() -> io::Result<()> {
    let dir = Scratch::new()?;
    fixture(&dir.0)?;
    write_map(&dir.0.join("warm-test-earth.png"), [154, 60, 20])?;
    let request = scene(&dir.0, None, "20261204.120000", false)?;
    let expected = request.render()?;
    for max in [0, 8 * 1024, 16 * 1024] {
        let mut warm = WarmRenderer::new(max);
        for _ in 0..3 {
            compare(&expected, &warm.render(&request)?);
            assert!(warm.stats().retained_bytes <= max);
        }
        assert_eq!(warm.stats().retained_maps, max / (8 * 1024));
        let prior = warm.stats();
        warm.clear();
        assert_eq!(warm.stats().retained_bytes, 0);
        assert_eq!(warm.stats().retained_maps, 0);
        assert_eq!(warm.stats().decoded, prior.decoded);
        assert_eq!(warm.stats().reused, prior.reused);
        compare(&expected, &warm.render(&request)?);
        assert_eq!(warm.stats().decoded, prior.decoded + 2);
    }
    Ok(())
}

#[test]
fn a_broken_replacement_is_not_hidden_by_the_cache() -> io::Result<()> {
    let dir = Scratch::new()?;
    fixture(&dir.0)?;
    let map = dir.0.join("warm-test-earth.png");
    write_map(&map, [154, 60, 20])?;
    let request = scene(&dir.0, None, "20261204.120000", false)?;
    let mut warm = WarmRenderer::default();
    let first = warm.render(&request)?;
    let good = fs::read(&map)?;
    fs::write(&map, vec![0; good.len()])?;
    assert!(request.render().is_err());
    assert!(warm.render(&request).is_err());
    fs::write(&map, good)?;
    compare(&first, &warm.render(&request)?);
    Ok(())
}

#[test]
fn switching_jupiters_longitude_does_not_mutate_shared_source_pixels() -> io::Result<()> {
    let dir = Scratch::new()?;
    let path = &dir.0;
    fixture(path)?;
    fs::write(
        path.join("scene.conf"),
        "[jupiter]\nmap=warm-test-jupiter.png\n",
    )?;
    write_map(&path.join("warm-test-jupiter.png"), [154, 60, 20])?;
    let args = vec![
        "-config".into(),
        path.join("scene.conf").to_str().unwrap().into(),
        "-searchdir".into(),
        path.to_str().unwrap().into(),
        "-body".into(),
        "jupiter".into(),
        "-geometry".into(),
        "160x96".into(),
        "-projection".into(),
        "lambert".into(),
        "-grs_longitude".into(),
    ];
    let make = |longitude: &str| -> io::Result<SceneRequest> {
        let mut options = args.clone();
        options.push(longitude.into());
        SceneRequest::from_legacy_args(&options, "20261204.120000".parse().unwrap(), 123)
    };
    let first = make("25")?;
    let second = make("110")?;
    let mut warm = WarmRenderer::default();
    let a = first.render()?;
    let b = second.render()?;
    assert!(pixels(&a) != pixels(&b), "cold positive control");
    compare(&a, &warm.render(&first)?);
    compare(&b, &warm.render(&second)?);
    compare(&a, &warm.render(&first)?);
    assert_eq!(warm.stats().decoded, 1);
    assert_eq!(warm.stats().reused, 2);
    Ok(())
}

#[test]
fn changing_map_quality_keeps_legacy_and_color_and_data_decodes_separate() -> io::Result<()> {
    let dir = Scratch::new()?;
    let path = &dir.0;
    fixture(path)?;
    write_map(&path.join("warm-test-earth.png"), [154, 60, 20])?;
    fs::write(
        path.join("scene.conf"),
        "[earth]\nmap=warm-test-earth.png\nnight_map=dual-role.png\ncloud_map=dual-role.png\ncloud_threshold=0\n",
    )?;
    let source_pixels = (0..128 * 64)
        .flat_map(|i| [if i % 2 == 0 { 0 } else { 255 }; 3])
        .collect();
    let input = RgbImage::from_rgb_bytes(128, 64, source_pixels).unwrap();
    png_codec::write_rgb8(File::create(path.join("dual-role.png"))?, &input)?;

    for projection in [None, Some("lambert")] {
        let mut args = vec![
            "-config".into(),
            path.join("scene.conf").to_str().unwrap().into(),
            "-searchdir".into(),
            path.to_str().unwrap().into(),
            "-geometry".into(),
            "160x96".into(),
            "-latitude".into(),
            "17".into(),
            "-longitude".into(),
            "42".into(),
            "-starfreq".into(),
            "0".into(),
        ];
        if let Some(p) = projection {
            args.extend(["-projection".into(), p.into()]);
        }
        let date = "20261204.120000".parse().unwrap();
        let legacy = SceneRequest::from_legacy_args(&args, date, 123)?;
        args.extend(["--map-quality".into(), "linear".into()]);
        let linear = SceneRequest::from_legacy_args(&args, date, 123)?;
        let legacy_cold = legacy.render()?;
        let linear_cold = linear.render()?;
        assert!(
            pixels(&legacy_cold) != pixels(&linear_cold),
            "cold positive control"
        );
        let mut warm = WarmRenderer::default();
        compare(&legacy_cold, &warm.render(&legacy)?);
        assert_eq!(
            warm.stats().decoded,
            2,
            "legacy dual role shares one decode"
        );
        compare(&linear_cold, &warm.render(&linear)?);
        assert_eq!(
            warm.stats().decoded,
            4,
            "area color and data require their own decodes"
        );
        compare(&legacy_cold, &warm.render(&legacy)?);
        compare(&linear_cold, &warm.render(&linear)?);
        assert_eq!(
            warm.stats().decoded,
            4,
            "repeat frames may reuse every decode"
        );
        assert_eq!(warm.stats().reused, 8);
    }
    Ok(())
}
