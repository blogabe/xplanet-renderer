# Renderer parity and regeneration

These checks use the Apple-silicon Homebrew build of Xplanet 1.6.2 as
the pixel reference. They are independent of desktop, installer, and
publisher tests. Use Python 3.11 or newer and the Rust toolchain in CI.

Most receipts share a name with their runner: `check-camera-path.py` replays
`receipts/camera-path-1.6.2.json`, and `--help` lists the inputs it needs.

## Portable regression check

Run from the repository root. Use the default development build here:
the generated fixtures feed legacy configuration to both renderers.
The shipped TOML-only profile is tested separately.

```sh
cargo build --locked --release
python3 -B reference/check-phase0-audit.py target/release/xplanet --seeded-layers --xp2-corrections
```

The runner generates its own maps and compares decoded pixels and
validation reports. The [fixture expectations](receipts/phase0-audit-1.6.2.json)
contain reference hashes and three recorded Linux x86-64 outcomes.
The historic `--portable-seeded-layers` mode accepts only the recorded
hashes for those cases and is not a passing gate for current builds. Use
`--xp2-corrections` to require corrected outputs without the old exceptions.
No old binary, fonts, private maps, or GUI are required.

## Legacy default inheritance and typography

The [default-inheritance witness receipt](receipts/legacy-defaults-1.6.2.json)
adds five no-text comparisons to the development CI lane and eight
text-enabled comparisons for a separately qualified FreeType build:

```sh
python3 -B reference/check-legacy-defaults.py target/release/xplanet
# With the original pinned stock FreeMonoBold font and FreeType 2.13.2:
python3 -B reference/check-legacy-defaults.py target/release/xplanet \
  --font /path/to/FreeMonoBold.ttf --oracle /path/to/verified-1.6.2
```

With no `--font`, the tool explicitly reports the eight unrun text
cases. With a matching font it requires all thirteen original decoded
RGB hashes and the visible/invariant controls in the receipt. An
optional original executable is compared live as well; the script never
rewrites the receipt. The original qualification used the same FreeType
version as the development renderer, not a build without text support.

## Strict TOML runtime check

The distribution-profile test lane exercises authored scenes, the legacy
importer, optional map inputs, the native receipt, and frame transport
without opening the legacy render CLI. On Apple silicon and Linux x64, CI also runs
the strict binary against the recorded shipping 1.6.2 pixel hashes:

```sh
# Match the development and strict CI lint gates before running the tests.
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets -p xplanet-native-math -- -D warnings
cargo clippy --locked --all-targets --features toml-runtime,tiff-codec,gif-codec,pnm-codec -- -D warnings
cargo test --locked --release --all-targets --features toml-runtime,tiff-codec,gif-codec,pnm-codec
cargo build --locked --release --features toml-runtime,tiff-codec,gif-codec,pnm-codec
python3 -B reference/check-toml-runtime.py target/release/xplanet --xp2-corrections
```

The strict executable validates and renders 103 hand-authored TOML
scenes: all named projections, all 72 seeded cloud/specular cases and
visible controls for layers, lighting and camera. Four more cases import
legacy Earth night, cloud and bump scenes and a Moon observer scene,
then validate and render the resulting TOML to both PNG file and stdout.
See the [pinned strict receipt](receipts/toml-runtime-1.6.2.json). The
harness also requires the executable to reject a direct legacy render.
Use `--oracle /path/to/xplanet` for a direct comparison with a verified
1.6.2 binary on the same Apple silicon platform. Omit
`--xp2-corrections` to compare strictly against the unchanged 1.6.2
hashes. In correction mode only the explicit results in the
[specular receipt](receipts/xp2-specular-white.json) are accepted as
intentional differences.

The additional [primary map controls receipt](receipts/primary-map-controls-1.6.2.json)
pins six generated cases against an independent Apple-silicon 1.6.2 source
build, with three additional importer comparisons: regional globe and
rectangular bounds, plus 640×350 SSEC conversion, each alongside a visible
control. Run:

```sh
python3 -B reference/check-primary-map-controls.py target/release/xplanet
```

Pass `--oracle /path/to/xplanet` to recheck the original hashes live. This
is a separate small corpus, not proof of every projection and cloud
combination on all platforms.

