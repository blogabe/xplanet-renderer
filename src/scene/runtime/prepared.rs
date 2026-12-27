//! Optional, local, cross-process cache of exact legacy fitted grayscale PNGs.
//! Only ordinary one-shot display commands opt in. The original remains authoritative.
use super::{
    assets::{load_map, open_image, LayerFit, LoadedMap},
    RgbImage, Rounding,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, BufRead, Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
};

// Increment when the stored fitted pixel semantics or format changes.
// The v1 payload is pre-rotation, pre-bounds, pre-lighting grayscale samples (expanded to exact RGB on load)..
const MAGIC: &[u8; 8] = b"XPGR0001";
const VERSION: &[u8] = b"xplanet-exact-gray-legacy-v1";
const MAX_SOURCE: usize = 64 * 1024 * 1024;
const MAX_PAYLOAD: usize = 64 * 1024 * 1024;
const SLOTS: u8 = 4;
const HEADER_SIZE: usize = 8 + 32 + 32 + 8;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub(super) struct PreparedCache {
    dir: PathBuf,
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
        let slot = self.slot(&key);
        if let Some(map) = read_slot(&slot, &key, fit.size, payload_len) {
            return Ok(map);
        }

        let map = load_map(Cursor::new(source), path, Some(fit))?;
        // A PNG with e.g. transparency can pass the cheap IHDR check but
        // require non-exact resampling. Do not cache that path or its warning.
        if !map.resized && map.image.dimensions() == fit.size {
            self.write_slot(&slot, &key, &map);
        }
        Ok(map)
    }

    fn slot(&self, key: &[u8; 32]) -> PathBuf {
        self.dir.join(format!("xp-gray-v1-{}.bin", key[0] % SLOTS))
    }

    fn write_slot(&self, slot: &Path, key: &[u8; 32], map: &LoadedMap) {
        // Fixed slots and fixed exclusive staging names bound normal storage,
        // even across processes and interrupted writes. A stale staging file
        // disables writes to that slot until the cache is cleared; reads and
        // rendering continue. Never remove a staging file owned by a peer.
        // Never replace an unrelated file even if the caller mistakenly
        // points at a directory containing other data. A damaged magic
        // leaves this named slot unavailable until the caller clears it.
        if let Ok(meta) = slot.symlink_metadata() {
            if !meta.is_file() {
                return;
            }
            let Ok(mut old) = xplanet_receipt_fs::open(slot) else {
                return;
            };
            let mut magic = [0; 8];
            if old.read_exact(&mut magic).is_err() || &magic != MAGIC {
                return;
            }
        }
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
        let tmp = slot.with_extension("pending");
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
        let (w, h) = map.image.dimensions();
        let result = (|| -> io::Result<()> {
            file.write_all(MAGIC)?;
            file.write_all(key)?;
            file.write_all(&Sha256::digest(&gray))?;
            file.write_all(&w.to_be_bytes())?;
            file.write_all(&h.to_be_bytes())?;
            file.write_all(&gray)?;
            file.flush()?;
            drop(file);
            fs::rename(&tmp, slot)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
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
