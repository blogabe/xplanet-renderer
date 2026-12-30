# Assemble the Xplanet release source

This recipe combines a pinned renderer commit with the macOS presenter and
license files from a pinned [launcher](https://github.com/blogabe/Xplanet)
commit. Pass `--include-wayland` to include the shared Linux Wayland presenter
from the same pin (recorded as `linux_wallpaper=wayland` in PACKAGE-PINS).
The old `--include-plasma` name is an alias for the new selection; use older
release recipes to reproduce their original archives. The source archive is
not a complete launcher installation: it omits the launcher’s maps,
management scripts, Configurator, and Windows wallpaper helper. Portable
packages obtain their presenter and launcher files from the launcher checkout.
Both input commits must be resolvable in their public repositories before a
release ships. The attached source archive is not GitHub’s automatic source
snapshot.

## Inputs

- Git and Python 3.11 or newer, the two local clones, and each **full public
  commit ID**. Use a renderer commit that contains this recipe and whose
  Cargo package version matches the requested release. The paired launcher
  commit is a separate pin even when its presenter is unchanged.
- The directory produced by `cargo vendor --locked /absolute/path/to/vendor`
  in a clean checkout of that exact renderer commit, using the recorded Rust
  toolchain. The first vendoring run normally needs crates.io access. Keep
  the directory basename `vendor` if you also need to use Cargo’s printed
  source-replacement example. The assembly checks the locked package checksum
  recorded by Cargo and each vendored file’s checksum; generate this input
  with Cargo from the registry, not from an untrusted directory. It keeps
  crate sources, nested license notices, and the generated notice inventory.
  The output assigns a single-version crate its bare name and a crate with
  multiple locked versions its name and version. It writes sorted checksum
  JSON. Input directory naming (`cargo vendor --versioned-dirs` versus
  default) and checksum JSON formatting do not change the archive.
  It derives the bundled FreeType/libpng include header from the vendor-verified
  upstream prebuilt file; no undocumented manual vendor overlay is required.
- The original FreeType 2.15.0 source archive from the
  [FreeType project](https://sourceforge.net/projects/freetype/files/freetype2/2.15.0/).
  Its exact checksum is in `packaging/freetype-source.sha256`; assembly copies
  the unmodified archive and the upstream license notices. Update this pin
  when a newer source release is required for security.
- A separately reviewed stock data tarball and its independently recorded
  SHA-256. Its root contains `STOCK-SHA256SUMS`, `ASSET-CREDITS.md`,
  `default.scene.toml`, `earth.scene.toml`, and all stock data, not an
  enclosing directory. The manifest must list every regular file except
  itself, with a two-space separator, and the credits must retain the source
  and redistribution terms. Provide the approved stock tarball as a release
  input, not a working installation or another assembled source archive.

The source and launcher trees are reproducible from the public Git commits,
and the crate sources from the pinned lockfile. The stock data still requires
an independent reviewed input; this recipe does **not** regenerate maps,
port legacy data, or establish redistribution rights. Until the reviewed
stock input and its provenance are made public, the full archive is not
independently rebuildable from public inputs. Once reviewed, the stock input
can accompany the assembled source as a separate, checksum-listed
`xplanet-VERSION-stock-source.tar.gz` asset on the same GitHub release.
It does not need its own repository or version. Publish its SHA-256 in
the release manifest and use that same digest in `PACKAGE-PINS`. Do not retitle private inputs
as public assets. Release and release-candidate assembly reject known private staging
markers, which is a sanity check, not a substitute for per-asset review.

## Build the archive

Use a new output path. For a reviewable release candidate:

```sh
python3 packaging/assemble-source.py \
  --renderer /path/to/xplanet-renderer --renderer-commit "$renderer_commit" \
  --launcher /path/to/Xplanet --launcher-commit "$launcher_commit" \
  --include-wayland \
  --stock /path/to/reviewed-stock.tar.gz --stock-sha256 "$stock_sha256" \
  --vendor /path/to/vendor --freetype-source /path/to/freetype-2.15.0.tar.xz \
  --version "$version" --status release_candidate \
  --output "/path/to/output/xplanet-${version}-source.tar.gz"
```

Omit `--status release_candidate` for local verification. The command writes
one archive and prints its SHA-256; it does not upload, tag, or install
anything. Archive entries are sorted and their ownership, modes, and times
normalized. For a byte-for-byte repeat, record Python and zlib versions along
with both commits, the stock and FreeType digests, the vendor source-tree digest,
and the archive timestamp (default zero) from `PACKAGE-PINS`. To prepare
the final bytes, assemble with `--status release` from the merged public pins
before qualification and test that exact archive; don't change the status or rebuild an already
qualified archive just before publishing. This recipe
defines the archive format going forward; it does not claim to recreate past
archive bytes or produce byte-identical binaries across toolchain versions.

On macOS, extract the resulting source and set `CSPICE_LIB_DIR` to the
directory with a trusted static `libcspice.a` (for Homebrew, use
`$(brew --prefix cspice)/lib`). Run
`sh build-package.sh /absolute/staging/path` with the Command Line Tools,
Rust 1.100.1 or newer, pkgconf, and libjpeg-turbo. Rust 1.100.1 is the supported floor tested by CI. The package enables CSPICE by default and
still accepts `--with-cspice` for older tap recipes. For diagnostics
without CSPICE, build a standalone binary with Cargo rather than using
the installer, so package feature records always match the installed
renderer. Previously published recipes and assets are unchanged. No kernel is
downloaded or installed.

For portable builds, fetch the N0067 [official toolkit input](CSPICE-NOTICE.md)
for the platform and use `CC` and `AR` for the selected target:
`sh prepare-cspice.sh ARCHIVE /absolute/new/library-directory linux`
(or `windows`). The script verifies the input hash, builds source, and
does not run upstream utilities. Set `CSPICE_LIB_DIR` to the resulting
directory and use `sh package-features.sh ARCH` for the full Cargo feature
set. Build for the same ABI as the renderer and check native dependencies
after linking. With the target compiler, linker, Cargo sysroot, and pinned
native libraries configured, run `sh packaging/build-portable-renderer.sh TARGET`
from the extracted source. This produces the full Rust executable and checks
it for build paths before packaging. For the staged Windows build, LLVM-MinGW builds CSPICE
for the UCRT on both architectures; Windows x64 uses Zig for the final
GNU link and Windows ARM64 uses LLVM-MinGW for the final gnullvm link.
For Windows ARM64, build the static unwinder from the [pinned LLVM source
archive](https://codeload.github.com/llvm/llvm-project/tar.gz/6532c21545b74e8dbc62183785d397da73e2442e)
with the matching LLVM-MinGW 20261202 toolchain, CMake, and Python 3.12+:
`sh packaging/build-windows-arm64-unwind.sh LLVM_SOURCE_TAR LLVM_MINGW_PREFIX NEW_OUTPUT_DIR`.
The recipe verifies the archive checksum and compiler revision, remaps the
library's diagnostic locations, and leaves the original toolchain untouched.
Set `XP_RELEASE_ARM64_UNWIND_DIR` to that output directory for the ARM64
renderer build. Record the library digest and include its license in the
native source supplement; verify the final PE and native behavior again.
On Linux and Windows the target computer should need no CSPICE installation. Record the upstream notices
and review distribution/export terms before publishing.

The package links the pinned FreeType source rather than system FreeType.
Portable builds disable optional Brotli/bzip2/HarfBuzz/PNG/zlib linkage
inside FreeType; embedded PNG font strikes are not available. PNG maps
and images remain supported. Runtime FMA dispatch remains x86-64 only.

For Windows, use both target build recipes in the matching release’s Windows
native source supplement. It records the x64 GNU and ARM64 gnullvm target
sysroots and the Rust/LLVM-MinGW/Zig and native-library inputs and accompanies
the portable ZIPs. That supplement and a separate native runtime check are
required before making a Windows binary qualification claim. This assembler
does not build Windows or Linux binaries and does not change the supported
platforms or installer defaults.


## Check final binaries for build paths

Use the release builders, not a plain `cargo build`, for published bytes.
They discard inherited Rust flags and remap the checkout, build, and Cargo
paths before invoking Cargo. The macOS builder also checks the Swift helper.
Do not regenerate or alter a candidate after it passes qualification.

After extracting the final archives into a fresh directory, run
`sh packaging/check-release-paths.sh FILE ...` from the pinned renderer
checkout on each renderer and native helper. Set `XP_RELEASE_SCAN_ROOT`
to the original build workspace when it is known. Scan the actual executable
installed by the Homebrew qualification too. A hit fails the gate without
printing the embedded path. Do not include debug-symbol sidecars unless they
are independently checked. The offline test
`sh packaging/test-release-paths.sh` checks known leaks and paths with spaces.
`sh packaging/test-release-profile.sh` checks that cross-builds use the profile
of their target.

## Verify a release pair

The **Shipping profiles and launcher integration** workflow runs on renderer
pull requests and main pushes with the full public launcher revision in
`packaging/ci-launcher-revision`. A manual run can override that exact commit;
choose the candidate renderer revision and the paired launcher before cutting
a release. The workflow builds and exercises static CSPICE on macOS (Apple silicon and Intel)
and Linux, dispatched FMA on x86-64, and the actual paired macOS
helper in headless mode. It checks marker glyph placement and records a
crowded stock scene's decoded-pixel digest. A native Windows x64 GNU job
compiles and runs the shipping features and native source pins. It uses
the hosted MinGW GCC environment rather than the portable release's exact
Zig/MinGW sysroot. This does not build or run Windows ARM64 gnullvm.
The separate **Published Linux x64 pair / replay** job downloads the
current pinned release archive, verifies its SHA-256 and source pins,
then runs the replay smoke test against its renderer. Neither job replaces
qualifying all release archives, native ABI floors, Windows runtime, or a
live desktop.

In the release verification record, name both **full** source commits and the
SHA-256 digests of the final source archive, stock input, and each final
binary archive. Repeat assembly from the same pins with a second vendoring
layout, compare digests, and qualify the exact outputs separately. Keep older
qualified and published bytes immutable; don't point the tap at a missing or
unchecked URL.
