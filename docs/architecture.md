# Renderer source layout

The Rust renderer provides a library and one command-line executable.
Three local crates under `native/` supply math, file identity for review
receipts and optional CSPICE bindings. The Xplanet launcher, desktop
presenter, feed jobs, and Configurator are separate consumers. The CPU renderer's baseline is Xplanet 1.6.2.

## Follow a frame

1. `src/main.rs` is the process entry point. `src/scene/runtime/` contains
   the compatibility scene loader and the command adapter. Rendering and
   read-only validation use the same option parser and configuration
   tokens. Validation still applies its own diagnostics and asset checks.
2. The public `SceneRequest` parses a legacy scene and returns a decoded
   `SceneFrame` without using a subprocess or publishing files. The
   caller supplies a fallback date and random seed. This is the compatibility
   API. Authored TOML scenes use `SceneDocument`; both paths build inputs
   for the same renderer. `scene/` also handles body state
   and camera paths; `astro/` owns body catalogues, time, and ephemerides,
   and `geometry/` owns coordinate, view, and projection math.
3. `render/` has separate projected and perspective draw paths and
   shared render concerns such as illumination, terrain, and atmosphere.
   `overlay/` owns markers, arcs, labels, and satellite presentation.
   `image/` owns format adapters; the existing RGB/RGBA primitives
   remain where the drawing code uses them pending a separate extraction.
4. `output/` provides atomic file replacement. The CLI owns encoding
   policy, hooks, retries, and the frame pipe. The pipe remains a
   single-frame RGB PNG stream, without standalone publication side
   effects. Opt-in [frame workers](frame-worker.md) use a separate
   versioned PNG or RGBX protocol. The one-shot pipe favors faster
   lossless compression when there is room below the consumer's size limit. PNG files keep their usual encoding;
   decoded pixels, not the compressed stream bytes, are the contract.

## Render from Rust

With the default `png-codec` feature, an embedding application can use
the compatibility renderer without spawning the command:

```rust,no_run
use xplanet_renderer::{SceneRequest, clock::SceneTime};

let date: SceneTime = "20261204.030200".parse()?;
let args = ["-searchdir", "/path/to/assets", "-geometry", "640x360"]
    .map(String::from);
let request = SceneRequest::from_legacy_args(&args, date, 42)?;
let frame = request.render()?;
assert_eq!(frame.dimensions(), (640, 360));
# Ok::<(), Box<dyn std::error::Error>>(())
```

Use `SceneFrame::Rgb` or `SceneFrame::Rgba` to inspect the decoded
pixels. The request may be rendered again with the same date and seed;
input assets must remain unchanged to get the same frame. The API
rejects file-output and hook switches and skips configured trail-report
publication. It does not sandbox reads from a scene's asset paths.

## Model and compatibility boundaries

Earth and Saturn are scene targets, not parallel renderer trees.
Code is named for the operation or model: secular elements, E5,
GUST86, SGP4, projected drawing, or ring optics. A model's coefficients
stay beside its evaluator and retain their generator and source
provenance. TASS and the alternate Saturn satellite models share a
private dispatch module, not an exported renderer API per body.

`math/` owns the 1.6.2 rounding profile and shared operations where
the precise nesting is the same. Do not combine scalar and paired
trigonometric paths or reorder accumulation for appearance. Native
math and optional CSPICE bindings remain under `native/`. Existing
library import paths are re-exported for compatibility with probes and
examples, not promised as a stable external API.

See [Build and verify](../README.md#build-and-verify) before changing numerical, layer
order, path precedence, or publication behavior.

### Authored frame planning

The TOML front end compiles camera, lighting, assets, and output into typed
scene inputs once. Each frame plan supplies an explicit UTC instant, the
selected random seed and any interpolated observer position. A fixed clock
retains its authored seed; a clockless replay pins the sequence-start seed.
The plan carries no legacy command switches or mutable renderer state.

The adapter constructs a fresh drawing request for each frame. Still,
timeline and worker renders consume it directly. The public reusable request
API retains its original state and resamples observer tracks when given a
different time. Drawing still uses the compatibility compositor: projection
scratch state, effective observer coordinates, and RNG advancement remain
local to the drawing request, never to the compiled scene.
