# Known differences

The historical comparison in the [README](../README.md) is with Hari Nair's
official SourceForge Xplanet 1.3.1. The internal fidelity reference is
the Apple-silicon Homebrew build of C/C++ Xplanet 1.6.2. The
[parity guide](../reference/README.md) describes what is actually compared.
Exact results below apply to the named cases, not to every scene or platform.

## Changes since the published 2.2.4

These corrections change scenes that 2.2.4 could already draw. Each one
restores the 1.6.2 result:

- markers and arc endpoints without an explicit radius on Jupiter and Saturn
  ([receipt](../reference/receipts/flattened-overlays-1.6.2.json));
- the color of a mapped target drawn as a point: the authored
  `system` body color is now used
  ([receipt](../reference/receipts/primary-point-color-1.6.2.json));
- which bodies are drawn when they are partly off screen or very close to the
  camera ([receipt](../reference/receipts/audit-geometry-1.6.2.json)).

The small off-axis body, twilight, and specular corrections below were already
in 2.2.4. They are intentional differences from 1.6.2 and have not changed.

Other corrections on this page concern settings that 2.2.4 scenes did not
have, such as spacecraft and satellite cameras, separation north, orbital-plane
views, Rayleigh atmospheres, SPICE annotations, sky markers, body-scoped grids,
marker radius limits, and named marker positions. They were made before those
settings were first released, so they do not change a 2.2.4 scene.

## Differences and corrections

