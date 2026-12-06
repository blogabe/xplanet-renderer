# Renderer option reference

Use `xplanet2 --dump-schema` for a versioned JSON catalogue of renderer
commands and keywords or `xplanet2 --generate-man` to write the same
reference as a roff man page:

```sh
xplanet2 --generate-man > xplanet2.1
man ./xplanet2.1
```

The repository also carries the [JSON catalogue](xplanet.schema.json)
and [generated man page](man/xplanet.1). They cover canonical legacy CLI
options and aliases, supported exact switches and command modes, body
configuration keywords and families, marker/arc/satellite/SPICE and
scattering keywords, and portable scene fields. Retired options are listed
explicitly rather than being presented as supported.

Treat this schema as a discovery and editor reference, not as validation
of a particular value, current assets, or a build's optional capabilities.
Use `xplanet2 --validate --scene FILE.toml` to inspect the actual
release input. Bare legacy validation is for the development build.
The catalogue is shared across builds; `group_applicability` labels
compatibility-only sections instead of removing them. A legacy status
does not imply support by the release CLI or the importer. The catalogue's
own `schema_version` is separate from the authored scene version.

See the [launcher policy protocol](launcher-policy.md#monthly-earth-map-preflight)
for the fixed-clock and monthly-texture preflight forms.

For maintainers: describe a new option in
[`reference/option-metadata.tsv`](../reference/option-metadata.tsv).
The generator checks the names against the current parser declarations.
When the grammar changes, run:

```sh
python3 -B reference/generate-option-reference.py
python3 -B reference/generate-option-reference.py --check
python3 -B reference/test-option-reference.py
```

The generator refuses unregistered names, stale rows, and known legacy
options with no matching parser path. CI checks that the tracked JSON and
man page are byte-for-byte regenerated outputs. This does not install a
man page or configure any package manager.
