//! Render-adjacent launcher settings are read as data, never shell code.
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

const LIMIT: u64 = 16 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    #[serde(default)]
    desktop: Desktop,
    #[serde(default)]
    maps: Maps,
    #[serde(default)]
    renderer: Renderer,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Desktop {
    scene: Option<String>,
    live: Option<bool>,
    reactive_policy: Option<String>,
    placement: Option<String>,
    fit: Option<DesktopFit>,
    transport: Option<Transport>,
    #[serde(default)]
    watch: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum DesktopFit {
    Contain,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Transport {
    OneShot,
    WarmPng,
    WarmRgbx,
}

impl Transport {
    fn as_str(&self) -> &'static str {
        match self {
            Self::OneShot => "one-shot",
            Self::WarmPng => "warm-png",
            Self::WarmRgbx => "warm-rgbx",
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Maps {
    monthly_set: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Renderer {
    path: Option<String>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn clean_row(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_control)
}

pub(crate) fn local_path(value: &str) -> bool {
    clean_row(value)
        && !value.contains(['\\', ':'])
        && value.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

fn valid_placement(value: &str) -> bool {
    let mut axes = value
        .as_bytes()
        .split_inclusive(|b| matches!(b, b'+' | b'-'));
    if !matches!(axes.next(), Some(b"+" | b"-")) {
        return false;
    }
    let axis = |digits: &[u8]| {
        (1..=5).contains(&digits.len())
            && digits.iter().all(u8::is_ascii_digit)
            && std::str::from_utf8(digits)
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .is_some_and(|value| value <= 32768)
    };
    let Some(horizontal) = axes.next() else {
        return false;
    };
    horizontal
        .split_last()
        .is_some_and(|(sign, digits)| matches!(sign, b'+' | b'-') && axis(digits))
        && axes.next().is_some_and(axis)
        && axes.next().is_none()
}

pub fn run(root: &Path, out: impl Write) -> io::Result<bool> {
    write_policy(root, out, false)
}

pub fn run_v1(root: &Path, out: impl Write) -> io::Result<bool> {
    write_policy(root, out, true)
}

fn write_policy(root: &Path, mut out: impl Write, versioned: bool) -> io::Result<bool> {
    let root = root.canonicalize()?;
    let config = root.join("config");
    let dir = fs::symlink_metadata(&config)?;
    if !dir.is_dir() || dir.file_type().is_symlink() {
        return Err(invalid("config must be a real directory"));
    }
    let path = config.join("launcher.toml");
    let policy = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !meta.is_file() || meta.len() > LIMIT {
                return Err(invalid("launcher.toml must be a real file within 16 KiB"));
            }
            let mut text = String::new();
            File::open(path)?
                .take(LIMIT + 1)
                .read_to_string(&mut text)?;
            if text.len() as u64 > LIMIT {
                return Err(invalid("launcher.toml exceeds 16 KiB"));
            }
            toml::from_str::<Policy>(&text)
                .map_err(|e| invalid(format!("invalid launcher.toml: {}", e.message())))?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Policy {
            schema_version: 1,
            desktop: Desktop::default(),
            maps: Maps::default(),
            renderer: Renderer::default(),
        },
        Err(e) => return Err(e),
    };
    if policy.schema_version != 1 {
        return Err(invalid("launcher.toml schema_version must be 1"));
    }
    let scene = policy
        .desktop
        .scene
        .as_deref()
        .unwrap_or("config/xplanet.toml");
    let stock_scene = scene == "stock";
    if !stock_scene && (!local_path(scene) || !scene.ends_with(".toml")) {
        return Err(invalid(
            "desktop.scene must be stock or a project-relative TOML path",
        ));
    }
    let reactive = policy.desktop.reactive_policy.as_deref();
    if let Some(path) = reactive {
        if !local_path(path) || !path.ends_with(".toml") {
            return Err(invalid(
                "desktop.reactive_policy must be a project-relative TOML path",
            ));
        }
        if policy.desktop.live == Some(false) {
            return Err(invalid("a reactive policy requires the live desktop clock"));
        }
    }
    if stock_scene
        && (reactive.is_some()
            || policy.desktop.live == Some(false)
            || policy.maps.monthly_set.is_some()
            || !policy.desktop.watch.is_empty())
    {
        return Err(invalid("desktop.scene = stock requires the live clock and cannot be combined with reactive, monthly map, or project watch settings"));
    }
    let placement = policy.desktop.placement.as_deref();
    if let Some(offset) = placement {
        if !valid_placement(offset) {
            return Err(invalid("desktop.placement must be signed X and Y offsets, e.g. +300+0 (up to 32768 pixels per axis)"));
        }
        if reactive.is_some() {
            return Err(invalid(
                "desktop.placement requires an authored scene, not a reactive policy",
            ));
        }
    }
    let fit = policy.desktop.fit.as_ref();
    if fit.is_some() && (placement.is_some() || reactive.is_some()) {
        return Err(invalid(
            "desktop.fit cannot be combined with desktop.placement or desktop.reactive_policy",
        ));
    }
    let monthly = policy.maps.monthly_set.as_deref();
    if let Some(name) = monthly {
        if name.len() > 64
            || !name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || name == "stock"
        {
            return Err(invalid(
                "maps.monthly_set takes one map set name, not a path",
            ));
        }
    }
    let watch = &policy.desktop.watch;
    let mut unique = std::collections::BTreeSet::new();
    if watch.len() > 64
        || watch.iter().any(|path| {
            !local_path(path)
                || path.len() > 1024
                || path.chars().any(char::is_whitespace)
                || !unique.insert(path)
        })
    {
        return Err(invalid(
            "desktop.watch takes up to 64 distinct project-relative paths without spaces",
        ));
    }
    let renderer = policy.renderer.path.as_deref();
    if let Some(path) = renderer {
        if !clean_row(path) || !Path::new(path).is_absolute() {
            return Err(invalid("renderer.path must be an absolute path"));
        }
    }
    // Check everything before emitting rows. Consumers read literal fields.
    if versioned {
        writeln!(out, "policy\t1")?;
    }
    writeln!(out, "scene\t{scene}")?;
    writeln!(out, "live\t{}", policy.desktop.live.unwrap_or(true))?;
    if let Some(path) = reactive {
        writeln!(out, "reactive\t{path}")?;
    }
    if let Some(transport) = &policy.desktop.transport {
        writeln!(out, "transport\t{}", transport.as_str())?;
    }
    if let Some(offset) = placement {
        writeln!(out, "placement\t{offset}")?;
    }
    if let Some(DesktopFit::Contain) = fit {
        writeln!(out, "fit\tcontain")?;
    }
    if let Some(name) = monthly {
        writeln!(out, "monthly_set\t{name}")?;
    }
    for path in watch {
        writeln!(out, "watch\t{path}")?;
    }
    if let Some(path) = renderer {
        writeln!(out, "renderer\t{path}")?;
    }
    Ok(true)
}
