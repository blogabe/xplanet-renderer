# Renderer capabilities

Run `xplanet2 --capabilities` with no arguments. On success the renderer
prints one JSON object to standard output and exits zero. The report is
about the binary, not a launcher installation, a live scene, or a running
desktop job. It does not open a scene or load ephemeris kernels.

## Schema 1

| Field | Type | Meaning |
| --- | --- | --- |
| `schema_version` | Integer | Always `1` for this schema. |
| `version` | String | Renderer package version. |
| `profile` | String | `toml-runtime` for the authored runtime; `development-compatibility` for the development build. |
| `codecs` | Array of strings | Compiled map codecs, named as in the version banner: `PNG`, `GIF`, `PBM` (Netpbm), `JPEG`, and `TIFF`. This is not an output format list. |
| `freetype` | Boolean | FreeType text support is compiled in. |
| `cspice.compiled` | Boolean | CSPICE support is compiled in. |
| `cspice.version` | String or null | Toolkit version if available; null if not compiled in or the version probe failed. |
| `tle_catalog_ids` | Array of strings | Additional TLE catalogue ID formats accepted. Schema 1 reports `Alpha-5`; numeric IDs remain supported. |
| `frame_pipe` | Integer | Frame pipe protocol level. |
| `authored_frame_worker` | Integer | Authored frame worker protocol level. |
| `display_label_scale` | Integer | Display label scale protocol level. |
| `scene_resolver` | Integer (optional) | Version 1 accepts the read-only [scene resolver](scene-resolver.md). This is not a scene feature or a renderer installation claim. |
| `scattering_generation` | Integer (optional) | Version 1 accepts the [explicit offline Rayleigh generator and read-only preflight](scattering-generation.md); it does not imply runtime atmosphere scene support. |
| `scene_features` | Array of strings (optional) | Stable, additive IDs of newer authored-scene settings recognized by the binary. The actual machine report is authoritative; feature contracts are described below and in [scene files](scene-files.md#version-1-fields) and [map quality](map-quality.md). |

`records.satellites.diagnostics.v1` identifies shared located diagnostics
for authored satellite selector validation and rendering. It does not claim
the legacy `circle`, `arc_thickness`, or brace title forms are supported.
A binary with that ID but without `records.satellites.v2` warns when those
forms are ignored. `records.satellites.v2` adds these aliases and brace titles,
with order-independent authored title selection (an explicitly empty title
suppresses the caption). `records.arcs.v2` adds the ground/sky arc thickness
alias and allows the four coordinates and options to be interleaved while
retaining coordinate and repeated radius order. `records.markers.v2`
adds per-marker `radius`, `min_radius`, `max_radius`,
`min_radius_for_markers`, interleaved settings/coordinates, and a located
warning for recognized but not applied `lang`. Named body positions
require `records.markers.body_position.v1`: a full catalogue body name in
`position` selects its planetographic direction on the host body, with
geometric scene ephemerides. A distinct named body and explicit coordinates
are incompatible; a same-host name requires explicit coordinates.
`records.markers.body_position.light_time.v1` adds named positions with `camera.light_time` for fixed and named-body observers in rectangular, Lambert, orthographic and globe projections; that ID retains its original scope. The additional
`records.markers.body_position.light_time_extended.v1` gates named-position
rows with `camera.light_time = true` and other projections, opposite-body
observers, numeric observers/aims (including mixed providers), and
interpolated/latest observer tracks, and orbital-plane flat projections.
Along-path aim, globe orbital-plane origins and stepped map epochs remain
rejected. Either retarded capability uses the actual geometric
observer and selected ephemeris; ordinary provider capabilities still apply.
Feature ID meaning is immutable; extensions with changed semantics need a
new ID.

An absent `scene_features` list (including the published 2.2.4 renderer)
means none of the newer, individually negotiated settings is available.
Check membership by exact ID and ignore IDs you do not know. Do not compare
renderer version strings or assume a feature from the capability schema
version. IDs are ASCII, at most 128 bytes, and use lowercase letters, digits,
and underscores in dot-separated segments beginning with a letter; `*` is
reserved for a wildcard segment after the first. Ignore individual malformed
or unfamiliar IDs without losing recognized entries; duplicates are harmless.
An ID is never redefined: a changed contract gets a new ID. Do not invent a
version-string footer. The map controls need no optional compile feature,
but referenced formats still depend on compiled codecs. Future settings
requiring an optional compiled feature advertise it only when usable in
that build. Native validation is still required.

Consumers should check `schema_version` and ignore unrecognized keys in a
known schema. Older binaries can still be inspected with `--version`.
The version banner retains its existing feature lines for those callers.
Use scene validation separately to verify scene assets and required
capabilities. The inventory includes no local paths or runtime settings.

`dependencies.native.v1` means exact static-snapshot dependency inventory.
`handoff.native_dependencies.v2` separately negotiates schema-4 static
receipt review/verification through `--toml-handoff-v2`. Without that ID,
use the legacy v1 contract; do not infer support from the version string
or from the inventory capability. This is not persistent approval of
changing producer assets. See the
[handoff contract](launcher-policy.md#native-static-snapshot-dependencies-schema-1).

`camera.observer_opposite_body`, `camera.observer_orbital_plane`,
`camera.projection_latitude_deg`, and `camera.center_px` advertise the independent authored camera controls
with those exact key paths. They accept only the ranges and compatible
projection modes documented in [scene files](scene-files.md#version-1-fields).
Omit these fields for existing rendering and backwards compatibility.
`camera.path_relative_to` and `camera.aim_along_path` cover named-body velocity
reference and along-path aim. `camera.numeric_path.v1` expands that scope
when a path camera uses a numeric observer or reference. A scene using
`north = "path"` or along-path aim must specify exactly one reference:
`camera.path_relative_to`, `camera.path_relative_naif_id` (CSPICE builds only),
or `camera.path_relative_norad_id`. Numeric references require the respective
capability ID and explicit provider inputs. `camera.separation_body` and
`camera.separation_deg` are required together, including for
`north = "separation"`. Track/separation combinations are not implied.
`camera.numeric_projection.v1` gates direct NORAD observers on non-globe
projections and direct NAIF observers on projections other than globe and
rectangular. `camera.numeric_mixed.v1` (CSPICE builds only) gates exactly
one observer and one aim using the two different providers, with globe and
Earth anchor. For either capability, the applicable provider IDs must
also be present. Neither capability permits multiple observers/aims.
`camera.observer_track_mode` advertises explicit interpolated, step or latest
track sampling, and `camera.observer_track_clamp` independently advertises
endpoint clamping. Omission retains bounded interpolation; explicit
latest does not accept a clamp field.

`ephemeris.jpl_file` means the authored classic packed DE200/405/406 reader,
strict sampled coverage and static native dependency binding; it does not
claim native SPK support or qualification of newer DE binaries.

`system.body_appearance.v1` covers body-scoped maps and lighting, original copied
default fields, and the alternative nested target map syntax described in
[scene files](scene-files.md#body-scoped-appearance). It does not claim Rayleigh
scattering, body annotation layers, or unqualified optional image codecs.

`system.body_ground_layers.v1` adds per-body ground marker and arc files with
ordered shared defaults, strict record preflight, and native dependency receipt
roles. It does not claim per-body satellite layers, custom annotation styling, or named-body directions on companion ground layers.

Additional per-layer settings use distinct IDs so a consumer cannot infer
them from an earlier body-layer capability. `layers.arc_spacing_deg` adds
the global default interval for ground and sky arc rows lacking an explicit
spacing; `layers.arc_thickness` adds the global sky-only stroke default.
Body ground strokes retain their independent per-body style.
`layers.sky_markers` adds ordered global celestial and pixel/absolute
marker selectors; named directions require a physical host, and therefore
are invalid on sky-only records. `system.body_grid.v1` adds scoped and
inherited body grid controls. `system.body_satellites.v1` adds inherited
and Earth-scoped selector lists, including physical Earth in companion
globe rendering; native static reviews bind the existing selector/catalog
and referenced row asset roles. `records.markers.companion_body_position.v1`
adds named directions resolved for actual companion host geometry, while
`records.markers.companion_body_position.light_time.v1` separately covers
the qualified ordinary fixed/named globe retarded case.
`records.markers.companion_body_position.track_light_time.v1` extends
that case to independently qualified interpolated/latest named-body
observer tracks, without indirect aim or stepped map epochs. A target-only
named-marker list does not require companion IDs. The renderer refuses
unqualified compound companion camera modes; see [scene files](scene-files.md).

`system.body_annotation_style.v1` adds per-body and inherited marker color,
font and size, arc color and thickness, and apparent-radius annotation/name
label controls. Explicit marker fonts and enabled body-name label controls
require FreeType and native validation/rendering of their selected fonts. This is separate
from the body ground layer capability and does not claim companion satellite
sources or inherited grids.


`system.body_rayleigh.v1` adds target and companion spherical-globe
atmospheres, copied defaults, explicit zero overrides, immutable table
preflight, and native dependency receipt entries. It is separate from
the offline generator capability; see [body atmospheres](scene-files.md#body-atmospheres-rayleigh-scattering).
The named [runtime oracle receipt](../reference/receipts/runtime-rayleigh-1.6.2.json)
records exact positive controls and a still-open distant saturated-companion
difference; it is not a blanket bit-exact claim.


The NORAD camera IDs require an explicit `camera.norad_catalog` and geometric
globe rendering; the same catalog snapshot drives native validation and
rendering. `camera.norad_light_time.v1` adds the bounded direct NORAD
retarded camera path. Authored fixed-clock requests are deterministic; the
legacy repeated frontend preserves the original preceding-origin behavior.
See the [NORAD camera scene settings](scene-files.md), the
[geometric receipt](../reference/receipts/norad-camera-1.6.2.json), and the
[light-time receipt](../reference/receipts/norad-light-time-1.6.2.json).


The individually negotiated appearance settings are `layers.sun_glare_ratio`,
`camera.grs_longitude_deg`, `layers.star_base_magnitude`, and
`layers.star_log_step`; their values retain the established renderer defaults
when omitted. `label.title`, `label.body`, `label.altitude`, and `label.utc`
are advertised only by FreeType-enabled builds; a consumer also checks
`freetype: true`. Without FreeType an authored status-label table is not
renderable and validation explicitly rejects it. A scene without that table
does not gain a text requirement.
