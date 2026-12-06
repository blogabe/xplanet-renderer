# Qualifying the April 8, 2024 eclipse replay

This checks a real lunar shadow, not just the changing day/night terminator.
The three event frames use the [NASA/GSFC WGS 84 centerline table][centerline].
The [NASA contact plot][contacts] places the first and last penumbral
contacts near 15:42 and 20:52 UT. The 15:00 and 21:20 UTC samples are
outside that window.

| UTC, 2024-04-08 | NASA center latitude | NASA center longitude |
| --- | ---: | ---: |
| 18:20 | 26.0717° | −103.3683° |
| 18:40 | 31.7367° | −97.3433° |
| 19:00 | 37.3450° | −89.7433° |

Longitudes are east-positive. The table values are NASA's degrees and
decimal minutes converted to decimal degrees.

## Separate the shadow from illumination

1. A synthetic uniform day texture (all channels 200) and night texture
   (all channels 20) go directly through the renderer's Earth–Moon
   occultation stage on a 1440 × 720 geographic grid. This tests the
   shadow geometry without an image, terminator, cloud, or night-light
   pattern to confuse the result. Regions reaching value 21 or below
   define the measured dark-core centroid. NASA-center values are
   sampled in the closest 0.25° cell.
2. For a native command-line test, use the shipped Xplanet 1.6.2 Earth
   map and a fixed world-map view. At each time render twice with the
   same options: once with the production Rust renderer and once with
   an isolated, test-only executable that skips only Earth–Moon
   occultation. Both still render the normal terminator. Compare
   decoded pixels at the same instant, including exact pre- and
   post-eclipse negatives rather than assuming a later image is a
   no-shadow control for an earlier image.
3. Render the three event instants as a `--timeline` perspective replay.
   Compare each timestamp and decoded frame against independently
   invoked Rust and installed Apple-silicon Homebrew 1.6.2 single-frame
   renders with the identical camera and inputs.

A checksum-verified official [NASA/JPL DE440s SPK][de440s] supplies
alternate Earth and Moon positions for the opt-in CSPICE run. The
analytic run needs no external ephemeris. Neither run uses wallpaper
settings, personal maps, or live clouds.

## Measured results on Apple silicon

| Profile | 18:20 dark-core offset | 18:40 dark-core offset | 19:00 dark-core offset |
| --- | ---: | ---: | ---: |
| Built-in analytic | 44.8 km | 44.0 km | 53.3 km |
| DE440s via CSPICE N0067 | 33.1 km | 35.1 km | 39.6 km |

The synthetic NASA-center samples reach the night value (20) at all
three event times in both profiles. Neither profile changes a pixel on
the direct diagnostic texture before or after the event. The offsets
above are distances to the sampled core centroid, not a validation of
contact time, path width, magnitude, or photometry. The grid alone has
about 23–28 km spacing in this region. DE440s improves the measured
alignment on this fixture but does not make the whole render a new
scientific eclipse predictor.

At 720 × 360 with the packaged Earth map, isolating only occultation
changes this many decoded pixels:

| Profile | 15:00 | 18:20 | 18:40 | 19:00 | 21:20 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Built-in analytic | 0 | 17,261 | 21,180 | 37,471 | 0 |
| DE440s | 0 | 17,259 | 21,205 | 37,161 | 0 |

With occultation bypassed, the ordinary pre/post day/night change
still moves about 160,728 pixels. That is why an image difference
across two times is not proof of the shadow. The native Homebrew 1.6.2
oracle matched all ten world-map frames and all six 960 × 640 globe
replay frames exactly (6,278,400 decoded pixels). Each of the six
replay frames also matched the independently invoked Rust renderer.

## Reproduce

The default test is entirely offline:

```sh
cargo test --release --locked --test eclipse_2024 -- --nocapture
```

To also qualify the DE440s path, supply the local official kernel,
whose SHA-256 is
`c1c7feeab882263fc493a9d5a5b2ddd71b54826cdf65d8d17a76126b260a49f2`.
Use the existing `cspice` build instructions for its installed library.

```sh
XPLANET_TEST_DE440S=/path/to/de440s.bsp \
  cargo test --release --locked --features cspice --test eclipse_2024 -- \
  --include-ignored --nocapture
```

The separate native comparison above was measured on Apple silicon only.
Linux and Windows replay parity were not measured for this eclipse.
This is not a comparison against observed satellite imagery and is not
intended for timing a real-world observation.

[centerline]: https://eclipse.gsfc.nasa.gov/SEhistory/SEpath/SE2024Apr08Tpath.html
[contacts]: https://eclipse.gsfc.nasa.gov/SEhistory/SEplot/SE2024Apr08T.pdf
[de440s]: https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets/de440s.bsp
