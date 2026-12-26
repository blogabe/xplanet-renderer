# Map quality profiles

The default authored scene profile, `maps.quality = "legacy"`, preserves the
1.6.2 sampling rules and decoded-pixel reference checks. The optional
`maps.quality = "linear"` deliberately changes color samples:

- Spherical texture sampling uses the same coordinates, seam, and pole
  rules, but mixes color in linear sRGB and quantizes once. Interpolating
  white texels keeps them white; lighting can still legitimately darken
  them.
- Color map resizing and the illuminated texture reduction average
  by pixel area in linear light. Height, specular strength, and cloud
  intensity are data maps, so resizing averages their values directly.
  Background images and implicitly loaded secondary-body color textures use
  the color rule too. Solid-RGB globes may also differ slightly through
  the existing globe sampling pipeline. This is not a new lighting,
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
- The authored profile works for validation, file output, the PNG frame pipe,
  frame workers, and embedded or timeline scene requests. As before, assets
  must fit the applicable decode limits.

In an existing TOML scene, set the quality alongside its day map:

```toml
[maps]
day = "images/earth.png"
quality = "linear"
```

The published 2.2.4 renderer does not accept the new field, including an explicit
`"legacy"` value. Omit the field for backwards-compatible default behavior;
use a renderer that reports `maps.quality` in the `scene_features` array
of [`--capabilities`](capabilities.md) to opt in. The compatibility importer
accepts the explicitly supplied `--map-quality linear` option after its
`--` separator and preserves it in the emitted TOML.

The example below uses the development compatibility build, not the
installed `xplanet2` command.

```sh
target/release/xplanet -config scene.conf -geometry 1280x720 -num_times 1 \
  --map-quality linear -output scene.png
```

Changing profiles is a rendering choice, not a requirement for using
v2. Use the default when comparing with 1.6.2.
