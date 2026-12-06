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
as public assets. A release-candidate assembly rejects known private staging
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
and the archive timestamp (default zero) from `PACKAGE-PINS`. This recipe
defines the archive format going forward; it does not claim to recreate past
archive bytes or produce byte-identical binaries across toolchain versions.

On macOS, extract the resulting source and run
`sh build-package.sh /absolute/staging/path` with the Command Line Tools,
Rust, pkgconf, FreeType, and libjpeg-turbo. The packaged build targets macOS
15.0 and installs `xplanet2(1)` under `share/man/man1`; the standalone presenter has its own target. The source build can
enable CSPICE separately with `sh build-with-cspice.sh` and a toolkit provided
by the user; the ordinary package contains neither the toolkit nor kernels.

For Windows, use both target build recipes in the matching release’s Windows
native source supplement. It records the x64 GNU and ARM64 gnullvm target
sysroots and the Rust/LLVM-MinGW/Zig and native-library inputs and accompanies
the portable ZIPs. That supplement and a separate native runtime check are
required before making a Windows binary qualification claim. This assembler
does not build Windows or Linux binaries and does not change the supported
platforms or installer defaults.
