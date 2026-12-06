use xplanet_renderer::{clock::SceneTime, timeline::FrameTimeline};

#[test]
fn timeline_uses_exact_civil_seconds_and_allows_seek() -> std::io::Result<()> {
    let range = FrameTimeline::from_utc("2024-02-28T23:59:57Z", "2024-02-29T00:00:04Z", 2)?;
    let actual: Vec<_> = range
        .frames()
        .map(|time| time.to_iso_utc().unwrap())
        .collect();
    assert_eq!(
        actual,
        [
            "2024-02-28T23:59:57Z",
            "2024-02-28T23:59:59Z",
            "2024-02-29T00:00:01Z",
            "2024-02-29T00:00:03Z",
        ]
    );
    assert_eq!(range.frame_count(), 4);
    assert_eq!(range.frame(usize::MAX), None);
    assert_eq!(
        range.frame(3),
        Some("20240229.000003".parse::<SceneTime>().unwrap())
    );

    let range = FrameTimeline::from_utc("1999-12-31T21:13:21Z", "2000-01-01T00:00:00Z", 1)?;
    assert_eq!(range.frame_count(), 10_000);
    assert_eq!(range.frame(9_999), Some("20000101.000000".parse().unwrap()));
    let aligned = FrameTimeline::from_utc("1999-12-31T23:59:59Z", "2000-01-01T00:00:00Z", 1)?;
    assert_eq!(aligned.frame_count(), 2);
    assert_eq!(aligned.frame(1), Some("20000101.000000".parse().unwrap()));
    Ok(())
}

#[test]
fn timeline_bounds_and_utc_syntax_are_explicit() {
    let a = "2026-12-05T00:00:00Z";
    let b = "2026-12-05T23:59:59Z";
    assert!(FrameTimeline::from_utc(a, b, 0).is_err());
    assert!(FrameTimeline::from_utc(a, b, 1).is_err());
    assert!(FrameTimeline::from_utc(b, a, 1).is_err());
    assert_eq!(FrameTimeline::from_utc(a, a, 1).unwrap().frame_count(), 1);

    let old = SceneTime::parse_iso_utc("1500-02-29T00:00:00Z").unwrap();
    assert_eq!(old, "15000229.000000".parse().unwrap());
    assert!(old.to_iso_utc().is_err());
    assert!(FrameTimeline::from_utc("1899-12-31T23:59:59Z", a, 1).is_err());

    let date = SceneTime::parse_iso_utc(a).unwrap();
    assert!(FrameTimeline::new(date.advance(0.5).unwrap(), date, 1).is_err());
    for bad in [
        "2026-02-29T00:00:00Z",
        "2026-01-01T00:00:60Z",
        "2026-01-01T24:00:00Z",
        "2026-01-01T00:00:00+00:00",
        "2026-01-01T00:00:00.5Z",
        "2026-01-01t00:00:00Z",
        "２０２６-01-01T00:00:00Z",
    ] {
        assert!(SceneTime::parse_iso_utc(bad).is_err(), "{bad}");
    }
    for bound in ["1900-01-01T00:00:00Z", "9999-12-31T23:59:59Z"] {
        let date = SceneTime::parse_iso_utc(bound).unwrap();
        assert_eq!(date.to_iso_utc().unwrap(), bound);
    }
}

