# Renderer capabilities

Run `xplanet2 --capabilities` with no arguments. On success the renderer
prints one JSON object to standard output and exits zero. The report is
about the binary, not a launcher installation, a live scene, or a running
desktop job. It does not open a scene or load ephemeris kernels.

## Schema 1

| Field | Type | Meaning |
| --- | --- | --- |
| `schema_version` | Integer | Always `1` for this schema. |
| `version` | String | Renderer package version. |
| `profile` | String | `toml-runtime` for the authored runtime; `development-compatibility` for the development build. |
| `codecs` | Array of strings | Compiled map codecs, named as in the version banner: `PNG`, `GIF`, `PBM` (Netpbm), `JPEG`, and `TIFF`. This is not an output format list. |
| `freetype` | Boolean | FreeType text support is compiled in. |
| `cspice.compiled` | Boolean | CSPICE support is compiled in. |
| `cspice.version` | String or null | Toolkit version if available; null if not compiled in or the version probe failed. |
| `tle_catalog_ids` | Array of strings | Additional TLE catalogue ID formats accepted. Schema 1 reports `Alpha-5`; numeric IDs remain supported. |
| `frame_pipe` | Integer | Frame pipe protocol level. |
| `authored_frame_worker` | Integer | Authored frame worker protocol level. |
| `display_label_scale` | Integer | Display label scale protocol level. |

Consumers should check `schema_version` and ignore unrecognized keys in a
known schema. Older binaries can still be inspected with `--version`.
The version banner retains its existing feature lines for those callers.
Use scene validation separately to verify scene assets and required
capabilities. The inventory includes no local paths or runtime settings.
