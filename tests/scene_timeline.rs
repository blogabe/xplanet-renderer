#![cfg(feature = "png-codec")]

use serde_json::json;
use std::{
    fs, io,
    io::Cursor,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "xplanet-scene-timeline-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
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

#[test]
fn authored_scene_replay_preserves_transparency_and_exact_single_frame_output() -> io::Result<()> {
    let dir = Scratch::new()?;
    let xplanet = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(args)
            .output()
    };
    let mut scene = json!({
        "schema_version": 1,
        "camera": {"body": "earth", "projection": "globe", "latitude_deg": 0, "longitude_deg": 0},
        "clock": {"utc": "1500-02-29T00:00:00Z", "seed": 91},
        "maps": {"solid_rgb": [83, 133, 167]},
        "output": {"width": 96, "height": 64, "transparent": true}
    });
    // An old date is valid in an authored scene. The replay range, not that
    // initial clock field, supplies the modern render instants.
    fs::write(dir.0.join("earth.json"), scene.to_string())?;
    let mut editable = scene.clone();
    editable["camera"].as_object_mut().unwrap().remove("body");
    editable["target"] = json!({"body": "earth"});
    let table = toml::Table::try_from(editable).unwrap();
    fs::write(
        dir.0.join("earth.scene.toml"),
        toml::to_string(&table).unwrap(),
    )?;
    let dates = ["2026-12-05T00:00:00Z", "2026-12-05T06:00:00Z"];
    let head = [
        "--timeline",
        dates[0],
        dates[1],
        "21600",
        "--output-dir",
        "from-scene",
        "--",
        "--scene",
        "earth.json",
    ];
    let result = xplanet(&[&head[..], &["-target", "mars"]].concat())?;
    assert!(!result.status.success());
    assert!(!dir.0.join("from-scene").exists());
    let result = xplanet(&head)?;
    assert!(result.status.success(), "{result:?}");

    let mut toml_command = head;
    toml_command[5] = "from-toml";
    toml_command[8] = "earth.scene.toml";
    let result = xplanet(&toml_command)?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        fs::read(dir.0.join("from-toml/index.tsv"))?,
        fs::read(dir.0.join("from-scene/index.tsv"))?
    );

    let mut warm_command = toml_command.to_vec();
    warm_command[5] = "from-warm-toml";
    warm_command.insert(6, "--warm");
    let result = xplanet(&warm_command)?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        fs::read(dir.0.join("from-warm-toml/index.tsv"))?,
        fs::read(dir.0.join("from-scene/index.tsv"))?
    );

    let mut previous = None;
    for (i, date) in dates.iter().enumerate() {
        scene["clock"]["utc"] = json!(date);
        fs::write(dir.0.join("one-frame.json"), scene.to_string())?;
        let result = xplanet(&["--scene", "one-frame.json", "--output", "-"])?;
        assert!(
            result.status.success(),
            "{:?}",
            String::from_utf8_lossy(&result.stderr)
        );
        let frame = dir.0.join(format!("from-scene/frame-{:05}.png", i + 1));
        assert!(result.stdout == fs::read(frame)?, "frame {i} differs");
        let frame = dir.0.join(format!("from-toml/frame-{:05}.png", i + 1));
        assert_eq!(result.stdout, fs::read(frame)?, "TOML frame {i} differs");
        let warm = dir.0.join(format!("from-warm-toml/frame-{:05}.png", i + 1));
        let warm_pixels =
            xplanet_renderer::png_codec::read_rgba8(Cursor::new(fs::read(warm)?), 96 * 64 * 4)?;
        let direct_pixels =
            xplanet_renderer::png_codec::read_rgba8(Cursor::new(&result.stdout), 96 * 64 * 4)?;
        assert_eq!(
            warm_pixels.rgba_bytes(),
            direct_pixels.rgba_bytes(),
            "warm TOML frame {i} differs"
        );
        assert_eq!(result.stdout[25], 6, "PNG should remain RGBA");
        let preview = xplanet(&[
            "--scene",
            "earth.scene.toml",
            "--replay-frame",
            date,
            dates[0],
            "--output",
            "-",
        ])?;
        assert!(preview.status.success(), "{preview:?}");
        assert_eq!(
            preview.stdout, result.stdout,
            "transparent scrub preview differs"
        );
        assert_ne!(previous.as_ref(), Some(&result.stdout), "time did not move");
        previous = Some(result.stdout);
    }
    Ok(())
}

