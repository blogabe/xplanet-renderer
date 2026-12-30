#![cfg(feature = "png-codec")]

use std::{
    fs::{self, File, FileTimes},
    io::{self, Cursor},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, SystemTime},
};
use sha2::{Digest, Sha256};
use xplanet_renderer::{png_codec, raster::RgbImage};

const ENV: &str = "XPLANET_PREPARED_MAP_CACHE_DIR";
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct WriterChild(Child);
impl Drop for WriterChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
    paths.retain(|path| {
        path.extension()
            .is_some_and(|ext| ext == "bin" || ext == "pending")
    });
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
    // Use a new empty directory to distinguish a rejected relative path from a hit.
    let relative = root.join("relative-cache");
    fs::create_dir(&relative)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&relative, fs::Permissions::from_mode(0o700))?;
    }
    for bad in [Path::new("relative-cache"), &root.join("missing"), &input] {
        equivalent(&raw, &pipe(&root, Some(bad))?)?;
    }
    assert!(fs::read_dir(&relative)?.next().is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&relative, fs::Permissions::from_mode(0o755))?;
        equivalent(&raw, &pipe(&root, Some(&relative.canonicalize()?))?)?;
        assert!(fs::read_dir(&relative)?.next().is_none());
    }
    // Every slot is occupied by a non-cache file: never replace any of them.
    let foreign = root.join("foreign");
    fs::create_dir(&foreign)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&foreign, fs::Permissions::from_mode(0o700))?;
    }
    for i in 0..4 {
        fs::write(
            foreign.join(format!("xp-gray-v1-{i}.bin")),
            format!("foreign-{i}"),
        )?;
    }
    equivalent(&raw, &pipe(&root, Some(&foreign.canonicalize()?))?)?;
    for i in 0..4 {
        assert_eq!(
            fs::read_to_string(foreign.join(format!("xp-gray-v1-{i}.bin")))?,
            format!("foreign-{i}")
        );
    }
    // A killed writer releases the kernel lock. While a writer holds it, a
    // separate renderer must never clean its pending file or write a slot.
    for p in slots(&cache)? {
        fs::remove_file(p)?;
    }
    for i in 0..4 {
        fs::write(cache.join(format!("xp-gray-v1-{i}.bin")), [])?;
        fs::write(cache.join(format!("xp-gray-v1-{i}.pending")), b"XPGR")?;
    }
    let mut writer = WriterChild(
        Command::new(std::env::current_exe()?)
            .args(["--exact", "interrupted_writer_fixture", "--nocapture"])
            .env("XP_PREPARED_TEST_LOCK_DIR", &cache)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    // The child signals only once it holds the real OS lock. Kill and reap it
    // even if the assertion or render fails, so the fixture cannot leak.
    let ready = cache.join("writer-ready");
    let result = (|| -> io::Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            if writer.0.try_wait()?.is_some() || std::time::Instant::now() >= deadline {
                return Err(io::Error::other("writer fixture never locked"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        equivalent(&raw, &pipe(&root, Some(&cache))?)?;
        if slots(&cache)?.len() != 8 {
            return Err(io::Error::other("active writer staging was changed"));
        }
        for i in 0..4 {
            if fs::metadata(cache.join(format!("xp-gray-v1-{i}.bin")))?.len() != 0
                || fs::read(cache.join(format!("xp-gray-v1-{i}.pending")))? != b"XPGR"
            {
                return Err(io::Error::other("active writer slot was changed"));
            }
        }
        Ok(())
    })();
    let killed = writer.0.kill();
    let waited = writer.0.wait();
    result?;
    killed?;
    waited?;
    fs::remove_file(ready)?;
    // No time-based wait or manual cleanup: a zero-length slot and partial
    // staging file are repaired on the next eligible miss.
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    let repaired: Vec<_> = slots(&cache)?
        .into_iter()
        .filter(|p| p.extension().is_some_and(|ext| ext == "bin"))
        .filter(|p| p.metadata().is_ok_and(|m| m.len() > 0))
        .collect();
    assert_eq!(repaired.len(), 1);
    assert_eq!(fs::read(&repaired[0])?, payload);
    assert!(!repaired[0].with_extension("pending").exists());
    stamp(&repaired[0], past)?;
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    assert_eq!(repaired[0].metadata()?.modified()?, past);
    Ok(())
}

// Mirror the documented key format so the regression deliberately exercises
// two different images with the same preferred slot, not chance hashes.
fn cache_key(source: &[u8], include_package: bool) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"xplanet-exact-gray-legacy-v1");
    if include_package {
        hash.update(env!("CARGO_PKG_VERSION").as_bytes());
        hash.update([0]);
    }
    hash.update(64u32.to_be_bytes());
    hash.update(32u32.to_be_bytes());
    hash.update([0]);
    hash.update(source);
    hash.finalize().into()
}

