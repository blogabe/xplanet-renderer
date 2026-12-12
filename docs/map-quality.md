# Map quality profiles

Xplanet's default, `--map-quality legacy`, preserves the 1.6.2 sampling
rules and decoded-pixel reference checks. The optional
`--map-quality linear` deliberately changes color samples:

- Spherical texture sampling uses the same coordinates, seam, and pole
  rules, but mixes color in linear sRGB and quantizes once. Interpolating
  white texels keeps them white; lighting can still legitimately darken
  them.
- Color map resizing and the illuminated texture reduction average
  by pixel area in linear light. Height, specular strength, and cloud
  intensity are data maps, so resizing averages their values directly.
  Background images use the color rule. This is not a new lighting,
  sprite-alpha or color-management pipeline: texture channel codes are
  interpreted as sRGB color or raw data regardless of embedded profiles.
- When a smaller texture is requested, non-interlaced PNG (including
  RGB, alpha, indexed, and grayscale), Netpbm, and supported chunky
  eight-bit RGB TIFF strips can filter during decode without allocating
  a full-size RGB image. PNG map alpha is ignored as before. GIF
  frame composition, JPEG, tiled or planar TIFF, and interlaced PNG
  use full decode followed by the same area filter. JPEG native DCT
  scaling is not an area-filter substitute. Existing grayscale PNG
  and GIF point reduction stays in the legacy profile.
- The same option is accepted for file output, the PNG frame pipe, and
  the embedded scene request. The renderer's JSON validator recognizes
  it. As before, assets must fit the applicable decode limits.

The example below uses the development compatibility build, not the
installed `xplanet2` command.

```sh
target/release/xplanet -config scene.conf -geometry 1280x720 -num_times 1 \
  --map-quality linear -output scene.png
```

Changing profiles is a rendering choice, not a requirement for using
v2. Use the default when comparing with 1.6.2.
