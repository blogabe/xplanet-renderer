# Warm CPU rendering

The renderer library can reuse decoded surface maps across requests without
changing legacy output. It does not keep ephemerides, lighting, or rendered
frames. The one-shot CLI is unchanged, and an existing desktop helper that
spawns a new renderer per refresh gets no benefit until it uses a long-lived
renderer session.

```rust
use xplanet_renderer::{SceneRequest, WarmRenderer};

let mut renderer = WarmRenderer::default();
let time = "20261204.120000".parse().unwrap();
let request = SceneRequest::from_legacy_args(&[], time, 123)?;
let frame = renderer.render(&request)?;
# Ok::<(), std::io::Error>(())
```

Use the same session for a new request when the date, camera, configuration,
or projection changes. Per-frame illumination, overlays, and asset resolution
still run normally. Body surface inputs include day, night, bump, specular,
and cloud maps; background images and marker icons are separate.

## What stays in memory

- The default limit is 320 MiB of retained encoded and decoded buffer capacity
  and 32 maps, whichever is reached first. This holds the five full-size maps
  of a detailed Earth scene. Least-recently-used maps are evicted, except those
  that the previous frame used: a set that does not fit keeps the part that does. Use `WarmRenderer::new(bytes)` to choose a budget; zero disables
  retention. This is not a cap on temporary rendering allocations or process RSS.
- Each map is reopened as resolved for the current frame. Reuse requires exact
  agreement with the stored encoded bytes, decode size, and reduction policy.
  Night, cloud, bump and specular maps are kept at the size of the day map.
  File metadata bounds the source read; it does not establish identity. A
  different month map or a cloud file replaced with equal size and timestamp
  cannot return stale pixels. Area-filtered maps with linear color or raw
  intensity have separate entries.
- A miss is decoded from the same bytes used for comparison. More than 64 MiB
  of encoded data, nonregular inputs, and maps whose decoded buffers do not fit
  are not retained. Invalid replacements report the normal decode error.
- Decoded pixels are shared and copied only if one frame needs to mutate them.
  The per-frame target dimensions, longitude rotation, map bounds, and
  lighting follow the selected rendering profile; reuse does not change
  its pixels.

## Verify or measure

```sh
cargo test --test warm_renderer
```

The tests check exact Globe and Lambert output, real changes in the cold
controls after asset replacement, changing scene time, Jupiter rotation,
bounded retention, and failure/recovery. Timings are in
[performance](performance.md).
