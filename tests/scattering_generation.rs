#![cfg(feature = "png-codec")]
#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Do not raise the unqualified Rust API floor."
)]

use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "xp-scattering-generator-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir)?;
        Ok(Self(dir.canonicalize()?))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const TINY: &str = "INCIDENCE 3\n0 45 90\nEMISSION 3\n0 45 90\nTANGENT_HEIGHT 3\n0 5 10\nTEMPLATES disk%03d.bin limb%03d.bin\nWAVELENGTHS 3\n700 510 440\nRADIUS 6378.140\nSCALE_HEIGHT 8000\nINDEX_OF_REFRACTION 1.000293\nDENSITY 2.6867774e25\n";

fn run(root: &Path, recipe: &str, args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_xplanet"))
        .args(["--generate-scattering-tables", recipe, "--project-root"])
        .arg(root)
        .args(args)
        .output()
}
fn success(result: Output) -> Value {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}
fn refusal(result: Output, message: &str) {
    assert!(
        !result.status.success() && result.stdout.is_empty(),
        "{result:?}"
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains(message),
        "{result:?}"
    );
}

#[test]
fn stock_earth_preflight_is_bounded_and_read_only() -> io::Result<()> {
    let dir = Scratch::new()?;
    let axis = |name: &str, end: u32| {
        format!(
            "{name} {}\n{}\n",
            end + 1,
            (0..=end)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let parameters = TINY.split_once("TEMPLATES").unwrap().1;
    let stock = format!(
        "{}{}{}TEMPLATES{parameters}",
        axis("INCIDENCE", 120),
        axis("EMISSION", 90),
        axis("TANGENT_HEIGHT", 100)
    );
    // The original Earth recipe only differs in comments and table prefix.
    fs::write(dir.0.join("earth"), &stock)?;
    let plan = success(run(&dir.0, "earth", &["--check"])?);
    assert_eq!(plan["plan"]["tables"], 362);
    assert_eq!(plan["total_files"], 363);
    assert_eq!(plan["plan"]["coefficients"], 12_614_976);
    assert_eq!(plan["plan"]["decoded_bytes"], 100_919_808);
    let steps = plan["plan"]["integration_steps"].as_u64().unwrap();
    assert!(steps > 3_000_000_000 && steps <= 3_500_000_000);
    assert!(plan["total_bytes"].is_null());
    assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
    fs::write(
        dir.0.join("earth-too-costly"),
        stock.replace("SCALE_HEIGHT 8000", "SCALE_HEIGHT 5000"),
    )?;
    refusal(run(&dir.0, "earth-too-costly", &["--check"])?, "work limit");
    // A very shallow atmosphere makes the numerical work cheap even with
    // many angles, but the encoded/decoded aggregate table set is too large.
    let values = (0..300)
        .map(|i| (f64::from(i) / 4.0).to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let oversized = format!(
        "INCIDENCE 300\n{values}\nEMISSION 300\n{values}\nTANGENT_HEIGHT 2\n0 0.001\nTEMPLATES{parameters}"
    );
    fs::write(dir.0.join("oversized"), oversized)?;
    refusal(run(&dir.0, "oversized", &["--check"])?, "table set exceeds");
    Ok(())
}

#[test]
fn complete_binary_and_png_sets_decode_and_have_exact_accounting() -> io::Result<()> {
    let dir = Scratch::new()?;
    for (codec, recipe) in [
        ("bin", TINY.to_owned()),
        ("png", TINY.replace(".bin", ".png")),
    ] {
        let name = format!("tiny-{codec}");
        let dest = format!("out-{codec}");
        fs::write(dir.0.join(&name), &recipe)?;
        let plan = success(run(&dir.0, &name, &["--check"])?);
        let done = success(run(&dir.0, &name, &["--output-dir", &dest])?);
        assert_eq!(done["plan"], plan["plan"]);
        assert_eq!(done["recipe_sha256"], plan["recipe_sha256"]);
        assert_eq!(done["total_files"], 363);
        assert_eq!(fs::read(dir.0.join(&dest).join(&name))?, recipe.as_bytes());
        assert_eq!(fs::read(dir.0.join(&name))?, recipe.as_bytes());
        let entries = fs::read_dir(dir.0.join(&dest))?.collect::<io::Result<Vec<_>>>()?;
        assert_eq!(entries.len(), 363);
        let total = entries.iter().try_fold(0u64, |sum, entry| {
            Ok::<_, io::Error>(sum + entry.metadata()?.len())
        })?;
        assert_eq!(done["total_bytes"], total);
        assert!(total <= done["total_bytes_upper_bound"].as_u64().unwrap());
        refusal(
            run(&dir.0, &name, &["--output-dir", &dest])?,
            "already exists",
        );
    }
    let mut positive = 0;
    for family in ["disk", "limb"] {
        for phase in 0..181 {
            let bytes = fs::read(dir.0.join(format!("out-bin/{family}{phase:03}.bin")))?;
            let n = std::mem::size_of::<usize>();
            let [channels, w, h] = std::array::from_fn(|i| {
                usize::from_ne_bytes(bytes[i * n..(i + 1) * n].try_into().unwrap())
            });
            assert_eq!([channels, w, h], [3, 3, 3]);
            assert_eq!(bytes.len(), 3 * n + 27 * 8);
            let image = xplanet_renderer::png_codec::read_rgba8(
                io::BufReader::new(fs::File::open(
                    dir.0.join(format!("out-png/{family}{phase:03}.png")),
                )?),
                1024,
            )?;
            assert_eq!(image.dimensions(), (3, 9));
            for (v, pixel) in bytes[3 * n..]
                .chunks_exact(8)
                .zip(image.rgba_bytes().chunks_exact(4))
            {
                let v = f64::from_ne_bytes(v.try_into().unwrap());
                assert!(v.is_finite() && (0.0..=1.0).contains(&v));
                if v > 0.0 {
                    positive += 1;
                }
                assert_eq!(
                    (v * f64::from(u32::MAX)) as u32,
                    u32::from_be_bytes([pixel[3], pixel[0], pixel[1], pixel[2]])
                );
            }
        }
    }
    assert!(positive > 0);
    Ok(())
}

#[test]
fn generation_refuses_collisions_unsafe_sources_and_cleans_failed_staging_only() -> io::Result<()> {
    let dir = Scratch::new()?;
    fs::write(dir.0.join("tiny"), TINY)?;
    fs::create_dir(dir.0.join("existing"))?;
    fs::write(dir.0.join("existing/keep"), "untouched")?;
    refusal(
        run(&dir.0, "tiny", &["--output-dir", "existing"])?,
        "already exists",
    );
    refusal(run(&dir.0, "../tiny", &["--check"])?, "project-relative");
    refusal(
        run(&dir.0, "tiny", &["--output-dir", "../new"])?,
        "project-relative",
    );
    for (name, recipe, reason) in [
        (
            "collision",
            TINY.replace("limb%03d.bin", "DISK%03d.BIN"),
            "colliding",
        ),
        ("disk000.bin", TINY.to_owned(), "colliding"),
        (
            "bad-axis",
            TINY.replace("EMISSION 3\n0 45 90", "EMISSION 3\n0 45 91"),
            "integration range",
        ),
        ("duplicate", format!("{TINY}DENSITY 1\n"), "duplicate"),
        (
            "bad-name",
            TINY.replace("disk%03d.bin", "AUX.%03d.bin"),
            "unsafe",
        ),
    ] {
        fs::write(dir.0.join(name), recipe)?;
        refusal(run(&dir.0, name, &["--check"])?, reason);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.0.join("tiny"), dir.0.join("linked"))?;
        refusal(run(&dir.0, "linked", &["--check"])?, "symlinks");
        std::os::unix::fs::symlink(dir.0.join("existing"), dir.0.join("linked-dir"))?;
        refusal(
            run(&dir.0, "tiny", &["--output-dir", "linked-dir/new"])?,
            "symlinks",
        );
        refusal(
            run(&dir.0, "tiny", &["--output-dir", "linked-dir"])?,
            "already exists",
        );
    }
    // A mathematically unrepresentable physical input still passes the
    // dimensional work preflight; finite-value checks must refuse publication
    // and remove only its own scratch outputs.
    fs::write(
        dir.0.join("unstable"),
        TINY.replace("700 510 440", "1e-300 510 440"),
    )?;
    success(run(&dir.0, "unstable", &["--check"])?);
    refusal(
        run(&dir.0, "unstable", &["--output-dir", "unpublished"])?,
        "nonfinite",
    );
    assert!(!dir.0.join("unpublished").exists());
    assert!(!fs::read_dir(&dir.0)?.any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".xplanet-scattering-")));
    assert_eq!(
        fs::read_to_string(dir.0.join("existing/keep"))?,
        "untouched"
    );
    Ok(())
}
