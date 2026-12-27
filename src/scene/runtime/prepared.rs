//! Optional, local, cross-process cache of exact legacy fitted grayscale PNGs.
//! Only ordinary one-shot display commands opt in. The original remains authoritative.
use super::{
    assets::{load_map, open_image, LayerFit, LoadedMap},
    RgbImage, Rounding,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

// Increment when the stored fitted pixel semantics or format changes.
// The v1 payload is pre-rotation, pre-bounds, pre-lighting grayscale samples (expanded to exact RGB on load).
const MAGIC: &[u8; 8] = b"XPGR0001";
const VERSION: &[u8] = b"xplanet-exact-gray-legacy-v1";
const MAX_SOURCE: usize = 64 * 1024 * 1024;
const MAX_PAYLOAD: usize = 64 * 1024 * 1024;
const SLOTS: u8 = 4;
const HEADER_SIZE: usize = 8 + 32 + 32 + 8;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub(super) struct PreparedCache {
    dir: PathBuf,
    // Serialize only publications by this process; independent decodes stay parallel.
    writer: Mutex<()>,
}

impl PreparedCache {
    pub(super) fn from_environment() -> Option<Self> {
        Self::open(Path::new(&std::env::var_os(
            "XPLANET_PREPARED_MAP_CACHE_DIR",
        )?))
    }

    // Explicit existing dedicated directory; never silently create files in the
    // project or HOME. Avoid links and shared writable/readable Unix cache roots.
    fn open(dir: &Path) -> Option<Self> {
        if !dir.is_absolute() {
            return None;
        }
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return None;
            }
        }
        Some(Self {
            dir: dir.canonicalize().ok()?,
            writer: Mutex::new(()),
        })
    }

    pub(super) fn load(&self, path: &Path, fit: Option<LayerFit>) -> io::Result<LoadedMap> {
        let mut input = open_image(path)?;
        let Some(fit) = fit.filter(|fit| fit.area.is_none()) else {
            return load_map(input, path, fit);
        };
        let Some(payload_len) =
            RgbImage::rgb_byte_count(fit.size.0, fit.size.1).filter(|&n| n <= MAX_PAYLOAD)
        else {
            return load_map(input, path, Some(fit));
        };
        // A header is only a speed/eligibility hint, never independent source
        // validation. A miss always passes the actual bytes to the canonical
        // decoder, and only a successful exact reduction is retained.
        if !input.fill_buf().is_ok_and(|h| eligible(h, fit.size)) {
            return load_map(input, path, Some(fit));
        }
        let Some(size) = input
            .get_ref()
            .metadata()
            .ok()
            .filter(|m| m.is_file() && m.len() > 0 && m.len() <= MAX_SOURCE as u64)
            .map(|m| m.len() as usize)
        else {
            return load_map(input, path, Some(fit));
        };
        let mut source = Vec::new();
        if source.try_reserve_exact(size + 1).is_err() {
            return load_map(input, path, Some(fit));
        }
        if (&mut input)
            .take((size + 1) as u64)
            .read_to_end(&mut source)
            .is_err()
            || source.len() != size
        {
            input.rewind()?;
            return load_map(input, path, Some(fit));
        }
        // If the file changed while being read, eligibility must come from
        // the exact bytes that will be hashed and decoded, not the first peek.
        if !eligible(&source, fit.size) {
            return load_map(Cursor::new(source), path, Some(fit));
        }

        let key = key(&source, fit);
        if let Some(map) = self
            .slots(&key)
            .find_map(|slot| read_slot(&slot, &key, fit.size, payload_len))
        {
            return Ok(map);
        }

        let map = load_map(Cursor::new(source), path, Some(fit))?;
        // A PNG with e.g. transparency can pass the cheap IHDR check but
        // require non-exact resampling. Do not cache that path or its warning.
        if !map.resized && map.image.dimensions() == fit.size {
            self.write_slot(&key, &map);
        }
        Ok(map)
    }

    fn slots(&self, key: &[u8; 32]) -> impl Iterator<Item = PathBuf> + '_ {
        let start = key[0] % SLOTS;
        (0..SLOTS).map(move |offset| {
            self.dir
                .join(format!("xp-gray-v1-{}.bin", (start + offset) % SLOTS))
        })
    }

    // This empty, reserved lock file is never removed by a renderer. An OS
    // lock is released even if a process is killed, unlike a create-new
    // staging file. A busy/unavailable lock skips publication, not rendering.
    fn lock_writer(&self) -> Option<File> {
        let path = self.dir.join("xp-gray-v1.lock");
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.is_file() || meta.len() != 0 {
                return None;
            }
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path).ok()?;
        // Do not use a link or special file as the lock, even if the caller
        // accidentally put other files in the dedicated cache directory.
        let checked = xplanet_receipt_fs::open(&path).ok()?;
        if file.metadata().ok()?.len() != 0
            || xplanet_receipt_fs::identity(&file).ok()?
                != xplanet_receipt_fs::identity(&checked).ok()?
        {
            return None;
        }
        drop(checked);
        file.try_lock().ok()?;
        Some(file)
    }

    fn write_slot(&self, key: &[u8; 32], map: &LoadedMap) {
        let bytes = map.image.rgb_bytes();
        let mut gray = Vec::new();
        if gray.try_reserve_exact(bytes.len() / 3).is_err() {
            return;
        }
        for &[r, g, b] in bytes.as_chunks::<3>().0 {
            if r != g || r != b {
                return;
            }
            gray.push(r);
        }
        let Ok(_local) = self.writer.lock() else {
            return;
        };
        let Some(_writer) = self.lock_writer() else {
            return;
        };
        let (w, h) = map.image.dimensions();
        // Another process may have populated the key while we decoded.
        if self
            .slots(key)
            .any(|slot| read_slot(&slot, key, (w, h), bytes.len()).is_some())
        {
            return;
        }
        // A key may occupy any slot. Repair the same key first, then use an
        // empty slot, then evict the oldest written recognized entry. Do not
        // rewrite on a hit, or replace nonempty unrecognized data or links.
        let Some(slot) = self
            .slots(key)
            .filter_map(|slot| {
                let rank = replacement_rank(&slot, key)?;
                pending_recoverable(&slot.with_extension("pending")).then_some((rank, slot))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, slot)| slot)
        else {
            return;
        };
        let tmp = slot.with_extension("pending");
        // A cooperating writer cannot still own this staging name while we
        // hold the OS lock. Remove only empty or recognized partial entries.
        if tmp.symlink_metadata().is_ok() && fs::remove_file(&tmp).is_err() {
            return;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let Ok(mut file) = options.open(&tmp) else {
            return;
        };
        let result = (|| -> io::Result<()> {
            file.write_all(MAGIC)?;
            file.write_all(key)?;
            file.write_all(&Sha256::digest(&gray))?;
            file.write_all(&w.to_be_bytes())?;
            file.write_all(&h.to_be_bytes())?;
            file.write_all(&gray)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &slot)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

// Lower rank wins. A zero-length regular slot is an empty interrupted
// entry; an unrecognized nonempty file must remain untouched.
fn replacement_rank(path: &Path, key: &[u8; 32]) -> Option<(u8, SystemTime)> {
    let meta = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some((1, SystemTime::UNIX_EPOCH)),
        _ => return None,
    };
    if meta.len() == 0 {
        return Some((1, SystemTime::UNIX_EPOCH));
    }
    let mut file = xplanet_receipt_fs::open(path).ok()?;
    let mut magic = [0; 8];
    file.read_exact(&mut magic).ok()?;
    if &magic != MAGIC {
        return None;
    }
    let mut old_key = [0; 32];
    let same = file.read_exact(&mut old_key).is_ok() && &old_key == key;
    Some((
        if same { 0 } else { 2 },
        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    ))
}

fn pending_recoverable(path: &Path) -> bool {
    match path.symlink_metadata() {
        Err(e) => e.kind() == io::ErrorKind::NotFound,
        Ok(meta) if meta.is_file() => {
            let Ok(file) = xplanet_receipt_fs::open(path) else {
                return false;
            };
            let mut prefix = Vec::new();
            file.take(MAGIC.len() as u64)
                .read_to_end(&mut prefix)
                .is_ok()
                && MAGIC.starts_with(&prefix)
        }
        _ => false,
    }
}

fn eligible(header: &[u8], size: (u32, u32)) -> bool {
    if header.len() < 33
        || &header[..8] != PNG_SIGNATURE
        || &header[8..16] != b"\0\0\0\x0dIHDR"
        || header[24..29] != [8, 0, 0, 0, 0]
        || size.0 == 0
        || size.1 == 0
    {
        return false;
    }
    let w = u32::from_be_bytes(header[16..20].try_into().expect("IHDR width"));
    let h = u32::from_be_bytes(header[20..24].try_into().expect("IHDR height"));
    w > 0
        && h > 0
        && w <= 32768
        && h <= 32768
        && u64::from(w) * u64::from(h) <= 256 * 1024 * 1024
        && w % size.0 == 0
        && h % size.1 == 0
        && w / size.0 == h / size.1
        && w / size.0 >= 2
        && (w / size.0).is_power_of_two()
}

fn key(source: &[u8], fit: LayerFit) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(VERSION);
    hash.update(env!("CARGO_PKG_VERSION").as_bytes());
    hash.update([0]);
    hash.update(fit.size.0.to_be_bytes());
    hash.update(fit.size.1.to_be_bytes());
    hash.update([match fit.rounding {
        Rounding::Shipping => 0,
        Rounding::Diagnostic => 1,
    }]);
    hash.update(source);
    hash.finalize().into()
}

fn read_slot(path: &Path, key: &[u8; 32], size: (u32, u32), len: usize) -> Option<LoadedMap> {
    // No leaf symlink or special file. A malformed or pruned cache is a miss.
    let gray_len = len / 3;
    let mut file = xplanet_receipt_fs::open(path).ok()?;
    if file.metadata().ok()?.len() != (HEADER_SIZE + gray_len) as u64 {
        return None;
    }
    let mut header = [0; HEADER_SIZE];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != MAGIC
        || &header[8..40] != key
        || header[72..76] != size.0.to_be_bytes()
        || header[76..80] != size.1.to_be_bytes()
    {
        return None;
    }
    let mut gray = Vec::new();
    gray.try_reserve_exact(gray_len + 1).ok()?;
    file.take((gray_len + 1) as u64)
        .read_to_end(&mut gray)
        .ok()?;
    if gray.len() != gray_len || Sha256::digest(&gray).as_slice() != &header[40..72] {
        return None;
    }
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    for g in gray {
        pixels.extend_from_slice(&[g, g, g]);
    }
    Some(LoadedMap {
        image: RgbImage::from_rgb_bytes(size.0, size.1, pixels)?,
        resized: false,
    })
}
