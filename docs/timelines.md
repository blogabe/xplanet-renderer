# Replay and export a timed sequence

A timeline takes a UTC start, UTC end and positive interval in whole seconds.
It contains the start plus every interval tick at or before the end. It
includes the end only when it falls on that grid. The dates use
`YYYY-MM-DDTHH:MM:SSZ`; fractional or leap seconds and numeric timezone
offsets are rejected. A timeline allows up to 10,000 frames from years
1900 to 9999. It does not wait for the clock.

Inspect the sample times without rendering or writing anything:

```sh
xplanet2 --timeline 2026-12-04T00:00:00Z 2026-12-05T00:00:00Z 3600 --plan
```

Render those 25 times with the same camera and seed to an output directory
that does not already exist:

```sh
xplanet2 --timeline 2026-12-04T00:00:00Z 2026-12-05T00:00:00Z 3600 \
  --output-dir earth-replay -- -config earth.conf -searchdir . \
  -geometry 1280x720 -latitude 0 -longitude 0
```

To export a [declarative scene](scene-files.md), pass its TOML or JSON path
after the separator. The document's camera, assets, dimensions, transparency
and fixed seed are preserved:

```sh
xplanet2 --timeline 2026-12-04T00:00:00Z 2026-12-05T00:00:00Z 3600 \
  --output-dir scene-replay -- --scene scene.scene.toml
```

The timeline overrides any initial scene date. A clockless scene seeds its
star field from the first timeline tick and keeps that seed for every frame.
To match any of those frames in a standalone render, use its exact UTC time
and set `clock.seed` to the first tick's Unix seconds (low 32 bits). The
timeline does not run launcher jobs, hooks or live downloads. The compatibility scene parameters use the
same restrictions as the single-frame embedding API. Files are numbered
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
frozen textures, overlay files, font and renderer build to reproduce an
export. A historical date alone will not retrieve past cloud imagery or
marker feeds. This mode produces PNGs, not a video container. For scrubbing
or application UI, use `FrameTimeline::frame(index)` and render at the returned
time. The legacy file-mode `-wait`, `-timewarp` and `-num_times` behavior is unchanged.

For a single scrub preview, render the exact sample time and supply the
timeline start separately. This uses the same frame path as export, retains
transparency, and does not write any scene or frame file itself:

```sh
xplanet2 --scene config/replay.scene.toml --project-root . --stdin \
  --replay-frame 2026-12-04T06:00:00Z 2026-12-04T00:00:00Z --output - < draft.toml
```

For scenes in a project, append `--project-root ROOT` after `--scene FILE`
so authored assets resolve from the same location as in a single render.
Timeline PNGs honor the scene's transparency setting just like still PNGs.

On filesystems without exclusive rename or hard links, such as exFAT on
macOS, Xplanet encodes each PNG before copying it to a new, exclusively
created file. Readers can see that copy in progress. If copying fails,
the error names the potentially incomplete file; the timeline completion
index is not written. Existing files are never overwritten by an export.
