//! Read-only scene choice for callers that already selected the renderer and
//! obtained validated launcher-policy-v1 fields from their bound reader.
use crate::{launcher_policy, toml_handoff};
use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const USAGE: &str = "expected --resolve-scene-v1 PROJECT_ROOT --scene STOCK_OR_RELATIVE --clock live|scene [--reactive RELATIVE] [--at UTC] [--configurator]";

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[derive(Clone, Serialize)]
#[serde(tag = "mode", content = "utc", rename_all = "snake_case")]
enum Clock {
    Live,
    Scene,
    At(String),
}

struct Request<'a> {
    root: &'a Path,
    base: &'a str,
    live: bool,
    reactive: Option<&'a str>,
    at: Option<String>,
    configurator: bool,
}

impl<'a> Request<'a> {
    fn parse(args: &'a [String]) -> io::Result<Self> {
        let [root, scene_flag, base, clock_flag, clock, tail @ ..] = args else {
            return Err(invalid(USAGE));
        };
        if scene_flag != "--scene" || clock_flag != "--clock" {
            return Err(invalid(USAGE));
        }
        let live = match clock.as_str() {
            "live" => true,
            "scene" => false,
            _ => return Err(invalid(USAGE)),
        };
        let (reactive, tail) = match tail {
            [flag, path, rest @ ..] if flag == "--reactive" => (Some(path.as_str()), rest),
            _ => (None, tail),
        };
        let (at, tail) = match tail {
            [flag, at, rest @ ..] if flag == "--at" => {
                xplanet_renderer::clock::SceneTime::parse_iso_utc(at)
                    .map_err(|_| invalid("expected --at YYYY-MM-DDTHH:MM:SSZ"))?;
                (Some(at.clone()), rest)
            }
            _ => (None, tail),
        };
        let configurator = match tail {
            [] => false,
            [flag] if flag == "--configurator" => true,
            _ => return Err(invalid(USAGE)),
        };
        let relative_toml =
            |path: &str| launcher_policy::local_path(path) && path.ends_with(".toml");
        if !(base == "stock" || relative_toml(base))
            || reactive.is_some_and(|path| !relative_toml(path))
            || (base == "stock" && (!live || reactive.is_some()))
            || (!live && reactive.is_some())
            || (configurator && at.is_some())
        {
            return Err(invalid("invalid scene choice input from launcher policy"));
        }
        Ok(Self {
            root: Path::new(root),
            base,
            live,
            reactive,
            at,
            configurator,
        })
    }

