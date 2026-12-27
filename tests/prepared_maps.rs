#![cfg(feature = "png-codec")]

use std::{
    fs::{self, File, FileTimes},
    io::{self, Cursor},
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, SystemTime},
};
use xplanet_renderer::{png_codec, raster::RgbImage};

const ENV: &str = "XPLANET_PREPARED_MAP_CACHE_DIR";
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn day(root: &Path, width: u32, height: u32) -> io::Result<()> {
    let pixels = [180, 140, 100].repeat((width * height) as usize);
    png_codec::write_rgb8(
        File::create(root.join("day.png"))?,
        &RgbImage::from_rgb_bytes(width, height, pixels).unwrap(),
    )
}
fn bump(root: &Path, variant: u32) -> io::Result<()> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 256, 128);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        let gray: Vec<u8> = (0..256 * 128)
            .map(|i| {
                let x = i % 256;
                let y = i / 256;
                if variant == 0 {
                    ((x * 3 + y * 5) % 256) as u8
                } else {
                    ((x * 11 + y * 2) % 256) as u8
                }
            })
            .collect();
        writer.write_image_data(&gray).map_err(io::Error::other)?;
    }
    assert!(encoded.len() < 65536);
    // The two distinct PNGs have identical size and later identical mtime.
    encoded.resize(65536, 0);
    fs::write(root.join("bump.png"), encoded)
}
fn scene(root: &Path, quality: &str) -> io::Result<()> {
    fs::write(
        root.join("scene.toml"),
        format!(
            r#"schema_version=1
[camera]
projection="rectangular"
latitude_deg=0
longitude_deg=0
[clock]
utc="2026-12-04T03:02:00Z"
[maps]
quality="{quality}"
day="day.png"
bump="bump.png"
bump_scale=2
bump_shade=30
[layers]
star_frequency=0
[output]
width=160
height=80
"#
        ),
    )
}
fn cli(root: &Path, cache: Option<&Path>, args: &[&str]) -> io::Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xplanet"));
    command.current_dir(root).env_remove(ENV).args(args);
    if let Some(cache) = cache {
        command.env(ENV, cache);
    }
    command.output()
}
fn pipe(root: &Path, cache: Option<&Path>) -> io::Result<Output> {
    cli(
        root,
        cache,
        &[
            "--frame-pipe",
            "scene",
            "--scene",
            "scene.toml",
            "--project-root",
            ".",
        ],
    )
}
fn equivalent(a: &Output, b: &Output) -> io::Result<()> {
    assert_eq!(a.status.success(), b.status.success(), "{a:?} {b:?}");
    assert_eq!(a.stderr, b.stderr, "diagnostics changed");
    if a.status.success() {
        let p = png_codec::read_rgb8(Cursor::new(&a.stdout), 160 * 80 * 3)?;
        let q = png_codec::read_rgb8(Cursor::new(&b.stdout), 160 * 80 * 3)?;
        assert_eq!(p, q);
    } else {
        assert_eq!(a.stdout, b.stdout);
    }
    Ok(())
}
fn slots(cache: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(cache)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}
fn stamp(path: &Path, time: SystemTime) -> io::Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .set_times(FileTimes::new().set_modified(time))
}
#[test]
fn prepared_cache_cross_process_invalidation_and_diagnostics() -> io::Result<()> {
    let root = std::env::temp_dir().join(format!("xp-prepared-cache-{}", std::process::id()));
    fs::create_dir(&root)?;
    let _cleanup = Scratch(root.clone());
    let cache = root.join("cache");
    fs::create_dir(&cache)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o700))?;
    }
    let cache = cache.canonicalize()?;
    day(&root, 64, 32)?;
    bump(&root, 0)?;
    scene(&root, "legacy")?;
    let raw = pipe(&root, None)?;
    assert!(raw.status.success(), "{raw:?}");
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    let files = slots(&cache)?;
    assert_eq!(files.len(), 1);
    let slot = &files[0];
    let payload = fs::read(slot)?;
    assert_eq!(payload.len(), 80 + 64 * 32);
    let past = SystemTime::UNIX_EPOCH + Duration::from_secs(1234567890);
    stamp(slot, past)?;
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    assert_eq!(slot.metadata()?.modified()?, past, "hit rewrote entry");

    // Corrupt payload, truncated header, and wrong dimension all miss.
    for corrupted in [
        {
            let mut bytes = payload.clone();
            *bytes.last_mut().unwrap() ^= 1;
            bytes
        },
        payload[..40].to_vec(),
        {
            let mut bytes = payload.clone();
            bytes[75] ^= 1;
            bytes
        },
    ] {
        fs::write(slot, corrupted)?;
        equivalent(&raw, &pipe(&root, Some(&cache))?)?;
        assert_eq!(fs::read(slot)?, payload);
    }
    // Changed source with the same file length and modification time.
    let input = root.join("bump.png");
    stamp(&input, past)?;
    let size = input.metadata()?.len();
    bump(&root, 1)?;
    stamp(&input, past)?;
    assert_eq!(input.metadata()?.len(), size);
    assert_eq!(input.metadata()?.modified()?, past);
    let changed = pipe(&root, None)?;
    assert!(changed.status.success());
    assert_ne!(
        changed.stdout, raw.stdout,
        "fixture did not exercise bump shading"
    );
    equivalent(&changed, &pipe(&root, Some(&cache))?)?;
    equivalent(&changed, &pipe(&root, Some(&cache))?)?;

    // Same output canvas, different day-map dimensions and a different quality.
    day(&root, 128, 64)?;
    let fitted = pipe(&root, None)?;
    assert!(fitted.status.success());
    equivalent(&fitted, &pipe(&root, Some(&cache))?)?;
    equivalent(&fitted, &pipe(&root, Some(&cache))?)?;
    assert!(slots(&cache)?
        .iter()
        .any(|p| p.metadata().is_ok_and(|m| m.len() == 80 + 128 * 64)));
    let before: Vec<_> = slots(&cache)?
        .iter()
        .map(fs::read)
        .collect::<io::Result<_>>()?;
    scene(&root, "linear")?;
    let linear = pipe(&root, None)?;
    assert!(linear.status.success());
    equivalent(&linear, &pipe(&root, Some(&cache))?)?;
    assert_eq!(
        before,
        slots(&cache)?
            .iter()
            .map(fs::read)
            .collect::<io::Result<Vec<_>>>()?
    );

    // Returning to the old source and size cannot mask missing or bad originals.
    scene(&root, "legacy")?;
    day(&root, 64, 32)?;
    fs::remove_file(&input)?;
    equivalent(&pipe(&root, None)?, &pipe(&root, Some(&cache))?)?;
    fs::write(&input, &payload[..40])?;
    equivalent(&pipe(&root, None)?, &pipe(&root, Some(&cache))?)?;
    bump(&root, 0)?;
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;

    // Keep a qualifying IHDR and original length/mtime, but corrupt its CRC.
    let valid = fs::read(&input)?;
    stamp(&input, past)?;
    let mut bad_png = valid.clone();
    bad_png[29] ^= 1;
    fs::write(&input, &bad_png)?;
    stamp(&input, past)?;
    assert_eq!(input.metadata()?.len(), valid.len() as u64);
    let bad = pipe(&root, None)?;
    assert!(!bad.status.success(), "bad PNG unexpectedly decoded");
    equivalent(&bad, &pipe(&root, Some(&cache))?)?;
    fs::write(&input, valid)?;
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;

    // Multiple cold processes may race the same write. A reader must never
    // see a partially written entry; only one completed bounded slot remains.
    let race = root.join("race");
    fs::create_dir(&race)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&race, fs::Permissions::from_mode(0o700))?;
    }
    std::thread::scope(|scope| {
        let a = scope.spawn(|| pipe(&root, Some(&race)));
        let b = scope.spawn(|| pipe(&root, Some(&race)));
        equivalent(&raw, &a.join().unwrap()?)?;
        equivalent(&raw, &b.join().unwrap()?)?;
        Ok::<_, io::Error>(())
    })?;
    let race_files = slots(&race)?;
    assert_eq!(race_files.len(), 1);
    let occupied = &race_files[0];
    fs::write(occupied, b"unrelated file")?;
    equivalent(&raw, &pipe(&root, Some(&race))?)?;
    assert_eq!(fs::read(occupied)?, b"unrelated file");
    #[cfg(unix)]
    {
        let sentinel = root.join("sentinel");
        fs::write(&sentinel, b"do not replace")?;
        fs::remove_file(occupied)?;
        std::os::unix::fs::symlink(&sentinel, occupied)?;
        equivalent(&raw, &pipe(&root, Some(&race))?)?;
        assert!(occupied.symlink_metadata()?.is_symlink());
        assert_eq!(fs::read(sentinel)?, b"do not replace");
    }

    // Export and validation deliberately cannot consult the opt-in display cache.
    let empty = root.join("empty");
    fs::create_dir(&empty)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&empty, fs::Permissions::from_mode(0o700))?;
    }
    for args in [
        &[
            "--scene",
            "scene.toml",
            "--project-root",
            ".",
            "--output",
            "-",
        ][..],
        &["--validate", "--scene", "scene.toml", "--project-root", "."][..],
    ] {
        let a = cli(&root, None, args)?;
        let b = cli(&root, Some(&empty), args)?;
        assert_eq!(a.status.success(), b.status.success());
        assert_eq!(a.stdout, b.stdout);
        assert_eq!(a.stderr, b.stderr);
        assert!(slots(&empty)?.is_empty());
    }
    assert!(slots(&cache)?.len() <= 4);

    // Relative, missing, and not-a-directory cache requests are silent fallbacks.
    for bad in [Path::new("cache"), &root.join("missing"), &input] {
        equivalent(&raw, &pipe(&root, Some(bad))?)?;
    }
    // A crashed writer is a bounded, ignored pending slot, not a blocker.
    for p in slots(&cache)? {
        fs::remove_file(p)?;
    }
    for i in 0..4 {
        fs::write(
            cache.join(format!("xp-gray-v1-{i}.pending")),
            b"interrupted",
        )?;
    }
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    assert_eq!(slots(&cache)?.len(), 4);
    Ok(())
}
