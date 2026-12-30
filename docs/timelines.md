# Replay and export a timed sequence

A timeline takes a UTC start, UTC end, and positive interval in whole seconds.
It contains the start plus every interval tick at or before the end. It
includes the end only when it falls on that grid. The dates use
`YYYY-MM-DDTHH:MM:SSZ`; fractional or leap seconds and numeric timezone
offsets are rejected. A timeline allows up to 10,000 frames from years
1900 to 9999. It does not wait for the clock.

Inspect the sample times without rendering or writing anything:

```sh
xplanet2 --timeline 2026-12-04T00:00:00Z 2026-12-05T00:00:00Z 3600 --plan
```

Render those 25 times to a new directory from a
[declarative scene](scene-files.md). The document's assets, dimensions, transparency and
fixed seed are preserved. The camera stays fixed unless the scene has keys:

```sh
xplanet2 --timeline 2026-12-04T00:00:00Z 2026-12-05T00:00:00Z 3600 \
  --output-dir scene-replay -- --scene scene.scene.toml
```

The timeline overrides any initial scene date. A clockless scene seeds its
star field from the first timeline tick and keeps that seed for every frame.
To match any of those frames in a standalone render, use its exact UTC time
and set `clock.seed` to the first tick's Unix seconds (low 32 bits). The
timeline does not run launcher jobs, hooks, or live downloads. Legacy flags
are available only in the development compatibility build, under the same
restrictions as its single-frame embedding API. Files are numbered
from `frame-00001.png`; `index.tsv` appears only after all frames are complete.
If something fails, complete PNGs already written are kept and no index is
published. Retry to a new directory.

Add `--warm` before the separator (`--output-dir scene-replay --warm -- --scene scene.scene.toml`)
to opt in to a bounded CPU session that reuses decoded surface maps across timeline frames.
It reloads an eligible map when its source bytes change, rather than
assuming unchanged file length or timestamps prove identical data. The
cache changes neither the decoded output pixels nor the timeline's time
sampling.

This changes the render clock, not the provenance of scene assets. Use
frozen textures, overlay files, font, and renderer build to reproduce an
export. A historical date alone will not retrieve past cloud imagery or
marker feeds. This mode produces PNGs, not a video container. For scrubbing
or application UI, use `FrameTimeline::frame(index)` and render at the returned
time. The legacy file-mode `-wait`, `-timewarp`, and `-num_times` behavior is unchanged.

For a single scrub preview, use renderer 2.2.4 or later. Render the exact
sample time and supply the timeline start separately. This uses the same frame path as export, retains
transparency, and writes only to standard output. Omit `--stdin` to preview
a saved scene:

```sh
xplanet2 --scene config/replay.scene.toml --project-root . --stdin \
  --replay-frame 2026-12-04T06:00:00Z 2026-12-04T00:00:00Z --output - < draft.toml
```

For scenes in a project, append `--project-root ROOT` after `--scene FILE`
so authored assets resolve from the same location as in a single render.
Timeline PNGs honor the scene's transparency setting just like still PNGs.

## Export an unsaved draft

To export an unsaved draft, append `--stdin` after the scene path and optional
project root. The scene path anchors the format and assets exactly as for
preview. This writes only the new export directory, not the scene file:

```sh
xplanet2 --timeline 2026-12-04T00:00:00Z 2026-12-04T12:00:00Z 3600 \
  --output-dir draft-frames --warm -- --scene config/replay.scene.toml \
  --project-root . --stdin < draft.toml
```

## Chapters and camera keys

Add optional cues to the scene itself. A chapter names a point a viewer can
jump to. It does not add a frame to the timeline or change any pixels.

```toml
[[replay.chapters]]
utc = "2026-12-04T06:00:00Z"
label = "Cross the date line"

[[replay.camera]]
utc = "2026-12-04T00:00:00Z"
latitude_deg = 10
longitude_deg = 170

[[replay.camera]]
utc = "2026-12-04T12:00:00Z"
latitude_deg = 20
longitude_deg = -170
```

Each list takes up to 1,000 entries in strictly increasing UTC order.
Quote the timestamps. Chapter labels must be nonblank, without control
characters and at most 128 UTF-8 bytes.

Keys move a body-fixed viewpoint. Latitude changes linearly and longitude
takes the shorter way around the globe, westward for an exact 180° tie.
In this example the halfway frame is at 15°N on the date line. Before the
first key and after the last, the camera holds the nearest key. Range,
roll, projection, and other settings stay as authored in `[camera]`.
Keys cannot be combined with an observer body or track, an opposite-body
or orbital-plane observer, a NAIF or NORAD observer or aim, angular
separation, or a local solar clock. Chapters alone can accompany these cameras.

A timeline export, an explicit-time preview, and a still with `clock.utc` all
use the keys. A clockless still or normal live wallpaper keeps the base
`[camera]` viewpoint rather than playing the replay path on the desktop.

On filesystems without exclusive rename or hard links, such as exFAT on
macOS, Xplanet encodes each PNG before copying it to a new, exclusively
created file. Readers can see that copy in progress. If copying fails,
the error names the potentially incomplete file; the timeline completion
index is not written. Existing files are never overwritten by an export.
