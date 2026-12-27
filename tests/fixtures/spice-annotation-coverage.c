/* SPDX-License-Identifier: GPL-2.0-or-later
 * Synthetic (not flight data) SPK coverage fixtures.
 * Run with a local CSPICE N0067 build:
 * cc spice-annotation-coverage.c -I /path/to/cspice/include \
 *    /path/to/cspice/lib/cspice.a -lm -o make-fixtures
 * ./make-fixtures (run in the desired fixture directory).
 */
#include "SpiceUsr.h"

static void segment(SpiceInt handle, SpiceInt target, SpiceInt center,
                    SpiceDouble start, SpiceDouble stop, const char *name) {
    SpiceDouble states[2][6] = {
        {1000., 2000., 3000., 0.001, 0.002, 0.003},
        {1000., 2000., 3000., 0.001, 0.002, 0.003}
    };
    spkw08_c(handle, target, center, "J2000", start, stop,
             name, 1, 2, states, start, stop - start);
}

int main(void) {
    SpiceInt handle;
    spkopn_c("spice-annotation-target.bsp", "SYNTHETIC TARGET", 0, &handle);
    /* Known signed NAIF ID, arbitrary state. Narrow span around J2000. */
    segment(handle, -32, 399, -43200., 43200., "SYNTHETIC NARROW TARGET");
    spkcls_c(handle);
    spkopn_c("spice-annotation-reference.bsp", "SYNTHETIC REFERENCE", 0, &handle);
    /* Known signed target with broad coverage; narrow Earth-to-Sun chain. */
    segment(handle, -32, 399, -172800., 172800., "SYNTHETIC WIDE TARGET");
    segment(handle, 399, 10, -43200., 43200., "SYNTHETIC NARROW REFERENCE");
    spkcls_c(handle);
    spkopn_c("spice-annotation-gap.bsp", "SYNTHETIC GAP", 0, &handle);
    segment(handle, -32, 399, -43200., -21600., "SYNTHETIC EARLY");
    segment(handle, -32, 399, 21600., 43200., "SYNTHETIC LATE");
    spkcls_c(handle);
    return 0;
}
