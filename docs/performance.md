# Renderer performance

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

The whole-build FMA result is experimental, not the RC profile. The RC
does not require x86-64 FMA instructions or ship the experimental resize
dispatch. A targeted optimization needs its own compatibility and
fidelity checks before adoption.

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
