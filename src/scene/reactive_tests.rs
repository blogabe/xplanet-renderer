use super::*;
use serde_json::{json, Value};

const START: &str = "2028-01-01T12:00:00Z";
const END: &str = "2028-01-01T13:00:00Z";
const MIDDLE: &str = "2028-01-01T12:30:00Z";
const BEFORE: &str = "2028-01-01T11:59:59Z";
const VERIFIED: &str = "2027-12-31T00:00:00Z";
const EXPIRES: &str = "2028-01-02T00:00:00Z";

fn eclipse(id: &str, priority: i16, from: &str, to: &str) -> Value {
    json!({
        "id": id, "kind": "eclipse", "scene": "event.json", "priority": priority,
        "start_utc": START, "end_utc": END,
        "evidence": {"state": "verified", "verified_utc": from, "expires_utc": to},
    })
}

fn policy(events: &[Value]) -> io::Result<Policy> {
    Policy::parse(
        &serde_json::to_vec(&json!({
            "schema_version": 1, "baseline": "normal.json", "events": events,
        }))
        .unwrap(),
    )
}

fn at(raw: &str) -> Utc {
    Utc::parse(raw).unwrap()
}

#[test]
fn exact_half_open_eclipse_window_restores_baseline() {
    let model = policy(&[eclipse("eclipse", 0, VERIFIED, EXPIRES)]).unwrap();
    for (time, expected) in [
        (BEFORE, None),
        (START, Some("eclipse")),
        (MIDDLE, Some("eclipse")),
        (END, None),
    ] {
        let choice = model.select(at(time));
        assert_eq!(choice.event_id, expected);
        assert_eq!(
            choice.scene,
            if expected.is_some() {
                "event.json"
            } else {
                "normal.json"
            }
        );
    }
}

#[test]
fn stale_unverified_and_future_evidence_do_not_override() {
    let mut unverified = eclipse("unverified", 99, VERIFIED, EXPIRES);
    unverified["evidence"] = json!({"state": "unverified"});
    let stale = eclipse("stale", 98, VERIFIED, MIDDLE);
    let future = eclipse("future", 97, "2028-01-01T12:30:01Z", EXPIRES);
    let mut candidates = vec![unverified, stale, future];
    let empty = policy(&candidates).unwrap();
    let choice = empty.select(at(MIDDLE));
    assert_eq!(choice.scene, "normal.json");
    assert_eq!(choice.event_id, None);
    assert_eq!(
        choice
            .ignored
            .iter()
            .map(|e| (e.id, e.reason))
            .collect::<Vec<_>>(),
        [
            ("unverified", "unverified"),
            ("stale", "stale"),
            ("future", "not_yet_verified")
        ]
    );
    candidates.push(eclipse("valid-at-boundary", 0, MIDDLE, EXPIRES));
    assert_eq!(
        policy(&candidates).unwrap().select(at(MIDDLE)).event_id,
        Some("valid-at-boundary")
    );
}

#[test]
fn priority_then_id_break_ties_independent_of_input_order() {
    let mut events = vec![
        eclipse("aardvark", 2, VERIFIED, EXPIRES),
        eclipse("zulu", 3, VERIFIED, EXPIRES),
        eclipse("bravo", 3, VERIFIED, EXPIRES),
    ];
    assert_eq!(
        policy(&events).unwrap().select(at(START)).event_id,
        Some("bravo")
    );
    events.reverse();
    assert_eq!(
        policy(&events).unwrap().select(at(START)).event_id,
        Some("bravo")
    );
}

#[test]
fn malformed_data_gets_a_clear_error_instead_of_a_reaction() {
    for time in [
        "2028-01-01",
        "2028-01-01T12:00:00+00:00",
        "2028-02-30T12:00:00Z",
        "2028-01-01T12:00:60Z",
        "1899-01-01T00:00:00Z",
        "2028-01-01T12:xx:00Z",
    ] {
        assert!(Utc::parse(time).is_err(), "{time}");
    }
    let event = eclipse("one", 1, VERIFIED, EXPIRES);
    assert!(policy(&[event.clone(), event]).is_err());
    for (field, bad) in [
        ("start_utc", json!(END)),
        ("scene", json!("../private.json")),
        ("scene", json!("C:\\users\\private.json")),
        ("kind", json!("quake")),
        (
            "evidence",
            json!({"state": "verified", "verified_utc": START, "expires_utc": START}),
        ),
    ] {
        let mut row = eclipse("instance", 0, VERIFIED, EXPIRES);
        row[field] = bad;
        assert!(policy(&[row]).is_err(), "{field}");
    }
    let mut oversized = serde_json::to_vec(&json!({
        "schema_version": 1, "baseline": "base.json", "events": []
    }))
    .unwrap();
    assert!(Policy::parse(&oversized).is_ok());
    oversized.resize(LIMIT + 1, b' ');
    assert!(Policy::parse(&oversized)
        .err()
        .unwrap()
        .to_string()
        .contains("exceeds 64 KiB"));
}

fn sample(color: [u8; 3]) -> Value {
    json!({
        "schema_version": 1,
        "camera": {"body": "earth", "projection": "rectangular"},
        "clock": {"utc": "2026-12-04T03:02:00Z", "seed": 52},
        "maps": {"solid_rgb": color},
        "output": {"width": 48, "height": 24},
    })
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "xplanet-reactive-example-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(fs::canonicalize(path)?)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn file(&self, name: &str, document: &Value) -> io::Result<PathBuf> {
        let path = self.0.join(name);
        fs::write(&path, serde_json::to_vec(document).unwrap())?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn authored_scene_pixels_follow_replay_and_failed_override_preserves_last_frame() -> io::Result<()>
{
    let scratch = Scratch::new()?;
    let baseline = scratch.file("normal.json", &sample([12, 42, 70]))?;
    let event = scratch.file("event.json", &sample([72, 36, 15]))?;
    let policy = policy(&[eclipse("one", 1, VERIFIED, EXPIRES)])?;
    let output = scratch.0.join("out.png");
    let render_at = |time, expect| -> io::Result<Vec<u8>> {
        let at = at(time);
        render(&scratch.0, &policy.select(at), at, &output)?;
        let png = fs::read(&output)?;
        let image = png_codec::read_rgb8(io::Cursor::new(&png), 64 * 1024)?;
        let frame = SceneDocument::load(expect)?.request_at(at.0)?.render()?;
        let SceneFrame::Rgb(expected) = frame else {
            panic!("expected RGB scene");
        };
        assert_eq!(image.rgb_bytes(), expected.rgb_bytes());
        Ok(png)
    };
    render_at(BEFORE, &baseline)?;
    let active = render_at(MIDDLE, &event)?;
    assert_eq!(active, render_at(MIDDLE, &event)?);
    let restored = render_at(END, &baseline)?;
    fs::write(event, b"broken selected scene")?;
    assert!(render(&scratch.0, &policy.select(at(MIDDLE)), at(MIDDLE), &output).is_err());
    assert_eq!(restored, fs::read(&output)?);
    Ok(())
}
