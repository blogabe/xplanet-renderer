# Frame worker protocol

The existing `--frame-pipe WIDTHxHEIGHT` still emits exactly one PNG with
no extra header. The opt-in `--frame-worker WIDTHxHEIGHT [scene options]`
keeps one CPU renderer and its bounded texture cache alive. The separate
`--frame-worker-rgbx` command uses the same protocol without PNG encoding.
Neither command starts a desktop or changes wallpaper.

## Version 1 binary stream

All integers in the stream are unsigned big-endian. The 16-byte handshake
is `XPW1`, one format byte (1 = RGB8 PNG; 2 = raw RGBX8), three zero
bytes, width (u32), and height (u32). The canvas is fixed for the session.
A consumer must reject unexpected versions, formats, or dimensions before
presenting frames. Format 2 has four packed bytes per pixel, R, G, B, 255,
in top-to-bottom, left-to-right order; no padding and no transparency.

Send ASCII `F` on stdin per requested frame. The worker replies on stdout
with one u32 payload length and then exactly that many bytes. A zero
length is a withheld frame; keep the last good presentation. Do not
pipeline requests. EOF between requests shuts down the worker. An invalid
request, malformed/truncated response, or process error is terminal for
that connection; cap reads at 64 MiB, use a deadline, and reject partial
frames. Raw canvases over 16,777,216 pixels fail before the handshake. PNG
canvases are bounded by the renderer's normal surface limit, but a PNG
over 64 MiB is withheld. PNG is the conservative choice because it reduces
bytes written per refresh.

Consumers opt in explicitly. The renderer's `-version` report includes
`Authored frame worker: 1` when the authored form below is available. The
existing `Frame pipe: 1` line and one-shot protocol remain compatible.

## Authored scenes

```sh
xplanet2 --frame-pipe 1920x1080 --scene example.scene.toml
xplanet2 --frame-pipe scene --scene example.scene.toml --at 2026-12-05T00:00:00Z
xplanet2 --frame-worker 1920x1080 --scene example.scene.toml --live
xplanet2 --frame-worker-rgbx 1920x1080 --scene config/example.scene.toml --project-root .
```

The one-shot form accepts `scene` instead of a size to preserve the
authored dimensions. A worker needs a fixed explicit canvas for its
handshake. The scene's UTC clock is used unless the caller passes
`--live` for current UTC on each frame or `--at UTC` for a pinned instant.
`--project-root` resolves relative scene assets from the named project.
Changes to the scene file or its referenced maps are observed on the next
request; the worker checks the bytes of eligible maps before reusing
decoded textures. A missing scene or required map withholds the frame,
rather than showing yesterday's pixels as today's successful frame.

For a managed desktop, an authored one-shot frame accepts a trailing
`--display-label-scale MILLI` (125–8000, 1000 is identity) to map label
sizes and status margins to the fitted display's raster density. Look for
`Display label scale: 1` in the renderer's `-version` report. Marker
and body label text scales. Text-only `position=pixel` markers also
scale their row/column offsets so heads-up labels keep their spacing.
Projected anchors, `position=absolute` anchors, icons, symbols, and the
source scene do not move. An ordinary render, a warm worker,
and a one-shot render without this option retain authored pixel sizes.

These forms do not take legacy scene flags, invoke hooks, or select a
desktop output. PNG compression is lossless and the encoding may differ
from file output. A reactive policy uses the one-shot form
`--frame-pipe WIDTHxHEIGHT|scene --reactive POLICY [--at UTC]` so the event
decision and selected scene are reevaluated for each invocation.

See [renderer performance](performance.md#repeated-frames) for a
comparison of repeated one-shot renders with the warm worker.

## Optional exact prepared-map cache (one-shot display)

The authored `--frame-pipe ... --scene ...` command can optionally reuse
expensive legacy grayscale PNG reductions across separate renderer processes.
A caller may set `XPLANET_PREPARED_MAP_CACHE_DIR` to an existing absolute,
dedicated, trusted local directory (private permissions on Unix). For example:

```sh
mkdir -p -m 700 "$HOME/.cache/xplanet/prepared-maps"
XPLANET_PREPARED_MAP_CACHE_DIR="$HOME/.cache/xplanet/prepared-maps" \
  xplanet2 --frame-pipe scene --scene example.scene.toml > frame.png
```

The renderer never creates this directory or writes a cache by default.
This is an execution policy, not a portable scene setting, and is not used
by validation, exports, reactive policy frames, receipt/review commands,
library renders, or warm workers. A launcher can pass the environment
variable only to an ordinary display process. The 2.2.5 launcher enables
it for ordinary one-shot desktop frames by default; see the launcher
[management guide](https://github.com/blogabe/Xplanet/blob/main/docs/management.md)
for disabling or clearing its cache. Keep this disposable cache outside scene packs, project
directories and cloud synchronization. Only use a directory you control;
the checksum detects accidental damage, not a malicious local writer.

The cache accepts only eligible exact power-of-two legacy reductions of
noninterlaced 8-bit grayscale PNGs without transparency. The canonical
decoder prepares the map; no new resampling algorithm is used. The key
includes the original bytes, decoded day-map fit dimensions, rounding
profile, package version, and preparation-format version. It is independent of the display
canvas. Linear quality, other image layouts and nonqualifying fits keep the
ordinary decoder. Each hit rereads and hashes the original file and verifies
the cache dimensions, length and payload digest. A missing, changed or
invalid original never silently reuses an old texture. Source and ordinary
resize diagnostics are unchanged.

Four fixed slots retain at most 64 MiB of expanded RGB per entry, stored as
one grayscale byte per pixel (at most about 85.4 MiB total on disk, plus
at most the same size in fixed staging files). Each key can occupy any
slot; a miss prefers an empty slot, then evicts the oldest written
recognized entry, rather than evicting a colliding key. Hits do not rewrite
entries. Publications serialize with a persistent empty OS-locked file;
a busy, unavailable, or damaged cache never prevents a normal render.
A killed writer automatically releases its OS lock. On the next eligible
miss, empty slots and recognizable interrupted staging files can be reused
without waiting or manual cleanup. Publication synchronizes the staging
file before atomic rename. Nonempty unrecognized files and links are
left untouched; the directory is reserved for this cache. Do not remove
the lock file while renderers are running. Unset the
variable to disable; with renderers stopped, the dedicated directory can
be discarded and recreated. No original assets are changed.
