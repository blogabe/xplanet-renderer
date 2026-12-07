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

**Release hold:** The upstream Toolkit designation does not establish the
export status of an Xplanet binary. NAIF's rules distinguish bundling
Toolkit modules with a tool from mirroring the unmodified Toolkit. They do
not settle GPL compatibility for this statically linked distribution.
Before distributing a linked binary, document the project's own export
determination and the basis for satisfying both sets of terms. Verify
which upstream notices and exact corresponding source/build inputs must
accompany the binary. Do not invent an SPDX identifier or assume that
dynamic linking would settle the issue. Source builds from a separately
obtained Toolkit are a distinct distribution path and must not be
described as prebuilt linked downloads.
