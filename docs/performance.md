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

## C/C++ 1.6.2 versus Rust: one-shot PNG files

On Apple-silicon macOS, the Homebrew build of Xplanet 1.6.2 and an
optimized Rust build rendered the same fixed-time 5120×2160 orthographic
Earth scene. It used day, night, cloud, bump and specular maps. Each run
started a fresh process and wrote one PNG file. The timing includes
startup, asset decoding, rendering, PNG encoding and the file write.
No GPU or desktop presenter was involved.

| Renderer | Median elapsed time |
| --- | ---: |
| Homebrew C/C++ 1.6.2 | 4.07 s |
| Rust release build | 3.02 s |

There were six alternating runs per renderer, with the first run of
each excluded from its median. All 12 outputs had the same decoded RGB
pixels. Rust took about **26% less time** in this case. This is an
end-to-end comparison of two builds, not a measure of the language alone
or a guarantee for other scenes, file formats, machines or OS versions.

This historical result does not include a published asset manifest,
exact executable identities or a timing script. It is not a reproducible
benchmark receipt or an Intel performance claim. No cross-platform speed
claim is made. To compare on your hardware, use release builds of both
renderers, hold the maps, date, view and output size fixed, verify decoded
RGB equality, and alternate fresh runs rather than comparing one warm run
with one cold run.

## Linux x86-64 audit: one-shot PNG files

An independent benchmark kit at renderer `8a19751` compared one synthetic
five-map 5120×2160 scene on a two-vCPU Linux x86-64 machine. Times are
medians of three fresh processes after a discarded run, including map
decoding, rendering and PNG writing. The kit verifies fixture pixel hashes.

| Build | Globe | Rectangular |
| --- | ---: | ---: |
| C++ 1.6.2, GCC 13.3 `-O2` | 7.34 s | 7.94 s |
| C++ 1.6.2, Clang 18.1 `-O2 -mfma` | 5.83 s | 6.14 s |
| Rust 1.100.1, release defaults | 9.25 s | 9.89 s |
| Rust 1.100.1, `-C target-feature=+fma` | 5.28 s | 5.98 s |
| Rust 1.100.1, strict TOML runtime | 9.69 s | 10.19 s |

All three Rust builds produced identical PNGs on both scenes. Compared
with the Clang FMA C++ build, Rust differed by 24 globe and 55 rectangular
pixels, by at most one channel level. The default Rust build took longer
than plain C++ on this machine. This is one workload, not a cross-platform
or final-package benchmark. The observed difference between the two Rust
baseline builds was within the run-to-run spread.

The whole-build `+fma` setting above is an experiment, not the package
profile. At that revision, the x86-64 package selected hardware FMA at runtime
for the resize kernel only; it did not raise the CPU baseline for the whole
binary. An earlier 2.0.0 release candidate exercised that fallback
in a Linux x86-64 QEMU guest with the FMA CPU flag masked; that is not
a run on physical pre-FMA hardware or a retest of 2.0.2. The timings
above do not measure this dispatch or establish package performance.

## What improved within Rust

These changes help a different workload: sending frames to a presenter.
In a separate 5120×2160 Earth scene test, an earlier Rust one-shot PNG
pipe took 3.28 seconds per frame. The faster lossless PNG path took
1.85 seconds one-shot, and a warm worker using the same encoder took
1.63 seconds. Each figure is the median of four responses in its mode.
All 12 decoded frames matched. These numbers are comparisons between
Rust builds or modes, not comparisons against C/C++.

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