This complements, rather than translates, the entire legacy gate.
Explicit pixel centering and stepped tracks have separate TOML checks
(`check-camera-controls.py` and `check-camera-track.py`). Legacy invalid-option
fallbacks are not verified as TOML equivalents. This strict receipt does
not qualify Intel Mac or Windows pixel results or the optional JPEG,
FreeType and CSPICE integrations.

## Body ground layers and annotation appearance

The [ground-layer receipt](receipts/body-layers-1.6.2.json) pins seven
portable and four text-enabled original 1.6.2 comparisons. These prove
visible primary and companion markers/arcs, shared default lists, and local
extensions. The [annotation-style receipt](receipts/body-annotation-style-1.6.2.json)
adds 15 portable and 10 matching text-enabled original comparisons of
inherited and local marker/arc styling, visibility thresholds, late defaults,
orbit thickness, font/row precedence and body-name labeling.

```sh
python3 -B reference/check-body-layers.py target/release/xplanet
python3 -B reference/check-body-annotation-style.py target/release/xplanet
# Separate native FreeType 2.15.0 lane with the pinned stock original font:
python3 -B reference/check-body-layers.py target/release/xplanet \
  --font /path/to/FreeMonoBold.ttf --oracle /path/to/verified-1.6.2
python3 -B reference/check-body-annotation-style.py target/release/xplanet \
  --font /path/to/FreeMonoBold.ttf --oracle /path/to/verified-1.6.2
XP_REFERENCE_FONT=/path/to/FreeMonoBold.ttf cargo test --locked --release \
  --features toml-runtime,freetype-text --test toml_receipt \
  body_annotation_font_review_binds_hidden_owner_and_actual_marker_font -- --ignored
```

All qualified cases compare exact decoded pixels. The separate
[distant-Neptune diagnostic](receipts/body-layers-distant-diagnostic.json)
documents preexisting legacy blend rounding drift, not an accepted tolerance
or a replacement for the exact receipts. No private maps or fonts are embedded.

## Flattened-body ground overlays

Run the strict renderer against the named
[flattened-overlay receipt](receipts/flattened-overlays-1.6.2.json):

```sh
python3 -B reference/check-flattened-overlays.py target/release/xplanet
```

The 20 synthetic cases cover markers, default and mixed arc radii, fully
explicit arc radii, and the unannotated control on Jupiter, Saturn, Earth,
and Mars. Six Jupiter/Saturn cases differed on the pre-fix renderer;
the corrected cases now match decoded RGB pixels from the independently
built 1.6.2 source exactly. The other fourteen cases were already exact
and remain so. No earlier pinned receipt is rewritten. To reproduce the
comparison directly, add `--oracle /path/to/xplanet-1.6.2` and
`--pre-fix /path/to/renderer-at-d031a7e`. Receipt regeneration is explicit
and requires both binaries and exactly the six named observed corrections.

Also qualify the companion overlay path with a development (legacy CLI)
binary. These six synthetic cases view Jupiter while targeting Io, and
Saturn while targeting Titan. The unannotated controls and the visible
marker/arc variants all match the original exactly. The companion
snapshot records only the original hashes, not pre-fix hashes.

```sh
cargo build --locked --release --features tiff-codec,gif-codec,pnm-codec
python3 -B reference/check-flattened-overlays.py target/release/xplanet --companion
```


## Optional live comparison on Apple silicon

Use the installed Homebrew **1.6.2** binary from the 1.6.2 keg, not whatever
`xplanet` resolves to on PATH. The runner checks its output live using
the same generated maps; it requires no third-party data. Record the
OS, compiler/SDK, and binary hash when comparing a different build.

```sh
oracle="$(brew --cellar xplanet)/1.6.2/bin/xplanet"
"$oracle" -version
shasum -a 256 "$oracle"
python3 -B reference/check-phase0-audit.py target/release/xplanet \
  --oracle "$oracle" --seeded-layers --xp2-corrections
```

