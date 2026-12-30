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
cargo run --release --features jpeg-turbo-codec,tiff-codec \
  --example warm_maps -- check 3 -config /path/earth.conf \
  -searchdir /path/assets -geometry 5120x2160 -latitude 23 -longitude -11 -radius 92
```

The tests check exact Globe and Lambert output, real changes in the cold
controls after asset replacement, changing scene time, Jupiter rotation,
bounded retention, and failure/recovery. The example checks exact decoded
pixels per frame in `check` mode. Change `check` to `cold` or `warm` to
measure each mode in a separate process. Report the first frame separately
and compare medians of the rest. Do not time the first physics frame as a
cache hit. Check peak process RSS separately with the system time utility.
The example does not encode or deliver a PNG; those costs belong to the
separate frame-transport benchmark.


### Historical initial measurement (before the current 320 MiB limit)

A release build with all codec features was tested on Apple silicon with the
existing 5120×2160 Earth fixture (day, night, cloud, bump and specular maps).
The time is renderer-only with no image encoding or display. Two independent
runs of six frames per mode were ordered cold, warm, warm, cold. First-frame
medians have two samples; later medians have ten.

| Projection | Cold first | Warm first | Cold later | Warm later |
| --- | ---: | ---: | ---: | ---: |
| Globe | 1.546 s | 1.646 s | 1.528 s | 1.027 s |
| Lambert | 1.671 s | 1.802 s | 1.776 s | 1.295 s |

Under the older retention limit, the session retained around 175 MiB and
reused four maps per later frame.
The 16K specular map exceeded that older retention budget and still decoded
each time. These measurements do not describe the current 320 MiB default. Peak process RSS was about 636–638 MiB cold and 823–825 MiB warm.
These measurements are a case study, not a promise of speed or memory use for
every scene. The startup cost is not amortized by the one-shot command.

All eight full-size comparison frames matched the cold renderer exactly:
initial, repeated, monthly-map symlink replacement, and a different cloud
file atomically installed with unchanged byte length and modification time,
in both Globe and Lambert. Fresh cold renders confirmed that both asset
changes affected millions of pixels.
