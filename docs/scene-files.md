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
local satellite selectors with adjacent TLE or OMM companions. The
date fixes the random seed for the comparison. Multiple bodies can
carry separate names, colors, apparent size, and orbit strokes.
The status label can preserve an explicit placement, color, date format, and local font.
Secondary textures and other custom label settings, satellite trail report
output, moving camera paths, SPICE options, script hooks, and other
unmapped features refuse
conversion rather than being silently dropped. The importer distinguishes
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
These are compatibility rules, not new authored TOML keys.

Assets are referenced, not copied; use local files under the scene
directory and keep them with the scene file. The importer renders both
versions in memory and compares every RGB pixel at the selected time
and canvas. It fails closed on a mismatch, not a promise about every
later timestamp or changed asset. Saving is atomic and never replaces
a file or symlink. Use a `.json` destination only when a tool needs JSON.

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
  `observer_body` or `latitude_deg`/`longitude_deg` (latitude ±90,
  longitude ±360). Instead of longitude, set `local_solar_time_hours`
  (0 inclusive, 24 exclusive) with an optional body-fixed latitude. This
  centers the view at that local solar angle using the renderer's Sun
  position at the requested UTC; it does not set a time zone or move the Sun.
  It is not defined for the Sun. Do not combine it with longitude or a named
  observer. Optional `north` selects the body (default), terrestrial
  equatorial, galactic, or orbital north reference, as `body`,
  `terrestrial`, `galactic`, or `orbit`. Optional `roll_deg` rotates the view. Optional
  `range_body_radii` must exceed 1. Use either `field_of_view_deg` (between
  0 and 180, exclusive) or `radius_percent` (greater than 0, up to 1000),
  not both. Not every projection uses all perspective controls.
- **`clock`** can be omitted for a live TOML scene. Direct file rendering
  then uses the current time; frame streams use an explicit `--live` or
  `--at` when the document has no fixed clock. JSON scene exchange,
  scene packs, and reviewed snapshots still use a fixed timestamp.
  When set, `utc` is fixed whole-second UTC in
  `YYYY-MM-DDTHH:MM:SSZ` form, interpreted with the existing astronomical
  calendar. Optional `seed` is an unsigned 32-bit number for stars and other
  random choices. If omitted, the fixed timestamp determines the seed.
- **`maps`** is required. Specify one of `day` (an image) or `solid_rgb`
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
  the same stock size as other markers.
- **`lighting`** is optional and controls the target body only. `twilight_deg`
  is an integer from 0 through 90; zero disables the existing twilight blend.
  `night_shade_percent` is the existing night-side intensity setting (integer
  0 through 100). With
  a night map, intermediate values select the authored night texture; the
  endpoints do not use that texture. With no night map, the parameter scales
  the day texture on the night side. Omit these fields for existing defaults.
- `layers.sky_arcs` draws constellation segments behind the globe, separate from surface arcs. Each non-comment row is declination (degrees), right ascension (hours), declination (degrees), right ascension (hours). It accepts contained files, up to 16 and 512 KiB total. Scene packs do not yet accept native sky-arc records.
- **`layers`** is optional. `markers`, `arcs`, and `satellites` are arrays
  of paths to local renderer files. A missing marker or ground-arc file
  warns and is skipped during rendering and validation. An empty or
  comment-only file draws nothing without a warning. Unreadable files,
  unsafe paths, and invalid records still fail.
  Marker, ground-arc, and sky-arc record syntax errors identify the actual
  file and one-based physical line, even when a row would be offscreen.
  The native validation JSON keeps the scene layer in `field`, and includes
  an additive `record_field` for the offending key or coordinate when known.
  Rendering reports the same location and rejects the frame. Explicit marker
  images must be contained and decode successfully; text rows must resolve and
  load their font, and a timestamp label must format using a valid named
  timezone. These checks occur before visibility or minimum-body-radius
  filtering, using the same preparation path during validation and rendering.
  A build without FreeType rejects text rows. Missing optional overlay files
  still warn and skip; `image=none` remains a valid choice. Invalid UTF-8
  and length violations report the offending physical line. This does not
  add new record syntax or change the legacy recovery rules. The existing
  optional ground-overlay absence warning remains unchanged.
  `satellites` is for Earth only
  and uses the native selector/companion convention: for selector
  `layers/iss`, put `layers/iss.tle` or `layers/iss.omm.csv` beside it.
  Satellite selectors in authored scenes use the same record parser during
  native validation and rendering. Invalid known field values, malformed
  rows, unknown catalog IDs, unreadable dependencies, and invalid UTF-8
  fail the frame; validation identifies the selector file and line.
  Native validation also runs the same ordered SGP4/SDP4 propagation
  samples as rendering, including the initial trail sample, each requested
  trail step, and the current position. Failure identifies the selector file,
  line, NORAD ID, and failed UTC sample; no partial authored frame is published.
  Validation uses the fixed scene clock, or the sampled current clock for a
  clockless scene; it is not a forecast that future elements will propagate.
  Every later frame rechecks the samples. No arbitrary element age cutoff is
  imposed in place of actual propagation.
  Well-formed unknown settings warn and are ignored, as do the currently
  unimplemented `circle`, `arc_thickness`, and brace-form titles.
  `trail_output` is never applied in authored scenes (warning). Valid
  existing rows retain their pixel behavior. The diagnostic contract does
  not add new satellite rendering features; prefer `altcirc`, `thickness`,
  and quoted titles for those existing controls.
  Selector limits are 4 MiB, 8,192 physical lines, and 511 bytes per row;
  selector and companion must be regular files inside the project.
  `stars` optionally points to a local star catalogue. Optional
  `star_frequency` is the generated-star density from 0 through 1;
  0 disables generated stars. Optional `grid` sets a geographic grid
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
Asset lookup follows filesystem symlinks, including when a cloud
or monthly map is replaced; this is not a sandbox. Paths *inside* legacy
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
The camera interpolates within the track and refuses an uncovered time.
`camera.light_time = true` enables the existing light-time correction.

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
project, without symlinks, no larger than 1 GiB, and exactly match its header
record count. Sampled record interval bounds and coefficient positions are
validated. Xplanet does not download
or distribute this data. The [JPL export documentation](https://ssd.jpl.nasa.gov/planets/eph_export.html) explains the packed binary format. Validate at the desired time; dates are checked in
ephemeris Julian days. The renderer refuses unavailable or invalid data,
including at actual light-time and orbit samples; it does not switch back to
analytic planetary positions when the DE file has insufficient coverage.
Natural satellites other than the Moon retain their analytic offsets unless
explicitly replaced by SPICE.

If both `[spice]` and `[ephemeris]` are used, explicitly selected SPICE
bodies take precedence. Non-Moon satellites of a selected SPICE primary use
that primary with their usual relative analytic motion; the Moon uses the
JPL Earth–Moon result unless the Moon itself is selected for SPICE. The
remaining planetary positions come from the JPL file.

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
Put the file inside the project with a real path (no symlinks). A scene
can name at most eight regular `.bsp` files of at most 128 MiB each.
Meta-kernels and text kernels are not accepted. `bodies` names the
renderer bodies whose positions should come from SPICE; other bodies
keep their usual ephemerides. Validate at the desired time before
rendering. Unavailable body/time coverage, missing kernel files, and
builds without CSPICE are errors instead of silently falling back.

Kernels are local inputs, not part of a scene pack. A reviewed local
scene binds the kernel files in its selection receipt. Review again after
replacing a kernel. This adds no network fetch and distributes no kernels.
