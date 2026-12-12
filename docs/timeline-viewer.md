# Offline timeline viewer

The browser example plays an existing [timed export](timelines.md).
It is not an in-browser renderer or a hosted service. Keep the files in
`examples/timeline-viewer` together, then open that directory's
`index.html` directly in a browser. No server, install, network, or account
is needed for the viewer.

Select the export's `index.tsv` and explicitly select its numbered PNGs in
the two pickers. Open the export, then use Previous, Next, Play, or the
scrubber. The displayed timestamps are UTC. Playback speed is a preview
rate, not the actual interval between the simulated frames.

Only the selected files are read. The viewer never walks folders or
follows a path named by the index. It does not upload, save, or modify
files. Missing frames show their original index position and UTC time.
Extra numbered files are reported and ignored. If an earlier render was
interrupted, the renderer intentionally did not publish a completion
index for it; this example does not guess a replacement.

The viewer checks the UTF-8 TSV header, ordered frame names, strictly
increasing fixed-interval UTC times, duplicate selections, and file
bounds. It accepts at most 10,000 frames, a 1 MiB index, and renderer
RGB/RGBA PNGs up to 112 MiB and 24 megapixels each. It checks the PNG
header, trailer, and dimensions before asking the browser to decode each
viewed frame; this is not a checksum audit of an export. Choose **Clear**
to release the selected files and displayed image.

## Exercise the example

On a development checkout, generate a small three-frame export:

```sh
cargo run --locked -- --timeline 2026-12-04T03:02:00Z 2026-12-04T09:02:00Z 10800 \
  --output-dir earth-browser-demo -- --scene examples/solid-earth.json
```

Open that export in the viewer. For the automated browser test on macOS or Linux, point
the development-only Python runner to a Chromium-family executable and
the same export. It starts an isolated temporary headless profile, not a
regular browser session, and exercises the actual viewer scripts and PNG
decoding:

```sh
python3 examples/timeline-viewer/test-headless.py \
  --chrome /path/to/chrome --export earth-browser-demo
```

The automated check uses headless Chromium. Safari and Firefox behavior
has not been verified.
