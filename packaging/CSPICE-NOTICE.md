# NASA/JPL CSPICE

Full Xplanet renderer builds link the static N0067 CSPICE library from
NASA/JPL's Navigation and Ancillary Information Facility (NAIF). The
CSPICE Toolkit and its documentation are separate from Xplanet, and
no SPICE kernels are included. Consult the
[NAIF Toolkit rules and disclaimer](https://naif.jpl.nasa.gov/naif/rules.html)
and the [official toolkit downloads](https://naif.jpl.nasa.gov/naif/toolkit.html).
NAIF does not support third-party builds of Xplanet.

The portable packages build CSPICE from pinned NAIF Toolkit sources;
they do not mirror the original Toolkit archive. See
`cspice-source.sha256` and `prepare-cspice.sh` for the source checksums
and platform-specific build steps. NAIF's export designation for its
Toolkit does not extend to Xplanet. Redistribution remains subject to
the NAIF terms and applicable export requirements.
