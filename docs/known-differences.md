# Known differences

Two older programs matter here. The [README](../README.md) compares features
with Hari Nair's official Xplanet 1.3.1. Pixels are compared with one oracle,
the Apple-silicon Homebrew build of C/C++ Xplanet 1.6.2.

This page is the register of known differences from that oracle. It is not a
claim that everything else is identical: only the scenes in the
[receipts](../reference/README.md) have been compared, most of them on Apple
silicon only.

## Pixels that differ on purpose

The first three were already in 2.2.4 and have not changed since:

- **Blended twilight:** where the day and night maps have the same value in a
  channel, that value is kept. The original can round just below it and
  truncate one level lower.
- **Specular highlights:** white stays white when blended toward a white
  highlight instead of becoming 254. Three pinned scenes change by one level in
  at most five pixels each ([receipt](../reference/receipts/xp2-specular-white.json)).
- **Small off-axis bodies:** limb coverage is clamped to full, which avoids
  isolated black pixels on lit bodies in wide perspective views.

The other two belong to settings that 2.2.4 scenes did not have:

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
- Seven camera scenes: three NORAD cases differ by one level in one pixel (three
  channels), four NAIF cases (three apparent, one geometric) by one level in one
  to six pixels
  ([receipt](../reference/receipts/audit-geometry-1.6.2.json)).
- Opaque icons with varied colors on companion named markers: 2 to 33 pixels
  differ by one level in one channel in six of eight cases
  ([receipt](../reference/receipts/companion-named-marker-compositing.json)).
- Overlays on distant companions, unresolved: seen from Neptune, marker and arc
  layers can differ by at most one level. Six of eight diagnostic cases differ,
  in 54 to 359 pixels: four companion or inherited overlays, one primary marker
  and one mixed case without Sun glare. The plain control and primary arcs are
  exact ([receipt](../reference/receipts/body-layers-distant-diagnostic.json)).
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
- **Marker files:** missing required images and invalid time zones fail even on
  hidden bodies. Missing or corrupt optional icons and missing overlay files
  warn, and the rest of the scene is drawn, as in 2.2.4.
- **Links to other folders:** ordinary live scenes behave as in 2.2.4. Maps and
  ground marker and arc files may be links that lead outside the project. So may
  a satellite file and its `.tle`. A missing `.tle` or a broken link to one
  warns and the rest is drawn; validation failed there in 2.2.4 and now warns.
  Explicit body maps, body layers, annotation fonts and marker icons must stay
  inside it. The [scene guide](scene-files.md) has the full rules.