To inspect compiler contraction independently, use
[the exact 1.6.2 release source](https://github.com/blogabe/xplanet-legacy/releases/tag/v1.6.2).
The [build script](build-cpp-1.6.2.zsh) checks archive SHA-256
`104316b5415cfbf5322cb323acf83f393efc2614a8627a2479312859b5a19f21`.
It uses Apple Clang, the current SDK, `-O2`, and minimum macOS 13 by default
with the installed Homebrew build dependencies. It builds two controls,
with default and disabled contraction, and records the toolchain. It
does not install them, and neither is automatically the shipping oracle.

```sh
zsh reference/build-cpp-1.6.2.zsh /path/to/verified-archive.tar.gz \
  "$(brew --prefix)" /path/to/new-reference-workdir
```

## Regeneration

- `generate-option-reference.py` uses `option-metadata.tsv` and the
  renderer option definitions to generate the embedded schema and man
  page; use `--check` and run `test-option-reference.py` for drift.
- `generate-jupiter-series.py`, `generate-pluto-tables.py`,
  `generate-saturn-moon-tables.py`, and `generate-uranus-series.py`
  take the extracted, checksum-verified 1.6.2 source directory and
  emit Rust coefficients on stdout. Compare to the corresponding tables
  in `src/astro/ephemeris/analytic/` before replacing anything.

### Independent original importer gate

`python3 -B reference/check-importer-original.py target/release/xplanet` runs
against a strict TOML build, without an installed original renderer or network
access. Each fixture starts in an empty temporary project. Successful migration
must validate, not modify inputs, and reproduce the original decoded RGB8 hash
in both file and stdout transports. A refusal must name the lost field, leave
all inputs unchanged, emit no scene, and create no output. Original images
also establish visible controls and prove an offscreen secondary map is invisible
in its primary-frame witness; its rejection is semantic, not pixel-dependent.
The receipt was independently captured on Apple silicon; no general tolerance
or unqualified-platform equivalence is asserted. The exact no-font gate runs
on macOS arm64 and Linux x64 CI. The same fixture receipt includes a separately
invoked text lane using the pinned original FreeMonoBold.ttf (`--font PATH`). Original text
was generated by a FreeType-enabled 1.6.2 build (FreeType 2.13.2), not a
no-op text stub. Exact text comparison requires matching FreeType; the
shipping 2.15.0 font engine does not reproduce every reference glyph.
The text lane exercises legacy global/per-body typography and observer-body
status semantics (authored status selects its body with `[label].body`).
To audit the original hashes, add `--oracle PATH`; use `--capture-original
--oracle PATH` without a candidate to print an independently captured proposed
receipt for review only. Never regenerate expected hashes from Rust output.

### Classic packed JPL DE original and vector qualification (opt-in)

Large official JPL binary data are not stored in the repository. Obtain only
privately the three binaries and four reference files from the exact URLs in
`receipts/jpl-classic-1.6.2.json`, and verify their sizes and locally pinned
SHA-256 digests. Normal tests require no download. The official files used by
these opt-in gates are named locally `de200.bin`, `de405.bin`, `de406.bin`,
`testpo.200`, `testpo.405`, `testpo.406` (ASCII-directory reference), and
`testpo-linux.406` (distinct Linux-directory reference). DE200's ASCII and
Linux reference copies are byte-identical; retain only one.

Run the original image/coverage gate offline using an already built strict
renderer and the private directory of these files:

```sh
python3 -B reference/check-native-jpl.py target/release/xplanet --data /path/to/private-jpl
```

An optional `--oracle PATH` repeats the independent original 1.6.2 pixel
witness with the exact receipt binary. The pinned image gate was qualified
on Apple silicon only. It applies no numerical image tolerance. The separate
opt-in Rust vector test requires environment variables `XPLANET_TEST_DE200`,
`XPLANET_TEST_DE405`, `XPLANET_TEST_DE406`, each corresponding `_TESTPO`
variable, and `XPLANET_TEST_DE406_TESTPO_LINUX`, then:

```sh
cargo test --locked --release --features toml-runtime --test authored_jpl real_classic_de_vectors_and_authored_render -- --ignored --nocapture
```

These are 30,001 JPL-published target/center planetary position components,
not synthesized reference data. No velocity, libration, nutation, extra DE
version, other target platform, or external provider qualification follows.
Original geometric+retarded and orbit-off/on fixtures are explicitly
non-inert; actual sampled coverage failures are tested with no output.

For simultaneous classic DE405 and Voyager 2 annotation qualification on Apple
silicon, run `python3 -B reference/check-native-jpl-spice.py --help`. The optional
original executable, stock font, native binary and two SPK inputs must match
`receipts/native-jpl-spice-1.6.2.json`; the five exact decoded RGB witnesses
include visible marker and trail controls. Large original inputs are not bundled.

The optional `python3 -B reference/check-authored-naif-camera.py --help` checks
four original 1.6.2 signed-NAIF camera witnesses against the native renderer.
It requires the pinned original executable, font and Voyager 2 SPKs listed in
`receipts/authored-naif-camera-1.6.2.json`; it verifies both exact decoded RGB
and a nonblank pixel count. No external data is distributed or downloaded.

The DE405 original gate additionally pins both visible lunar orbit states
(468 RGB pixels change when the orbit is enabled). A separate synthetic mixed
provider regression proves that selecting SPICE Earth cannot move an unselected
JPL Moon's trail away from its own body; no real spacecraft data is needed.

`check-named-marker-light-time.py --help` exercises the separately negotiated
retarded named-marker refinement. The analytic witnesses need no ephemeris
files; the optional pinned classic DE405 and DE440s SPK add native, selected
SPICE, and mixed-source witnesses. With both, 112 decoded RGB cases are pinned,
including exact visible marker movement separated from illuminated-surface
changes. Inputs and original executable are pinned in the receipt; no data is
downloaded or bundled. The separately negotiated extended named-marker
receipt adds numeric observers/aim, opposite views, interpolation/latest
tracks and remaining projections (212 exact frames), and a separate real
DE405/DE440s mixed-provider receipt adds 24 exact frames. To replay:
`check-camera-named-markers.py --help` and
`check-camera-named-jpl.py --help`. Along-path aim with named retarded
markers, stepped map epochs and orbital-plane origins remain explicit refusals.

The optional camera control gates use synthetic maps (and deterministic star
grid for path aim). They compare decoded RGB without tolerance:
`check-camera-controls.py` (42 static controls),
`check-camera-path.py` (24 named path/separation),
`check-camera-separation-north.py` (10 exact zero-angle and geometric-secondary north),
`check-camera-track.py` (18 sampling/clamping),
`check-camera-track-hours.py` (18 local solar hours and UTC-token variants),
`check-camera-numeric.py` (64 direct projections and mixed providers),
`check-camera-numeric-path.py` (36 typed path references, retarded
and geometric), `check-camera-orbital.py` (164 exact orbital-plane views and eight named globe-range refusals with original digests retained),
and `check-camera-orbital-named.py` (32 exact orbital-plane flat named-marker controls and eight explicit globe-range
refusals with original digests retained). The two numeric gates require the existing pinned DE440s SPK and a CSPICE
renderer. Each has a separate original receipt; use `--help`.
No external data is bundled or fetched.

The DE405 original gate also pins a 2024-04-08 real solar eclipse (pre-event,
inside the shadow, and retarded inside the shadow) at 1440×720. The selected
shadow site darkens from RGB 199 to 171/170 while a nearby lit site is 197.
These exact original comparisons complement the synthetic uncovered-implicit-
Moon regression and independent NASA shadow-path tests; no raster is used in
dependency review itself.

`check-family-norad-rayleigh.py --renderer <strict> --oracle <1.6.2>`
checks geometric ISS observation of Earth and Moon with and without active
synthetic Rayleigh tables. The four RGB receipts are exact; both active
controls change all 12,288 pixels. This is a geometric camera witness,
not a claim about all atmosphere/light-time combinations.

`check-audit-geometry.py --renderer <strict> --legacy-renderer <dev>
--oracle <1.6.2>` checks the original half-radius hemisphere thresholds,
near-body culling, strong off-screen Io halos in RGB and RGBA, and six
legacy Rayleigh no-ops. The native `--spk <de440s.bsp> --font
<FreeMonoBold.ttf>` lane instead checks close NAIF planetary centers,
including apparent cameras. The receipt pins every exact decoded image
and the explicitly named pre-existing numerical residuals by both hashes;
no blanket pixel tolerance.

`check-spice-planet-dot.py --renderer <native> --oracle <1.6.2>
--spice-dir <local-SPKs> --font <FreeMonoBold.ttf>` replays the
22 exact original perspective SPICE marker and trajectory RGB witnesses in
`receipts/spice-planet-dot-1.6.2.json`. Both native profiles match: a
wide planetary dot hides the marker, a close disk shows the 76-pixel ring,
and the actual Voyager trajectory draws 10 direct or 12 corrected pixels
despite its hidden marker. The original, font, and both kernel hashes are
checked; all frames and the 12 marker/trail effects must match exactly.
Inputs are copied into a temporary directory, removed after the run, and
neither downloaded nor bundled. Run once with each native profile.

`check-primary-point-color.py <strict> --oracle <1.6.2>` verifies the
original point color when a textured primary body is reframed
small enough to draw as a dot. The independent receipt includes declared and
inherited colors and inert legacy defaults.

`check-optional-overlay-recovery.py <native> --released <2.2.4>
--oracle <1.6.2> --font <FreeMonoBold.ttf>` exercises missing orbit selectors
and catalogs, unknown IDs, decayed rows, corrupt optional icons, and visible
healthy controls. The 2.2.4 reference must match every recovery frame; the
original pre-existing extreme synthetic TLE case now also checks its exact
saved difference count and hash; it is not a general pixel tolerance.
No live files or feeds are used.

### Authored perspective appearance and status label

`check-authored-appearance-status.py` pins 15 independent decoded-RGB
perspective appearance controls plus eight status controls from original
1.6.2 on Apple silicon: omitted/default/active solar glare, Jupiter GRS
map longitude, catalogue base magnitude/step, explicit title and named
body, altitude and local/UTC date aliases. Each fixture imports through
the actual authored scene CLI, validates, then renders. Explicit field
presence and omission are checked. The optional text lane requires the
matching FreeType 2.15.0 build and stock FreeMono Bold font. The five
original star fixtures also have inherited automatic-name text on tiny
planets, so they are retained only in the FreeType lane. A separate five
case receipt disables automatic name labels for all bodies (including
companions), exactly on both FreeType and portable builds. The no-font
lane runs 15 exact non-text cases; the FreeType lane runs 28 cases,
including all 23 original pins unchanged.

```sh
python3 -B reference/check-authored-appearance-status.py target/release/xplanet
python3 -B reference/check-authored-appearance-status.py target/release/xplanet \
  --oracle /path/to/xplanet-1.6.2/src/xplanet --font /path/to/FreeMonoBold.ttf
```

This does not change any original glare arithmetic or authorize
an expanded numerical tolerance. See
[`receipts/authored-appearance-status-1.6.2.json`](receipts/authored-appearance-status-1.6.2.json) and
[`receipts/authored-star-exposure-no-label-1.6.2.json`](receipts/authored-star-exposure-no-label-1.6.2.json).

## Additional authored annotation and inherited-layer witnesses

The original 1.6.2 oracle produces these decoded RGB expectations, with
no broad numerical tolerance. Each runner accepts the strict target
renderer path; optional `--oracle PATH` rechecks the independent original.
See each script's `--help`. Existing assets are generated by the tests.

| Runner | Exact controls | Receipt |
| --- | ---: | --- |
| `check-global-arc-style.py` | 13 | [global arc style](receipts/global-arc-style-1.6.2.json) |
| `check-body-grid.py` | 13 | [inherited/body grid](receipts/body-grid-1.6.2.json) |
| `check-body-satellites.py` | 10 | [physical Earth satellite scope](receipts/body-satellites-1.6.2.json) |
| `check-sky-markers.py` | 8 | [sky marker coordinates](receipts/sky-markers-1.6.2.json) |
| `check-sky-status-font.py` (matching FreeType) | 5 | [sky status-font inheritance](receipts/sky-status-font-1.6.2.json) |
| `check-companion-named-markers.py` | 8 | [companion marker direction](receipts/companion-named-markers-1.6.2.json) |
| `check-companion-named-track-lighttime.py` | 16 | [companion retarded track](receipts/companion-named-marker-track-light-time-1.6.2.json) |

`check-companion-named-marker-compositing.py` additionally requires the original
and an identified prior Rust development compatibility renderer. Its
[diagnostic receipt](receipts/companion-named-marker-compositing.json)
records eight exact prior/current RGB comparisons and six narrowly measured
preexisting original one-channel differences, not an accepted general
pixel tolerance.

The existing strict `check-toml-runtime.py --xp2-corrections` entry
point also replays portable P2 receipts on Apple silicon and Linux x64;
nonportable arc-style checks remain Apple-silicon-specific. Current CI
requires the advertised features rather than silently skipping their receipts.
The existing shipping checks replay selected native CSPICE and FreeType
receipts on Apple silicon using the DE440s and checksum-pinned stock font inputs.
The real mixed classic DE405/SPK controls remain a separately pinned
local oracle lane with explicit input files. This is profile-specific
evidence, not a claim that every target has the same decoded hashes.