#[cfg(all(feature = "png-codec", not(feature = "toml-runtime")))]
mod export {
    use super::*;
    use std::{
        fs, io,
        path::PathBuf,
        process::{Command, Output},
        sync::atomic::{AtomicU64, Ordering},
    };
    use xplanet_renderer::{png_codec, raster::RgbImage, SceneFrame};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> io::Result<Self> {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let p = std::env::temp_dir().join(format!(
                    "xplanet-timeline-test-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&p) {
                    Ok(()) => return Ok(Self(p)),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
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

    fn command(directory: &Scratch, args: &[&str]) -> io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&directory.0)
            .env("TZ", "HST10")
            .args(args)
            .output()
    }

    #[test]
    fn timeline_cli_export_matches_independent_renderer_frames() -> io::Result<()> {
        let dir = Scratch::new()?;
        fs::write(dir.0.join("scene.conf"), "[earth]\nmap=day.png\n")?;
        let raster = RgbImage::from_rgb_bytes(64, 32, vec![120; 64 * 32 * 3]).unwrap();
        png_codec::write_rgb8(fs::File::create(dir.0.join("day.png"))?, &raster)?;

        let flags = [
            "-config",
            "scene.conf",
            "-searchdir",
            ".",
            "-geometry",
            "96x48",
            "-starfreq",
            "0",
            "-projection",
            "rectangular",
            "-latitude",
            "0",
            "-longitude",
            "0",
        ];
        let dates = [
            "2026-12-05T00:00:00Z",
            "2026-12-05T03:00:00Z",
            "2026-12-05T06:00:00Z",
        ];
        let head = ["--timeline", dates[0], dates[2], "10800"];
        let plan = command(&dir, &[&head[..], &["--plan"]].concat())?;
        assert!(plan.status.success(), "{plan:?}");
        assert_eq!(
            String::from_utf8(plan.stdout).unwrap(),
            format!(
                "frame\tutc\n1\t{}\n2\t{}\n3\t{}\n",
                dates[0], dates[1], dates[2]
            )
        );
        assert_eq!(fs::read_dir(&dir.0)?.count(), 2);

        // An embedded command cannot execute legacy hooks as a side effect.
        let result = command(
            &dir,
            &[
                &head[..],
                &[
                    "--output-dir",
                    "rejected",
                    "--",
                    "-post_command",
                    "touch bad",
                ],
            ]
            .concat(),
        )?;
        assert!(!result.status.success());
        assert!(!dir.0.join("rejected").exists());
        assert!(!dir.0.join("bad").exists());
        for folder in ["first", "repeat"] {
            // The authored range is authoritative even when an explicit date was
            // already present in the compatibility scene arguments.
            let result = command(
                &dir,
                &[
                    &head[..],
                    &["--output-dir", folder, "--"],
                    &flags,
                    &["-date", "20011111.033000"],
                ]
                .concat(),
            )?;
            assert!(result.status.success(), "{result:?}");
        }

        let observed = fs::read_to_string(dir.0.join("first/index.tsv"))?;
        let mut expected = String::from("frame\tutc\tfile\n");
        let mut prior = None;
        for (i, date) in ["20261205.000000", "20261205.030000", "20261205.060000"]
            .into_iter()
            .enumerate()
        {
            let n = i + 1;
            let frame = format!("frame-{n:05}.png");
            expected.push_str(&format!("{n}\t{}\t{frame}\n", dates[i]));
            let result = command(
                &dir,
                &[
                    &flags[..],
                    &["-date", date, "-num_times", "1", "-output", &frame],
                ]
                .concat(),
            )?;
            assert!(result.status.success(), "{result:?}");
            let reference = fs::read(dir.0.join(&frame))?;
            let sample = fs::read(dir.0.join("first").join(&frame))?;
            assert!(sample == reference, "frame {n} PNG differs");
            assert!(
                sample == fs::read(dir.0.join("repeat").join(&frame))?,
                "repeat #{n} differs"
            );
            assert_ne!(
                prior.as_ref(),
                Some(&sample),
                "fixture must change with time"
            );
            prior = Some(sample);
        }
        assert_eq!(observed, expected);

        let repeated = command(
            &dir,
            &[&head[..], &["--output-dir", "first", "--"], &flags].concat(),
        )?;
        assert!(!repeated.status.success(), "{repeated:?}");
        assert_eq!(fs::read_to_string(dir.0.join("first/index.tsv"))?, expected);
        Ok(())
    }

    #[test]
    fn failed_or_colliding_export_never_publishes_an_index() -> io::Result<()> {
        let dir = Scratch::new()?;
        let range = FrameTimeline::from_utc("2026-12-05T00:00:00Z", "2026-12-05T00:00:01Z", 1)?;
        let raster = RgbImage::from_rgb_bytes(1, 1, vec![120; 3]).unwrap();
        let destination = dir.0.join("failed");
        let mut first = true;
        let result = range.export_png(&destination, |_| {
            if std::mem::take(&mut first) {
                Ok(SceneFrame::Rgb(raster.clone()))
            } else {
                Err(io::Error::other("bad texture"))
            }
        });
        let message = result.unwrap_err().to_string();
        assert!(message.contains("frame 2") && message.contains("bad texture"));
        assert!(destination.join("frame-00001.png").is_file());
        assert!(!destination.join("frame-00002.png").exists());
        assert!(!destination.join("index.tsv").exists());

        let destination = dir.0.join("collision");
        let collided = destination.join("frame-00001.png");
        let error = range
            .export_png(&destination, |_| {
                fs::write(&collided, b"new file from another process")?;
                Ok(SceneFrame::Rgb(raster.clone()))
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(collided)?, b"new file from another process");
        assert!(!destination.join("index.tsv").exists());
        Ok(())
    }
}
