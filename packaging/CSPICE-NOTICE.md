# NASA/JPL CSPICE

Full Xplanet renderer builds link the static N0067 CSPICE library from
NASA/JPL's Navigation and Ancillary Information Facility (NAIF). The
CSPICE Toolkit and its documentation are separate from Xplanet, and
no SPICE kernels are included. Consult the
[NAIF Toolkit rules and disclaimer](https://naif.jpl.nasa.gov/naif/rules.html)
and the [official toolkit downloads](https://naif.jpl.nasa.gov/naif/toolkit.html).
NAIF does not support third-party builds of Xplanet.

The portable build fetches the pinned upstream toolkit and compiles the
C library for the selected target. It changes only the build's copied
`SpiceZpl.h` platform selection; the original archive is not mirrored.
See `cspice-source.sha256` and `prepare-cspice.sh` for the exact input
and local change. Before publishing linked portable binaries, record
the distribution/export determination and carry forward the applicable
upstream notices and corresponding-source instructions.
