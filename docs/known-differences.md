# Known differences

The historical comparison in the [README](../README.md) is with Hari Nair's
official SourceForge Xplanet 1.3.1. The internal fidelity reference is
the Apple-silicon Homebrew build of C/C++ Xplanet 1.6.2. The
[parity guide](../reference/README.md) describes what is actually compared.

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
  ambiguity; a same-host name needs both coordinates. Light-time-corrected
  named marker validation is not yet supported, and the authored renderer
  refuses that combination. The
  [original named-marker receipt](../reference/receipts/marker-body-position-1.6.2.json)
  records 39 exact geometric comparisons.
- **Authored marker asset errors:** explicitly referenced marker images and
  text fonts are decoded/loaded before visibility checks, and invalid timestamp
  timezones fail with the row's file and physical line. A build without FreeType
  refuses text rows. This strict authored behavior prevents corrupt or missing
  explicit assets from disappearing silently, even on a hidden body. Legacy
  optional icon recovery and absent optional overlay files remain unchanged.
- **Authored satellite records:** unknown well-formed settings and explicitly
  recognized but unimplemented legacy forms produce located warnings during
  validation and rendering instead of disappearing silently. Malformed known
  settings fail before frame publication. The v2 grammar supports
  `circle`/`altcirc`, `arc_thickness`/`thickness`, and brace titles. An
  explicit empty authored title suppresses the caption regardless of order;
  legacy empty titles before the ID still fall back to the catalog name.
  The importer refuses that differing case without changing the source.
  The [scene-file guide](scene-files.md) describes this contract; the
  [original comparison receipt](../reference/receipts/satellite-arc-grammar-1.6.2.json)
  records 14 exact visible controls and the one intentional empty-title difference.
- **SPICE annotations:** the authored adapter does not infer companion
  `.krn` files. It requires explicit contained kernels and annotation sources,
  refuses malformed rows or incomplete trail coverage, and reports actual
  native icon/font dependencies. Legacy CLI recovery remains tolerant.
  The brace title and `arc_thickness` alias follow original 1.6.2 semantics,
  including suppression of an empty title after the NAIF ID. The
  [five exact original witnesses](../reference/receipts/authored-spice-1.6.2.json)
  include visible Voyager 2 marker and trajectory controls on Apple silicon.
- **NAIF cameras:** authored settings require explicit selected kernels and
  a bounded camera mode; no implicit SPICE companion lists or geographic
  fallback. The [four original Voyager camera witnesses](../reference/receipts/authored-naif-camera-1.6.2.json)
  are exact for rectangular and globe Saturn observation from Voyager 2
  Earth-to-Voyager aim, and Voyager-to-Saturn-barycenter aim on Apple silicon. Other projection/relative
  path modes are not claimed by this capability.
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
  Strict authored positive scales on flattened Jupiter/Saturn are refused;
  the old renderer draws an ellipsoid without Rayleigh. A legacy inherited
  no-op on these bodies is represented by explicit zero overrides.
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
  aim, and three independently varying visible controls. The authored scope is
  geometric globe cameras. Light-time correction is deliberately refused:
  the legacy compatibility path differs against original 1.6.2 for Moon
  observation and satellite aim, even though the Earth observation control
  was exact. Mixed NAIF/NORAD, other projection and relative-path modes,
  and implicit catalog migration are not claimed.
- **Quality modes:** the optional linear-light map profile deliberately
  changes pixels. GPU rendering is not a supported release path.

Build options affect codec and ephemeris support. A passing renderer test
does not qualify a desktop presenter, package, or operating-system floor.