#[test]
fn clockless_replay_uses_one_seed_and_matches_standalone_at_each_instant() -> io::Result<()> {
    use xplanet_renderer::clock::SceneTime;

    let dir = Scratch::new()?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(args)
            .output()
    };
    let clockless = r#"
schema_version = 1
[target]
body = "earth"
[camera]
projection = "globe"
radius_percent = 18
[maps]
solid_rgb = [83, 133, 167]
[layers]
star_frequency = 0.1
[output]
width = 96
height = 64
"#;
    fs::write(dir.0.join("live.scene.toml"), clockless)?;
    let times = ["2026-12-05T00:00:00Z", "2026-12-05T06:00:00Z"];
    let seed = SceneTime::parse_iso_utc(times[0]).unwrap().unix_seconds() as u32;
    let command = [
        "--timeline",
        times[0],
        times[1],
        "21600",
        "--output-dir",
        "cold",
        "--",
        "--scene",
        "live.scene.toml",
    ];
    let cold = run(&command)?;
    assert!(cold.status.success(), "{cold:?}");
    let mut warm_command = command.to_vec();
    warm_command[5] = "warm";
    warm_command.insert(6, "--warm");
    let warm = run(&warm_command)?;
    assert!(warm.status.success(), "{warm:?}");
    let mut previous = None;
    for (index, time) in times.iter().enumerate() {
        fs::write(
            dir.0.join("at.scene.toml"),
            format!("{clockless}\n[clock]\nutc = \"{time}\"\nseed = {seed}\n"),
        )?;
        let still = run(&["--scene", "at.scene.toml", "--output", "-"])?;
        assert!(still.status.success(), "{still:?}");
        let filename = format!("frame-{:05}.png", index + 1);
        let rgb = |data: Vec<u8>| {
            xplanet_renderer::png_codec::read_rgb8(Cursor::new(data), 96 * 64 * 3)
                .unwrap()
                .rgb_bytes()
                .to_vec()
        };
        let mut draft = Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args([
                "--scene",
                "unsaved.scene.toml",
                "--project-root",
                ".",
                "--stdin",
                "--replay-frame",
                time,
                times[0],
                "--output",
                "-",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        std::io::Write::write_all(&mut draft.stdin.take().unwrap(), clockless.as_bytes())?;
        let draft = draft.wait_with_output()?;
        assert!(draft.status.success(), "{draft:?}");
        assert_eq!(
            rgb(draft.stdout),
            rgb(still.stdout.clone()),
            "draft preview differs"
        );
        assert!(!dir.0.join("unsaved.scene.toml").exists());
        let pixels = rgb(still.stdout);
        assert_eq!(pixels, rgb(fs::read(dir.0.join("cold").join(&filename))?));
        assert_eq!(pixels, rgb(fs::read(dir.0.join("warm").join(&filename))?));
        assert_ne!(previous.as_ref(), Some(&pixels));
        previous = Some(pixels);
    }
    for (time, start, dest) in [
        (times[0], times[1], "-"),
        ("1500-02-29T00:00:00Z", times[0], "-"),
        (times[0], times[0], "not-written.png"),
    ] {
        let result = run(&[
            "--scene",
            "live.scene.toml",
            "--replay-frame",
            time,
            start,
            "--output",
            dest,
        ])?;
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(!dir.0.join("not-written.png").exists());
    }
    Ok(())
}

#[test]
fn authored_scene_pipe_matches_a_direct_render_at_the_presenter_canvas() -> io::Result<()> {
    let dir = Scratch::new()?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(args)
            .output()
    };
    let source = include_str!("../examples/solid-earth.scene.toml");
    fs::write(dir.0.join("original.scene.toml"), source)?;
    fs::write(
        dir.0.join("sized.scene.toml"),
        source
            .replace("width = 640", "width = 96")
            .replace("height = 480", "height = 64"),
    )?;
    let pipe = run(&["--frame-pipe", "96x64", "--scene", "original.scene.toml"])?;
    let direct = run(&["--scene", "sized.scene.toml", "--output", "-"])?;
    assert!(
        pipe.status.success() && direct.status.success(),
        "{pipe:?} {direct:?}"
    );
    let pixels = |bytes: &[u8]| {
        xplanet_renderer::png_codec::read_rgb8(Cursor::new(bytes), 640 * 480 * 3).unwrap()
    };
    assert_eq!(
        pixels(&pipe.stdout).rgb_bytes(),
        pixels(&direct.stdout).rgb_bytes()
    );
    let native = run(&[
        "--frame-pipe",
        "scene",
        "--scene",
        "original.scene.toml",
        "--at",
        "2026-12-04T03:02:00Z",
    ])?;
    assert!(native.status.success(), "{native:?}");
    let native_direct = run(&["--scene", "original.scene.toml", "--output", "-"])?;
    assert!(native_direct.status.success(), "{native_direct:?}");
    assert_eq!(pixels(&native.stdout).dimensions(), (640, 480));
    assert_eq!(
        pixels(&native.stdout).rgb_bytes(),
        pixels(&native_direct.stdout).rgb_bytes()
    );
    let live = run(&[
        "--frame-pipe",
        "96x64",
        "--scene",
        "original.scene.toml",
        "--live",
    ])?;
    assert!(live.status.success(), "{live:?}");
    assert_ne!(
        pixels(&pipe.stdout).rgb_bytes(),
        pixels(&live.stdout).rgb_bytes()
    );
    let invalid = run(&[
        "--frame-pipe",
        "96x64",
        "--scene",
        "original.scene.toml",
        "-target",
        "sun",
    ])?;
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    Ok(())
}

