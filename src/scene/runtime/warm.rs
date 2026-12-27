//! Bounded cache for an explicit, in-process rendering session.

use super::*;
use super::assets::{load_map, LayerFit, LoadedMap};
use std::{
    cell::RefCell,
    collections::VecDeque,
    io::{Cursor, Seek},
};

const DEFAULT_CACHE_BYTES: usize = 320 * 1024 * 1024;
const MAX_CACHED_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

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
                frame: 0,
                stats: WarmRendererStats::default(),
            },
        }
    }

    fn inputs(&mut self) -> MapInputs<'_> {
        self.cache.frame += 1;
        MapInputs(Some(RefCell::new(&mut self.cache)), None)
    }

    /// Render a request with the same pixels and diagnostics as its cold path.
    /// The same session may render requests with a different date, seed,
    /// camera, projection or configuration; only map decodes are shared.
    pub fn render(&mut self, request: &SceneRequest) -> io::Result<SceneFrame> {
        request.render_with_inputs(&self.inputs())
    }

    pub(crate) fn render_once(&mut self, request: SceneRequest) -> io::Result<SceneFrame> {
        request.render_once_with_inputs(&self.inputs())
    }

    /// Replay at an explicit instant while reusing the same decoded textures.
    pub fn render_at(&mut self, request: &SceneRequest, time: SceneTime) -> io::Result<SceneFrame> {
        request.render_at_with_inputs(time, &self.inputs())
    }

    #[cfg(not(feature = "toml-runtime"))]
    pub(super) fn render_pipe(&mut self, opts: &mut Options) -> io::Result<Frame> {
        render_with_inputs(opts, &self.inputs())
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
pub(super) struct MapInputs<'a>(
    Option<RefCell<&'a mut SurfaceCache>>,
    Option<super::prepared::PreparedCache>,
);

impl MapInputs<'_> {
    pub(super) fn cold() -> Self {
        Self(None, None)
    }

    pub(super) fn display() -> Self {
        Self(None, super::prepared::PreparedCache::from_environment())
    }

    pub(super) fn read(&self, path: &Path, fit: Option<LayerFit>) -> io::Result<LoadedMap> {
        self.read_all(&[(path, fit)])
            .pop()
            .expect("one result per request")
    }

    /// Decode several maps side by side, returning them in request order.
    pub(super) fn read_all(&self, requests: &[MapRequest<'_>]) -> Vec<io::Result<LoadedMap>> {
        let Some(cache) = &self.0 else {
            let prepared = &self.1;
            return crate::parallel::map(requests, |&(path, fit)| match prepared {
                Some(prepared) => prepared.load(path, fit),
                None => load_map(open_image(path)?, path, fit),
            });
        };
        // A layer used twice in one frame is one decode and one reuse.
        let mut distinct: Vec<MapRequest<'_>> = Vec::new();
        for request in requests {
            if !distinct.contains(request) {
                distinct.push(*request);
            }
        }
        let loaded = {
            let cache = cache.borrow();
            let cache: &SurfaceCache = &cache;
            crate::parallel::map(&distinct, |&(path, fit)| cache.load(path, fit))
        };
        let mut cache = cache.borrow_mut();
        let mut loaded: Vec<_> = loaded.into_iter().map(Some).collect();
        let mut shared: Vec<Option<LoadedMap>> = vec![None; distinct.len()];
        requests
            .iter()
            .map(|request| {
                let index = distinct
                    .iter()
                    .position(|other| other == request)
                    .expect("every request is listed");
                if let Some(first) = loaded[index].take() {
                    let map = cache.record(*request, first)?;
                    shared[index] = Some(map.clone());
                    return Ok(map);
                }
                if let Some(map) = &shared[index] {
                    cache.stats.reused = cache.stats.reused.saturating_add(1);
                    return Ok(map.clone());
                }
                // The first use failed; report the same failure again.
                let again = cache.load(request.0, request.1);
                cache.record(*request, again)
            })
            .collect()
    }
}

/// A map path and, for a layer, how it must fit the day map.
pub(super) type MapRequest<'a> = (&'a Path, Option<LayerFit>);

enum Loaded {
    /// The retained entry holds exactly these encoded bytes.
    Hit(LoadedMap),
    /// Newly decoded, with its source bytes when they may be retained.
    Decoded(io::Result<LoadedMap>, Option<Vec<u8>>),
}

