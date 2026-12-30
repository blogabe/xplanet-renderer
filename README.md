# Xplanet Renderer

Xplanet Renderer is a faithful reimplementation of Hari Nair’s Xplanet
renderer in Rust. It renders planets, moons, and their surroundings from
a chosen time and viewpoint using Xplanet-compatible maps, markers, and
overlays. Release builds take authored TOML scenes; a separate compatibility
build and a one-time importer support migration from legacy inputs. The
renderer produces images or streams frames to a presenter. It does not
manage your desktop.

The default CPU path aims to preserve the behavior of Xplanet 1.6.2.
See [known differences](docs/known-differences.md) for migration and platform limits.

## Why Rust?

- **Memory safety in the renderer core.** The library and CLI forbid
  unsafe Rust. Native libraries and the small platform bindings remain
  outside that guarantee.
- **Faster repeated frame delivery.** A lossless PNG frame pipe and an
  optional warm CPU session avoid unnecessary work. See the
  [measured workloads and their limits](docs/performance.md).
- **One renderer across platforms.** A display-independent Rust library
  serves file renders and frame streams. Desktop presenters stay
  separate, and the same rendering core serves both one-shot commands
  and long-lived sessions.

## What changed since Xplanet 1.3.1?

The comparison below is against Hari’s last official
[SourceForge 1.3.1 release](https://sourceforge.net/projects/xplanet/files/xplanet/1.3.1/),
published March 13, 2016. The more recent
[C/C++ fork’s 1.6.2 release](https://github.com/blogabe/xplanet-legacy/releases/tag/v1.6.2)
is the **fidelity reference**, not the historical comparison point.

**Kept:** CPU rendering of planetary globes and projected maps; the 15
named projections; perspective and projected cameras, timed sequences,
and origin paths; day/night, bump, specular, and cloud layers; rings,
shadows, and Rayleigh scattering; stars, grids, labels, arcs, markers,
and TLE satellite overlays. Built-in ephemerides, native JPL DE files,
and optional CSPICE are existing Xplanet capabilities, not new v2
features.

**Added since 1.3.1, carried forward from the C/C++ fork:**

- Alpha-5 catalog IDs and CelesTrak-style OMM CSV alongside TLE. TLE
  retains priority over CSV in the same search directory.
- Read-only scene validation with versioned JSON output. The release command
  is `--validate --scene FILE.toml`.
- A one-shot PNG stream, `--frame-pipe WIDTHxHEIGHT`, for a separate
  presenter. It does not run shell hooks, write auxiliary files or
  satellite trail reports, or own a refresh schedule. File renders
  in the development compatibility build support legacy sequence numbering,
  hooks, and trail reports.
- Rendering and input fixes, including projection edges, map reduction,
  bounds on extreme grid and arc work, and recovery from malformed
  records. File publication preserves the previous image on failure
  rather than writing over it in place.

Use `xplanet2 --version` for the version banner, or
[`xplanet2 --capabilities`](docs/capabilities.md) for a machine-readable
inventory of the exact binary on your system.

**Changed in the Rust renderer:**

| Area | Difference from 1.3.1 |
| --- | --- |
| Build and portability | Cargo and feature flags replace Autotools and the bundled getopt implementation. The renderer itself has no window-system dependency. Earlier native source checks cover macOS, Linux, and Windows on both x86-64 and ARM64. They are not qualification of an installer, desktop setup, or OS minimum. |
| Image formats | PNG input and output are enabled by default. The strict authored file and one-shot output paths write PNG. JPEG, TIFF, GIF, and Netpbm map input require their features; the development CLI also has additional output formats, including BMP output but not input. JPEG uses libturbojpeg. |
| Fonts | Optional FreeType text replaces the choice of text backends. The development compatibility CLI warns and ignores `-pango`. |
| Input and output policy | Asset reads and drawing work are bounded. Output rejects symlinks and non-regular destinations. A single frame is limited to 33,177,600 pixels (7680×4320 UHD); some formerly accepted inputs are intentionally rejected. The development compatibility build retains verified legacy fallbacks; validation has a stricter contract. |
| Bundled data | This repo does not include the old distribution’s maps, fonts, catalogs, kernels, or example configurations. Point TOML scenes to compatible assets in the project. The development build also supports `-searchdir` and a companion `share/xplanet` directory. Assets keep their own terms. |

**Left behind:** X11 root-window and window modes, XScreenSaver
integration, legacy Aqua/Finder wallpaper setting, and the built-in
Windows/Cygwin wallpaper backend. The later AppKit wallpaper setter and Swift presenter
are not part of the renderer either. Desktop presentation, background
jobs, installation, and updates belong to
[Xplanet](https://github.com/blogabe/Xplanet), with separate platform
support. On the development compatibility CLI, file mode needs `-output` or
`-transpng`. The old `-fork`,
`-hibernate`, `-idlewait`, `-save_desktop_file`, `-wallpaper_backend`,
`-vroot`, `-window`, `-window-id`, `-window_title`, `-XID`,
`-xscreensaver`, and window `-transparency` do not provide legacy
desktop behavior. The grammar retains 86 legacy spellings, including
retired switches, so old ambiguous abbreviations do not silently
select another option. Transparent PNG output remains. Use a TOML
observer track for an authored path, or `-origin_file` on the development
CLI rather than its unavailable `-XYZ_file` mode.

Full distribution builds are prepared with CSPICE by default. Ordinary
scenes still use built-in ephemerides; only a scene that names an installed
SPICE kernel uses it. No kernel is included. Previously published packages are unchanged.
See [packaging](packaging/README.md) for the native dependencies and checks.

## V2 features

- There is no GPU support. A Metal prototype matched pixels only when most work
  stayed on the CPU, and was then not consistently faster.
- [Warm CPU rendering](docs/warm-cpu.md) reuses bounded decoded textures
  across frames while checking for asset changes.
- [Versioned frame workers](docs/frame-worker.md) support PNG and optional
  raw RGBX. The original one-shot PNG interface is unchanged.
- [Opt-in map quality](docs/map-quality.md) preserves full white and uses
  area resampling in linear light. Standard CPU sampling remains the default;
  see [known differences](docs/known-differences.md) for the twilight correction.
- Write or import [portable scenes](docs/scene-files.md) in TOML.
  Use the one-time importer for legacy `.conf` files; the
  release build does not read them at runtime. JSON remains available
  for tools. [UTC timelines](docs/timelines.md) preview a single frame or
  export a deterministic PNG sequence.
- The [option reference](docs/option-reference.md) exports a checked JSON
  catalogue and generates the installed `xplanet2(1)` manual.
- The [launcher policy protocol](docs/launcher-policy.md) documents the
  versioned policy, reviewed scene receipts, and monthly map preflight.
- The [offline timeline viewer](examples/timeline-viewer/index.html) plays
  selected PNG exports in a browser; see the [viewer guide](docs/timeline-viewer.md).
  The [orrery example](docs/orrery.md)
  draws the built-in ephemeris positions at a selected UTC instant.
- [Reactive scene replay](docs/reactive-scenes.md) demonstrates a verified
  eclipse window switching scenes and then restoring the baseline offline.
  See the [2024 eclipse example](docs/eclipse-2024.md) for a measured rendering case.

## Directory layout

| Path | What belongs there |
| --- | --- |
| `src/scene/runtime/` | Shared scene options, configuration, validation, asset lookup, and assembly. The command adapter owns scheduling and publication. |
| `src/scene/`, `src/astro/` | Body state and camera paths; time, ephemerides, body catalog, and satellite propagation. Tables live beside their models. |
| `src/geometry/`, `src/math/` | Coordinates, view transforms, projections, and the measured 1.6.2 arithmetic rules. |
| `src/render/`, `src/overlay/` | Drawing, lighting, and texture effects; markers, arcs, labels, grids, and satellite presentation. |
| `src/image/`, `src/output/` | Image codecs and palettes; atomic file publication. |
| `native/` | Platform arithmetic, safe file-identity wrappers, and optional CSPICE bindings. |
| `tests/`, `examples/` | Rust regression tests and small programs that exercise the renderer. |
| `reference/` | Portable and Mac parity checks, reference hashes, and table generators. See the [parity guide](reference/README.md). |
| `docs/`, `.github/workflows/` | Architecture, verification, and automated checks. |

The [architecture notes](docs/architecture.md) trace a frame through
these directories and explain where the CLI still owns scene assembly.

## Build and verify

```sh
cargo build --locked --release
cargo test --locked --release --all-targets
python3 -B reference/check-phase0-audit.py target/release/xplanet --seeded-layers --xp2-corrections
```

The parity check generates its own assets and checks decoded
pixels against recorded 1.6.2 hashes and documented corrections. It does not
need the old binary,
stock maps or a GUI session. That comparison uses a development build
because the reference fixtures exercise the legacy parser. For an actual
v2 build that reads TOML at runtime:

```sh
cargo test --locked --release --all-targets --features toml-runtime
cargo build --locked --release --features toml-runtime
target/release/xplanet --scene examples/solid-earth.scene.toml --output earth.png
```

Add `jpeg-turbo-codec` with a compatible libturbojpeg before using JPEG
maps in a scene. Run the suite with the codec and text features you
intend to package, then check the native receipt and paired launcher.
The development build additionally exercises legacy CLI fixtures that
the release CLI does not accept.

To test a particular launcher checkout against this renderer, run the
headless integration smoke test from the renderer directory:

```sh
python3 -B /path/to/Xplanet/tests/v2_cross_repo_smoke.py \
  --renderer target/release/xplanet --require-toml-runtime --require-replay
```

It requires zsh and Python 3.11 or later, uses synthetic assets, and does not
start a desktop job. [Shipping profiles and launcher integration](
.github/workflows/launcher-smoke.yml) tests current renderer code with an
exact public launcher commit on macOS and Linux. Apple silicon runs the
strict TOML profile first in its own checkout at the same renderer SHA,
then the shipping profile, with both required to pass. Intel Mac shipping
and Linux and Windows profiles remain separate. A separate job runs the
same smoke test with the pinned published Linux x64 binary and its matching
launcher commit. Superseded pull request runs are cancelled; pushes to
main and manual runs remain independent.

See the [source layout](docs/architecture.md) for how the renderer is organized.

## License and credit

Xplanet Renderer is offered under the GNU General Public License,
version 2 or (at your option) any later version
(`GPL-2.0-or-later`). See [LICENSE](LICENSE) for version 2 of the
license. Xplanet was created by Hari Nair; see the original project
and the [1.6.2 contributors](https://github.com/blogabe/xplanet-legacy/blob/49f2e7d/AUTHORS).
Retain inherited copyright, attribution, and file-specific notices.
Third-party libraries, data, and assets keep their applicable terms;
this project's license does not grant permission to redistribute them.
