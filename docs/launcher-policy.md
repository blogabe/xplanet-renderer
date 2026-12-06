# Launcher policy protocol

The matching launcher calls **xplanet2 --launcher-policy-v1 PROJECT_ROOT**.
The renderer reads config/launcher.toml as data and validates the entire
file before printing any rows. An absent file selects built-in defaults.
An invalid policy exits nonzero; the launcher does not fall back to legacy
configuration.

The UTF-8 response begins with policy, a literal tab, and 1. Subsequent
newline-terminated rows contain one key and one value separated by a tab.
Values are nonempty and contain no control characters. Required singleton
rows are scene (project-relative TOML path) and live (true or false).
Optional singleton rows are reactive (project-relative TOML path),
transport (one-shot, warm-png, or warm-rgbx), monthly_set, and renderer
(absolute executable path). The watch row can repeat for distinct relative
paths. The launcher rejects unknown fields, invalid values, and a missing
or incompatible header. The renderer and launcher must be tested as a pair.

The previous **--launcher-policy PROJECT_ROOT** interface remains headerless
for existing callers. New launchers use the versioned interface only.

## Monthly Earth map preflight

`--require-fixed-clock` rejects an authored scene without `clock.utc`
when that scene is intended to stay frozen. For an authored desktop,
the launcher verifies the proposed monthly texture
with `--validate --scene SCENE --project-root ROOT [--require-fixed-clock]
--monthly-earth-map maps/SET/FILE.png`. This temporarily substitutes the
candidate for the scene's managed `images/earth.png` texture reference during
validation. The check does not need an existing alias and never changes it.

The monthly job can use `--validate --monthly-earth-map maps/SET/FILE.png
--project-root ROOT` to decode the candidate without checking a scene. Both
forms require a regular contained file without symlinks in the candidate path.

## Distribution check

Build the TOML-only candidate with cargo build --locked --release
--features toml-runtime and package the executable as xplanet2.
The candidate does not accept runtime legacy config for file renders,
validation, or frame-pipe and worker modes. Migrate once with
--import-legacy and use --scene at runtime. The private reference
build without toml-runtime exists to run the existing parity corpus;
it is not the v2 release executable.

The exact-commit launcher smoke workflow builds the TOML-only profile
and requires migration guidance from each disabled route. Locally,
its --reference-1-6-2 flag also compares the imported scene to the
frozen configuration rendered by C++ 1.6.2.

## Reviewed desktop scene

The same release pair supports `--toml-handoff-v1`. It is read-only
with respect to the configured desktop:

- `review PROJECT_ROOT RELATIVE_SCENE` validates the stored TOML
  bytes and emits a canonical JSON schema-2 receipt, with no selection.
- `verify-review PROJECT_ROOT` reads and verifies a candidate receipt
  on standard input before explicit selection.
- `verify PROJECT_ROOT` reads `config/desktop-v2.scene` and checks that
  the selector remains unchanged during verification.

Both verifier forms print just the absolute reviewed scene path and
one newline on success. On failure they print no path and exit nonzero.
The receipt binds the canonical project root, the relative saved TOML
path, the running renderer's canonical location, and bounded
SHA-256, size and file identity stamps for the scene, renderer, and any
explicit SPICE kernels.
A same-path reinstall or replaced file invalidates the stamp even if
the new bytes match. Identity is local to the filesystem and OS;
receipts are not portable or signed. Except for explicitly selected
SPICE kernels, referenced assets are not frozen.
Schema 1 receipts are not upgraded on startup. Review and Apply again.