#[test]
fn colliding_keys_retain_both_maps_and_evict_oldest_only_when_full() -> io::Result<()> {
    let root = std::env::temp_dir().join(format!("xp-prepared-collision-{}", std::process::id()));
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
    let input = root.join("bump.png");
    let source_a = fs::read(&input)?;
    let key_a = cache_key(&source_a, true);
    bump(&root, 1)?;
    let mut source_b = fs::read(&input)?;
    let key_b = (0..=255u8)
        .find_map(|byte| {
            *source_b.last_mut().unwrap() = byte;
            let key = cache_key(&source_b, true);
            (key != key_a && key[0] % 4 == key_a[0] % 4).then_some(key)
        })
        .expect("fixture must collide");
    fs::write(root.join("specular.png"), source_b)?;
    fs::write(&input, &source_a)?;
    scene(&root, "legacy")?;
    let scene_path = root.join("scene.toml");
    let text = fs::read_to_string(&scene_path)?.replace(
        "bump_scale=2",
        "specular=\"specular.png\"
 bump_scale=2",
    );
    fs::write(&scene_path, text)?;
    let raw = pipe(&root, None)?;
    assert!(raw.status.success());
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    let files = slots(&cache)?;
    assert_eq!(files.len(), 2, "collision discarded a fitted map");
    let past = SystemTime::UNIX_EPOCH + Duration::from_secs(1234567890);
    for file in &files {
        stamp(file, past)?;
    }
    let keys: Vec<_> = files
        .iter()
        .map(|p| fs::read(p).map(|v| v[8..40].to_vec()))
        .collect::<io::Result<_>>()?;
    assert!(keys.contains(&key_a.to_vec()) && keys.contains(&key_b.to_vec()));
    for _ in 0..5 {
        equivalent(&raw, &pipe(&root, Some(&cache))?)?;
        assert_eq!(slots(&cache)?, files);
        for file in &files {
            assert_eq!(
                file.metadata()?.modified()?,
                past,
                "collision rewrote entry"
            );
        }
    }
    // Simulate an older package/key. Keep its valid payload, but make sure it
    // cannot count as a hit under the new package key.
    let a_slot = files
        .iter()
        .find(|p| fs::read(p).is_ok_and(|v| v[8..40] == key_a))
        .unwrap();
    let mut old = fs::read(a_slot)?;
    old[8..40].copy_from_slice(&cache_key(&source_a, false));
    fs::write(a_slot, old)?;
    stamp(a_slot, past)?;
    equivalent(&raw, &pipe(&root, Some(&cache))?)?;
    assert_eq!(slots(&cache)?.len(), 3);
    assert_eq!(a_slot.metadata()?.modified()?, past);
    // Fill the last slot, then ensure the oldest recognized entry is evicted.
    // Pin all write times to make the identity of the victim deterministic.
    let mut other = source_a.clone();
    other.push(1);
    fs::write(&input, &other)?;
    equivalent(&pipe(&root, None)?, &pipe(&root, Some(&cache))?)?;
    let full = slots(&cache)?;
    assert_eq!(full.len(), 4);
    for p in &full {
        stamp(p, past + Duration::from_secs(100))?;
    }
    stamp(a_slot, past)?;
    other.push(2);
    fs::write(&input, &other)?;
    equivalent(&pipe(&root, None)?, &pipe(&root, Some(&cache))?)?;
    assert_eq!(slots(&cache)?, full);
    assert_eq!(&fs::read(a_slot)?[8..40], &cache_key(&other, true));
    Ok(())
}

// Invoked in a child test-harness process only by the interruption test.
// Holding the lock while the process is terminated exercises OS recovery.
#[test]
fn interrupted_writer_fixture() -> io::Result<()> {
    let Some(cache) = std::env::var_os("XP_PREPARED_TEST_LOCK_DIR") else {
        return Ok(());
    };
    let cache = PathBuf::from(cache);
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(cache.join("xp-gray-v1.lock"))?;
    lock.lock()?;
    fs::write(cache.join("writer-ready"), [])?;
    // Bounded even if the parent disappears before terminating the child.
    std::thread::sleep(Duration::from_secs(30));
    drop(lock);
    Ok(())
}
