//! Bounded receipt file operations without following a leaf symlink.
use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

mod selection;
pub use selection::{select_contained, ContainedSelection};

type Identity = [u64; 8];

/// Open a regular data file for reading, following ordinary file symlinks.
/// Reject special files before opening; the Unix descriptor is opened
/// non-blocking and rechecked so a concurrent substitution cannot wait for a
/// peer to open the file.
pub fn open_regular_data(path: &Path) -> io::Result<File> {
    fn require_regular(meta: std::fs::Metadata) -> io::Result<()> {
        if meta.is_file() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a regular file",
            ))
        }
    }

    require_regular(path.metadata()?)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    require_regular(file.metadata()?)?;
    Ok(file)
}

pub fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const OPEN_REPARSE_POINT: u32 = 0x00200000;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let f = options.open(path)?;
    let meta = f.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other("receipt file must not be a reparse point"));
        }
    }
    if !meta.is_file() {
        return Err(io::Error::other("expected a regular receipt file"));
    }
    Ok(f)
}

#[cfg(unix)]
pub fn identity(f: &File) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata()?;
    Ok([
        m.dev(),
        m.ino(),
        m.mtime() as u64,
        m.mtime_nsec() as u64,
        m.ctime() as u64,
        m.ctime_nsec() as u64,
        m.size(),
        u64::from(m.mode()),
    ])
}

#[cfg(windows)]
pub fn identity(f: &File) -> io::Result<Identity> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    // BY_HANDLE_FILE_INFORMATION contains only DWORDs (including FILETIMEs).
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut Info) -> i32;
    }
    let mut row = Info::default();
    // SAFETY: File owns the live handle; row is writable with the exact C layout.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut row) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let pair = |v: [u32; 2]| u64::from(v[0]) | (u64::from(v[1]) << 32);
    Ok([
        u64::from(row.volume),
        pair([row.index_low, row.index_high]),
        pair(row.creation),
        pair(row.write),
        pair([row.size_low, row.size_high]),
        u64::from(row.attributes),
        0,
        0,
    ])
}

/// Open a real directory without following a leaf symlink/reparse point.
pub fn open_directory(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        // FILE_FLAG_BACKUP_SEMANTICS permits opening directories; OPEN_REPARSE_POINT
        // prevents following a directory junction or symlink.
        options.custom_flags(0x02000000 | 0x00200000);
        let f = options.open(path)?;
        let m = f.metadata()?;
        if m.file_attributes() & 0x400 != 0 || !m.is_dir() {
            return Err(io::Error::other("expected a real output directory"));
        }
        Ok(f)
    }
    #[cfg(not(windows))]
    {
        let f = options.open(path)?;
        if !f.metadata()?.is_dir() {
            return Err(io::Error::other("expected a real output directory"));
        }
        Ok(f)
    }
}

/// Publish a staged directory exclusively. No non-atomic fallback: an
/// unsupported filesystem must leave the complete set staged or fail safely.
pub fn publish_new_directory(from: &Path, to: &Path) -> io::Result<()> {
    rename_exclusive(from, to)
}

/// Publish a complete staged file without replacing another writer's output.
///
/// On file systems without exclusive rename or hard links, create the final
/// path exclusively and copy the already encoded bytes. It is not atomic for
/// readers on those volumes, but no existing target can be overwritten.
pub fn publish_new(from: &Path, to: &Path) -> io::Result<()> {
    match rename_exclusive(from, to) {
        Ok(()) => return Ok(()),
        Err(error) if unsupported_link(&error) => {}
        Err(error) => return Err(error),
    }
    match std::fs::hard_link(from, to) {
        Ok(()) => return Ok(()),
        Err(error) if unsupported_link(&error) => {}
        Err(error) => return Err(error),
    }
    let mut source = File::open(from)?;
    let mut output = OpenOptions::new().create_new(true).write(true).open(to)?;
    // Do not unlink a name on failure: another process might have replaced it.
    io::copy(&mut source, &mut output)
        .and_then(|_| output.sync_all())
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "could not finish {}: {error}; an incomplete new file may remain",
                    to.display()
                ),
            )
        })
}

fn unsupported_link(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    return error.raw_os_error().is_some_and(|code| {
        [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS, libc::EPERM].contains(&code)
    });
    #[cfg(not(unix))]
    false
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both pointers address owned NUL-terminated paths for the duration
    // of the call. Exclusive rename cannot replace the target.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    // Use the Linux syscall directly to avoid raising the dynamic libc floor.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(code)
            if [libc::ENOSYS, libc::ENOTSUP, libc::EOPNOTSUPP, libc::EINVAL].contains(&code) =>
        {
            Err(io::Error::new(io::ErrorKind::Unsupported, error))
        }
        _ => Err(error),
    }
}

#[cfg(windows)]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
        if value.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NUL in output path",
            ));
        }
        value.push(0);
        Ok(value)
    }
    // Canonicalize the existing directory to preserve long-path support
    // without resolving or following the destination itself.
    fn absolute(path: &Path) -> io::Result<std::path::PathBuf> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let leaf = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        Ok(parent.canonicalize()?.join(leaf))
    }
    let from = wide(&absolute(from)?)?;
    let to = wide(&absolute(to)?)?;
    // SAFETY: the buffers are NUL-terminated paths. Flags zero forbids
    // replacement and a non-atomic copy across volumes.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn rename_exclusive(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
