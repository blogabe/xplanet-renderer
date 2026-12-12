//! Typed event policy and caller-driven replay; no external data or clock.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use crate::{clock::SceneTime, output_file::write_atomically, png_codec, SceneDocument, SceneFrame};

const LIMIT: usize = 64 * 1024;
const MAX_EVENTS: usize = 128;
const USAGE: &str = "reactive_scene POLICY.json --at YYYY-MM-DDTHH:MM:SSZ [--output frame.png]";

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[derive(Clone, Copy)]
struct Utc(SceneTime);

impl Utc {
    fn seconds(self) -> i64 {
        self.0.unix_seconds()
    }

    fn parse(raw: &str) -> io::Result<Self> {
        let input = raw.as_bytes();
        let error = || invalid("expected YYYY-MM-DDTHH:MM:SSZ (1900–9999)");
        if input.len() != 20
            || [
                (4, b'-'),
                (7, b'-'),
                (10, b'T'),
                (13, b':'),
                (16, b':'),
                (19, b'Z'),
            ]
            .into_iter()
            .any(|(at, token)| input[at] != token)
            || input
                .iter()
                .enumerate()
                .any(|(i, byte)| !matches!(i, 4 | 7 | 10 | 13 | 16 | 19) && !byte.is_ascii_digit())
            || &raw[..4] < "1900"
        {
            return Err(error());
        }
        format!(
            "{}{}{}.{}{}{}",
            &raw[..4],
            &raw[5..7],
            &raw[8..10],
            &raw[11..13],
            &raw[14..16],
            &raw[17..19]
        )
        .parse::<SceneTime>()
        .map(Self)
        .map_err(|_| error())
    }
}

impl<'de> Deserialize<'de> for Utc {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        Self::parse(&String::deserialize(d)?).map_err(D::Error::custom)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Eclipse,
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum Evidence {
    Verified { verified_utc: Utc, expires_utc: Utc },
    Unverified,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    id: String,
    kind: Kind,
    scene: String,
    priority: i16,
    start_utc: Utc,
    end_utc: Utc,
    evidence: Evidence,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    baseline: String,
    events: Vec<Event>,
}

#[derive(Serialize)]
struct Ignored<'a> {
    id: &'a str,
    reason: &'static str,
}

#[derive(Serialize)]
struct Selection<'a> {
    scene: &'a str,
    event_id: Option<&'a str>,
    event_kind: Option<&'a Kind>,
    ignored: Vec<Ignored<'a>>,
}

fn portable_scene(value: &str) -> bool {
    (value.ends_with(".json") || value.ends_with(".toml"))
        && !value.split('/').any(|part| {
            part.is_empty()
                || matches!(part, "." | "..")
                || part.starts_with(' ')
                || part.ends_with([' ', '.'])
                || part.chars().any(|ch| {
                    ch.is_control() || matches!(ch, '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
                })
        })
}

impl Policy {
    fn parse(input: &[u8]) -> io::Result<Self> {
        if input.len() > LIMIT {
            return Err(invalid("reactive policy exceeds 64 KiB"));
        }
        let policy: Self = serde_json::from_slice(input)
            .map_err(|error| invalid(format!("invalid reactive policy: {error}")))?;
        Self::validate(policy)
    }

    fn read(path: &Path) -> io::Result<Self> {
        let mut raw = Vec::new();
        File::open(path)?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut raw)?;
        if raw.len() > LIMIT {
            return Err(invalid("reactive policy exceeds 64 KiB"));
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            let text = std::str::from_utf8(&raw).map_err(io::Error::other)?;
            let policy = toml::from_str(text)
                .map_err(|error| invalid(format!("invalid reactive policy TOML: {error}")))?;
            return Self::validate(policy);
        }
        Self::parse(&raw)
    }

    fn validate(mut policy: Self) -> io::Result<Self> {
        if policy.schema_version != 1 || policy.events.len() > MAX_EVENTS {
            return Err(invalid("expected policy schema 1 and at most 128 events"));
        }
        if !portable_scene(&policy.baseline) {
            return Err(invalid(
                "baseline must be a portable relative TOML or JSON scene path",
            ));
        }
        let mut ids = BTreeSet::new();
        for event in &policy.events {
            if event.id.is_empty()
                || event.id.len() > 64
                || !event
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                || !ids.insert(&event.id)
            {
                return Err(invalid("event IDs must be unique lowercase ASCII slugs"));
            }
            if !portable_scene(&event.scene) || event.start_utc.seconds() >= event.end_utc.seconds()
            {
                return Err(invalid(format!(
                    "invalid scene path or time window for {}",
                    event.id
                )));
            }
            if let Evidence::Verified {
                verified_utc,
                expires_utc,
            } = event.evidence
            {
                if verified_utc.seconds() >= expires_utc.seconds() {
                    return Err(invalid(format!(
                        "invalid verification interval for {}",
                        event.id
                    )));
                }
            }
        }
        policy
            .events
            .sort_unstable_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        Ok(policy)
    }

    fn select(&self, at: Utc) -> Selection<'_> {
        let timestamp = at.seconds();
        let mut chosen = None;
        let mut ignored = Vec::new();
        for event in self.events.iter().filter(|event| {
            (event.start_utc.seconds()..event.end_utc.seconds()).contains(&timestamp)
        }) {
            let reason = match event.evidence {
                Evidence::Unverified => Some("unverified"),
                Evidence::Verified { verified_utc, .. } if timestamp < verified_utc.seconds() => {
                    Some("not_yet_verified")
                }
                Evidence::Verified { expires_utc, .. } if timestamp >= expires_utc.seconds() => {
                    Some("stale")
                }
                Evidence::Verified { .. } => None,
            };
            if let Some(reason) = reason {
                ignored.push(Ignored {
                    id: &event.id,
                    reason,
                });
            } else if chosen.is_none() {
                chosen = Some(event);
            }
        }
        Selection {
            scene: chosen.map_or(&self.baseline, |e| &e.scene),
            event_id: chosen.map(|e| e.id.as_str()),
            event_kind: chosen.map(|e| &e.kind),
            ignored,
        }
    }
}

