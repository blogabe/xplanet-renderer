# GPU support

Xplanet Renderer uses the CPU. It has no GPU switch or GPU build
feature. The desktop presenter displays rendered frames separately;
it does not accelerate the renderer.

An Apple Metal prototype tested two ways to accelerate Earth rendering.
Moving geometry and shading to single-precision shaders made some
frames faster but changed their pixels. A hybrid path kept sensitive
geometry and arithmetic on the CPU and matched the tested globe and
Lambert frames exactly, but did not deliver a consistent end-to-end
speedup. Those experiments do not establish parity for other bodies,
overlays, transparent output, or platforms.

Any future backend must match decoded pixels, including alpha where
applicable, and beat the warm CPU renderer on representative workloads.
That means timing asset reuse, data transfers, and frame delivery as well
as shader execution. Unsupported scenes or devices must be able to use
the CPU without changing the picture. See [Build and verify](../README.md#build-and-verify) for the baseline.
