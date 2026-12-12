//! Bounded cache for an explicit, in-process rendering session.

use super::*;
use crate::image::resample::SampleSpace;
use std::{
    cell::RefCell,
    collections::VecDeque,
    io::{Cursor, Seek},
};

const DEFAULT_CACHE_BYTES: usize = 256 * 1024 * 1024;
const MAX_CACHED_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

type DecodeTarget = Option<(u32, u32)>;

/// Counters for the decoded surface maps used by a warm renderer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WarmRendererStats {
    /// Number of loads that reused decoded pixels.
    pub reused: u64,
    /// Number of decoder calls, including eligible misses, uncached inputs,
    /// and decoding failures.
    pub decoded: u64,
    /// Number of retained decoded maps.
    pub retained_maps: usize,
    /// Total retained encoded and decoded byte-buffer capacity, not process
    /// memory. Temporary decoding and per-frame rendering are separate.
    pub retained_bytes: usize,
}

/// Reuses immutable input textures across CPU frames. Lighting, overlays,
/// camera state, asset lookup, and all file handling follow the cold renderer.
/// This does not change the single-frame CLI or publish anything to the desktop.
pub struct WarmRenderer {
    cache: SurfaceCache,
}

impl Default for WarmRenderer {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_BYTES)
    }
}

impl WarmRenderer {
    /// Make a session with a bound on retained texture byte buffers and no
    /// more than 32 retained textures. A byte limit of zero disables reuse.
    /// This is not a limit on temporary allocations used to render a frame.
    pub fn new(max_retained_bytes: usize) -> Self {
        Self {
            cache: SurfaceCache {
                budget: max_retained_bytes,
                entries: VecDeque::new(),
                stats: WarmRendererStats::default(),
            },
        }
    }

    /// Render a request with the same pixels and diagnostics as its cold path.
    /// The same session may render requests with a different date, seed,
    /// camera, projection or configuration; only map decodes are shared.
    pub fn render(&mut self, request: &SceneRequest) -> io::Result<SceneFrame> {
        request.render_with_inputs(&MapInputs(Some(RefCell::new(&mut self.cache))))
    }

    pub(crate) fn render_once(&mut self, request: SceneRequest) -> io::Result<SceneFrame> {
        request.render_once_with_inputs(&MapInputs(Some(RefCell::new(&mut self.cache))))
    }

    /// Replay at an explicit instant while reusing the same decoded textures.
    pub fn render_at(&mut self, request: &SceneRequest, time: SceneTime) -> io::Result<SceneFrame> {
        request.render_at_with_inputs(time, &MapInputs(Some(RefCell::new(&mut self.cache))))
    }

    #[cfg(not(feature = "toml-runtime"))]
    pub(super) fn render_pipe(&mut self, opts: &mut Options) -> io::Result<Frame> {
        render_with_inputs(opts, &MapInputs(Some(RefCell::new(&mut self.cache))))
    }

    /// Cumulative counts and current retained memory for the session.
    pub fn stats(&self) -> WarmRendererStats {
        self.cache.stats
    }

    /// Discard retained maps without resetting lifetime counters.
    pub fn clear(&mut self) {
        self.cache.entries.clear();
        self.cache.stats.retained_maps = 0;
        self.cache.stats.retained_bytes = 0;
    }
}

// The legacy perspective compositor uses synchronous, shared companion
// callbacks. Borrow the session only for one decode, never during rendering
// or while calling those callbacks.
pub(super) struct MapInputs<'a>(Option<RefCell<&'a mut SurfaceCache>>);

impl MapInputs<'_> {
    pub(super) fn cold() -> Self {
        Self(None)
    }

    pub(super) fn read(&self, path: &Path, target: DecodeTarget) -> io::Result<RgbImage> {
        match &self.0 {
            None => read_surface(path, target),
            Some(cache) => cache.borrow_mut().read(path, target, None),
        }
    }
    pub(super) fn read_area(
        &self,
        path: &Path,
        target: (u32, u32),
        space: SampleSpace,
    ) -> io::Result<RgbImage> {
        match &self.0 {
            None => read_surface_area(path, target, space),
            Some(cache) => cache.borrow_mut().read(path, Some(target), Some(space)),
        }
    }
}