#[derive(Serialize)]
struct ReplayReport<'a> {
    schema_version: u8,
    at_utc: &'a str,
    #[serde(flatten)]
    selection: Selection<'a>,
}

fn render(root: &Path, choice: &Selection<'_>, at: Utc, destination: &Path) -> io::Result<()> {
    if destination.extension().and_then(|s| s.to_str()) != Some("png") {
        return Err(invalid("output must be a .png file"));
    }
    let scene = fs::canonicalize(root.join(choice.scene))?;
    if !scene.starts_with(root) || !scene.is_file() {
        return Err(invalid(
            "selected scene must be a regular file inside the policy directory",
        ));
    }
    let document = SceneDocument::load(&scene)?;
    let frame = document.request_at(at.0)?.render_once()?;
    write_atomically(destination, |file| match &frame {
        SceneFrame::Rgb(rgb) => png_codec::write_rgb8(file, rgb),
        SceneFrame::Rgba(rgba) => png_codec::write_rgba8(file, rgba),
    })
}

/// Run the explicit-time replay example command.
#[doc(hidden)]
pub fn run_replay(args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let args: Vec<_> = args.take(6).collect();
    if args.as_slice() == ["--help"] {
        println!("{USAGE}");
        return Ok(());
    }
    let (path, raw_utc, output) = match args.as_slice() {
        [policy, at, utc] if at == "--at" => (policy, utc, None),
        [policy, at, utc, output, path] if at == "--at" && output == "--output" => {
            (policy, utc, Some(Path::new(path)))
        }
        _ => return Err(invalid(USAGE)),
    };
    let raw_utc = raw_utc
        .to_str()
        .ok_or_else(|| invalid("invalid UTF-8 time"))?;
    let at = Utc::parse(raw_utc)?;
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err(invalid("expected a regular policy file"));
    }
    let policy = Policy::read(&path)?;
    let selection = policy.select(at);
    if let Some(output) = output {
        let root = fs::canonicalize(
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?;
        render(&root, &selection, at, output)?;
    }
    let report = ReplayReport {
        schema_version: 1,
        at_utc: raw_utc,
        selection,
    };
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &report).map_err(io::Error::other)?;
    writeln!(stdout)
}

/// Re-evaluate a locally verified event policy for one presenter frame.
#[doc(hidden)]
pub fn run_reactive_pipe(args: &[String], out: impl Write) -> io::Result<bool> {
    let (canvas, policy, time, explicit_time) = match args {
        [canvas, mode, policy] if mode == "--reactive" => (
            canvas,
            policy,
            Utc(SceneTime::now().map_err(io::Error::other)?),
            false,
        ),
        [canvas, mode, policy, flag, at] if mode == "--reactive" && flag == "--at" => {
            (canvas, policy, Utc::parse(at)?, true)
        }
        _ => {
            return Err(invalid(
                "expected --frame-pipe WIDTHxHEIGHT|scene --reactive POLICY [--at UTC]",
            ));
        }
    };
    let policy = Path::new(policy).canonicalize()?;
    if !policy.is_file() {
        return Err(invalid("expected a regular policy file"));
    }
    let root = policy
        .parent()
        .ok_or_else(|| invalid("policy has no parent directory"))?;
    let config = Policy::read(&policy)?;
    let choice = config.select(time);
    let path = root.join(choice.scene).canonicalize()?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(invalid(
            "selected scene must be inside the policy directory",
        ));
    }
    let document = SceneDocument::load(&path)?;
    super::runtime::pipe_authored_document(&document, canvas, time.0, explicit_time, out)
}

#[cfg(test)]
#[path = "reactive_tests.rs"]
mod tests;
