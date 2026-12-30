# Launcher policy protocol

The optional [scene resolver](scene-resolver.md) consumes validated scene
fields from the existing policy protocol. It does not replace the reader.

The matching launcher calls **xplanet2 --launcher-policy-v1 PROJECT_ROOT**.
The renderer reads config/launcher.toml as data and validates the entire
file before printing any rows. An absent file selects built-in defaults.
An invalid policy exits nonzero; the launcher does not fall back to legacy
configuration.

The UTF-8 response begins with policy, a literal tab, and 1. Subsequent
newline-terminated rows contain one key and one value separated by a tab.
Values are nonempty and contain no control characters. Required singleton
rows are scene (`stock` or a project-relative TOML path) and live (true or false).
The stock scene requires a live clock; it cannot be combined with a reactive
policy, monthly map set, or project watch paths. Choose an authored scene
(for example `config/xplanet.toml`) to use any of those settings.
Optional singleton rows are reactive (project-relative TOML path),
transport (one-shot, warm-png, or warm-rgbx), monthly_set, renderer
(absolute executable path), placement (signed X and Y pixel offsets,
for example `+300+0`, up to 32,768 pixels per axis), and fit (`contain`).
Placement requires an authored scene and cannot be combined with a reactive
policy. The renderer rejects fit combined with placement or a reactive policy.
The macOS launcher uses one-shot PNG for centered fit even if the policy
requests a warm transport. The watch row can repeat for up to 64 distinct project-relative paths,
each at most 1,024 bytes without whitespace. The launcher rejects unknown fields, invalid values, and a missing
or incompatible header. The renderer and launcher must be tested as a pair.

The previous **--launcher-policy PROJECT_ROOT** interface remains headerless
for existing callers. New launchers use the versioned interface only.

## Monthly Earth map preflight

These read-only checks are available from the command line. The current
launcher does not call them.

`--require-fixed-clock` rejects an authored scene without `clock.utc`
when that scene is intended to stay frozen. To check a proposed monthly
texture against a scene, use
`--validate --scene SCENE --project-root ROOT [--require-fixed-clock]
--monthly-earth-map maps/SET/FILE.png`. This temporarily substitutes the
candidate for the scene's managed `images/earth.png` texture reference during
validation. The check does not need an existing alias and never changes it.

Without a scene, use `--validate --monthly-earth-map maps/SET/FILE.png
--project-root ROOT` to decode the candidate only. Both
forms require a regular contained file without symlinks in the candidate path.

## Distribution and verification

The installed `xplanet2` uses the `toml-runtime` profile. File renders,
validation, frame pipes, and workers do not accept legacy configuration.
Migrate once with `--import-legacy`, then use `--scene`. The development
profile without `toml-runtime` supports the legacy parity corpus; it is
not the release executable.

