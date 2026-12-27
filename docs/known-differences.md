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
  An invalid zone named in a marker remains an error.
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
- **Authored marker asset errors:** explicitly referenced marker images and
  text fonts are decoded/loaded before visibility checks, and invalid timestamp
  timezones fail with the row's file and physical line. A build without FreeType
  refuses text rows. This strict authored behavior prevents corrupt or missing
  explicit assets from disappearing silently, even on a hidden body. Legacy
  optional icon recovery and absent optional overlay files remain unchanged.
- **Authored satellite records:** unknown well-formed settings and explicitly
  recognized but unimplemented legacy forms produce located warnings during
  validation and rendering instead of disappearing silently. Malformed known
  settings fail before frame publication. Legacy `circle`, `arc_thickness`
  and brace titles are not yet a full-fidelity authored grammar; the
  [scene-file guide](scene-files.md) describes the diagnostics contract.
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
  magnified Moon from Neptune with saturated scattering previously had 428
  differing channels (maximum one code value). Instrumented original and
  Rust match the sphere determinant, opacity, and disk color at affected
  samples. The difference is in subsequent Sun glare, not Rayleigh math.
  The historical [runtime receipt](../reference/receipts/runtime-rayleigh-1.6.2.json)
  remains unchanged; the named correction below records the deliberate change.
  Strict authored positive scales on flattened Jupiter/Saturn are refused;
  the old renderer draws an ellipsoid without Rayleigh. A legacy inherited
  no-op on these bodies is represented by explicit zero overrides.
- **Sun glare:** a white glare cannot darken an already saturated white
  channel. Original blending can round below 255 before truncating to 254;
  XP2 preserves only saturated white-on-white channels in the glare pass.
  Unequal glare channels, ordinary blending and RGBA alpha remain unchanged.
  In the named distant Moon RGB and RGBA witnesses, 405 pre-fix channels
  (325 pixels) rise from 254 to 255. The independently measured original
  differs from the corrected result by 391 channels (313 pixels), all 1-level
  corrections. The disabled control is exactly unchanged. See the
  [correction receipt](../reference/receipts/xp2-glare-white.json), which
  retains original, pre-fix and corrected hashes and exact changed offsets.
- **Quality modes:** the optional linear-light map profile deliberately
  changes pixels. GPU rendering is not a supported release path.

Build options affect codec and ephemeris support. A passing renderer test
does not qualify a desktop presenter, package, or operating-system floor.