    fn clock(&self, reviewed: bool) -> Clock {
        if let Some(at) = &self.at {
            Clock::At(at.clone())
        } else if self.live && !reviewed {
            Clock::Live
        } else {
            Clock::Scene
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Stock,
    Authored,
    Reviewed,
    Reactive,
}

#[derive(Serialize)]
struct Response {
    schema_version: u8,
    #[serde(flatten)]
    result: Resolution,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Resolution {
    Resolved {
        kind: Kind,
        project_root: String,
        scene: Option<String>,
        reactive_policy: Option<String>,
        /// The unselected project scene offered by the Configurator for a
        /// reactive desktop; this is not the selected event scene.
        base_scene: Option<String>,
        clock: Clock,
        selection_sha256: Option<String>,
    },
    Recovery {
        reason: &'static str,
        project_root: String,
        draft_scene: String,
    },
    Refused {
        reason: &'static str,
    },
}

fn name(path: &Path) -> io::Result<String> {
    // The wire contract preserves native spelling, including Windows'
    // extended-length prefix. Do not canonicalize again (some editor anchors
    // may not exist) or strip/translate a prefix after the eligibility checks.
    path.to_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .map(str::to_owned)
        .ok_or_else(|| invalid("expected a printable UTF-8 path"))
}

// The current launcher distinguishes absent selectors from broken links or
// inaccessible entries. Never turn either latter condition into fallback.
fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
        && path.canonicalize().is_ok_and(|actual| actual == path)
}

fn real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
        && path.canonicalize().is_ok_and(|actual| actual == path)
}

fn resolve(request: &Request<'_>, binary: &Path) -> io::Result<Resolution> {
    let refused = |reason| Ok(Resolution::Refused { reason });
    let root = request.root.canonicalize()?;
    if !real_directory(&root.join("config")) {
        return refused("project_config");
    }
    if present(&root.join("config/desktop.scene"))? {
        return refused("legacy_selection");
    }
    // A stock scene always requires the selected binary's installed share
    // directory, just as launcher startup did before consulting the selector.
    let stock = request.base == "stock";
    let (base_root, base) = if stock {
        let share = xplanet_renderer::installed_share()?;
        let path = share.join("default.scene.toml");
        if !real_directory(&share) || !real_file(&path) {
            return refused("stock_scene");
        }
        (share, path)
    } else {
        (root.clone(), root.join(request.base))
    };
    if present(&root.join("config/desktop-v2.scene"))? {
        match toml_handoff::resolve_selection(&root, binary) {
            Ok((scene, digest)) => {
                return Ok(Resolution::Resolved {
                    kind: Kind::Reviewed,
                    project_root: name(&root)?,
                    scene: Some(name(&scene)?),
                    reactive_policy: None,
                    base_scene: None,
                    clock: request.clock(true),
                    selection_sha256: Some(digest),
                })
            }
            Err(error) if request.configurator => {
                let draft: PathBuf = if base_root == root && real_file(&base) {
                    base
                } else {
                    root.join("config/configurator-start.scene.toml")
                };
                return Ok(Resolution::Recovery {
                    reason: toml_handoff::review_reason(&error),
                    project_root: name(&root)?,
                    draft_scene: name(&draft)?,
                });
            }
            Err(error) => return refused(toml_handoff::review_reason(&error)),
        }
    }
    if let Some(relative) = request.reactive {
        let policy = root.join(relative);
        if !real_file(&policy) {
            return refused("reactive_policy");
        }
        return Ok(Resolution::Resolved {
            kind: Kind::Reactive,
            project_root: name(&root)?,
            scene: None,
            reactive_policy: Some(name(&policy)?),
            base_scene: Some(name(&base)?),
            clock: request.clock(false),
            selection_sha256: None,
        });
    }
    if !real_file(&base) {
        return refused("scene_path");
    }
    Ok(Resolution::Resolved {
        kind: if stock { Kind::Stock } else { Kind::Authored },
        project_root: name(&base_root)?,
        scene: Some(name(&base)?),
        reactive_policy: None,
        base_scene: None,
        clock: request.clock(false),
        selection_sha256: None,
    })
}

pub fn run(args: &[String], mut out: impl Write) -> io::Result<bool> {
    let request = Request::parse(args)?;
    let binary = env::current_exe()?.canonicalize()?;
    let result = resolve(&request, &binary)?;
    let success = !matches!(result, Resolution::Refused { .. });
    let response = Response {
        schema_version: 1,
        result,
    };
    serde_json::to_writer(&mut out, &response)?;
    writeln!(out)?;
    Ok(success)
}

#[cfg(all(test, windows))]
mod windows_path_tests {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    #[test]
    fn wire_names_preserve_extended_paths_and_refuse_non_unicode() {
        // Check spelling only: no network share or volume needs to exist.
        for spelling in [
            r"\\?\C:\project name\config\scene.toml",
            r"\\?\UNC\server\share\project name\config\scene.toml",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\config\scene.toml",
        ] {
            assert_eq!(name(Path::new(spelling)).unwrap(), spelling);
        }
        let invalid = OsString::from_wide(&[b'C' as u16, b':' as u16, 0xd800]);
        assert!(name(Path::new(&invalid)).is_err());
        assert!(name(Path::new("C:\\line\nbreak.toml")).is_err());
    }
}
