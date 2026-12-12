# Offline orrery example

The renderer includes an offline example to export two views of the solar
system at an explicit UTC timestamp. It needs no maps, external data, optional
image codecs, desktop helper, or network. Run it from the renderer checkout:

```sh
cargo run --locked --example orrery -- 2026-12-04T03:02:00Z > orrery.svg
cargo run --locked --example orrery -- 2026-12-04T03:02:00Z --positions > positions.tsv
```

The SVG separates the inner and outer planets so the two scales are legible.
Each includes the Sun at its origin. Both use a linear AU scale within the
panel; compare distances across panels using their individual scale bars.
Grid circles are distances in the projected plane, not orbital tracks. Planet
dots and label positions are illustrative and not scaled to body size. Labels
may move or fall back to the marker's tooltip rather than moving a planet's
center. The SVG is static, self-contained and uses no scripts. The TSV
retains all three coordinates, including Z.

The positions are the existing Xplanet analytic model's heliocentric J2000
equatorial centers in AU, viewed orthographically from +Z with +Y up and +X
right. This is not Earth sky or an ecliptic view. Earth uses the model's
Earth–Moon barycentric solution. There is no light-time correction, new
dynamical model, moon or dwarf-planet layer, or predicted observing
circumstance. The example accepts whole UTC seconds in years 1900 through
2100 as a display window, not a claim of uniform scientific accuracy
over that span.

The offline test compares all nine centers at two fixed timestamps to
macOS Apple-silicon Homebrew Xplanet 1.6.2's default `-print_ephemeris`
output, stored in
[`examples/orrery/compat-positions.tsv`](../examples/orrery/compat-positions.tsv).
The test allows 2e-9 AU for reported precision and arithmetic differences;
this is a compatibility comparison, not an independent accuracy estimate.
