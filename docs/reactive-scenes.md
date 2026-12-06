# Reactive scene replay

The offline Rust example selects an authored scene for an explicitly supplied
instant. An active, verified eclipse can select a separate scene; after its
window ends, the baseline is selected again. The program does not read the
computer's clock, track a current scene between runs, watch a feed, send
notifications or change the desktop.

```sh
cargo run --locked --example reactive_scene -- \
  examples/reactive/synthetic-policy.json --at 2028-01-01T12:00:00Z
cargo run --locked --example reactive_scene -- \
  examples/reactive/synthetic-policy.json --at 2028-01-01T13:00:00Z \
  --output baseline-after.png
```

The sample is **synthetic** and is not an eclipse forecast. Both commands emit
a JSON decision; only an explicit `--output` renders one PNG, using the
selected [authored scene](scene-files.md) at the replay instant and its fixed
random seed. A selected scene that cannot render is an error, not an invisible
override failure. Rendering preserves any last successful output on errors.

## Rules

- Policies are at most 64 KiB of JSON or TOML and have `schema_version: 1`,
  `baseline` and an `events` list of at most 128 records. Events have a
  unique lowercase ASCII slug `id`, `kind: "eclipse"`, a `scene` path,
  a signed 16-bit integer `priority`, `start_utc`, `end_utc` and
  `evidence`. Scene names are portable relative TOML or JSON paths; a selected
  scene that resolves outside the policy directory is refused.
- Whole-second UTC input is required (1900 to 9999). An event applies at its
  exact `start_utc`, but not at `end_utc`. No ambient clock, local time
  zone or display restart is involved.
- Evidence is either `{"state":"unverified"}` or `{"state":"verified",
  "verified_utc":"…","expires_utc":"…"}`. Unverified records never
  activate. Verified evidence only applies from `verified_utc` inclusive
  to `expires_utc` exclusive. A policy may contain historical or future
  events; replaying a time cannot use evidence verified after that time.
  The validity window is supplied by the trusted local importer or author,
  not extrapolated from an imagery receipt.
- Eligible overlaps are resolved by highest priority, then smallest
  ASCII event ID. Input order cannot select the winner. The report names
  the selected event (or null) and gives reasons for in-window events
  excluded by their evidence. No event sets an implicit output path.

This is a replay foundation, not a live eclipse alert. An assertion in a
local policy is not proof of astronomical validity. Before any automatic
reaction in the launcher, connect separately validated eclipse forecasts,
pin the source snapshots for replay, and decide how a desktop shows or
dismisses the reaction. Quake ripples, Kp-driven aurora intensity and
provider-to-policy conversion are separate, unimplemented slices.

## Presenter frames

The renderer's live frame form is
`xplanet2 --frame-pipe WIDTHxHEIGHT --reactive POLICY.toml`. It chooses a
scene at each request using the current UTC clock. Use `--at UTC` only
for deterministic replay or testing. Scene paths in the policy are
relative to the policy file. The launcher can opt in with
`desktop.reactive_policy` in its optional TOML. It reevaluates at the
desktop refresh cadence; it does not fetch or certify an event feed.

A policy may use TOML with `schema_version`, `baseline` and
`[[events]]` entries. Each `[events.evidence]` table has the same fields
shown above. Scene files may be authored TOML or machine JSON. With no
active verified event the baseline renders. If the selected scene fails
to render, no frame is emitted.