#[test]
fn authored_track_changes_camera_and_refuses_uncovered_time() -> io::Result<()> {
    let dir = Scratch::new()?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(args)
            .output()
    };
    fs::write(
        dir.0.join("synthetic.track"),
        "20040630.210000 6.0 -11 260 9.7\n20040630.212000 5.7 -11 270 9.8\n",
    )?;
    let authored = r#"
schema_version = 1
[target]
body = "saturn"
[camera]
observer_track = "synthetic.track"
light_time = true
radius_percent = 25
[clock]
utc = "2004-06-30T21:10:00Z"
[maps]
solid_rgb = [193, 174, 126]
[layers]
star_frequency = 0
[output]
width = 256
height = 144
"#;
    fs::write(dir.0.join("saturn.scene.toml"), authored)?;
    let draw = || run(&["--scene", "saturn.scene.toml", "--output", "-"]);
    let a = draw()?;
    assert!(a.status.success(), "{a:?}");

    let clockless = authored.replace("[clock]\nutc = \"2004-06-30T21:10:00Z\"\n", "");
    fs::write(dir.0.join("clockless.scene.toml"), clockless)?;
    let pipe = |clock: &[&str]| {
        run(&[
            &["--frame-pipe", "scene", "--scene", "clockless.scene.toml"][..],
            clock,
        ]
        .concat())
    };
    let pixels = |bytes: &[u8]| {
        xplanet_renderer::png_codec::read_rgb8(Cursor::new(bytes), 256 * 144 * 3).unwrap()
    };
    let first = "2004-06-30T21:10:00Z";
    let second = "2004-06-30T21:12:00Z";
    let covered = pipe(&["--at", first])?;
    assert!(covered.status.success(), "{covered:?}");
    assert_eq!(
        pixels(&a.stdout).rgb_bytes(),
        pixels(&covered.stdout).rgb_bytes()
    );
    for clock in [&["--at", "2004-06-30T21:25:00Z"][..], &["--live"][..]] {
        let rejected = pipe(clock)?;
        assert!(!rejected.status.success());
        assert!(rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr)
            .contains("outside the authored observer track"));
    }
    let timeline = run(&[
        "--timeline",
        first,
        second,
        "120",
        "--output-dir",
        "clockless-frames",
        "--",
        "--scene",
        "clockless.scene.toml",
    ])?;
    assert!(timeline.status.success(), "{timeline:?}");
    let replay_frame =
        |index| fs::read(dir.0.join(format!("clockless-frames/frame-{index:05}.png")));
    assert_eq!(
        pixels(&a.stdout).rgb_bytes(),
        pixels(&replay_frame(1)?).rgb_bytes()
    );

    fs::write(
        dir.0.join("saturn.scene.toml"),
        authored.replace("21:10", "21:12"),
    )?;
    let b = draw()?;
    assert!(b.status.success(), "{b:?}");
    assert_ne!(a.stdout, b.stdout);
    assert_eq!(
        pixels(&b.stdout).rgb_bytes(),
        pixels(&replay_frame(2)?).rgb_bytes()
    );

    // A public reusable request can still retime its observer track without
    // retaining the second camera or changing the original frame.
    let document = xplanet_renderer::SceneDocument::load(&dir.0.join("saturn.scene.toml"))?;
    let first = xplanet_renderer::clock::SceneTime::parse_iso_utc(first).unwrap();
    let second = xplanet_renderer::clock::SceneTime::parse_iso_utc(second).unwrap();
    let request = document.request_at(first)?;
    let image = |frame| match frame {
        xplanet_renderer::SceneFrame::Rgb(image) => image.rgb_bytes().to_vec(),
        _ => panic!("expected RGB Saturn scene"),
    };
    assert_eq!(
        image(request.render_at(second)?),
        pixels(&b.stdout).rgb_bytes()
    );
    assert_eq!(image(request.render()?), pixels(&a.stdout).rgb_bytes());
    let outside =
        xplanet_renderer::clock::SceneTime::parse_iso_utc("2004-06-30T21:25:00Z").unwrap();
    assert!(request.render_at(outside).is_err());

    fs::write(
        dir.0.join("saturn.scene.toml"),
        authored.replace("21:10", "21:25"),
    )?;
    let rejected = draw()?;
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("outside the authored observer track")
    );

    fs::write(dir.0.join("saturn.scene.toml"), authored)?;
    fs::write(dir.0.join("synthetic.track"), "bad track\n")?;
    let rejected = draw()?;
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("valid, ascending positions"));
    Ok(())
}