The 2.0.2 rehearsal used renderer
[`56c71b0`](https://github.com/blogabe/xplanet-renderer/commit/56c71b046dd7a81b0761b9b7901765c3ce2d05b8)
and launcher
[`2232d8d`](https://github.com/blogabe/Xplanet/commit/2232d8dc56b448c5d06da5622a54db3698fe604e).
The published 2.0.2 package instead used renderer
[`2cd2695`](https://github.com/blogabe/xplanet-renderer/commit/2cd26956ea3c83e968ace43ca7f3b2dac564bd9c)
and launcher
[`4465bab`](https://github.com/blogabe/Xplanet/commit/4465bab01dd37a50a42bdd3ffb44005cef6bf98c).
The [launcher verification record](https://github.com/blogabe/Xplanet/blob/main/docs/release-verification.md#qualification-record)
distinguishes rehearsal results from the published archive identity. Use
each assembled archive's `PACKAGE-PINS`, not a moving `main` branch, to
identify the pair and repeat a release check.

[Shipping profiles and launcher integration](../.github/workflows/launcher-smoke.yml)
runs on pull requests and pushes to `main` and can be dispatched manually.
It tests current renderer builds against a pinned launcher, including
migration guidance and replay preview/export. On Apple silicon, the strict
TOML tests, lint, and parity run first with an isolated checkout of the exact
same requested renderer SHA and the runner's Python. The shipping profile
then runs with its original Python and feature settings, even after a strict
failure; the job requires both profiles to pass. A manual exact-SHA dispatch
therefore exercises both Apple silicon profiles. The other platforms and
profiles retain their separate jobs. Only superseded pull request runs are
cancelled; main pushes and manual runs are independent. A separate smoke job checks
the pinned published Linux x64 binary with its recorded launcher. That job is
not a desktop, installer, or other-platform qualification. The same smoke
test can run locally; its optional `--reference-1-6-2` compares an imported
scene to a frozen C++ 1.6.2 render.

## Reviewed desktop scene

The versioned handoff commands are read-only with respect to the configured
desktop. The deployed `--toml-handoff-v1` remains compatible with 2.2.4
launchers: its `review`, `verify-review`, and `verify` operations use
schema-3 receipts binding only scene, renderer, and explicit SPICE kernels.
Ordinary map and overlay files are not pinned by v1; they retain their
normal renderer validation and update behavior. As in 2.2.4, obsolete
schema-2 receipts require a fresh review.

The launcher uses v1 for ordinary Configurator Apply so live assets can
continue to update. The explicit `--fixed-files` review uses
`--toml-handoff-v2` only if the selected executable advertises `handoff.native_dependencies.v2` in
`--capabilities`. This explicitly stronger protocol adds native dependency
binding:

- `review PROJECT_ROOT RELATIVE_SCENE` validates the stored TOML
  bytes and emits a canonical JSON schema-4 receipt, with no selection.
- `dependencies PROJECT_ROOT RELATIVE_SCENE` emits the native dependency
  report for a scene without selecting it.
- `verify-review PROJECT_ROOT` reads and verifies a candidate receipt
  on standard input before explicit selection.
- `verify PROJECT_ROOT` reads `config/desktop-v2.scene` and checks that
  the selector remains unchanged during verification.

Both verifier forms print just the absolute reviewed scene path and
one newline on success. On failure they print no path and exit nonzero.
The receipt binds the canonical project root, the relative saved TOML
path, and the running renderer's canonical location. It binds the scene by
SHA-256 and byte count, so an identical save or restore at that same
location preserves its review. The binary and explicit SPICE kernels
retain both byte and file identity checks; replacing either can invalidate
the review even with identical bytes. File identity is also used to reject
a file changing during verification. Receipts cannot be moved to a different checkout and are not signed.

### Native static-snapshot dependencies (schema 1)

The `dependencies.native.v1` capability identifies exact native dependency
inventory. The distinct `handoff.native_dependencies.v2` capability identifies
schema-4 review and verification. The standalone `--scene-dependencies-v1 --scene PATH --project-root ROOT [--stdin]`
command accepts the same TOML/JSON saved scene or editor draft as the renderer
without requiring desktop config or touching the selection. The dependency report is a JSON object
with `schema_version`, `count`, `total_bytes`, `sha256`, and `entries`. Each entry
has `role`, `scope` (`project` or `installed`), portable relative `path`, and
`sha256` and `size` (null for an absent optional selection). `resolved_path`
is present when a contained project link (including a linked parent directory)
selects a different canonical project-relative path. An absent optional leaf
under a valid linked directory records its resolved missing path and null
`sha256`/`size`, so retargeting the directory changes the receipt.
The report follows the typed scene, native asset resolver, and native selector
and marker parsers, including the actually selected `.tle` or `.omm.csv`,
nested icon/font dependencies, local or stock palette, explicit maps, background,
track, sky-arc files, binary SPKs, classic packed JPL DE, explicit NORAD camera
catalogs, and implicit globe star/font/companion-map
selections. Absent optional files count as selections and appearance invalidates
a static review. Unselected lower-priority orbit catalogs are not hashed.
Unknown/unrepresentable secondary-overlay dependencies are refused. The
receipt stores the report's SHA-256 of compact JSON entries, schema, count,
and total bytes, not the full list, preserving the 16 KiB receipt cap.
The report is bounded to 4096 unique role/path selections, 512 MiB per file (1 GiB for a classic packed JPL DE),
4 GiB total, and 2 MiB of entries JSON. The existing SPK-specific limits still
apply. Identity, link selection and content are rechecked while hashing/parsing and
across validation; changed dependencies refuse verification. External targets,
dangling or cyclic links, special files, and linked installed assets are not
portable static dependencies, even when an existing live 2.2.4 asset lookup
can render outside the project. Identical restored bytes at the same selected
path may preserve a review. Schema-3 receipts are accepted by v1, never by v2;
schema-4 receipts are accepted by v2, never by v1. A failed v2 verification is
not a request to retry with v1. Both protocols retain the executable identity
check, so a replacement executable requires explicit re-review rather than
receipt reuse.

This is an **exact static snapshot**, not authorization to follow indefinitely
changing producer outputs. TotalMarker selectors/catalogs, generated markers,
arcs, cloud and night composites, and monthly image aliases routinely change;
these updates properly invalidate a static byte-bound review. Persistent
managed approval requires a distinct producer-identity and path policy,
current native validation, and separate lifecycle tests; it is not supported by
this capability. Do not select or replace a managed live desktop on this basis.
The report does not lock files against later writes or eliminate the time gap
between verification and a subsequent render. A pack/replay consumer must
recheck the report across the operation and refuse unproven changes; it may not
turn a snapshot digest into a generic trusted-path exemption.
