# Known differences

The fidelity reference is the Apple-silicon Homebrew build of C/C++ Xplanet
1.6.2. This page lists where the renderer deliberately or measurably differs
from it. Everything else is meant to match; the
[parity guide](../reference/README.md) says what has been compared and holds
the receipts. The [README](../README.md) compares with the older 1.3.1.

## Pixels that differ on purpose

- **Blended twilight:** where the day and night maps have the same value in a
  channel, that value is kept. The original can round just below it and
  truncate one level lower.
- **Specular highlights:** white stays white when blended toward a white
  highlight instead of becoming 254. Three pinned scenes change by one level in
  at most five pixels each ([receipt](../reference/receipts/xp2-specular-white.json)).
- **Small off-axis bodies:** limb coverage is clamped to full, which avoids
  isolated black pixels on lit bodies in wide perspective views.
- **The Sun's own SPICE marker:** on an orthographic flat map the original
  can plot NAIF ID 10 relative to itself at 0° N, 0° E. That marker is omitted
  ([receipt](../reference/receipts/orthographic-self-spice-1.6.2.json)).
- **Linear map quality:** the optional [`maps.quality = "linear"`](map-quality.md)
  changes color samples. It is off by default.

## Small measured differences

These are recorded, not accepted as a general tolerance.

- A distant, magnified Moon with saturated scattering: 428 channels differ by
  one level, from the Sun glare blend
  ([receipt](../reference/receipts/runtime-rayleigh-1.6.2.json)).
- Seven apparent-camera scenes: three NORAD cases differ by one pixel in three
  channels, four NAIF cases by one level in one to six pixels
  ([receipt](../reference/receipts/audit-geometry-1.6.2.json)).
- Opaque icons with varied colors on companion named markers: 2 to 33 pixels
  differ by one level in one channel in six of eight cases
  ([receipt](../reference/receipts/companion-named-marker-compositing.json)).
- An extreme synthetic TLE propagated 35 days is skipped rather than drawn
  ([receipt](../reference/receipts/optional-overlay-recovery-1.6.2-and-2.2.4.json)).
- Font files and FreeType builds can change text. Builds without FreeType omit
  the automatic names of tiny bodies and refuse text rows and status labels.
- Platform math can differ between operating systems and processors. Most
  receipts were captured on Apple silicon only.

## Input that is handled differently

- **Configuration:** release builds read TOML. Convert an old `.conf` once with
  the [importer](scene-files.md#import-a-supported-legacy-scene) and move any
  `xp.def` settings by hand. The importer refuses what it cannot carry over,
  including locale-dependent timestamps and ambiguous repeated fields.
- **Desktop:** the renderer sets no wallpaper and opens no windows. The
  launcher and its presenters do.
- **Pluto and Charon** need a covering ephemeris outside about 1700–2100; the
  analytic model is not extrapolated.
- **SSEC cloud images** must be exactly 640×350. The original crops or resizes
  other sizes. The importer accepts only `true` or `false` for `cloud_ssec`.
- **Time zones:** Windows uses the zone data bundled in the renderer; macOS and
  Linux use the system's. An unresolvable host zone gives a warning and a UTC
  label; an invalid zone in a marker is an error. Marker `lang` is recognized,
  warned about and not applied.
- **Marker files:** missing required images, unsafe paths and invalid time
  zones fail even on hidden bodies. Missing or corrupt optional icons and
  missing overlay files warn, and the rest of the scene is drawn.
- **Satellite files:** unknown settings warn and malformed known settings fail.
  An explicit empty title hides the caption whatever its position; the original
  falls back to the catalog name when the title comes before the ID.
- **Named-body markers:** a different body combined with explicit coordinates
  is refused, and a marker on its own named body needs both coordinates. Neither
  is accepted in `system.defaults.layers.markers`, because the original leaves
  such coordinates uninitialized.
- **SPICE:** kernels and annotation files must be named; companion `.krn` lists
  are not discovered. Light-time annotations are refused on projections without
  an original witness.
- **Atmosphere scales** above zero are refused on Jupiter, Saturn and flat
  projections, where the original ignores them.
- **Orbital-plane globe views** refuse an explicit range. The original sizes
  the picture by one distance while aiming at another body.
- **Repeated frames and observer tracks** never depend on the previous frame.
  Each frame starts from its own time and selected track rows.

Codec and ephemeris support depends on the build; see
[`--capabilities`](capabilities.md).