#[test]
fn timeline_uses_project_assets_and_the_still_png_output_policy() -> io::Result<()> {
    use xplanet_renderer::{png_codec, raster::RgbImage};
    let dir = Scratch::new()?;
    fs::create_dir(dir.0.join("config"))?;
    let day = RgbImage::from_rgb_bytes(32, 16, [10, 130, 230].repeat(32 * 16)).unwrap();
    png_codec::write_rgb8(fs::File::create(dir.0.join("day.png"))?, &day)?;
    const DATE: &str = "2026-12-05T00:00:00Z";
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xplanet"))
            .current_dir(&dir.0)
            .args(args)
            .output()
    };
    for (projection, transparent, color) in [("orthographic", false, 2), ("rectangular", true, 6)] {
        let scene = format!(
            "schema_version=1\n[target]\nbody='earth'\n[camera]\nprojection='{projection}'\n[clock]\nutc='{DATE}'\n[maps]\nday='day.png'\n[output]\nwidth=96\nheight=64\ntransparent={transparent}\n"
        );
        fs::write(dir.0.join("config/scene.toml"), scene)?;
        let still = run(&[
            "--scene",
            "config/scene.toml",
            "--project-root",
            ".",
            "--output",
            "-",
        ])?;
        assert!(still.status.success(), "{still:?}");
        assert_eq!(still.stdout[25], color);
        let span = [
            "--timeline",
            DATE,
            DATE,
            "60",
            "--output-dir",
            projection,
            "--",
            "--scene",
            "config/scene.toml",
            "--project-root",
            ".",
        ];
        let result = run(&span)?;
        assert!(result.status.success(), "{result:?}");
        let frame = dir.0.join(projection).join("frame-00001.png");
        assert_eq!(still.stdout, fs::read(frame)?);
        let retry = run(&span)?;
        assert!(!retry.status.success());
        assert!(String::from_utf8_lossy(&retry.stderr).contains(projection));
    }
    Ok(())
}
