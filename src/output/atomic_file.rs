//! Atomic output publication that preserves the previous complete image.
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn destination(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(value) if value.is_file() => Ok(Some(value)),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "image output must be a regular file",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.modified().ok() == b.modified().ok()
        && a.len() == b.len()
}
#[cfg(not(unix))]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    a.modified().ok() == b.modified().ok()
        && a.created().ok() == b.created().ok()
        && a.len() == b.len()
}

/// Encode in the same directory, and publish only after the completed file has
/// been flushed. Refuse symlinks, non-regular files and changed destinations.
pub fn write_atomically(
    path: &Path,
    encode: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    write_impl(path, true, encode)
}

/// Encode completely before publishing, without replacing an existing destination.
/// On a filesystem without atomic no-replace operations, a completed temporary
/// file is copied to an exclusively created destination.
pub fn write_new_atomically(
    path: &Path,
    encode: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    write_impl(path, false, encode)
}

fn write_impl(
    path: &Path,
    replace: bool,
    encode: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let previous = destination(path)?;
    if !replace && previous.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "image output already exists",
        ));
    }
    if let Some(previous) = &previous {
        // Check the existing file without truncating it.
        let file = OpenOptions::new().write(true).open(path)?;
        if !same_file(previous, &file.metadata()?) {
            return Err(io::Error::other("image output changed before encoding"));
        }
    }
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |n| n.as_nanos());
    let (temporary, mut file) = loop {
        let temp = dir.join(format!(
            ".xplanet-frame-{}-{stamp:x}-{:x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match File::create_new(&temp) {
            Ok(file) => break (Temporary(temp), file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    encode(&mut file)?;
    if let Some(ref previous) = previous {
        file.set_permissions(previous.permissions())?;
    }
    file.sync_all()?;
    drop(file);
    match previous {
        #[cfg(feature = "png-codec")]
        None => xplanet_receipt_fs::publish_new(&temporary.0, path),
        #[cfg(not(feature = "png-codec"))]
        None => fs::hard_link(&temporary.0, path),
        Some(expected) => {
            if !destination(path)?.is_some_and(|m| same_file(&expected, &m)) {
                return Err(io::Error::other("image output changed during encoding"));
            }
            fs::rename(&temporary.0, path)
        }
    }
}
