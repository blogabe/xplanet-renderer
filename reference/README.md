# Renderer parity and regeneration

These checks use the Apple-silicon Homebrew build of Xplanet 1.6.2 as
the pixel reference. They are independent of desktop, installer, and
publisher tests. Use Python 3.11 or newer and the Rust toolchain in CI.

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
hashes for those cases. The explicit XP2 correction mode requires the
corrected outputs and does not accept the old platform exceptions.
No old binary, fonts, private maps, or GUI are required.

## Strict TOML runtime check

The distribution-profile test lane exercises authored scenes, the legacy
importer, optional map inputs, the native receipt, and frame transport
without opening the legacy render CLI. On Apple silicon, CI also runs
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

This complements, rather than translates, the entire legacy gate.
Explicit pixel centering, stepped origin files and legacy invalid-option
fallbacks are not verified as TOML equivalents. The strict receipt does
not qualify the Intel, Linux or Windows pixel results or the optional
JPEG, FreeType and CSPICE integrations.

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
  --oracle "$oracle" --seeded-layers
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
