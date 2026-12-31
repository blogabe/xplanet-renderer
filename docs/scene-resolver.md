# Scene resolver, protocol 1

The optional `--resolve-scene-v1` command returns a read-only scene choice.
It does not render, select or apply a scene, write a receipt, find or launch
another binary, or manage desktop processes.

The launcher must first select its trusted bound policy reader, obtain and
validate the existing `--launcher-policy-v1 PROJECT_ROOT` rows, and select
the renderer executable using its own installation and binding rules. Invoke
the resolver on **that selected executable** (not necessarily the policy
reader), passing only the validated scene-related fields as separate arguments:

```text
xplanet2 --resolve-scene-v1 PROJECT_ROOT --scene STOCK_OR_RELATIVE --clock live|scene [--reactive RELATIVE] [--at UTC] [--configurator]
```

- `--scene` takes the literal `scene` row (`stock` or a project-relative TOML
  path). `--clock live` corresponds to `live=true`, and `--clock scene` to
  `live=false`.
- Include `--reactive` only for a reactive policy row. `--at UTC` is the
  preview's explicit UTC instant, with the usual authored-frame format
  `YYYY-MM-DDTHH:MM:SSZ`. The two options, if present, must appear in this
  order. `--configurator` is exclusive with `--at` and is for an editor
  seeking an unselected recovery draft.
- Renderer discovery, policy validation and all non-scene policy fields
  (including binding, placement, fit, transport, watch paths and schedule)
  remain the launcher's responsibility. The resolver does not read a second
  launcher policy, infer a renderer from that policy, or relax its validation.

## JSON result

Negotiate this command using the `scene_resolver: 1` field of
[capabilities schema 1](capabilities.md). Missing or unsupported capability
means the caller must use its existing compatible path. The output is one
newline-terminated JSON object with `schema_version: 1`. A successful
resolution exits zero and has `status: "resolved"`:

| Field | Meaning |
| --- | --- |
| `kind` | `stock`, `authored`, `reviewed`, or `reactive`. |
| `project_root` | Absolute selected scene root. For stock this is the selected executable's real packaged `share/xplanet` directory; for other modes it is the real project root. |
| `scene` | Absolute regular, unlinked TOML scene path, or null in reactive mode. |
| `reactive_policy` | Absolute regular, unlinked policy path for reactive mode; otherwise null. |
| `base_scene` | Project policy's unselected base scene path for reactive editing; otherwise null. This is not a render selection and need not exist. |
| `clock` | Object with `mode` equal to `live`, `scene`, or `at`. Only `at` includes the explicit `utc` string. |
| `selection_sha256` | SHA-256 of exact, verified selector bytes for reviewed scenes; otherwise null. |

### Path strings

All path fields use native absolute UTF-8 spelling rooted in the real
directory returned by the filesystem. On Windows, protocol 1 preserves the
extended-length namespace returned by Rust's filesystem canonicalization:
for example, `\\?\C:\project\config\scene.toml` for a drive path, or
`\\?\UNC\server\share\project\config\scene.toml` for a UNC path. Other
canonical Windows volume spellings are preserved, too. The separators are
native backslashes. These examples show decoded JSON strings, not the JSON
escape sequences.

Treat these strings as opaque native paths; pass them as separate arguments
without removing the extended prefix, converting separators, or folding
case. This preserves UNC and long paths and avoids changing the meaning of
Windows path components with special names or trailing spaces/periods.
For selection rechecks, compare the exact decoded field strings returned
by this protocol. For an existing path supplied by the caller, compare its
filesystem identity or canonicalize into the same native namespace; do not
compare to a plain drive/UNC string with a different prefix (for example,
Python's usual `C:\project\...` spelling). Do not use lexical path equality
as a substitute for receipt verification. Unselected `base_scene` and
`draft_scene` anchors can be nonexistent, so a caller must not require them
to resolve or treat their spelling as proof of file identity. Non-UTF-8 or
control-character paths are refused rather than converted lossily.

### Selection and rendering

A valid reviewed receipt takes precedence over an ordinary or reactive
policy. The selected renderer verifies the actual schema using the
appropriate existing handoff contract (schema 3 or schema 4), with no
fallback on failure. The selector is captured, verified, and rechecked for
changes during this operation. Callers must still rerun verification and
compare kind, scene, root, and selection digest before and after rendering
to protect the existing preview publication contract. A digest alone is not
authority and does not freeze changing ordinary assets.

For a frame-pipe render of stock, authored, or reviewed choices, callers
use `--frame-pipe scene --scene` and `--project-root`, plus `--live` for
`clock.mode = live` or `--at UTC` for `clock.mode = at`. Omit clock switches for `clock.mode = scene`;
the renderer then enforces the scene's own fixed clock. Reviewed scenes
default to that fixed clock even when the policy requested live rendering.
For reactive choices, pass `--reactive` with the policy and optionally
`--at UTC`; the renderer reevaluates the policy and chooses an event scene
on each frame. It resolves that scene relative to the policy directory.
Do not pass the base scene as a frame input.

This is selection, not full scene/asset validation. Ordinary authored and
reactive inputs are checked for a usable unlinked path; render and validation
commands retain their existing semantic checks.

## Refusals and draft recovery

An invalid selected receipt never results in a different render choice.
For ordinary callers a refused choice exits nonzero and emits
`{"schema_version":1,"status":"refused","reason":"..."}`, with no scene
path. Reason tags distinguish `project_config`, `legacy_selection`,
`stock_scene`, `scene_path`, `reactive_policy`, `invalid_receipt`,
`stale_review`, `scene_contents`, `renderer_executable`,
`scene_dependencies`, `spice_kernels`, `native_dependencies`,
`selection_changed`, and `verification_failed`. A consumer should fail
closed on an unfamiliar reason, status, or schema.

Only when `--configurator` is supplied and the reviewed selection cannot
be verified, the command may exit zero with `status: "recovery"`, the
same reason tag, the project root and a `draft_scene` path. That draft
is the real ordinary project policy base (if usable), otherwise the
project's `config/configurator-start.scene.toml` anchor. Neither is
taken from untrusted receipt metadata. This result is editor context only:
it is not renderable approval, carries no reviewed identity, and does not
write or clear the current selection. The editor must review and explicitly
Apply the chosen scene again.

Malformed invocations, inaccessible input and protocol I/O errors may
instead exit nonzero without JSON, with a diagnostic on standard error.
Treat these as refusals, never permission to substitute a scene.

The existing policy and handoff commands, standalone renders, and all
launcher call sites remain unchanged. The new command is intended for a
future launcher to negotiate explicitly.