struct Entry {
    path: PathBuf,
    fit: Option<LayerFit>,
    encoded: Vec<u8>,
    decoded: LoadedMap,
    last_used: u64,
}

impl Entry {
    fn retained_bytes(&self) -> usize {
        self.encoded.capacity() + self.decoded.image.rgb_capacity()
    }
}

struct SurfaceCache {
    budget: usize,
    entries: VecDeque<Entry>,
    stats: WarmRendererStats,
    frame: u64,
}

impl SurfaceCache {
    /// Read and compare or decode one map without changing the cache, so that
    /// the maps of a frame can be loaded concurrently.
    fn load(&self, path: &Path, fit: Option<LayerFit>) -> io::Result<Loaded> {
        let mut input = open_image(path)?;
        let uncached = |input| Ok(Loaded::Decoded(load_map(input, path, fit), None));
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
            return uncached(input);
        };

        let mut encoded = Vec::new();
        if encoded.try_reserve_exact(size + 1).is_err() {
            return uncached(input);
        }
        let read = (&mut input)
            .take((size + 1) as u64)
            .read_to_end(&mut encoded);
        if read.is_err() || encoded.len() > size {
            // Don't change behavior for an input that grew between stat and
            // read, or a codec that could decode despite a later read error.
            input.rewind()?;
            return uncached(input);
        }
        if let Some(entry) = self
            .entries
            .iter()
            .find(|e| e.path == path && e.fit == fit)
            .filter(|e| e.encoded == encoded)
        {
            return Ok(Loaded::Hit(entry.decoded.clone()));
        }
        // Decode the very same bytes used for comparison. Avoid relying on
        // mtime, inode or platform-specific rename behavior. The decode size
        // and the legacy/linear-color/linear-data policy also matter
        // because decoders can reduce the input with different filters.
        let map = load_map(Cursor::new(encoded.as_slice()), path, fit);
        Ok(Loaded::Decoded(map, Some(encoded)))
    }

    /// Account for one loaded map and retain it if it fits.
    fn record(
        &mut self,
        (path, fit): MapRequest<'_>,
        loaded: io::Result<Loaded>,
    ) -> io::Result<LoadedMap> {
        let prior = self
            .entries
            .iter()
            .position(|e| e.path == path && e.fit == fit);
        let (map, encoded) = match loaded? {
            Loaded::Hit(map) => {
                if let Some(mut entry) = prior.and_then(|i| self.entries.remove(i)) {
                    entry.last_used = self.frame;
                    self.entries.push_back(entry);
                }
                self.stats.reused = self.stats.reused.saturating_add(1);
                return Ok(map);
            }
            Loaded::Decoded(map, encoded) => (map, encoded),
        };
        self.stats.decoded = self.stats.decoded.saturating_add(1);
        let map = map?;
        let Some(encoded) = encoded else {
            return Ok(map);
        };
        if let Some(old) = prior.and_then(|i| self.entries.remove(i)) {
            self.stats.retained_bytes -= old.retained_bytes();
        }
        let candidate = Entry {
            path: path.to_owned(),
            fit,
            encoded,
            decoded: map.clone(),
            last_used: self.frame,
        };
        let bytes = candidate.retained_bytes();
        if bytes <= self.budget {
            // Frames usually repeat the same maps in the same order. Evicting
            // one that the previous frame used would then miss on every map,
            // so a set that does not fit keeps the part that does.
            let mut spare = self.budget - self.stats.retained_bytes;
            let mut evict = 0;
            let mut room = self.entries.len() < MAX_ENTRIES;
            while (spare < bytes || !room) && evict < self.entries.len() {
                if self.entries[evict].last_used + 1 >= self.frame {
                    break;
                }
                spare += self.entries[evict].retained_bytes();
                evict += 1;
                room = true;
            }
            if spare >= bytes && room {
                for old in self.entries.drain(..evict) {
                    self.stats.retained_bytes -= old.retained_bytes();
                }
                self.entries.push_back(candidate);
                self.stats.retained_bytes += bytes;
            }
        }
        self.stats.retained_maps = self.entries.len();
        Ok(map)
    }
}