- **Reviewed scenes:** schema-4 reviews (`--toml-handoff-v2`) cover the native
  files the scene selects, including selected optional files that are missing,
  so data that appears there later invalidates them. They do not cover other
  project files or orbit catalogs passed over for a higher-priority one. A
  selected link that leaves the project, is broken or is circular is refused. Schema-3 reviews
  (`--toml-handoff-v1`) cover only the scene, the renderer and SPICE kernels.
  See the [handoff contract](launcher-policy.md#reviewed-desktop-scene).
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
- **Random views:** a scene names its target, observer and projection. The
  importer refuses random ones; the stock `random_origin=true` and
  `random_target=true` defaults import without effect. Generated stars use
  `clock.seed`.
- **Repeated frames and observer tracks** in authored scenes never depend on the
  previous frame. Each frame starts from its own time and selected track rows.
  In the development build that reads old `.conf` files, repeated NAIF and
  NORAD camera frames with light time start from the previous origin, as in 1.6.2.

## Corrected since 2.2.4

These corrections bring the renderer back to 1.6.2, so they are not differences
from it. Three of them change scenes that 2.2.4 could already draw:

| Correction | Receipt |
| --- | --- |
| Markers and arc ends without a radius on Jupiter and Saturn follow the flattened surface | [flattened-overlays](../reference/receipts/flattened-overlays-1.6.2.json) |
| A mapped target drawn as a point uses its `system` body color | [primary-point-color](../reference/receipts/primary-point-color-1.6.2.json) |
| Bodies are selected for drawing by the original's projected-disk rule, which can hide a limb that is physically visible | [audit-geometry](../reference/receipts/audit-geometry-1.6.2.json) |

The others concern settings that no 2.2.4 scene had, or the development build
that reads old `.conf` files:

| Correction | Receipt |
| --- | --- |
| Marker limits on hemisphere maps use half the nominal radius | [audit-geometry](../reference/receipts/audit-geometry-1.6.2.json) |
| Legacy defaults: font size, satellite color, late `[default]` values and camera-origin status labels | [legacy-defaults](../reference/receipts/legacy-defaults-1.6.2.json) |
| Spacecraft (NAIF) cameras: observer setup and target delay with light time | [naif-spice-light-time](../reference/receipts/naif-spice-light-time-1.6.2.json) |
| Satellite (NORAD) cameras: light time | [norad-light-time](../reference/receipts/norad-light-time-1.6.2.json) |
| Path direction of a NORAD observer with light time | [camera-numeric-path](../reference/receipts/camera-numeric-path-1.6.2.json) |
| North direction at zero separation and with light time | [camera-separation-north](../reference/receipts/camera-separation-north-1.6.2.json) |
| Flat orbital-plane views keep the original map radius | [camera-orbital](../reference/receipts/camera-orbital-1.6.2.json) |
| Rayleigh scattering tables: 152,687 of 12,614,976 full-stock coefficients changed | [scattering-generation](../reference/receipts/scattering-generation-1.6.2.json) |

## Easy to mistake for differences

These follow 1.6.2:

- A camera at a body's center skips that body's markers and arcs
  ([tests](../tests/scene_audit_correctness.rs)).
- With light time, a companion's named marker on a track camera uses the Sun as
  reference when `observer_body` is omitted
  ([receipt](../reference/receipts/companion-named-marker-track-light-time-1.6.2.json)).
- Sky marker text without its own font uses the status label's font
  ([receipt](../reference/receipts/sky-status-font-1.6.2.json), with matching FreeType 2.15.0).
- The importer keeps a body's own `grid2` spacing as its minor grid density
  ([tests](../tests/legacy_import.rs)).

## Not yet qualified

- **Other platforms:** most receipts, including the scattering tables and legacy
  defaults, cover Apple silicon only. Identical twilight pixels across operating
  systems are not guaranteed.
- **Light time:** annotations in projections without an original witness,
  named markers on globe orbital-plane views, and named markers with along-path
  aim or stepped map times. These are refused, not approximated.
- **Seven larger apparent-camera cases** that need the DE421 ephemeris were not
  replayed. A DE440s matrix has 196 of 200 cases exact; the other
  four are the NAIF cases listed above
  ([receipt](../reference/receipts/audit-geometry-1.6.2.json)).
- **Timestamps that depend on the system language** have no parity claim
  ([receipt](../reference/receipts/marker-grammar-1.6.2.json)).
- **Desktops, packages and operating-system versions** are not qualified by a
  passing renderer test.

## Other recorded comparisons

These receipts name the scenes compared, their results and their limits:

- [authored-appearance-status](../reference/receipts/authored-appearance-status-1.6.2.json)
- [authored-naif-camera](../reference/receipts/authored-naif-camera-1.6.2.json)
- [authored-spice](../reference/receipts/authored-spice-1.6.2.json)
- [authored-star-exposure-no-label](../reference/receipts/authored-star-exposure-no-label-1.6.2.json)
- [camera-named-markers-extended](../reference/receipts/camera-named-markers-extended-1.6.2.json)
- [camera-named-markers-jpl-spk](../reference/receipts/camera-named-markers-jpl-spk-1.6.2.json)
- [camera-numeric](../reference/receipts/camera-numeric-1.6.2.json)
- [camera-orbital-named](../reference/receipts/camera-orbital-named-1.6.2.json)
- [camera-track](../reference/receipts/camera-track-1.6.2.json)
- [camera-track-hours](../reference/receipts/camera-track-hours-1.6.2.json)
- [family-appearance-ephemeris](../reference/receipts/family-appearance-ephemeris-1.6.2.json)
- [importer-ground-normalization](../reference/receipts/importer-ground-normalization-1.6.2.json)
- [importer-satellite-normalization](../reference/receipts/importer-satellite-normalization-1.6.2.json)
- [importer-spice-normalization](../reference/receipts/importer-spice-normalization-1.6.2.json)
- [marker-body-position](../reference/receipts/marker-body-position-1.6.2.json)
- [named-marker-light-time](../reference/receipts/named-marker-light-time-1.6.2.json)
- [norad-camera](../reference/receipts/norad-camera-1.6.2.json)
- [satellite-arc-grammar](../reference/receipts/satellite-arc-grammar-1.6.2.json)
- [spice-planet-dot](../reference/receipts/spice-planet-dot-1.6.2.json)

Codec and ephemeris support depends on the build; see
[`--capabilities`](capabilities.md).
