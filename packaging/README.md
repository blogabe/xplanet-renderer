# Assemble the Xplanet release source

This recipe combines a pinned renderer commit with the macOS presenter and
license files from a pinned [launcher](https://github.com/blogabe/Xplanet)
commit. It omits the launcher’s maps, management scripts, and Configurator.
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
  crate sources, nested license notices and the generated notice inventory.
  The output assigns a single-version crate its bare name and a crate with
  multiple locked versions its name and version. It writes sorted checksum
  JSON. Input directory naming (`cargo vendor --versioned-dirs` versus
  default) and checksum JSON formatting do not change the archive.
  It derives the bundled FreeType/libpng include header from the vendor-verified
  upstream prebuilt file; no undocumented manual vendor overlay is required.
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
  --stock /path/to/reviewed-stock.tar.gz --stock-sha256 "$stock_sha256" \
  --vendor /path/to/vendor --version "$version" --status release_candidate \
  --output "/path/to/output/xplanet-${version}-source.tar.gz"
```

Omit `--status release_candidate` for local verification. The command writes
one archive and prints its SHA-256; it does not upload, tag, or install
anything. Archive entries are sorted and their ownership, modes, and times
normalized. For a byte-for-byte repeat, record Python and zlib versions along
with both commits, the stock digest, the vendor source-tree digest,
and the archive timestamp (default zero) from `PACKAGE-PINS`. To prepare
the final bytes, assemble with `--status release` before qualification and
test that exact archive; don't change the status or rebuild an already
qualified archive just before publishing. This recipe
defines the archive format going forward; it does not claim to recreate past
archive bytes or produce byte-identical binaries across toolchain versions.

On macOS, extract the resulting source and run
`sh build-package.sh /absolute/staging/path` with the Command Line Tools,
Rust, pkgconf and libjpeg-turbo. The packaged build targets macOS
15.0 and installs `xplanet2(1)` under `share/man/man1`; the standalone presenter has its own target. The source build can
enable CSPICE with `CSPICE_LIB_DIR=/absolute/toolkit/lib sh build-package.sh
/absolute/staging/path --with-cspice`, or use `sh build-with-cspice.sh` for
a local developer build with Homebrew dependencies. The ordinary package
contains neither the toolkit nor kernels.

The shipping feature set selects the FreeType source bundled in the
lockfile-pinned `freetype-sys` crate (FreeType 2.13.2 at this pin).
The macOS formula no longer needs to select the user's installed FreeType;
it still needs pkgconf and libjpeg-turbo. Use
`sh package-features.sh standard aarch64` (or `x86_64`) for portable native
release recipes so the same bundled feature and architecture-dependent FMA
selection are applied. Linux and Windows still require their own target
sysroots, native JPEG/zlib build inputs and ABI tests. The assembled archive
carries the nested FreeType, libpng and zlib source notices.

For Windows, use both target build recipes in the matching release’s Windows
native source supplement. It records the x64 GNU and ARM64 gnullvm target
sysroots and the Rust/LLVM-MinGW/Zig and native-library inputs and accompanies
the portable ZIPs. That supplement and a separate native runtime check are
required before making a Windows binary qualification claim. This assembler
does not build Windows or Linux binaries and does not change the supported
platforms or installer defaults.


## Verify a release pair

The **Shipping profiles and launcher integration** workflow runs on renderer
pull requests and main pushes with the full public launcher revision in
`packaging/ci-launcher-revision`. A manual run can override that exact commit;
choose the candidate renderer revision and the paired launcher before cutting
a release. The workflow builds and exercises standard ARM64 and dispatched-FMA
x86-64 renderer features, macOS CSPICE linkage and the actual paired macOS
helper in headless mode. It checks marker glyph placement, including the
crowded Apollo 11 fixture, and records that scene's decoded-pixel digest.
Linux exercise of the shared bundled profile is not a Windows GNU or
gnullvm link or guest test. A green run does not qualify the release archives,
native ABI floors, Windows runtime, or a live desktop.

In the release verification record, name both **full** source commits and the
SHA-256 digests of the final source archive, stock input, and each final
binary archive. Repeat assembly from the same pins with a second vendoring
layout, compare digests, and qualify the exact outputs separately. Keep older
qualified and published bytes immutable; don't point the tap at a missing or
unchecked URL.
