# Development frame worker

The existing `--frame-pipe WIDTHxHEIGHT` still emits exactly one PNG with
no extra header. The opt-in `--frame-worker WIDTHxHEIGHT [scene options]`
keeps one CPU renderer and its bounded texture cache alive. The separate
`--frame-worker-rgbx` command uses the same protocol without PNG encoding.
Neither command starts a desktop or changes wallpaper.

## Version 1 binary stream

All integers in the stream are unsigned big-endian. The 16-byte handshake
is `XPW1`, one format byte (1 = RGB8 PNG; 2 = raw RGBX8), three zero
bytes, width (u32), and height (u32). The canvas is fixed for the session.
A consumer must reject unexpected versions, formats or dimensions before
presenting frames. Format 2 has four packed bytes per pixel, R, G, B, 255,
in top-to-bottom, left-to-right order; no padding and no transparency.

Send ASCII `F` on stdin per requested frame. The worker replies on stdout
with one u32 payload length and then exactly that many bytes. A zero
length is a withheld frame; keep the last good presentation. Do not
pipeline requests. EOF between requests shuts down the worker. An invalid
request, malformed/truncated response or process error is terminal for
that connection; cap reads at 64 MiB, use a deadline, and reject partial
frames. Raw canvases over 16,777,216 pixels fail before the handshake;
the existing 24-megapixel canvas limit also still applies. PNG is the
conservative choice because it reduces bytes written per refresh.

Consumers opt in explicitly. The renderer's `-version` report includes
`Authored frame worker: 1` when the authored form below is available. The
existing `Frame pipe: 1` line and one-shot protocol remain compatible.

## Authored scenes

```sh
xplanet --frame-pipe 1920x1080 --scene example.scene.toml
xplanet --frame-pipe scene --scene example.scene.toml --at 2026-12-05T00:00:00Z
xplanet --frame-worker 1920x1080 --scene example.scene.toml --live
xplanet --frame-worker-rgbx 1920x1080 --scene config/example.scene.toml --project-root .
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

These forms do not take legacy scene flags, invoke hooks, or select a
desktop output. PNG compression is lossless and the encoding may differ
from file output. A reactive policy uses the one-shot form
`--frame-pipe WIDTHxHEIGHT|scene --reactive POLICY [--at UTC]` so the event
decision and selected scene are reevaluated for each invocation.

One offline Apple-silicon benchmark of a five-map, 5120×2160 scene
compared the full authored frame pipe (render, PNG encode and transfer).
The median of later samples was 3.277 s with the previous encoder,
1.851 s with the fast one-shot pipe, and 1.627 s using a warm session.
All 12 decoded responses matched pixel for pixel. These small-sample
numbers describe one frozen scene, not startup time or a guarantee for
other scenes, formats or platforms.
