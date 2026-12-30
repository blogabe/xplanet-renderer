# Declarative scenes

Write new scenes as UTF-8 TOML, conventionally named `.scene.toml`.
JSON remains available for Configurator, scene packs, and other tools.
Both formats use schema version 1 and describe a reproducible view.
Neither downloads data or selects a shell command, output destination,
desktop presenter, or refresh interval.

```sh
xplanet2 --validate --scene example.scene.toml
xplanet2 --scene example.scene.toml --output frame.png
xplanet2 --scene example.scene.toml --output - > frame.png
```

Validation prints a JSON report (the existing diagnostic schema: `schema_version`,
`valid`, `diagnostics`) and returns nonzero for errors. It checks the same document
and camera options as rendering and inspects the referenced assets without writing
anything. It does not produce a trial frame or check the destination. For example, a
missing optional night map produces a warning, and the renderer can still render
the day map. The file form publishes one PNG atomically; `--output -` writes one
PNG to stdout. These forms do not mix with the old command-line options.
The release profile accepts TOML scenes at runtime. The authored
one-shot frame pipe still emits a single PNG. For live or fixed-time
snapshots and the warm worker, see
[frame transport](frame-worker.md). A TOML scene separates its camera and
lighting from its viewport and output. It can set twilight and night-side
lighting, follow local observer tracks, or use optional
[packed JPL DE ephemerides](#optional-packed-jpl-de-ephemeris) and
[SPICE ephemerides](#optional-spice-ephemeris).

An editor can check or preview an unsaved scene from a local project without
writing it first:

```sh
xplanet2 --validate --scene config/xplanet.toml --project-root . --stdin < draft.toml
xplanet2 --scene config/xplanet.toml --project-root . --stdin --output - < draft.toml
```

The chosen filename sets the format; its parent must already be inside the
project. The anchor can be an existing regular file or a new filename, but is
never opened for content or replaced. Assets resolve from the project root
like an ordinary launcher scene. Draft stills and replay previews render to
stdout. A [timeline export](timelines.md#export-an-unsaved-draft) can write
frames to a new output directory without saving or replacing the draft scene.

## Import a supported legacy scene

This is a one-time conversion. The v2 release build reads `.conf` only in the importer. It does not read or execute `xp.def`; move relevant launcher values to `launcher.toml` by hand.
Run the importer from the directory that holds the assets, using an
explicit source configuration, date, and geometry. A configuration in
a subdirectory such as `config/xp.conf` is fine.

```sh
# Preview: stdout is the proposed TOML; no file is created.
xplanet2 --import-legacy config/xp.conf -- \
  -target earth -projection orthographic -date 20261204.034200 \
  -geometry 1920x1080 -latitude 18 -longitude -70 -starfreq 0

# After reviewing, repeat with an unused destination in the same directory.
xplanet2 --import-legacy config/xp.conf --write earth-v2.scene.toml -- \
  -target earth -projection orthographic -date 20261204.034200 \
  -geometry 1920x1080 -latitude 18 -longitude -70 -starfreq 0
```

The importer uses the legacy renderer's config parser and asset lookup
within this directory, not shell evaluation. It never reads `xp.def`,
runs hooks, or touches the existing config or desktop. It converts a
primary target's surface maps or solid color, supported static camera
options, twilight, night shade, geographic grids, local marker and arc
files, and generated star density. An Earth scene can also reference
local satellite selectors with adjacent TLE or OMM companions. Explicit
SPICE annotation inputs can also be migrated using the [SPICE normalization
options](#one-time-explicit-spice-record-normalization). The
date fixes the random seed for the comparison. Multiple bodies can
carry separate names, colors, apparent size, and orbit strokes.
The status label can preserve an explicit placement, color, date format,
local font, title, named body, altitude display and UTC date formatting.
The importer also preserves explicit `-glare`, `-grs_longitude`,
`-base_magnitude`, `-log_magstep`, and local `-starmap`.
`-gmtlabel` is the legacy alias for `-utclabel`; both import to `label.utc`. A literal title, font or date format identical to a legacy switch is ambiguous in an import command and must be entered directly in the authored scene.
The importer preserves inherited and scoped grids, Earth companion satellite
selectors, global sky marker/arc lists, and the qualified named-camera
controls; explicit `-dynamic_origin` can migrate to latest track sampling.
Legacy mutable sequence `-origin_file` commands, satellite trail report
output, implicit SPICE or numeric provider path inputs, script hooks, and
other unmapped features refuse conversion rather than being silently dropped. The importer distinguishes
invalid values, missing values, and repeated options (fix them and retry)
from unsupported settings (recreate the relevant part in TOML, or keep
using Xplanet 1.6.2 for that scene). For unknown names, check their spelling
first. When possible, one refusal lists independent option and configuration
problems together. No new scene file is created if migration is refused.

In legacy configuration, a later `[default]` copies scalar properties
when the next body is encountered or at end of file; it retains each
body's name, day, night, and specular maps and appends the cumulative
default marker, arc, and satellite file lists in order. Legacy
`-fontsize` supplies the default marker and satellite caption size,
unless a more specific marker or row size is supplied. Satellite row
colors inherit the body's `marker_color` unless explicitly set.
These are compatibility rules, not new authored TOML keys. Importing legacy
`-fontsize` with marker or satellite selectors is refused; review typography
explicitly in the new scene.

Satellite aliases and equivalent option orders import without modifying
the selector. A legacy empty title before the satellite ID would fall back
to the catalog name; an authored empty title suppresses it. The importer
normalizes that ordering in a new destination-specific selector when
invoked with `--write`. Without `--write` it refuses to create any partial
assets. It never rewrites the original selector. See
[one-time satellite record normalization](#one-time-satellite-record-normalization).

A marker `lang` setting can alter a legacy timestamp caption when its
title contains format substitutions and a timezone is supplied. The
importer refuses that locale-dependent row with its location; normalize
it explicitly before import. Other recognized locale settings warn and
remain unapplied.

Assets are referenced, not copied; use local files under the scene
directory and keep them with the scene file. The importer renders both
versions in memory and compares every RGB pixel at the selected time
and canvas. It fails closed on a mismatch, not a promise about every
later timestamp or changed asset. Saving is atomic and never replaces
a file or symlink. Use a `.json` destination only when a tool needs JSON.

Legacy migration converts active Rayleigh settings that original 1.6.2
ignores on flat maps or flattened Jupiter/Saturn into explicit `scale=0`
with a diagnostic note. This covers both inherited and body-local values;
positive values in explicitly authored scenes still refuse unsupported modes.

## A textured Earth

Set `maps.day` to a map copied into `maps/` beside the scene file:

```toml
schema_version = 1

[target]
body = "earth"
magnify = 1.2

[camera]
projection = "globe"
latitude_deg = 20
longitude_deg = -105

[clock]
utc = "2026-12-04T03:02:00Z"
seed = 91

[maps]
day = "maps/earth.png"

[output]
width = 1920
height = 1080
background_rgb = [0, 0, 0]
```

For an asset-free example, use [`solid-earth.scene.toml`](../examples/solid-earth.scene.toml). The same example is available as [JSON](../examples/solid-earth.json) for tools.

## Version 1 fields

- **`target`** is a TOML table with a required `body` and optional
  `magnify`. It is optional overall: omitting a target defaults to Earth
  unless `camera.body` is provided. The same body or its magnification
  cannot be declared twice. JSON tools keep using `camera.body` and
  `system.bodies` for explicit settings.
- **`camera`** is optional. It defaults to Earth and the perspective globe.
  `body` and optional `observer_body` use full supported body names.
  `projection` is one of `globe`, `ancient`, `azimuthal`, `bonne`,
  `equal_area`, `gnomonic`, `hemisphere`, `icosagnomonic`, `lambert`,
  `mercator`, `mollweide`, `orthographic`, `peters`, `polyconic`,
  `rectangular` or `tsc`. Here `globe` really means perspective, not the
  legacy `-projection globe` abbreviation for gnomonic. Use either
  `observer_body`, `observer_opposite_body`, `observer_orbital_plane`, or
  `latitude_deg`/`longitude_deg` (latitude ±90, longitude ±360). `observer_opposite_body` reflects a named
  observer through the target's center, like legacy `-origin -sun`; it must
  differ from the target and cannot be combined with any other observer,
  indirect aim, geographic controls or observer track. With
  `camera.observer_orbital_plane = "above"` or `"below"`, the observer
  views the target's orbit from either side. Use a non-Sun target. The
  globe perspective fits the orbit by default; flat projections retain
  their ordinary map radius. The observer is exclusive with other observers,
  tracks, geographic/local-solar controls, path, angular separation and
  indirect aim. Globe orbital-plane views refuse an explicit
  `range_body_radii`, even on its own: the original renderer aims at the
  Sun or parent body but scales from the target distance. Leave the range
  unset for globe views; explicit field of view and radius remain available
  separately. Flat projection range/framing combinations remain valid.
  Omit the new field for existing behavior. The legacy importer accepts `-origin above` and `-origin below`. Instead of longitude,
  set `local_solar_time_hours`
  (0 inclusive, 24 exclusive) with an optional body-fixed latitude. This
  centers the view at that local solar angle using the renderer's Sun
  position at the requested UTC; it does not set a time zone or move the Sun.
  It is not defined for the Sun. Do not combine it with longitude or a named
  observer. Optional `north` selects the body (default), terrestrial
  equatorial, galactic, or orbital north reference, as `body`,
  `terrestrial`, `galactic`, or `orbit`. Optional `roll_deg` rotates the view. Optional
  `range_body_radii` must exceed 1. Use either `field_of_view_deg` (between
  0 and 180, exclusive) or `radius_percent` (greater than 0, up to 1000),
  not both. Not every projection uses all perspective controls. Optional
  `projection_latitude_deg` selects the projection-specific latitude for
  Mercator, Gnomonic or Bonne (strictly between -90 and 90 degrees; only
  Bonne accepts zero). `center_px = [60, 40]` sets the absolute pixel center
  from the top left, with integer coordinates in -32768..32768. Negative
  coordinates can place the center outside the image. Globe, orthographic,
  ancient, azimuthal, bonne, equal_area, gnomonic, hemisphere,
  icosagnomonic, mollweide, polyconic and tsc honor it; rectangular, Lambert,
  Mercator and Peters do not. Omit these keys for the existing defaults.
  The legacy importer accepts `-origin -BODY`, `-proj_param DEGREES` and
  `-center +X+Y` when the selected projection supports them, and checks
  their rendered result rather than silently dropping unsupported settings.
  These three new fields each require their exact `camera.*` capability ID.
  See [an asset-free opposite-view example](../examples/opposite-view.scene.toml).
  `north = "path"` makes north follow an explicit observer's velocity
  relative to `path_relative_to` (a distinct named body).
  Alternatively, `aim_along_path = true` points the camera along that relative
  velocity rather than at its physical target. Along-path aim requires a
  explicit observer, Earth/default anchor, globe projection, and a field of view
  rather than radius (default 45 degrees); it cannot also use path north.
  With either path mode, explicitly set the relative body: the importer writes
  `sun` for the legacy implicit reference. A renderer with
  `camera.numeric_path.v1` also supports NAIF or NORAD observers and
  typed path references `path_relative_naif_id` (CSPICE build) or
  `path_relative_norad_id`. Choose exactly one reference, distinct from
  the observer. Explicit referenced kernels or contained TLE/OMM catalogs
  use the existing `[spice].kernels` and `camera.norad_catalog` asset
  roles; numeric provider requirements apply even if only the reference
  uses it. Tracks, competing aim and separation are not supported in path
  modes. With light-time, NORAD path samples subtract the original
  Earth-center delay at the frame epoch from each neighboring civil-second
  orbit sample; geometric Earth orientation retains each sample epoch.
  For angular placement, provide both `separation_body` (distinct from the
  target) and `separation_deg` (signed degrees in -180..180).
  `north = "separation"` additionally aligns the camera's north with the
  plane between those bodies. Rectangular projection inherits the original
  longitude-only behavior and does not rotate when choosing separation north.
  Numeric cameras, along-path aim and tracks cannot use angular separation.
  Import accepts `-north path -path_relative_to BODY`, `-target path`,
  `-separation BODY:ANGLE` and `-north separation` within these limits.
  Numeric path selectors and implicit catalogs/kernel lists are not imported;
  declare the explicit typed fields and resources instead.
  See [a named path/separation example](../examples/path-north.scene.toml).
  Each new field requires its exact `camera.*` capability ID.
  Optional `camera.grs_longitude_deg` selects Jupiter's System II GRS longitude in
  degrees, -360 through 360. Explicit zero is meaningful; omission retains
  the existing Jupiter convention. It changes mapped Jupiter's geometry
  and texture longitude, not other bodies.
- **`clock`** can be omitted for a live TOML scene. Direct file rendering
  then uses the current time; frame streams use an explicit `--live` or
  `--at` when the document has no fixed clock. JSON scene exchange,
  scene packs, and reviewed snapshots still use a fixed timestamp.
  When set, `utc` is fixed whole-second UTC in
  `YYYY-MM-DDTHH:MM:SSZ` form, interpreted with the existing astronomical
  calendar. Optional `seed` is an unsigned 32-bit number for stars and other
  random choices. If omitted, the fixed timestamp determines the seed.
- **`maps`** is the target shorthand, required unless the target has a nested body map table. Specify one of `day` (an image) or `solid_rgb`
  (three integers from 0 through 255). A textured scene can also specify
  `night`, `bump`, `specular`, or `cloud` images. These use the existing
  sampling, lighting, and codec settings.
- Optional `maps.quality` is `"legacy"` (default) or `"linear"`. Linear-light sampling and area resampling deliberately change pixels; see [map quality profiles](map-quality.md).
  Released 2.2.4 rejects this new field even for `"legacy"`; omit it for
  backwards compatibility and opt in only when the renderer reports
  `maps.quality` in its [`--capabilities` scene_features](capabilities.md).
- Optional `maps.bounds_deg = [60, -90, -20, 45]` sets the regional
  texture extent in north, west, south, east order (degrees). North must
  exceed south, both in [-90, 90]; the signed east-minus-west longitude
  span must be nonzero and at most 360 degrees in magnitude. This does
  not automatically unwrap a dateline crossing. All surface maps share
  these bounds; `maps.bounds_fallback_rgb` supplies the color outside the
  patch (white by default). Regional bounds require a day map.
- Optional `maps.cloud_ssec = true` selects the original SSEC 640×350
  Mollweide preprocessing before cloud resizing. It repairs pink
  coastlines and stretches contrast. Both a day and a cloud map are
  required; the source cloud image must be exactly 640×350. Scene validation
  checks this source; rendering loads it when the target texture is used. This is a
  global conversion; combined with regional bounds it retains the legacy
  resize-to-day-map treatment, not geographic resampling of the cloud
  field onto that region. Default is false; ordinary equirectangular cloud
  images, including modern feeds originating at SSEC, should leave this
  option off. These three controls apply to the scene's primary body.
  Omit them when sharing scenes with released 2.2.4; check the three stable
  capability IDs `maps.bounds_deg`, `maps.bounds_fallback_rgb`, and
  `maps.cloud_ssec` before using them on another renderer.
  For migration, original 1.6.2 accepts `mapbounds={north,west,south,east}`
  (XP2's migration lexer also accepts `map_bounds`). In 1.6.2 a valid
  `[default]` block before the first body copies these properties to all
  bodies, despite the regional-map warning. Migration refuses inherited
  secondary bounds even when those bodies are offscreen; move the bounds
  to the primary body's section if that is what was intended. If inherited
  SSEC would affect a secondary cloud map, migration refuses it; an
  inherited flag without any relevant cloud map is omitted with a
  diagnostic. Original 1.6.2 accepts any value beginning with `t` or `T`
  for true; migration accepts only lowercase `true` or `false` and
  reports other spellings rather than guessing.
- Optional map tuning: `maps.cloud_threshold` (integer 0–255),
  `maps.cloud_gamma` (greater than 0, up to 100), `maps.bump_scale`
  (0–100), and `maps.bump_shade` (integer percent, 0–100).
  These retain the legacy values and do not alter defaults when omitted.
- **`label`** optionally draws the built-in status label using FreeType.
  Set `font` to a font inside the scene directory, `offset` to two signed
  pixel offsets (for example `"+10-45"`), and `color_rgb` to three 8-bit
  color channels. Optional `size` defaults to 12 and `date_format` uses
  the existing date formatting rules. Its font and size are also the defaults
  for text in marker files and satellite selectors
  (including NORAD captions). A row may override either with `font=` or
  `fontsize=`; its color, symbol, and icon are unchanged. Omit the table to hide
  the status label and keep the stock typography (FreeMono Bold at 12 pixels,
  unless the row overrides it). SPICE annotations retain their own styling rules.
  In 2.2.4 and later, authored marker rows can opt in with `fontrole=accent`.
  They use `label.size + label.accent_size_offset`; the signed offset defaults
  to 0, and the result must be from 1 through 256. Regular labels and numeric
  marker overrides are not affected. If a row has both `fontrole=accent`
  and numeric `fontsize=`, the number wins regardless of field order.
  Without a label table, accent rows use
  the same stock size as other markers. Optional `title` overrides the
  status title (an empty string uses the usual generated title; 510 UTF-8 bytes maximum,
  no control characters); `body` selects the named celestial body described,
  defaulting to the render target. `altitude = true` selects the legacy altitude
  display, and `utc = true` formats the date in UTC rather than local time.
  Both switches default to false. These require the existing FreeType status
  label and its font, position and color fields.
- **`lighting`** is optional and controls the target body only. `twilight_deg`
  is an integer from 0 through 90; zero disables the existing twilight blend.
  `night_shade_percent` is the existing night-side intensity setting (integer
  0 through 100). With
  a night map, intermediate values select the authored night texture; the
  endpoints do not use that texture. With no night map, the parameter scales
  the day texture on the night side. Omit these fields for existing defaults.
- `layers.arc_spacing_deg` selects the default positive arc interval (0.001–360 degrees, default 0.1); smaller values and nonfinite numbers are rejected. It applies to ground and sky arc records without their own spacing. `layers.arc_thickness` selects the global sky-arc stroke width (integer 1–128; default 1); per-body ground arcs retain their own annotation thickness, as in 1.6.2. Both fields are optional.
- `layers.sky_arcs` draws constellation segments behind the globe, separate from surface arcs. Each non-comment row is declination (degrees), right ascension (hours), declination (degrees), right ascension (hours). It accepts contained files, up to 16 and 512 KiB total. Native v2 certified scene packs can include contained sky-arc files; the legacy pack format does not accept them. A contained project link may select a regular sky-arc file; external and dangling links are invalid, while an absent ordinary optional file retains its warning and skipped layer.
- `layers.sky_markers` draws celestial icons and labels in a globe scene.
  Surface-position rows use declination in degrees and right ascension in
  hours; pixel/absolute positions are also supported. Named-body directions
  require a physical host, so they are not valid in sky records. At most 16
  files may be selected, with the same strict row and optional-file rules as
  ground markers. The new key requires capability `layers.sky_markers`.
  Sky text without its own font inherits the selected `[label]` font
  (including its stock fallback); explicit row fonts still use the ordinary
  portable project-relative rules. The
  [sky/status font receipt](../reference/receipts/sky-status-font-1.6.2.json)
  pins the original visible text and font inheritance with matching FreeType.
  Native v2 certified packs can bind the sky selector and its row assets;
  older pack formats need not accept this new dependency role.
- **`layers`** is optional. `markers`, `arcs`, and `satellites` are arrays
  of paths to local renderer files. A missing marker or ground-arc file
  warns and is skipped during rendering and validation. Existing scenes may
  also use the compatibility-only `optional_markers` array; a missing icon
  selected by this array warns rather than failing the scene. An empty or
  comment-only file draws nothing without a warning. Unreadable files,
  unsafe paths, and invalid records still fail.
  Marker, ground-arc, and sky-arc record syntax errors identify the actual
  file and one-based physical line, even when a row would be offscreen.
  The native validation JSON keeps the scene layer in `field`, and includes
  an additive `record_field` for the offending key or coordinate when known.
  Rendering reports the same location and rejects the frame. Marker settings
  may be interleaved with the two coordinate columns, which remain in their
  original order. `radius` is a nonnegative radial distance in equatorial
  body radii (omit for the actual surface, including flattened bodies);
  projected map and pixel anchors ignore the radial distance.
  `min_radius` and `max_radius` limit visibility using the projected body
  radius as a fraction of canvas height, including pixel anchors.
  Equality is visible. `min_radius_for_markers` aliases `min_radius`;
  duplicate settings/aliases and reversed limits are refused. The per-row
  values are finite and bounded to 0 through 1,000,000. `lang` is recognized
  but not applied; validation and rendering emit a located warning, including
  when a row is hidden. These forms require `records.markers.v2`; named
  body positions require `records.markers.body_position.v1`. Use a full
  catalogue name, such as `position=sun`, without coordinate columns to
  place a marker on the host at the planetographic direction of the named
  body's center. The marker is not drawn at that other body's world
  position. The host's surface radius and row radius/visibility rules
  still apply. The ephemeris is sampled at each rendered frame's time.
  A same-host name requires both coordinates; a different named body
  with explicit coordinates is refused to avoid ambiguous legacy
  order-dependent overwrite. Random, NAIF and pseudo-body position selectors are refused.
  `records.markers.body_position.light_time.v1` adds named-marker
  `camera.light_time=true` for a fixed or named-body observer in rectangular,
  Lambert, orthographic, and globe projections. The selected ephemeris samples
  both host and named body using their own retarded epochs from the frame's
  geometric observer. Renderers advertising
  `records.markers.body_position.light_time_extended.v1` also accept the
  remaining projections, opposite-body observers, direct NAIF or NORAD
  observers, indirect numeric aims (including mixed providers), and
  interpolated/latest observer tracks, plus orbital-plane flat projections.
  Along-path aim, globe orbital-plane origins, and stepped map epochs
  remain refused for this light-time refinement. Explicit marker
  images must be contained; a selected unreadable or damaged icon warns and
  leaves the rest of the frame intact. Missing images in `optional_markers`
  warn, while a missing required image remains an error. Text rows must resolve and
  load their font, and a timestamp label must format using a valid named
  timezone. These checks occur before visibility or minimum-body-radius
  filtering, using the same preparation path during validation and rendering.
  A build without FreeType rejects text rows. Missing optional overlay files
  still warn and skip; `image=none` remains a valid choice. Invalid UTF-8
  and length violations report the offending physical line. Ground and sky
  arcs accept `arc_thickness` as an alias for `thickness`. The four
  coordinates retain their order even when settings occur between them;
  repeated endpoint radii retain their order. Duplicate thickness settings
  (including both aliases) are refused. The existing
  optional ground- and sky-overlay absence warns without blocking the frame.
  `satellites` is for Earth only. For a globe with another target, use
  `system.bodies.earth.layers.satellites` for the physical Earth companion.
  `system.defaults.layers.satellites` prepends selectors to the Earth list
  regardless of the target (at most 16 files per scoped list and 32 in an
  inherited effective list); top-level and Earth-local nonempty lists are
  mutually exclusive when Earth is the target. Companion selectors are
  validated but not drawn in flat projections. These scoped selectors need
  `system.body_satellites.v1`; native v2 certification binds the same
  satellite selector, companion catalog and referenced assets, while the
  live renderer retains its ordinary link and optional-data rules.
  Earth satellite selectors use the native selector/companion convention: for selector
  `layers/iss`, put `layers/iss.tle` or `layers/iss.omm.csv` beside it.
  Satellite selectors in authored scenes use the same record parser during
  native validation and rendering. Invalid known field values, malformed
  rows, unsafe dependencies, and invalid UTF-8 fail the frame; validation
  identifies the selector file and line. Missing selectors or companions,
  interleaved catalog publication (unknown IDs), and decaying orbits warn and
  skip unavailable data while drawing healthy rows. Named colors need a palette.
  Native validation also runs the same ordered SGP4/SDP4 propagation
  samples as rendering, including the initial trail sample, each requested
  trail step, and the current position. Failure identifies the selector file,
  line, NORAD ID, and failed UTC sample; successful trail samples and healthy
  markers still render. The trail segment work limit is fatal. A camera's
  required orbit remains fatal if unavailable.
  Validation uses the fixed scene clock, or the sampled current clock for a
  clockless scene; it is not a forecast that future elements will propagate.
  Every later frame rechecks the samples. No arbitrary element age cutoff is
  imposed in place of actual propagation.
  Well-formed unknown settings warn and are ignored. `circle` and
  `altcirc` select the same elevation contour; either can be repeated.
  Negative angles use their magnitude, and angles above 90° are clamped.
  `arc_thickness` aliases `thickness`. Quoted and brace-form titles are
  equivalent, including a literal hash inside a title. The ID, title, and
  settings may occur in any order. An absent title uses the catalog name;
  an explicit empty title suppresses the caption regardless of order.
  Multiple titles or thickness settings are refused. `trail_output` is
  never applied in authored scenes (warning). Renderers lacking
  `records.satellites.v2` or `records.arcs.v2` do not promise these new forms.
  Selector limits are 4 MiB, 8,192 physical lines, and 511 bytes per row;
  selector and companion must be regular files inside the project.
  `stars` optionally points to a local star catalogue. Optional
  `star_frequency` is the generated-star density from 0 through 1;
  0 disables generated stars. Optional `star_base_magnitude` (default 10)
  and `star_log_step` (default 0.4) control catalogue star brightness in
  perspective scenes; only finite numbers are accepted. They do not change
  generated star density. Optional `sun_glare_ratio` (nonnegative finite;
  default 28, zero disables glare) controls the existing perspective Sun
  glare without changing its blending arithmetic. Optional `grid` sets a geographic grid
  with `major` density (0 through 90), `minor` density, and a three-byte
  RGB `color` array. The renderer reads local assets, not
  upstream feeds.
- **`palette`** is an optional local color-table path, relative to the scene.
  Use it for named colors in native marker and arc files; otherwise use RGB
  values in those records. See [Named overlay colors](#named-overlay-colors).
- **`system`** optionally sets unprojected multi-body styles.
  `defaults` and each entry in `bodies` (keyed by body name) can set
  `magnify`, `color_rgb`, `draw_orbit`, `orbit_window`
  (start, stop, step), and `orbit_color_rgb`. A body can also set
  `name`. The primary body's surface still comes from `maps`.
- **`output`** is required. Set positive integer `width` and `height`
  (up to 32768 per side and 33,177,600 pixels total, including 7680×4320 UHD). `transparent` is
  optional and defaults to false. Use at most one of `background_rgb`
  (three byte values) and `background_image` (an image path).

Unknown and duplicate fields are refused. The input is limited to 1 MiB.
Scene-level paths are relative to the scene file's directory, even when invoked
from elsewhere. Use forward slashes and omit absolute paths, empty components,
`.`, and `..`. If a scene explicitly uses `palette = "rgb.txt"` or
`label.font = "fonts/FreeMonoBold.ttf"` and that file is missing locally,
Xplanet can use the matching stock asset from its installed `share/xplanet`
directory. Marker text using the stock FreeMono Bold font has the same
fallback. Local files take precedence; other missing paths still fail.
### Body-scoped appearance

Use `system.body_appearance.v1` in the renderer's `--capabilities` report before
writing these new fields. The released top-level `maps` and `lighting` tables
still describe only the selected target. A target's nested maps or lighting table
is an alternative to its corresponding shorthand, not a second override layer.
The sole exception is scene-wide `maps.quality`: a top-level maps table
containing only `quality` may accompany a nested target maps table.

```toml
[system.defaults.maps]
cloud_threshold = 90

[system.defaults.lighting]
twilight_deg = 6
night_shade_percent = 30

[system.bodies.moon]
color_rgb = [204, 204, 153]
magnify = 24

[system.bodies.moon.maps]
day = "maps/moon.png"
night = "maps/moon-night.png"
bounds_deg = [80, -170, -70, 160]
bounds_fallback_rgb = [204, 204, 153]

[system.bodies.moon.lighting]
twilight_deg = 8
```

Body map selection distinguishes an explicit `day`, implicit `<body>.jpg` (project
root, then `images/`, then installed data), and `no_default_map = true` (no day
lookup; solid `color_rgb` or inherited body color). Do not combine explicit day
with `no_default_map = true`. Bounds may be inherited and may apply to a synthetic
solid surface; the bounds fallback is a different color from the body point.
The optional companion maps and thresholds use the same controls as the primary
surface. SSEC clouds are exactly 640×350; explicit SSEC requires a cloud map.
Body-scoped map path references are relative, contained regular files, without
symbolic links. Missing optional nonspecial layers warn; missing explicit day,
invalid file, or malformed SSEC fail native validation. The explicit body assets
and implicit selected maps are checked even when offscreen; reviewed snapshots
bind the selected file bytes and missing optional selections.

Defaults inherit only the original copied appearance fields: bump and cloud
maps, bounds and their fallback, bump/cloud controls, night shade, twilight, and Rayleigh atmosphere.
Day, night, specular and suppression of the default day image remain body-local.
An explicit false or zero replaces the inherited value. The importer carries
effective legacy values, including late `[default]` copies; companion
annotation and Earth satellite settings follow the separately qualified
body ground-layer contracts below. The importer names any settings that cannot
be represented rather than dropping them.

### Body ground layers

```toml
[system.defaults.layers]
markers = ["markers/shared"]
arcs = ["arcs/shared"]

[system.bodies.moon.layers]
markers = ["markers/moon"]
arcs = ["arcs/moon"]
```

Defaults prepend their ordered ground marker and arc files to each body's
local lists, including the target. Existing top-level `layers.markers`
and `layers.arcs` remain target shorthand; do not supply a nonempty
nested target list and its corresponding nonempty shorthand together.
Each nested list accepts up to 16 portable, project-relative files.
Missing ground files are skipped with the existing warning semantics,
while malformed records, broken links, non-regular files, and missing
referenced images or fonts are refused, including for unseen bodies.
A globe draws companion layers using the original default body-radius
threshold; flattened map projections draw target layers only. All
declared body files remain validated and inventoried regardless of
visibility or projection. The importer carries effective original list
order (factoring a genuinely common prefix only), including physical Earth
satellite selectors. Named-body marker positions on the target ground layer
retain the named-position capability. Globe companion ground layers resolve
named positions with the actual companion host geometry; flat scenes refuse
companion named positions with a located record error. The companion capability
is `records.markers.companion_body_position.v1`. Light-time companion named
positions require `records.markers.companion_body_position.light_time.v1`
and an ordinary fixed or named-body globe camera. Latest and interpolated
tracks with an ordinary named-body anchor (including the default Sun
when `observer_body` is omitted) are additionally qualified under
`records.markers.companion_body_position.track_light_time.v1`; numeric or
opposite observers, indirect aim, stepped/map epochs, and other combinations
are outside this qualification. Named-body positions cannot be used in
`system.defaults.layers.markers`.
A defaults selector applies to every body, including the body named in the
row. That same-host row requires two explicit coordinates, whereas a
different-host named position must omit them. Original 1.6.2 does not
initialize the same-host coordinates when they are omitted; the authored
renderer refuses that undefined case rather than inventing a position.
Use a target shorthand or a specific `system.bodies.<body>.layers.markers`
selector for named directions, and supply coordinates only for a same-host
name.
The [track companion receipt](../reference/receipts/companion-named-marker-track-light-time-1.6.2.json)
pins sixteen geometric/retarded bare and visible controls for latest and
interpolated named-body tracks (Mars and Sun anchors), plus eight exact
implicit-Sun comparisons.

The [companion named-marker witness](../reference/receipts/companion-named-markers-1.6.2.json)
pins positive primary, companion, combined, same-host and named observer
light-time controls using constant-color opaque icons. The [varied-channel icon diagnostic](../reference/receipts/companion-named-marker-compositing.json)
compares all eight current authored scenes against the prior development
renderer’s legacy CLI. They match exactly; six differ from the C++ original
by 2–33 pixels (one channel by one unit per affected pixel). This pre-existing
compositing sensitivity is not a new geometry difference.

The independent [body-layer receipt](../reference/receipts/body-layers-1.6.2.json)
pins visible primary and companion markers/arcs, inherited defaults,
and local extensions. Its separate matching FreeType 2.15.0 lane also
pins visible primary, companion, and inherited text captions. A separate [distant Neptune diagnostic](../reference/receipts/body-layers-distant-diagnostic.json)
documents preexisting legacy annotation-compositing differences: five
of seven controls differ by at most one channel unit (54–359 pixels);
a no-glare case also differs (127 pixels, 137 channels) and reproduces on
the prior body-appearance compatibility binary. This feature does not
change arithmetic or broaden the existing pixel exceptions.

### Body grid

```toml
[system.defaults.layers.grid]
enabled = true
major = 6
minor = 15
color = [230, 230, 230]

[system.bodies.moon.layers.grid]
enabled = false
```

Each field is optional and inherits the default, with original stock grid
settings of disabled, major 6, minor 15, and white. Major accepts 0–90,
minor is a nonnegative integer (the renderer retains its bounded density),
and color is RGB. `layers.grid` is the established target-only shorthand,
which still requires all three values and enables the target grid. Do not
combine it with a nested target grid override. Companion grids draw only in
globe projections; all values are checked even on hidden companions.

### Body annotation appearance

```toml
[system.defaults.annotation]
marker_color_rgb = [255, 0, 0]
marker_font_size = 12
arc_color_rgb = [255, 255, 255]
arc_thickness = 1
min_radius_for_markers_px = 40.0

[system.bodies.moon.annotation]
marker_font = "fonts/FreeMonoBold.ttf"
marker_color_rgb = [255, 180, 0]
marker_font_size = 16
arc_thickness = 3
min_radius_for_markers_px = 0.0
body_label_min_radius_px = 0.01
body_label_max_radius_px = 3.0
body_label_color_rgb = [255, 50, 0]
```

All nine properties inherit from `system.defaults.annotation` when omitted
from a body table. Explicit zero replaces a default. Marker and arc records
retain their explicit per-record colors, font, size, and width. A body marker
font is an exact project-relative, contained regular file (contained links allowed);
explicit font selection requires FreeType even when the owner is hidden.
An explicit marker size overrides the existing global `label.size` fallback.
The global `label.accent_size_offset` remains relative to the effective size
for accent rows; individual record sizes still win. Marker sizes are 1–256
pixels; arc thickness is 1–128 and also controls that body's orbit strokes.
Earth satellite layers inherit the applicable body marker color and arc
styling whether Earth is the target or a globe companion. Companion satellite
selection is separate from these style fields.

The perspective body-size threshold is 0–32768 apparent pixels, default 40:
ground annotations draw only when the apparent radius is strictly greater.
Flat projections do not apply this body threshold, as in 1.6.2. Body name
labels have independent inclusive minimum and maximum radii (0–100000,
defaults 0.01 and 3.0) and red default text color. Maximum zero, or a range
with minimum greater than maximum, suppresses the name label. Name labels
use the scene's existing global text font; explicit enabling or styling of
a nonempty effective name-label range requires a valid font and FreeType.
This does not change the separate top-level status label.

Strict validation and review receipts bind explicitly selected marker fonts
(and the applicable global name font) before hidden layers can be rendered.
The importer preserves the original ordered default copies and effective
scalar values; inherited grids use the independent body-grid fields
described above. Unsupported values remain named refusals.
The [independent style receipt](../reference/receipts/body-annotation-style-1.6.2.json)
pins 15 portable controls and 10 matching FreeType 2.15.0 controls.

### Body atmospheres (Rayleigh scattering)

Rayleigh scattering uses a project-relative recipe and its precomputed
lookup tables, not procedural generation during rendering. The same
lighting contract applies to the target, per-body companions, and copied
system defaults. For example:

```toml
[lighting.rayleigh]
recipe = "scattering/earth.recipe"
scale = 1.0
limb_scale = 1.0
emission_weight = 0.3

[system.bodies.moon.lighting.rayleigh]
recipe = "scattering/moon.recipe"
scale = 0.8
```

A positive effective `scale` activates scattering, requires a recipe,
and is supported on spherical globe bodies only. The original default
is `scale = 0` (disabled), `limb_scale = 1`, and
`emission_weight = 0`; supplying only a recipe does not activate it.
An explicit zero overrides an inherited positive scale and needs no
table files. When using an active system default, explicitly set the
flattened Jupiter and Saturn bodies to `scale = 0`. Other projections
and positive scales on flattened bodies are refused rather than silently
dropping the atmosphere.

Each distinct activated recipe is prepared before rendering, including
offscreen bodies. Binary (host-native size/byte order) or PNG phase
tables must match recipe dimensions and contain finite values. Disk
phases 0–91 and limb phases 0–180 are required; optional limb 181
preserves the original edge lookup. At most eight distinct active
recipes and 256 MiB each of encoded and decoded table data are allowed
per scene. Paths must resolve to regular project-contained files. Internal
links are bound into the immutable selection; shared recipes are captured and reused; the reviewed dependency
manifest binds every selected phase and the absence of the optional
phase. An existing compiled request uses its immutable captured data.
To generate tables explicitly into a fresh output directory, see
[scattering table generation](scattering-generation.md).

Existing live asset lookup follows filesystem symlinks for maps and
ordinary ground marker/arc sources, including when a cloud or monthly map
is replaced; this is not a sandbox. Explicit new body maps, body layers,
annotation fonts and marker icons must stay within the project. A strict
native static review records the logical path, canonical contained target
and bytes; it refuses escaping, unresolved or cyclic links, special files,
and any linked installed dependency. An implicit body map that is missing
(or whose old 2.2.4-compatible lookup falls back to body color) may still
render live, but an unresolved link cannot be approved in a static review.
Active Rayleigh recipes and their phase tables may use contained project
links; phase names resolve relative to the authored recipe location, not
the resolved target recipe. Preparation captures the logical and canonical
selection and immutable content. External, dangling and cyclic links refuse
validation, and optional phase 181 may be absent but not a broken link.
New ephemeris/sky-arc/spacecraft input types retain their separately documented
link contracts. Paths *inside* legacy
annotation and satellite records retain their old lookup rules. For a portable
set of those assets, place them together in the scene bundle and use its root
as the asset search root. The legacy resolver still tries the launch
directory first for those nested references, so avoid same-named files there.

## A local-solar-time Moon display

[`../examples/local-solar-view.json`](../examples/local-solar-view.json)
renders a solid-color Moon with terrestrial north and the view centered
at a local solar time of 15.5 hours. It needs no map assets. The example
centers the globe on a location; it is not a view from the surface.

## Track-based camera

For a globe scene, set `camera.observer_track` to a project-relative
file of ascending, complete positions. Each row is
`YYYYMMDD.HHMMSS range latitude longitude [local_solar_hour]`, where UTC
time is followed by the distance in equatorial radii and coordinates in
degrees. `observer_body` is the reference body for the track; it defaults
to the Sun if omitted. The track supplies the range and coordinates, so
don't also set fixed range, latitude, longitude, or local solar time.
The camera interpolates within the track and refuses an uncovered time by
default. Set `observer_track_mode = "interpolated"` explicitly only when a
renderer advertises that feature. Two optional modes are `step` (select the
last row at or before the requested frame time, use that row's observer epoch
while preserving the requested map epoch) and `latest` (last complete row in
the snapshot's file order, independent of its date, using the requested frame
time for both epochs). This avoids the legacy stepped sequence's dependence
on the preceding frame. `observer_track_clamp = true` explicitly permits
endpoint sampling before/after coverage for both interpolated and step
modes; it does not apply to latest. Only complete valid rows are accepted:
interpolation requires at least two strictly ascending dates, step one or
more strictly ascending dates, latest one or more positions in file order.
Date-only timestamp tokens (midnight UTC) and legacy short numeric time
suffixes are accepted; they are interpreted as left-padded HHMMSS (e.g. .200
is 00:02:00). The optional fifth local solar hour participates in shortest
circular interpolation (e.g. 23 to 1 passes through midnight). Latest and
interpolation accept 0 as midnight; step follows the original independent
single-row behavior and uses longitude instead of a missing or zero hour.
Step never inherits the preceding sequence row's mutable local hour.
Date-only rows without positional columns are not accepted.
`camera.light_time = true` enables the existing light-time correction,
except in step mode. The legacy importer accepts project-contained
`-dynamic_origin FILE` as latest. Legacy `-origin_file` sequence commands
must be migrated to an explicit authored track, not silently imported.
Track bytes retain the existing dependency and receipt policy; a fixed
snapshot never grants approval to later producer updates.

The track is supplied by the scene author. The renderer does not retrieve
spacecraft trajectories or infer a track from a mission name.

## Named overlay colors

An authored TOML scene can explicitly declare `palette = "assets/colors.txt"`
alongside its maps and layers. The file uses bounded UTF-8 X11-style RGB
entries, for example:

```
# Colors used by this scene
135 206 235 SkyBlue
0 0 255 Blue
```

The palette must be a regular file no larger than 128 KiB, with at least one
valid RGB entry. A local palette must resolve inside the scene directory.
Names are matched case-insensitively; the first duplicate wins. A named
color in an authored marker or arc must resolve during validation and
rendering; use an explicit `0xRRGGBB` or braced RGB value if there is no
palette entry for it. The built-in red and explicit RGB syntax remain
available without a table. Authored scenes never use an implicit palette
from the launch directory or the renderer's installation. The legacy
command still searches for `rgb.txt` as before.

## Editor integration

For an editor using a subprocess, append `--stdin` after the intended
filename and stream the unsaved TOML or JSON to the renderer. The filename only
anchors relative paths; it is not opened or created:

```sh
xplanet2 --validate --scene /path/to/bundle/unsaved.scene.toml --stdin < draft.scene.toml
xplanet2 --scene /path/to/bundle/unsaved.scene.toml --stdin --output - < draft.scene.toml
```

A Rust editor can validate an unsaved document with the same renderer code:
`SceneDocument::from_json(source, intended_path)?.validate(writer)`.
The Rust API's `request()` renders the declared instant;
`request_at(SceneTime)` selects another instant without changing the document.
Fixed-clock scenes keep their seed; clockless requests derive one from the
selected instant. For editors that need to match a sequence export, use
[`--replay-frame UTC START_UTC`](timelines.md) with `--output -`. It accepts
`--stdin`, retains transparency, and uses the sequence-start seed for
clockless scenes.
`xplanet2 --validate --scene` is the read-only subprocess entry point for
saved files. A Configurator integration should consume this contract rather
than duplicating the parser. Live provider updates, time ranges, scene bundles
with provenance, and desktop lifecycle are separate features.

[Replay the scene over a UTC range](timelines.md) with a fixed seed and an
optional camera path and chapter list.

## Optional packed JPL DE ephemeris

To use a local direct-access binary JPL DE ephemeris, rather than the
analytic planetary model, add:

```toml
[ephemeris]
jpl_file = "ephemeris/de405.bin"
```

This selects the existing native JPL reader without requiring CSPICE. Use a
classic packed direct-access DE200, DE405, or DE406 binary, not a SPICE
`.bsp`, ASCII coefficients, a meta-kernel, or another DE version. The version
is read from the binary header, not its filename. Both byte orders are
supported. The file must be a readable regular file within the scene's
project, no larger than 1 GiB, and exactly match its header
record count. Contained project links may select that regular file; the native
reader opens only the selected canonical target and the static receipt binds
both the declared and resolved paths. Sampled record interval bounds and coefficient positions are
validated. Xplanet does not download
or distribute this data. The [JPL export documentation](https://ssd.jpl.nasa.gov/planets/eph_export.html) explains the packed binary format. Validate at the desired time; dates are checked in
ephemeris Julian days. The renderer refuses unavailable or invalid data,
including at actual light-time, orbit samples, and implicit occultation/shadow
body epochs; it does not switch back to
analytic planetary positions when the DE file has insufficient coverage.
Natural satellites other than the Moon retain their analytic offsets unless
explicitly replaced by SPICE.

If both `[spice]` and `[ephemeris]` are used, explicitly selected SPICE
bodies take precedence. Non-Moon satellites of a selected SPICE primary use
that primary with their usual relative analytic motion; the Moon uses the
JPL Earth–Moon result unless the Moon itself is selected for SPICE. The
unselected Moon's absolute position and relative orbit share the same JPL
Earth reference; its trail is not recentered on a separately selected SPICE
Earth. The legacy orbit convention holds the chosen primary at the trail's
center epoch. The remaining planetary positions come from the JPL file.
Unavailable selected SPICE states, including every requested orbit sample,
fail the frame without fallback; validation identifies the failing DE file,
SPICE kernel/body, or explicit camera/annotation instead of misattributing
mixed-source errors.

The local static Configurator selection receipt binds native `ephemeris.jpl_file`
path and contents as part of the aggregate dependency report. File identity
is checked while opening, hashing, and validating; replacing bytes makes the
review stale. Identical bytes restored at the same path may preserve a review. Portable scene packs are a separate
contract; the local DE file is not distributed with the renderer.
The legacy importer accepts `-ephemeris_file` for an unambiguous regular
in-project file and checks decoded pixel equality before writing a scene.

The opt-in `authored_jpl::real_classic_de_vectors_and_authored_render` test
uses the official JPL packed DE200, DE405, and DE406 binaries and four JPL
`testpo` reference sets. The [pinned receipt](../reference/receipts/jpl-classic-1.6.2.json)
records exact official HTTPS URLs, byte sizes, locally computed SHA-256 digests,
actual packed coverage/record layout, and original image hashes. JPL publishes
the test vectors; the file digests are computed locally, not represented as
published JPL checksums. The test compares **30,001 planetary position
components** with absolute tolerance 2e-12 AU; maximum observed error on
Apple silicon was 6.395e-14 AU. The two official DE406 `testpo` variants use
different sample selections, and all selected vectors fit the actual packed
header coverage (which is one 64-day interval shorter than the reference-file
heading). This does not qualify velocity, nutation/libration, or barycentre
reference outputs, or any other DE version.

The companion opt-in `reference/check-native-jpl.py` gate uses independently
captured original Xplanet 1.6.2 decoded RGB hashes for 15 fixed-time scenes:
Earth orthographic, visible Earth-from-Mars geometric/retarded gradient
renders, and perspective orbit off/on for each file. All 15 were exact, with
light time and orbit effects visible in both engines. The gate also checks
strict file/stdout/pipe transport agreement, actual out-of-range errors,
real upper-bound orbit coverage on all three files, and lower-bound light-time
coverage for DE200/405 (DE406's BCE lower bound is tested directly through
native coordinates rather than the authored UTC clock). Normal CI needs no
network or large DE assets: it uses little- and big-endian synthetic fixtures,
including unknown version, trailing bytes, bad record bounds, and a corrupt
interior orbit sample that endpoint-only validation misses.


## Optional SPICE ephemeris

A renderer reporting `CSPICE_N0067` in `xplanet2 -version` can use
one or more local binary SPK ephemerides. Full distribution builds
enable the corresponding Cargo feature; older assets and minimal local
builds may not contain it. For an Earth eclipse scene:

```toml
[spice]
kernels = ["kernels/de440s.bsp"]
bodies = ["earth", "moon"]
```

Obtain DE440s from the [NASA/JPL NAIF kernel archive](https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets/).
Put the regular file inside the project. A contained link may select it; both
the logical and resolved path are bound in a native static receipt. A scene
can name at most eight regular `.bsp` files of at most 128 MiB each.
Meta-kernels and text kernels are not accepted. `bodies` names the
renderer bodies whose positions should come from SPICE; other bodies
keep their usual ephemerides. Validate at the desired time before
rendering. Unavailable body/time coverage, missing kernel files, and
builds without CSPICE are errors instead of silently falling back.

Kernels are local inputs, not part of a scene pack. A reviewed local
scene binds the kernel files in its selection receipt. Review again after
replacing a kernel. This adds no network fetch and distributes no kernels.

### SPICE marker and trajectory annotations

A renderer advertising `layers.spice_annotations` can select an ordered
list of up to eight distinct local annotation files:

```toml
[layers]
spice_annotations = ["annotations/voyager.txt"]

[spice]
kernels = ["kernels/de440s.bsp", "kernels/voyager-2.bsp"]
bodies = []
```

The example keeps the normal planetary ephemeris and uses SPICE only for
annotations. Set `bodies` to an explicit list if planetary ephemerides
should also come from SPICE. The annotation file contains the original
record form, for example:

```text
-32 {Voyager 2} relative_to=399 color=0xff0000 symbolsize=4 trail={-1,1,0.1} arc_thickness=2
```

The signed NAIF body ID and relative reference body must be known to CSPICE,
and the selected kernels are required. Optional annotation coverage is
checked at the marker epoch and each trail sample: missing data emits a
located warning, omits only the unavailable marker or segment, and never
bridges a trail gap. Malformed rows and essential camera or selected-body
coverage remain errors. An empty quoted or brace title after the ID suppresses its
label (and needs no FreeType); otherwise text requires FreeType. A title
omitted or empty before the ID uses the default NAIF name. Trail units are
days relative to the frame, including the endpoints according to the
original sampling rule. Both `thickness` and `arc_thickness` are accepted.
The conditional `layers.spice_annotations.light_time.v1` capability accepts
`camera.light_time = true` for rectangular and globe projections. It
checks coverage for the actual retarded position and every retarded trail
sample, not merely the geometric epoch. Perspective annotations suppress
a marker within one pixel of a planet center when the physical angular
radius is at most one percent of the field of view, as in 1.6.2; its
covered trail is not suppressed. Other projections with this
combination are refused until qualified.

Annotation sources must be regular contained project files, never linked or
absolute paths. Companion `.krn` files are not discovered; name all kernels
explicitly. Validation, still rendering, pipes, workers and timeline frames
apply the same strict row and sample rules. The native dependency report
binds the annotation sources, kernel files, and resolved explicit icons and
actual text fonts; re-review after changing any of them. These are local
inputs, not a promise of portable scene-pack support. Legacy migration
refuses implicit SPICE companion inputs with an explicit instruction to
select the source files and kernels; it does not silently drop them.

### SPICE cameras

A CSPICE build advertising `camera.observer_naif_id` can observe a named
body from a signed NAIF ID. These cameras use the selected kernels' actual
position rather than a geographic approximation:

```toml
[target]
body = "saturn"
[camera]
projection = "globe"
observer_naif_id = -32
field_of_view_deg = 20
[spice]
kernels = ["kernels/de440s.bsp", "kernels/voyager-2.bsp"]
bodies = []
```

The `camera.aim_naif_id` capability instead points a globe view at a NAIF
position from an explicit named or NAIF observer. The Earth/default target
is the compatibility renderer's internal anchor, not the physical aim.
Specify field of view (default 45 degrees); body/orbit north maps to
terrestrial north for non-body targets, matching the original.

```toml
[camera]
projection = "globe"
observer_body = "earth"
aim_naif_id = -32
field_of_view_deg = 20
[spice]
kernels = ["kernels/de440s.bsp", "kernels/voyager-2.bsp"]
bodies = []
```

These modes exclude geographic coordinates, local solar time, range
overrides, observer tracks, and replay geographic camera keys. Observer
mode supports globe or rectangular projection; aim mode supports only
globe, and an observer cannot aim at its own NAIF ID. A direct NAIF
observer coinciding with the physical target center is also refused;
Mercury and Venus barycenters coincide with their centers. Tiny differences
between ephemeris providers do not define a valid viewing direction.
Select kernels as
explicit contained project files. All coverage failures reject validation
and frames, including replay instants. Review binds actual kernel inputs;
they are not bundled, and legacy implicit companion lists are refused by
the importer. A CSPICE renderer advertising `camera.naif_light_time.v1`
also accepts `light_time = true` in either supported direct NAIF mode.
The original first samples against the preceding camera origin (zero in a
fresh request), constructs the apparent planet map, then recomputes observer
and target; status labels independently sample the final observer's delay.
Authored frames intentionally start with zero origin for deterministic warm
or out-of-order requests. The legacy running process retains the preceding
origin. Other legacy camera forms remain separate. With `camera.numeric_projection.v1`,
direct NAIF observers also support the remaining projections; with
`camera.numeric_mixed.v1`, NAIF and NORAD may be paired as described below.

### NORAD satellite cameras

A renderer advertising `camera.observer_norad_id`, `camera.aim_norad_id` and
`camera.norad_catalog` can render from or aim at a propagated Earth satellite,
without enabling satellite markers. For example, observe the Moon from the ISS:

```toml
[target]
body = "moon"
[camera]
projection = "globe"
observer_norad_id = 25544
norad_catalog = "orbits/iss.tle"
field_of_view_deg = 1.0
```

To aim at a satellite instead, set `aim_norad_id`, with an explicit
`observer_body` or a different `observer_norad_id`, and leave the target
anchor at Earth. Aim uses a globe and defaults to a 45-degree field of view.
The single contained `.tle` or `.omm.csv` file is bounded to
16 MiB and must have valid unique orbital IDs. A contained link can select it;
the declared filename chooses the catalog parser, and the resolved file is
opened without following further links. Native validation and receipts
check the actual selected catalog and propagate at each frame's epoch.
Renderers additionally advertising `camera.norad_light_time.v1` support
`light_time = true` for these direct cameras. The original 1.6.2 procedure
uses Earth-center light-travel seconds, truncated to whole seconds for
orbital propagation, and builds the apparent planet map from its initial
observer before recomputing the final observer and aim. Each authored frame
starts with the original's zero initial origin, so repeated or out-of-order
requests at the same epoch are deterministic; a legacy running process
instead carries its preceding origin. Geographic coordinates, local solar
time, range, and observer tracks remain explicitly refused. A renderer
advertising `camera.numeric_projection.v1` also supports direct numeric
observers on the non-globe projections (both geometric and light-time);
indirect numeric aim still requires globe. A CSPICE renderer advertising
`camera.numeric_mixed.v1` can combine exactly one NAIF observer with one
NORAD aim, or one NORAD observer with one NAIF aim, on the Earth/default
globe anchor. Both are explicit inputs, including the NAIF kernel(s) and
NORAD catalog; the two providers' ordinary capability IDs still apply.
Multiple observer or aim selectors remain errors. Legacy implicit catalog lookup
is not imported; specify the catalog directly. Released 2.2.4 does not accept
these keys.

### One-time satellite record normalization

The legacy importer can normalize a bounded subset of older satellite
selector syntax when invoked with `--write`. This includes the original
final-value behavior for repeated scalar and title fields, consecutive
`thickness` / `arc_thickness` settings, initial-letter alignment and trail
type spellings, and the empty title before the sole ID (which uses the
catalog name). An empty title after the ID still suppresses the title.
Altitude circles append rather than overwrite. Multiple IDs, invalid
earlier values, unknown fields, and report-output side effects are refused.

If normalization is necessary, the importer writes new selector files and
copies their exact local TLE or OMM companions into a new sibling directory
named `NEW.scene.toml.assets` (or `NEW.json.assets`). Each copied catalog is
bounded to 16 MiB, with 128 MiB of staged assets in total. The authored scene refers to these files, not to the
original selectors. The original source files are never modified. The
importer compares decoded record semantics and the selected frame before
publishing the new scene; it also checks the captured source and staged
bytes before publication. A normal failed import removes the files it
created without replacing existing destinations. A process killed during
migration can leave an incomplete destination-specific assets directory
without a scene; inspect that directory before removing or retrying.
Read-only import refuses migrations that require new files and explains
how to use `--write`. The unmodified, already-compatible case needs no
new asset directory. Marker and ground-arc normalization uses the same transaction, as below.
Explicit SPICE record normalization is separate, as described below.


### One-time marker and ground-arc normalization

With `--write`, the legacy importer also normalizes the supported
last-value marker title and style settings (image, font, font size, color,
transparency, alignment, symbol size and opacity). Recognized short
alignment values and the original `pi`/ `abs` position prefixes become full
values. Original `outlined=false` is sticky within a legacy row: a later
true spelling does not re-enable the outline. The compatibility reader
now follows those original rules; strict authored parsing is unchanged.

Repeated ground-arc color, spacing, thickness and arc_thickness settings
use the final value. One or two radius settings remain in their exact
endpoint order; coordinates are never reordered. The importer refuses
more than two arc radii, repeated marker geometry/visibility/locale fields,
ambiguous body positions, unknown fields, and malformed values (including
an invalid earlier scalar overwritten by a valid one). Locale-dependent
timestamp rows remain explicitly refused by the existing import policy.

Normalized files are named `marker-0000`, `arc-0000`, and so on inside
the same new destination-specific assets directory. Each new record file
is compared with the legacy typed record and the selected rendered frame
before publication. Existing local icon and font dependencies are still
referenced explicitly, not copied or silently substituted. An unchanged
record still uses its original path; no source file is modified.


### One-time explicit SPICE record normalization

CSPICE-enabled builds accept importer-only explicit repeated path options
for a legacy SPICE annotation migration:

```sh
xplanet2 --import-legacy earth.conf --write voyager.scene.toml -- \
  -date 19810825.180000 -geometry 720x360 -projection rectangular -starfreq 0 \
  --spice-kernel kernels/de440s.bsp \
  --spice-kernel kernels/voyager-2.bsp \
  --spice-annotation annotations/voyager.txt
```

Name every source file and the exact ordered local kernel set used for
the intended scene. Both sets are required, at most eight distinct
contained regular files each. The selected kernels remain local files
referenced in `[spice].kernels`; `bodies=[]` leaves planetary ephemerides
unchanged. The importer neither opens nor infers any companion `.krn`
list, even if one exists. If provenance is uncertain, identify the kernel
set before migration; the old `-spice_file` and `-spice_ephemeris` flags
remain named refusals. Global font/size and JPL ephemeris overrides are
not inferred by this bounded migration.

The normalizer preserves the original last-value title and supported
scalar style fields, including repeated thickness/arc_thickness and
recognized initial-letter align values. Empty title before the sole
signed NAIF ID uses the default NAIF name; empty title after that ID
suppresses it. Repeated reference-body or trail-window fields, multiple
IDs, unknown keys, and invalid superseded settings refuse migration.
No changes are made to the strict authored record grammar.

Normalized sources become `spice-0000`, etc. in the same exclusive
destination-specific assets directory as the other migration families.
The importer compares typed rows, located coverage diagnostics at the selected
instant (including every trajectory sample), and decoded frame pixels
using the explicitly supplied kernel set. It rechecks the input and staged
bytes before scene publication; any ordinary failure rolls back only
owned staged files. Original annotations, kernel files, and companion
lists are never changed. No-write preview is allowed only if no new
normalized file is required.
