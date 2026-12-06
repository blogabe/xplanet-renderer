//! Bounded receipt file operations without following a leaf symlink.
use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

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
