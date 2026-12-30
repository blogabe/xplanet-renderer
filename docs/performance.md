# Renderer performance

## Parallel renderer against C/C++ 1.6.2

These are medians of three fresh, alternating processes on a four-vCPU Linux
x86-64 virtual machine. Each run decodes five real Earth maps of up to
21600x10800, renders 5120x2160 and writes a PNG. The day scene uses two maps at
2560x1440. The C++ builds have no SPICE, TIFF or Pango support.

| Build | Orthographic | Perspective | Rectangular | Day and night |
| --- | ---: | ---: | ---: | ---: |
| C++ 1.6.2, GCC 13.3 `-O2` | 6.43 s | 6.03 s | 8.28 s | 2.12 s |
| C++ 1.6.2, Clang 18 `-O2 -mfma -ffp-contract=on` | 5.65 s | 5.32 s | 7.93 s | 1.90 s |
| Rust at `e3088d6` | 4.63 s | 4.88 s | 6.56 s | 1.43 s |
| Rust, now | 0.95 s | 0.90 s | 1.08 s | 0.54 s |

Restricted to one core, the perspective scene takes 5.85 s (GCC), 5.52 s
(Clang), 4.97 s (`e3088d6`) and 2.46 s (now) in one run each. A warm frame worker
takes 0.38 s per PNG frame after the first, against 4.24 s before. Peak memory
fell from 516 MB to at most 371 MB for one picture and from 796 MB to 506 MB for
the worker. The two Rust builds decode to equal RGB pixels in every scene. They
differ from the C++ builds as they did before. This is one Linux machine;
gains elsewhere depend on the scene, the maps and the number of cores.

How the work is divided:

- Rows of texels and pixels are computed on up to 16 worker threads. Each row
  depends on shared inputs only, so the number of threads cannot change a sample.
  The limit applies to one loop, not to the process: maps that are read at the
  same time each resize their own rows, so more threads can briefly run at once.
- On x86-64 packages, `runtime-fma-resize` selects hardware fused multiply-add
  for these loops at run time. Without it they use the portable path, which
  rounds identically. The feature keeps the name of its first use.
- Maps are decoded concurrently. Non-interlaced PNG layers are resized row by
  row while decoding, without holding the full-size source. Interlaced PNG and
  other formats are decoded first and then resized.
- PNG output is compressed in fixed bands of 1 MiB, so a file does not depend
  on the number of cores. Its bytes differ from earlier releases; its pixels
  do not.
- Bump shading skips texels that night will replace.
- Scattering tables integrate each light path once instead of once per phase.
  The stock Earth recipe takes 3 s instead of 5 min 55 s, with equal files.

## Earlier measurements

These older results are kept for comparison across generations. Each used a
different machine, scene or build, so do not compare a time in one row with a
time in another. The links lead to the full tables, methods and limits.

| Measurement, 5120x2160 | C/C++ 1.6.2 | Rust at the time |
| --- | ---: | ---: |
| [Apple silicon, Homebrew build, one PNG][m1] | 4.07 s | 3.02 s |
| [Linux x86-64 at `8a19751`, globe][m2] | 7.34 s GCC, 5.83 s Clang with FMA | 9.25 s, 5.28 s with FMA |
| [Linux x86-64 at `8a19751`, rectangular][m2] | 7.94 s GCC, 6.14 s Clang with FMA | 9.89 s, 5.98 s with FMA |
| [PNG pipe to a presenter][m3] | not measured | 3.28 s, then 1.85 s, and 1.63 s warm |

The Apple silicon result has no published asset manifest, executable identity or
timing script, so it cannot be reproduced exactly. The FMA rows were an
experiment, not the package profile. Renderer-only times for cold and warm
frames are in [warm CPU rendering](warm-cpu.md#historical-initial-measurement-before-the-current-320-mib-limit).

[m1]: https://github.com/blogabe/xplanet-renderer/blob/72557ffef810d84084af0d795e3fcb0e01c9af07/docs/performance.md#cc-162-versus-rust-one-shot-png-files
[m2]: https://github.com/blogabe/xplanet-renderer/blob/72557ffef810d84084af0d795e3fcb0e01c9af07/docs/performance.md#linux-x86-64-audit-one-shot-png-files
[m3]: https://github.com/blogabe/xplanet-renderer/blob/72557ffef810d84084af0d795e3fcb0e01c9af07/docs/performance.md#what-improved-within-rust

## Repeated frames

A [warm session](warm-cpu.md) keeps a bounded set of decoded textures
available for subsequent frames. This trades memory for time and
cannot save much when maps change each frame or do not fit the cache.
A [frame worker](frame-worker.md) can also send raw RGBX when the
presenter accepts it, avoiding PNG encoding at the cost of more bytes
on the pipe.

## Exact prepared grayscale maps (optional cold display only)

A native Apple-silicon M6 test of an ordinary 3240×1620 Lambert scene
with five real maps included a 21600×10800 grayscale relief PNG reduced
to the decoded day map's 5400×2700. The existing exact reduction requires
decoding the large source each cold process. A [local prepared-map cache](frame-worker.md#optional-exact-prepared-map-cache-one-shot-display)
keeps the canonical fitted grayscale samples, with source-byte and payload
verification on each new process. The source remains authoritative.

The five decoded inputs in this Mac measurement were day 5400×2700,
night 4800×2400, clouds 4096×2048, relief 21600×10800, and specular
16384×8192. Relief was the only eligible reduction. The improvement
depends on that decode being on the critical path: larger night or
specular sources can overlap and hide the savings, and non-power-of-two
fits (such as the specular map here) are not cached.

| Scene | Merged #64, cold | Candidate, cache disabled | Cache hit | First miss |
| --- | ---: | ---: | ---: | ---: |
| Lambert 3240×1620 | 409 ms | 408 ms | 216 ms | 590 ms |
| Lambert 5120×2160 | 453 ms | 453 ms | 259 ms | 553 ms |
| Globe 5120×2160 | 407 ms | 408 ms | 212 ms | 482 ms |

Medians of six alternated fresh process samples after the first comparison;
the first miss is one observation per scene. All 66 frames matched decoded
pixels and stderr per scene, so the timing includes validation overhead
without accepting approximate samples. The stored 14,580,080-byte entry
is one grayscale sample per fitted pixel plus metadata. The first miss
includes synchronized staging publication; hits take no writer lock.
No disk cache flush
was performed. These measurements exclude presenter composition and are not
Intel, Linux or Windows performance claims. The optional cache complements,
rather than replaces, the in-process warm worker and is off unless the
caller explicitly opts in. First-use population is slower; subsequent
eligible cold invocations recover the cost.
