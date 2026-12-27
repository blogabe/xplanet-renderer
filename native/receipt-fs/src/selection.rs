//! Canonical data selection within a declared real root.
//! This is not a filesystem sandbox: it captures and rechecks the chosen
//! dependency path and links at the operation's validation checkpoints.
use std::{
    fs::{self, Metadata},
    io,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct LinkStamp {
    path: PathBuf,
    target: PathBuf,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    size: u64,
    #[cfg(unix)]
    unix_identity: (u64, u64, i64, i64),
    #[cfg(windows)]
    attributes: u32,
}

fn stamp(path: &Path, meta: &Metadata, target: &Path) -> LinkStamp {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;
    LinkStamp {
        path: path.to_owned(),
        target: target.to_owned(),
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        size: meta.len(),
        #[cfg(unix)]
        unix_identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        #[cfg(windows)]
        attributes: meta.file_attributes(),
    }
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions and other reparse points are not ordinary directories.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

/// The canonical selection and its observed link identities. A missing
/// optional leaf may have a resolved path beneath an existing contained
/// linked directory; it is still an explicit selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainedSelection {
    pub resolved: PathBuf,
    pub present: bool,
    links: Vec<LinkStamp>,
}

fn invalid(path: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{}: {why}", path.display()),
    )
}

// Observe the symlinks hidden inside a link's own target path as well.
// Otherwise replacing A -> B -> file by temporarily replacing B (and
// restoring its target) can leave A and the final canonical file unchanged.
fn trace_target(
    path: &Path,
    logical: &Path,
    links: &mut Vec<LinkStamp>,
    remaining: &mut usize,
) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(invalid(
            logical,
            "asset link target is not an absolute resolved path",
        ));
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => current.push(prefix.as_os_str()),
            Component::RootDir => current.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                current.pop();
            }
            Component::Normal(name) => {
                let candidate = current.join(name);
                let metadata = candidate.symlink_metadata().map_err(|_| {
                    invalid(logical, "asset link is dangling, cyclic or unresolved")
                })?;
                if !is_link(&metadata) {
                    current = candidate;
                    continue;
                }
                if *remaining == 0 {
                    return Err(invalid(
                        logical,
                        "asset link chain exceeds the traversal limit",
                    ));
                }
                *remaining -= 1;
                let target = fs::read_link(&candidate)
                    .map_err(|_| invalid(logical, "asset link target is unresolved"))?;
                let before = stamp(&candidate, &metadata, &target);
                let target_path = if target.is_absolute() {
                    target.clone()
                } else {
                    current.join(&target)
                };
                current = trace_target(&target_path, logical, links, remaining)?;
                let after_metadata = candidate
                    .symlink_metadata()
                    .map_err(|_| invalid(logical, "asset link changed while resolving"))?;
                let after_target = fs::read_link(&candidate)
                    .map_err(|_| invalid(logical, "asset link changed while resolving"))?;
                if !is_link(&after_metadata)
                    || before != stamp(&candidate, &after_metadata, &after_target)
                {
                    return Err(invalid(logical, "asset link changed while resolving"));
                }
                links.push(before);
            }
        }
    }
    let traced = current
        .canonicalize()
        .map_err(|_| invalid(logical, "asset link target is unresolved"))?;
    if path.canonicalize().ok().as_ref() != Some(&traced) {
        return Err(invalid(logical, "asset link changed while resolving"));
    }
    Ok(traced)
}

/// Resolve a project-relative logical regular file, optionally absent.
/// Contained internal links are permitted only by an explicit caller choice;
/// installed assets and other distinct no-link contracts remain strict.
/// A missing optional leaf is not a dangling link, cycle, or special file.
/// Comparing successive selections detects a retargeted path or replaced link
/// even if both targets have identical content or remain absent.
pub fn select_contained(
    root: &Path,
    logical: &Path,
    optional: bool,
    allow_links: bool,
) -> io::Result<ContainedSelection> {
    let relative = logical
        .strip_prefix(root)
        .map_err(|_| invalid(logical, "asset is outside its declared root"))?;
    if root.canonicalize().ok().as_deref() != Some(root) || !root.is_dir() {
        return Err(invalid(
            logical,
            "asset root changed or is not a real directory",
        ));
    }
    let parts = relative
        .components()
        .map(|component| match component {
            Component::Normal(name) => Ok(name),
            _ => Err(invalid(
                logical,
                "asset path must remain inside its declared root",
            )),
        })
        .collect::<io::Result<Vec<_>>>()?;
    if parts.is_empty() {
        return Err(invalid(logical, "expected a regular data file"));
    }
    let mut resolved = root.to_owned();
    let mut links = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let candidate = resolved.join(part);
        let last = index + 1 == parts.len();
        let meta = match candidate.symlink_metadata() {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound && optional => {
                resolved = candidate;
                for remaining in &parts[index + 1..] {
                    resolved.push(remaining);
                }
                if !matches!(logical.canonicalize(), Err(e) if e.kind() == io::ErrorKind::NotFound)
                {
                    return Err(invalid(
                        logical,
                        "optional asset selection changed or is unresolved",
                    ));
                }
                return Ok(ContainedSelection {
                    resolved,
                    present: false,
                    links,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{}: required data file is missing", logical.display()),
                ));
            }
            Err(_) => return Err(invalid(logical, "cannot inspect asset path")),
        };
        let linked = is_link(&meta);
        if linked && !allow_links {
            return Err(invalid(
                logical,
                "asset must not use symlinks or reparse points",
            ));
        }
        let link = if linked {
            let target =
                fs::read_link(&candidate).map_err(|_| invalid(logical, "unresolved asset link"))?;
            Some(stamp(&candidate, &meta, &target))
        } else {
            None
        };
        let real = candidate
            .canonicalize()
            .map_err(|_| invalid(logical, "asset link is dangling, cyclic or unresolved"))?;
        if !real.starts_with(root) {
            return Err(invalid(logical, "asset resolves outside its declared root"));
        }
        if !allow_links && real != candidate {
            return Err(invalid(
                logical,
                "asset must not use symlinks or reparse points",
            ));
        }
        let real_meta = real
            .metadata()
            .map_err(|_| invalid(logical, "asset changed while resolving"))?;
        if (last && !real_meta.is_file()) || (!last && !real_meta.is_dir()) {
            return Err(invalid(
                logical,
                "expected regular file and directory components",
            ));
        }
        if let Some(before) = link {
            let target_path = if before.target.is_absolute() {
                before.target.clone()
            } else {
                resolved.join(&before.target)
            };
            let traced = trace_target(&target_path, logical, &mut links, &mut 40)?;
            if traced != real {
                return Err(invalid(logical, "asset link changed while resolving"));
            }
            let after_meta = candidate
                .symlink_metadata()
                .map_err(|_| invalid(logical, "asset link changed while resolving"))?;
            let after_target = fs::read_link(&candidate)
                .map_err(|_| invalid(logical, "asset link changed while resolving"))?;
            if !is_link(&after_meta) || before != stamp(&candidate, &after_meta, &after_target) {
                return Err(invalid(logical, "asset link changed while resolving"));
            }
            links.push(before);
        }
        resolved = real;
    }
    if logical.canonicalize().ok().as_ref() != Some(&resolved) {
        return Err(invalid(logical, "asset changed while resolving"));
    }
    Ok(ContainedSelection {
        resolved,
        present: true,
        links,
    })
}