struct Entry {
    path: PathBuf,
    target: DecodeTarget,
    space: Option<SampleSpace>,
    encoded: Vec<u8>,
    decoded: RgbImage,
}

impl Entry {
    fn retained_bytes(&self) -> usize {
        self.encoded.capacity() + self.decoded.rgb_capacity()
    }
}

struct SurfaceCache {
    budget: usize,
    entries: VecDeque<Entry>,
    stats: WarmRendererStats,
}

impl SurfaceCache {
    fn read(
        &mut self,
        path: &Path,
        target: DecodeTarget,
        space: Option<SampleSpace>,
    ) -> io::Result<RgbImage> {
        let mut input = open_image(path)?;
        // Eligibility is based on the already-open file, not an earlier stat
        // of the pathname. File size is used only to bound temporary storage.
        let limit = self.budget.min(MAX_CACHED_INPUT_BYTES);
        let Some(size) = input
            .get_ref()
            .metadata()
            .ok()
            .filter(|m| m.is_file() && m.len() > 0 && m.len() <= limit as u64)
            .map(|m| m.len() as usize)
        else {
            self.stats.decoded = self.stats.decoded.saturating_add(1);
            return decode_map(input, path, target, space, MAX_TEXTURE_BYTES);
        };

        let mut encoded = Vec::new();
        if encoded.try_reserve_exact(size + 1).is_err() {
            self.stats.decoded = self.stats.decoded.saturating_add(1);
            return decode_map(input, path, target, space, MAX_TEXTURE_BYTES);
        }
        let read = (&mut input)
            .take((size + 1) as u64)
            .read_to_end(&mut encoded);
        if read.is_err() || encoded.len() > size {
            // Don't change behavior for an input that grew between stat and
            // read, or a codec that could decode despite a later read error.
            input.rewind()?;
            self.stats.decoded = self.stats.decoded.saturating_add(1);
            return decode_map(input, path, target, space, MAX_TEXTURE_BYTES);
        }
        let prior = self
            .entries
            .iter()
            .position(|e| e.path == path && e.target == target && e.space == space);
        if let Some(hit) = prior.filter(|&i| self.entries[i].encoded == encoded) {
            let entry = self.entries.remove(hit).unwrap();
            let pixels = entry.decoded.clone();
            self.entries.push_back(entry);
            self.stats.reused = self.stats.reused.saturating_add(1);
            return Ok(pixels);
        }

        // Decode the very same bytes used for comparison. Avoid relying on
        // mtime, inode or platform-specific rename behavior. The decode size
        // and the legacy/linear-color/linear-data policy also matter
        // because decoders can reduce the input with different filters.
        self.stats.decoded = self.stats.decoded.saturating_add(1);
        let pixels = decode_map(
            Cursor::new(encoded.as_slice()),
            path,
            target,
            space,
            MAX_TEXTURE_BYTES,
        )?;

        if let Some(index) = prior {
            let old = self.entries.remove(index).unwrap();
            self.stats.retained_bytes -= old.retained_bytes();
        }
        let candidate = Entry {
            path: path.to_owned(),
            target,
            space,
            encoded,
            decoded: pixels.clone(),
        };
        let bytes = candidate.retained_bytes();
        if bytes <= self.budget {
            while self.stats.retained_bytes > self.budget - bytes
                || self.entries.len() >= MAX_ENTRIES
            {
                let old = self.entries.pop_front().unwrap();
                self.stats.retained_bytes -= old.retained_bytes();
            }
            self.entries.push_back(candidate);
            self.stats.retained_bytes += bytes;
        }
        self.stats.retained_maps = self.entries.len();
        Ok(pixels)
    }
}