- **Runtime configuration:** v2 release builds use TOML. Convert an old
  `.conf` once with the [importer](scene-files.md#import-a-supported-legacy-scene);
  review its diagnostics. Move any applicable `xp.def` settings by hand.
- **Desktop:** the renderer does not set wallpapers or provide X11
  windows. The launcher and native presenters own desktop behavior.
- **Text:** font files and FreeType builds can affect pixels. On Windows,
  explicit `TZ=UTC` works; an unset `TZ` can show a numeric local offset.
  Windows resolves named IANA zones from the time-zone data bundled in
  the renderer. macOS and Linux use the system time-zone data. Different
  database revisions can give different historical or future local times.
  Host status labels also support absolute TZif paths, fixed POSIX offsets and
  POSIX rules with explicit daylight-saving transitions. If the host zone
  cannot be resolved, the renderer warns and marks the label as UTC.
  An invalid zone named in a marker remains an error. Marker `lang` is
  recognized but not applied; validation and rendering warn with the
  row location. The importer refuses a locale-dependent timestamp row
  rather than silently changing its label. The
  [marker geometry and grammar receipt](../reference/receipts/marker-grammar-1.6.2.json)
  records 58 exact original comparisons, including a C-compatible timestamp
  control, but does not claim locale-dependent formatting parity.
- **Analytic Pluto:** Pluto and Charon need a covering ephemeris outside the
  fitted Pluto interval (approximately 1700–2100). XP2 does not extrapolate
  the analytic model beyond that range.
- **Small off-axis bodies:** XP2 clamps limb coverage to full when a ray's
  discriminant exceeds the center ray's. This avoids isolated black pixels
  on otherwise lit bodies in wide perspective views.
- **Blended twilight:** when the day and night maps have the same
  value in a channel, XP2 preserves it. Legacy arithmetic can round
  just below that value and truncate it one level lower. This correction
  can change pixels versus 1.6.2; it does not change the twilight curve
  or how unequal channel values are blended. Platform math can still
  differ; identical twilight pixels across operating systems are not
  guaranteed.
- **Specular highlights:** a white channel stays white when blended toward
  a white highlight. The old formula could truncate an almost-255 value to
  254. Three pinned scenes show an intentional one-level increase in at
  most five pixels each. The [correction receipt](../reference/receipts/xp2-specular-white.json)
  keeps those results separate from the original 1.6.2 hashes.
- **SSEC source dimensions:** XP2 requires an exact 640×350 legacy SSEC cloud image and rejects other source sizes during validation and rendering. Original 1.6.2 accepts other sizes and crops/resizes them. The legacy importer requires the exact lowercase `true` or `false` spelling for `cloud_ssec`, although C/C++ accepted values beginning with `t` or `T` as true.
- **Flattened-body overlays (correction to XP2 2.2.4):** Jupiter and Saturn
  markers and arc endpoints with omitted radii now follow the original
  planetographic surface. This can change 2.2.4 pixels, restoring fidelity
  to 1.6.2 rather than introducing a divergence. Explicit radii remain
  unchanged. The [26-case original comparison receipt](../reference/receipts/flattened-overlays-1.6.2.json)
  records named before/after differences and unchanged controls.
- **Original-fidelity corrections to legacy defaults:** the development
  compatibility path now carries global font sizing into marker and satellite
  captions, inherits satellite color from the body marker style, respects
  late `[default]` scalar resets and cumulative lists (without replacing
  body-specific day/night/specular maps or names), and accepts a status label
  describing the body at the camera origin. These can change pixels compared
  with earlier XP2 builds; the [original witness receipt](../reference/receipts/legacy-defaults-1.6.2.json)
  records exact agreement with 1.6.2 on Apple silicon, including the actual
  FreeType 2.13.2 text checks. This is a fidelity correction, not an expansion
  of the authored TOML settings. Other platforms have not yet been qualified
  by this receipt.
- **Authored named marker positions:** a full named body selects its
  planetographic direction on the host. A distinct body combined with
  explicit coordinates is refused to avoid the original token-order overwrite
  ambiguity; a same-host name needs both coordinates. The
  [original named-marker receipt](../reference/receipts/marker-body-position-1.6.2.json)
  records 39 exact geometric comparisons. The separate
  [retarded-position receipt](../reference/receipts/named-marker-light-time-1.6.2.json)
  records 112 exact comparisons for fixed or named-body observers, including
  actual analytic, DE405, selected SPICE and mixed source states. The additional
  [212 extended witnesses](../reference/receipts/camera-named-markers-extended-1.6.2.json)
  qualify numeric observers, indirect numeric aim, opposite observers,
  interpolation/latest tracks and the remaining projections on Apple silicon.
  A [separate 24-case original DE405/SPK receipt](../reference/receipts/camera-named-markers-jpl-spk-1.6.2.json)
  independently qualifies mixed JPL/NAIF geometry and visible retarded rows.
  A further [32 orbital-plane flat marker witnesses](../reference/receipts/camera-orbital-named-1.6.2.json)
  qualify visible retarded rows; the same receipt retains eight historical
  globe-range images, now replayed as explicit range refusals before marker
  placement. Along-path
  aim without a visible named-position
  witness, stepped map epochs and globe orbital-plane origins remain refused
  for named light-time, not silently approximated.
- **Authored marker asset errors:** explicitly referenced marker images and
  text fonts are decoded/loaded before visibility checks, and invalid timestamp
  timezones fail with the row's file and physical line. A build without FreeType
  refuses text rows. Required missing images and unsafe asset paths fail even
  on hidden bodies. A corrupt selected icon instead warns with location and
  draws the remaining scene, as in 2.2.4; absent optional-marker icons and
  absent sky/ground overlay files warn. Schema-4 reviews
  (`--toml-handoff-v2`) bind missing optional selections, so newly published
  data invalidates them. Schema-3 reviews (`--toml-handoff-v1`) bind only the
  scene, the renderer, and explicit SPICE kernels, not ordinary maps or
  overlays. See the [handoff contract](launcher-policy.md#reviewed-desktop-scene).
- **Live satellite links:** as in 2.2.4, a satellite selector or its `.tle`
  file may be a symlink to a file outside the project during live validation
  and rendering. A missing or dangling optional TLE warns and draws the rest
  of the scene; validation, which failed in 2.2.4, now reports the same warning.
  Only a native static review (schema 4) refuses external,
  dangling, or cyclic links.
- **Authored satellite records:** unknown well-formed settings and explicitly
  recognized but unimplemented legacy forms produce located warnings during
  validation and rendering instead of disappearing silently. Malformed known
  settings fail before frame publication. Missing satellite data or failed
  propagation warn and retain healthy rows and available trail samples, as in
  2.2.4; essential camera orbital data and work-budget violations stay fatal.
  The [optional overlay recovery receipt](../reference/receipts/optional-overlay-recovery-1.6.2-and-2.2.4.json)
  records exact decoded output against released 2.2.4 for missing and
  corrupt data and both TLE/OMM propagation loss. Original 1.6.2 is exact
  for the ordinary supported cases; an extreme, checksummed synthetic TLE
  at 35 days is already skipped by 2.2.4 rather than drawn as in 1.6.2
  (21 pixels, 63 channels). This is an existing numerical difference, not
  a fidelity tolerance or new behavior. OMM is not supported by 1.6.2.
  The v2 grammar supports
  `circle`/`altcirc`, `arc_thickness`/`thickness`, and brace titles. An
  explicit empty authored title suppresses the caption regardless of order;
  legacy empty titles before the ID still fall back to the catalog name.
  The importer refuses that differing case without changing the source.
  The [scene-file guide](scene-files.md) describes this contract; the
  [original comparison receipt](../reference/receipts/satellite-arc-grammar-1.6.2.json)
  records 14 exact visible controls and the one intentional empty-title difference.
- **SPICE annotations:** the authored adapter does not infer companion
  `.krn` files. It requires explicit contained kernels and annotation sources,
  refuses malformed rows, warns at the physical row for unavailable optional
  annotation samples, preserves covered adjacent trail fragments without
  bridging gaps, and reports actual native icon/font dependencies. Required
  camera and selected planetary ephemeris coverage still fail. Perspective
  marker suppression matches the original one-pixel/one-percent disk rule;
  this does not suppress trajectories. The [22 exact planet-dot controls](../reference/receipts/spice-planet-dot-1.6.2.json) include direct and corrected primary/NAIF-aim views and genuine Voyager trajectories in both profiles. Legacy CLI recovery remains tolerant.
  The brace title and `arc_thickness` alias follow original 1.6.2 semantics,
  including suppression of an empty title after the NAIF ID. The
  [five exact original witnesses](../reference/receipts/authored-spice-1.6.2.json)
  include visible Voyager 2 marker and trajectory controls on Apple silicon.
  The [apparent NAIF and SPICE receipt](../reference/receipts/naif-spice-light-time-1.6.2.json)
  contains 70 exact decoded RGB witnesses (54,432,000 components),
  including rectangular and globe annotation light time,
  including actual analytic and DE405 position sources and close perspective
  views whose retarded marker and trail masks visibly move by up to 3,478
  pixels. Other annotation projections with light time are explicitly refused.
  No changes to the previously exact annotation arithmetic were needed.
  On an orthographic flat map, 1.6.2 can plot NAIF ID 10 relative to
  itself at 0° N, 0° E; XP2 omits this directionless zero-vector marker.
  The [two original/candidate witnesses](../reference/receipts/orthographic-self-spice-1.6.2.json)
  reproduce 228 changed original pixels and zero changed XP2 pixels per view,
  with exact unannotated controls. This is intentionally not a fidelity fix.
- **Annotations on the camera's own body:** when the camera sits at a body's
  center, that body's markers and arcs are skipped, as in 1.6.2. The
  [regression tests](../tests/scene_audit_correctness.rs) cover this case.
- **NAIF cameras:** authored settings require explicit selected kernels and
  a bounded camera mode; no implicit SPICE companion lists or geographic
  fallback. The [four original Voyager camera witnesses](../reference/receipts/authored-naif-camera-1.6.2.json)
  are exact for rectangular and globe Saturn observation from Voyager 2
  Earth-to-Voyager aim, and Voyager-to-Saturn-barycenter aim on Apple silicon.
  Additional projection, mixed-provider and velocity-relative modes use separate
  capabilities and the numeric-camera receipts described below. Direct NAIF apparent geometry
  now reproduces the original two-pass observer setup and fractional target
  delay. Before this correction, real Saturn-from-Voyager rectangular and
  globe control images disagreed in 102,078 and 82,964 RGB components,
  respectively (maximum 2 and 54); the combined NAIF aim differed in 12.
  Original status labels sample the final observer's retarded geometry
  independently of the rendered first-pass apparent planet map. The same
  receipt records exact controls including the previously divergent 351
  label channels. Each authored frame resets its initial origin to zero;
  legacy repeated frames retain their previous origin, matching 1.6.2.
- **Rayleigh table generator fidelity correction:** the slant-length
  discriminant now uses the original Apple-silicon fused product order.
  The old XP2 generator differed in 579 of 9,774 tiny binary coefficients
  and 152,687 of 12,614,976 full-stock binary coefficients (disk only).
  Corrected output is bit-for-bit equal to independent 1.6.2 in both
  binary witnesses, including all 362 stock table files; the tiny PNG
  decoded coefficients and original render controls are also exact. The
  [generation receipt](../reference/receipts/scattering-generation-1.6.2.json)
  records the historical discrepancy rather than accepting a tolerance.
  This coefficient qualification is specific to Apple silicon.
- **Rayleigh runtime:** target and companion spherical-globe atmospheric
  rendering, including RGB and RGBA halo pixels and inherited zero/positive
  overrides, have exact Apple-silicon original witnesses. A distant,
  magnified Moon from Neptune with saturated scattering has 428 differing
  channels (maximum one code value, 254 versus 255); the disabled control
  is exact. Instrumented original and Rust match the sphere determinant,
  opacity, and disk color at affected samples. A subsequent white Sun glare
  blend differs by 1–3 ULP in opacity because of the projected Sun position;
  finite rounding may truncate white over white to 254. This is a separate
  pre-existing glare fidelity gap, not a Rayleigh formula discrepancy or an
  accepted pixel tolerance. See the [runtime receipt](../reference/receipts/runtime-rayleigh-1.6.2.json).
  Strict authored positive scales on flattened Jupiter/Saturn or flat
  projections are refused; the original ignores those settings. Explicit
  and inherited legacy no-ops now import as zero overrides with a note.
- **Original visibility and hemisphere marker limits:** the original
  projected-disk selection (including its Sun glare and Saturn ring factors)
  is used for target and companions before surface or halo work. Unlike a
  conservative perspective bound, this can cut a physically visible limb
  from the frame, intentionally matching 1.6.2. The old Rust bound could
  reveal Earth at a low satellite or NAIF observer and fill an off-screen
  Io halo across every pixel. Corrected the hemisphere projected radius
  to half its nominal radius for both marker visibility limits. The
  [audit receipt](../reference/receipts/audit-geometry-1.6.2.json) pins exact
  positive/negative controls and independent before/after matrices. Seven
  specifically named unchanged numerical residuals are pinned by both
  hashes (three NORAD one-pixel/three-channel cases and four native NAIF
  one-channel differences over 1/6/3/4 pixels, each maximum 1). These are
  not an accepted tolerance. The auditor's unavailable DE421 randomized
  seven larger apparent-camera cases were not replayed. A new DE440s
  matrix has 196 of 200 cases exact, up from 192 before the correction. The
  other four are the named NAIF residuals: one geometric and three apparent.
- **Distant companion overlays (unresolved):** seen from Neptune, visible
  marker and arc layers can differ from 1.6.2 by at most one channel level.
  In the [eight-case diagnostic](../reference/receipts/body-layers-distant-diagnostic.json),
  the four companion or inherited overlay cases differ in 54 to 359 pixels.
  A primary-marker case (57 pixels) and a mixed case without Sun glare
  (127 pixels) also differ; the plain control and primary arcs are exact.
  This is an open difference, not an accepted tolerance.
- **Mixed authored families:** independent original 1.6.2 Apple-silicon
  witnesses combine the actual native DE405 planetary ephemeris, real Voyager 2
  SPICE position annotations, and the synthetic Rayleigh table fixture. Both
  target and companion atmospheres remain visibly active; all eight decoded
  RGB images and independent on/off controls are exact. The same native
  dependency inventory binds the selected DE, SPICE kernels, annotation
  records, and Rayleigh table family.
  See the [mixed-family receipt](../reference/receipts/family-appearance-ephemeris-1.6.2.json).
- **NORAD cameras:** native TOML and JSON use an explicit orbital catalog,
  separate from visible satellite annotations. The [six original camera
  witnesses](../reference/receipts/norad-camera-1.6.2.json) are exact in the
  no-font Apple-silicon profile, including ISS-to-Moon observation, Moon-to-ISS
  aim, and three independently varying visible controls. An additional [apparent-camera matrix](../reference/receipts/norad-light-time-1.6.2.json)
  contains 72 exact decoded RGB witnesses on Apple silicon (11,943,936
  components), including TLE and OMM, three instants, rotation, two textures
  and sizes, dual NORAD observer/aim, six official DE405 scenes, and a
  two-frame legacy repeat. Earlier geometric-only camera compatibility
  differed at light time: the 128x96 gradient Moon observation had nine
  changed components (maximum 1), and Moon-to-ISS aim had 1,582 (maximum 2).
  The original subtracts whole light seconds from the satellite propagation
  epoch using the Earth's geometric center and the current camera origin,
  builds its apparent planet map from the first origin, then samples the
  final origin and aim again. These exact sequence semantics remove the
  measured differences without tolerance.
  Authored numeric observer projections and mixed NAIF/NORAD aim are
  separately negotiated; the [64-case original receipt](../reference/receipts/camera-numeric-1.6.2.json)
  records exact geometric and retarded comparisons, including both provider
  directions and all 15 non-globe observer projections. Numeric indirect aim
  still requires globe and Earth anchor. Implicit catalogs/kernel-list
  migration is not claimed.
- **Numeric path-relative light-time fidelity correction:** original 1.6.2
  computes the Earth-center delay at the frame epoch even while sampling
  the two neighboring NORAD orbit epochs for path velocity. The earlier
  compatibility path omitted that delay; four visible regression controls
  with NORAD path reference differed in 11,009, 153, 10,935, and 9,012 RGB
  components. They are now exact, within a
  [36-case original receipt](../reference/receipts/camera-numeric-path-1.6.2.json)
  for relative direction and along-path aim under both geometric and
  retarded named/numeric reference combinations. This is path-specific;
  ordinary camera light-time and geometric projection controls are unchanged.
- **Named markers on a track camera:** with light time, a companion's named
  marker uses the Sun as the track's reference body when `observer_body` is
  omitted. The [track receipt](../reference/receipts/companion-named-marker-track-light-time-1.6.2.json)
  includes exact controls for that implicit Sun reference.
- **Sky label font:** sky marker text without its own font uses the status
  label's font, as in 1.6.2. The
  [five-case receipt](../reference/receipts/sky-status-font-1.6.2.json)
  uses matching FreeType 2.15.0.
- **Random selection:** authored TOML has no random target, observer, or
  projection selection. This is intentional: a scene names its view. The
  importer refuses those options instead of picking one. The stock
  `random_origin=true` and `random_target=true` defaults import without effect.
  Generated stars still use the documented `clock.seed`.
- **Separation north (fidelity correction):** zero separation uses the
  original negative-side orientation; with light time, the secondary north
  reference is geometric at the frame epoch. The
  [ten exact original witnesses](../reference/receipts/camera-separation-north-1.6.2.json)
  include zero, near-zero, and near-180-degree views with and without light time.
- **Orbital-plane geometry:** the authored above/below selector independently
  reproduces 164 original images: orbit-fit globe perspectives, all flat
  projections, explicit flat-map range, radius and field-of-view controls,
  and combined flat-map range/framing. The
  [original receipt](../reference/receipts/camera-orbital-1.6.2.json) covers
  major- and moon-body views. Flat orbital-plane views now keep the original
  map radius instead of accidentally applying the globe orbit-fit FOV to
  source-map resolution; that prior XP2 behavior could change most pixels.
  Globe orbital-plane views refuse an explicit range for every target, with
  or without a field of view or radius. Xplanet 1.6.2 sizes pixels using the
  target distance while aiming at the Sun or parent body. For example,
  Neptune viewed from above at 5,000 target radii appears as a large ball
  in 1.6.2, whereas the previously accepted XP2 view shows a small Sun.
  The original receipt keeps all eight former globe-range image witnesses;
  the replay now requires a range diagnostic for those scenes. Globe views
  without an explicit range and all flat-map range controls are unchanged.
  Retarded globe orbital named-marker placement has no visible original
  witness and remains refused.
- **Observer-track determinism:** the authored default is still bounded
  interpolation. New latest, step and explicit clamp settings choose complete
  position snapshots rather than depending on previous mutable renderer frames.
  In step mode, map time is the requested clock, and observer time is the
  selected row, as in an independent original single-row render. A zero or
  missing stepped local-hour column leaves longitude active; interpolation and
  latest accept midnight. The [18 standard track controls](../reference/receipts/camera-track-1.6.2.json)
  and [18 local-hour controls](../reference/receipts/camera-track-hours-1.6.2.json)
  are exact against independently reset original frames, including short UTC
  tokens, hour-wrap interpolation and clamped endpoints. Positionless rows and
  mutable carry-forward of previous step state are not authored features.

- **Satellite migration normalization:** the one-time importer can normalize
  explicitly bounded legacy title order, repeated scalar fields, and loose
  alignment/trail spellings in destination-specific asset copies. Source
  selectors remain unchanged; authored parsing rules remain unchanged.
  The [four original witnesses](../reference/receipts/importer-satellite-normalization-1.6.2.json)
  are exact on Apple silicon, including visible title and suppression.
- **Ground record migration and compatibility:** legacy marker parsing now
  follows original final-value styles and titles, initial-letter alignment,
  pixel/absolute prefixes, and sticky false outlines for the bounded
  supported forms. The importer normalizes these and repeated arc styles
  in copies, preserving arc radius endpoint order. Authored grammar is
  not broadened. [Six original witnesses](../reference/receipts/importer-ground-normalization-1.6.2.json)
  are exact, with visible markers and different ordered-radius arc pixels
  on Apple silicon.
- **Grid spacing on import:** the importer keeps a body's own `grid2` spacing
  as its minor grid density. The [import tests](../tests/legacy_import.rs)
  cover inherited and body-specific values.
- **SPICE migration normalization:** explicit importer-only kernel and
  annotation paths allow bounded legacy final-value style/title normalization
  without discovering companion lists. Source files remain unchanged, and
  ambiguous repeated reference/trail fields are refused. The
  [four original Voyager witnesses](../reference/receipts/importer-spice-normalization-1.6.2.json)
  are exact on Apple silicon, including visible marker/trail and title
  suppression. Strict authored grammar remains unchanged.
- **Quality modes:** the optional linear-light map profile deliberately
  changes pixels. GPU rendering is not a supported release path.

Build options affect codec and ephemeris support. A passing renderer test
does not qualify a desktop presenter, package, or operating-system floor.


- **Automatic name labels on non-FreeType builds:** on the 480×320
  perspective catalogue exposure fixture (80° field of view), tiny target
  and companion body names appear in red in original 1.6.2 and matching
  FreeType XP2 builds; builds without FreeType omit those implicit default
  names. Each of five otherwise identical exposures has exactly 354
  differing pixels/354 red-only components (maximum 255). This is not a
  catalogue brightness difference or a tolerated mismatch. The exposure
  controls are independently exact when the original's inherited
  `[default] max_radius_for_label=0` is imported as the authored
  `system.defaults.annotation.body_label_max_radius_px=0`, suppressing
  automatic names on every body. The separate
  [no-name receipt](../reference/receipts/authored-star-exposure-no-label-1.6.2.json)
  pins all five no-name exposures; the
  [original FreeType receipt](../reference/receipts/authored-appearance-status-1.6.2.json)
  retains the five name-bearing hashes and eight explicit status-label
  witnesses unmodified. Explicit status labels still require FreeType.

### Existing named-marker icon compositing sensitivity

The [eight-case companion named-marker diagnostic](../reference/receipts/companion-named-marker-compositing.json)
compares varied-channel opaque icons against original Xplanet 1.6.2 and a
prior Rust development compatibility renderer. The current authored output
matches the prior Rust legacy output byte for byte in all eight decoded RGB
cases. Relative to the original, two cases are exact and the six visible
annotation cases differ by 2–33 pixels (one channel by one unit in each
affected pixel). This is a measured, pre-existing difference; it is not an
accepted general pixel tolerance or a new direction/placement discrepancy.
The corresponding constant-color original witness is exact in all eight
cases.


### Named-body markers inherited on their own host

The original 1.6.2 marker parser leaves the latitude and longitude
uninitialized when a `position=<body>` names the physical host and the row
omits coordinates. An authored defaults marker selector is applied to every
body, including that named host. To avoid reproducing undefined placement,
named-body positions are not accepted in `system.defaults.layers.markers`
or migrated into it. Use a body-specific selector instead: other-host named
directions omit coordinates; same-host named positions require both.
Ordinary coordinate and pixel markers may still be inherited.
