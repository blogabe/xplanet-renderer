//! Checked RGB storage and legacy spherical map sampling.

use xplanet_native_math::LegacyFma;

use crate::image::resample::{linear_sample, srgb_code, AreaRows, SampleSpace};
use crate::math::Rounding;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::num::NonZeroU32;
use std::sync::Arc;

/// The geographic extent of an image that covers only part of a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapBounds {
    north: f64,
    west: f64,
    latitude_span: f64,
    longitude_span: f64,
    flip: f64,
    fallback: [u8; 3],
}

impl MapBounds {
    /// Builds an extent from the legacy north, west, south, east degree tuple.
    pub fn from_degrees(corners: [f64; 4], flip: f64, fallback: [u8; 3]) -> Option<Self> {
        let [north, west, south, east] = corners;
        if !corners.into_iter().all(f64::is_finite)
            || !(-90. ..=90.).contains(&north)
            || !(-90. ..=90.).contains(&south)
            || south >= north
            || west == east
            || (east - west).abs() > 360.
            || !matches!(flip, -1.0 | 1.0)
        {
            return None;
        }
        let rad = PI / 180.;
        Some(Self {
            north: north * rad,
            west: west * rad,
            latitude_span: (north - south) * rad,
            longitude_span: (east - west) * rad,
            flip,
            fallback,
        })
    }

    /// Produces a rectangular projection fitted to the configured patch.
    pub fn projection(
        self,
        dimensions: (NonZeroU32, NonZeroU32),
        rounding: Rounding,
    ) -> crate::projection::Rectangular {
        crate::projection::Rectangular::bounded(
            dimensions,
            (self.north, self.west * self.flip),
            (self.longitude_span * self.flip, self.latitude_span),
            rounding,
        )
    }
}

/// Sampling and resizing policy for surface maps.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MapQuality {
    /// Preserve the legacy renderer's decoded pixels.
    #[default]
    Legacy,
    /// Area-filter resize operations and interpolate color in linear light.
    Linear,
}

/// An owned tightly packed RGB image in row-major order.
#[derive(Clone, Debug, PartialEq)]
pub struct RgbImage {
    width: NonZeroU32,
    height: NonZeroU32,
    data: Arc<Vec<u8>>,
    bounds: Option<MapBounds>,
    quality: MapQuality,
}

impl RgbImage {
    /// Validates that nonempty dimensions exactly match the packed storage.
    pub fn from_rgb_bytes(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        let width = NonZeroU32::new(width)?;
        let height = NonZeroU32::new(height)?;
        (Self::rgb_byte_count(width.get(), height.get())? == data.len()).then_some(Self {
            width,
            height,
            data: Arc::new(data),
            bounds: None,
            quality: MapQuality::Legacy,
        })
    }

    /// Computes the storage length without overflowing or accepting an empty image.
    pub fn rgb_byte_count(width: u32, height: u32) -> Option<usize> {
        let width = usize::try_from(NonZeroU32::new(width)?.get()).ok()?;
        let height = usize::try_from(NonZeroU32::new(height)?.get()).ok()?;
        width.checked_mul(height)?.checked_mul(3)
    }

    /// Returns the width and height in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width.get(), self.height.get())
    }

    /// Set the map’s geographic extent, leaving its packed bytes untouched.
    pub fn with_map_bounds(mut self, bounds: Option<MapBounds>) -> Self {
        self.bounds = bounds;
        self
    }

    /// Select spherical texture sampling without changing the stored pixels.
    pub fn with_map_quality(mut self, quality: MapQuality) -> Self {
        self.quality = quality;
        self
    }

    /// The spherical texture sampling policy.
    pub fn map_quality(&self) -> MapQuality {
        self.quality
    }

    /// The extent of this surface map, if it is not a full-body image.
    pub fn map_bounds(&self) -> Option<MapBounds> {
        self.bounds
    }

    pub(crate) fn grid_axes(&self, flip: f64) -> (f64, f64, f64, f64) {
        let (w, h) = self.dimensions();
        let (north, west, height, width) =
            self.bounds
                .map_or((FRAC_PI_2, -PI * flip, PI, TAU * flip), |bounds| {
                    (
                        bounds.north,
                        bounds.west,
                        bounds.latitude_span,
                        bounds.longitude_span,
                    )
                });
        (north, west, height / f64::from(h), width / f64::from(w))
    }

    /// Cyclically shifts each row, sampling source column `column + shift`.
    pub fn rotate_longitude(&mut self, shift: i32) {
        let w = self.width.get();
        let shift = i64::from(shift).rem_euclid(i64::from(w)) as usize * 3;
        if shift != 0 {
            Arc::make_mut(&mut self.data)
                .chunks_exact_mut(w as usize * 3)
                .for_each(|row| row.rotate_left(shift));
        }
    }

    /// Returns the raw RGB bytes in scanline order.
    pub fn rgb_bytes(&self) -> &[u8] {
        &self.data
    }

    #[cfg(feature = "png-codec")]
    pub(crate) fn rgb_capacity(&self) -> usize {
        self.data.capacity()
    }

    /// Preserve the original power-of-two map reduction after lighting and overlays.
    /// The integer block average is not applied to non-power-of-two textures.
    pub fn reduce_for_radius(self, pixel_radius: f64) -> Option<Self> {
        let (width, height) = self.dimensions();
        if !width.is_power_of_two()
            || !height.is_power_of_two()
            || pixel_radius <= 0.
            || !pixel_radius.is_finite()
        {
            return Some(self);
        }
        let (mut w, mut h) = (width, height);
        let mut ratio = f64::from(height) / pixel_radius;
        while ratio >= 4. && w / 2 >= 16 {
            w /= 2;
            if h > 1 {
                h /= 2;
            }
            ratio *= 0.5;
        }
        if w == width {
            return Some(self);
        }
        if self.quality == MapQuality::Linear {
            return self.resized_area(w, h, self.data.len(), SampleSpace::Srgb);
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(Self::rgb_byte_count(w, h)?).ok()?;
        let step_x = width as usize / w as usize;
        let step_y = height as usize / h as usize;
        let count = (step_x * step_y) as u64;
        for j in 0..h as usize {
            for i in 0..w as usize {
                let mut sum = [0u64; 3];
                for y in j * step_y..(j + 1) * step_y {
                    for x in i * step_x..(i + 1) * step_x {
                        let idx = (y * width as usize + x) * 3;
                        for k in 0..3 {
                            sum[k] += u64::from(self.data[idx + k]);
                        }
                    }
                }
                pixels.extend(sum.map(|v| (v / count) as u8));
            }
        }
        Some(Self::from_rgb_bytes(w, h, pixels)?.with_map_bounds(self.bounds))
    }

    /// Samples a global east-positive texture with 1.6.2 seam and pole rules.
    ///
    /// Legacy samples truncate each weighted contribution separately.
    /// Linear samples accumulate in linear light and quantize once.
    pub fn sample_global(&self, lon: f64, lat: f64) -> Option<[u8; 3]> {
        if !lon.is_finite() || !lat.is_finite() {
            return None;
        }
        let width = f64::from(self.width.get());
        let height = f64::from(self.height.get());
        let (x, y) = if let Some(bounds) = self.bounds {
            let mut lon = (lon * bounds.flip) % TAU;
            if lon > PI {
                lon -= TAU;
            }
            let x = (lon - bounds.west) / (bounds.longitude_span / width);
            let y = (bounds.north - lat) / (bounds.latitude_span / height);
            if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
                return Some(bounds.fallback);
            }
            (x, y)
        } else {
            let mut lon = lon % TAU;
            if lon > PI {
                lon -= TAU;
            }
            (
                (lon + PI) / (TAU / width),
                (FRAC_PI_2 - lat) / (PI / height),
            )
        };
        let (weights, offsets) = self.neighborhood(x, y);
        if self.quality == MapQuality::Linear {
            let mut color = [0.; 3];
            for (weight, offset) in weights.into_iter().zip(offsets) {
                for (channel, &source) in color.iter_mut().zip(&self.data[offset * 3..][..3]) {
                    *channel += weight * linear_sample(source);
                }
            }
            return Some(color.map(srgb_code));
        }
        let mut color = [0_u8; 3];
        for (weight, offset) in weights.into_iter().zip(offsets) {
            for (channel, source) in color.iter_mut().zip(&self.data[offset * 3..][..3]) {
                *channel = channel.wrapping_add((weight * f64::from(*source)) as u8);
            }
        }
        Some(color)
    }

    /// Resizes the RGB source as the 1.6.2 image loader does for overlays.
    ///
    /// Unlike spherical texture sampling, this rounds once after summing
    /// four contributions. The input is not changed.
    pub fn resized_legacy(
        &self,
        width: u32,
        height: u32,
        rounding: Rounding,
        max_bytes: usize,
    ) -> Option<Self> {
        self.resized_legacy_impl(width, height, rounding, max_bytes, true)
            .map(|(image, _)| image)
    }

    fn resized_legacy_impl(
        &self,
        width: u32,
        height: u32,
        rounding: Rounding,
        max_bytes: usize,
        _allow_hardware: bool,
    ) -> Option<(Self, bool)> {
        let len = Self::rgb_byte_count(width, height)?;
        if len > max_bytes {
            return None;
        }
        if self.dimensions() == (width, height) {
            return Some((self.clone(), false));
        }
        let (source_width, source_height) = self.dimensions();
        let mut data = Vec::new();
        data.try_reserve_exact(len).ok()?;
        #[cfg(all(feature = "runtime-fma-resize", target_arch = "x86_64"))]
        if _allow_hardware
            && rounding == Rounding::Shipping
            && xplanet_native_math::resize_rgb8_fma(
                &self.data,
                (source_width, source_height),
                (width, height),
                &mut data,
            )
        {
            return Some((
                Self::from_rgb_bytes(width, height, data)?.with_map_bounds(self.bounds),
                true,
            ));
        }
        let sx = f64::from(width) / f64::from(source_width);
        let sy = f64::from(height) / f64::from(source_height);
        for y in 0..height {
            let row = f64::from(y) / sy;
            for x in 0..width {
                let (weights, offsets) = self.neighborhood(f64::from(x) / sx, row);
                let mut pixel = [0.0_f64; 3];
                for (weight, offset) in weights.into_iter().zip(offsets) {
                    for (dst, &src) in pixel.iter_mut().zip(&self.data[offset * 3..][..3]) {
                        *dst = match rounding {
                            Rounding::Shipping => weight.legacy_fma(f64::from(src), *dst),
                            Rounding::Diagnostic => *dst + weight * f64::from(src),
                        };
                    }
                }
                data.extend(pixel.map(|v| (v + 0.5).floor() as u8));
            }
        }
        Some((
            Self::from_rgb_bytes(width, height, data)?.with_map_bounds(self.bounds),
            false,
        ))
    }

    /// Resize color-map data using area coverage in linear sRGB light.
    pub fn resized_linear_area(&self, width: u32, height: u32, max_bytes: usize) -> Option<Self> {
        self.resized_area(width, height, max_bytes, SampleSpace::Srgb)
    }

    pub(crate) fn resized_area(
        &self,
        width: u32,
        height: u32,
        max_bytes: usize,
        space: SampleSpace,
    ) -> Option<Self> {
        if self.dimensions() == (width, height) {
            return (self.data.len() <= max_bytes).then(|| self.clone());
        }
        let source = self.dimensions();
        let mut area = AreaRows::new(source, (width, height), space, max_bytes)?;
        for row in self.data.chunks_exact(source.0 as usize * 3) {
            area.push(|x| [row[3 * x], row[3 * x + 1], row[3 * x + 2]])?;
        }
        Some(
            area.finish()?
                .with_map_bounds(self.bounds)
                .with_map_quality(self.quality),
        )
    }

    fn neighborhood(&self, x: f64, y: f64) -> ([f64; 4], [usize; 4]) {
        let x = x.clamp(-0.5, f64::from(self.width.get()) - 0.5);
        let y = y.clamp(-0.5, f64::from(self.height.get()) - 0.5);
        let x0 = x.floor() as i64;
        let y0 = y.floor() as i64;
        let stride = self.width.get() as usize;
        let x1 = ((x0 + 1) as usize) % stride;
        let x0 = if x0 < 0 { stride - 1 } else { x0 as usize };
        let y1 = ((y0 + 1) as usize).min(self.height.get() as usize - 1);
        let y0 = y0.max(0) as usize;
        let t = x - x.floor();
        let u = 1.0 - (y - y.floor());
        let top_right = t * u;
        let weights = [
            u - top_right,
            top_right,
            1.0 - t - u + top_right,
            t - top_right,
        ];
        let offsets = [
            y0 * stride + x0,
            y0 * stride + x1,
            y1 * stride + x0,
            y1 * stride + x1,
        ];
        (weights, offsets)
    }
}

/// Renders a global texture into a rectangular image.
///
/// This entry point is currently limited to the whole-body east-positive
/// map path, with integral output coordinates and no annotations.
pub fn render_rectangular(
    texture: &RgbImage,
    width: NonZeroU32,
    height: NonZeroU32,
    center_lon: f64,
    rounding: crate::math::Rounding,
    max_output_bytes: usize,
) -> Option<RgbImage> {
    use crate::projection::Rectangular;
    if !center_lon.is_finite() {
        return None;
    }
    let projection = Rectangular::global(width, height, center_lon, rounding);
    render_global(texture, width, height, max_output_bytes, |x, y| {
        projection.pixel_to_spherical(x, y)
    })
}

/// Draws a rectangular surface using the body's native seam behavior.
pub fn render_body_rectangular(
    texture: &RgbImage,
    width: NonZeroU32,
    height: NonZeroU32,
    geometry: crate::earth_geometry::BodyGeometry,
    rounding: crate::math::Rounding,
    max_output_bytes: usize,
) -> Option<RgbImage> {
    let flip = geometry.body.flip();
    let projection = texture.bounds.map_or_else(
        || {
            crate::projection::Rectangular::global(
                width,
                height,
                geometry.observer.longitude * flip,
                rounding,
            )
        },
        |bounds| bounds.projection((width, height), rounding),
    );
    render_global(texture, width, height, max_output_bytes, |x, y| {
        let (lon, lat) = projection.pixel_to_spherical(x, y);
        if flip < 0.0 && texture.bounds.is_none() {
            // Legacy drawProjection reverses the longitude before sampling.
            // Its sampler reduces only longitudes above +π, so this maps
            // to reducing longitudes below -π on west-positive textures.
            let lon = lon % std::f64::consts::TAU;
            (
                if lon < -std::f64::consts::PI {
                    lon + std::f64::consts::TAU
                } else {
                    lon
                },
                lat,
            )
        } else {
            (lon, lat)
        }
    })
}

/// Renders a global texture into Lambert cylindrical equal-area projection.
pub fn render_lambert(
    texture: &RgbImage,
    width: NonZeroU32,
    height: NonZeroU32,
    geometry: crate::earth_geometry::EarthGeometry,
    rounding: crate::math::Rounding,
    max_output_bytes: usize,
) -> Option<RgbImage> {
    let projection = crate::projection::Lambert::new(
        width,
        height,
        geometry.observer.latitude,
        geometry.observer.longitude * geometry.body.flip(),
        geometry.north_roll,
        rounding,
    );
    render_global(texture, width, height, max_output_bytes, |x, y| {
        projection.pixel_to_spherical(x, y)
    })
}

/// Renders the legacy Mercator map using a positive latitude limit in radians.
pub fn render_mercator(
    texture: &RgbImage,
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: crate::earth_geometry::EarthGeometry,
    latitude_limit: f64,
    rounding: crate::math::Rounding,
    max_output_bytes: usize,
) -> Option<RgbImage> {
    let (width, height) = dimensions;
    let projection = crate::projection::Mercator::new(
        width,
        height,
        crate::earth_geometry::Geographic {
            longitude: geometry.observer.longitude * geometry.body.flip(),
            ..geometry.observer
        },
        geometry.north_roll,
        latitude_limit,
        rounding,
    )?;
    render_global(texture, width, height, max_output_bytes, |x, y| {
        projection.pixel_to_spherical(x, y)
    })
}

fn render_global(
    texture: &RgbImage,
    width: NonZeroU32,
    height: NonZeroU32,
    max_output_bytes: usize,
    coordinate: impl Fn(f64, f64) -> (f64, f64),
) -> Option<RgbImage> {
    let len = RgbImage::rgb_byte_count(width.get(), height.get())?;
    if len > max_output_bytes {
        return None;
    }
    let mut data = Vec::new();
    data.try_reserve_exact(len).ok()?;
    for y in 0..height.get() {
        for x in 0..width.get() {
            let (lon, lat) = coordinate(f64::from(x), f64::from(y));
            data.extend_from_slice(&texture.sample_global(lon, lat)?);
        }
    }
    RgbImage::from_rgb_bytes(width.get(), height.get(), data)
}

/// Renders a transparent orthographic Earth map, with opaque surface pixels.
pub fn render_orthographic(
    texture: &RgbImage,
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: crate::earth_geometry::EarthGeometry,
    radius: f64,
    rounding: Rounding,
    max_output_bytes: usize,
) -> Option<crate::annotation::RgbaImage> {
    let (w, h) = dimensions;
    let lens = crate::projection::Orthographic::new(
        w,
        h,
        geometry.observer.latitude,
        geometry.observer.longitude * geometry.body.flip(),
        geometry.north_roll,
        radius,
        geometry.projection_range(),
        rounding,
    )?
    .with_pixel_center(geometry.requested_pixel_center());
    let count = crate::annotation::len_rgba(w.get(), h.get())?;
    if count > max_output_bytes {
        return None;
    }
    let mut colors = Vec::new();
    colors.try_reserve_exact(count).ok()?;
    for y in 0..h.get() {
        for x in 0..w.get() {
            if let Some((lon, lat, brightness)) = lens.pixel_to_surface(f64::from(x), f64::from(y))
            {
                let [r, g, b] = texture
                    .sample_global(lon, lat)?
                    .map(|v| (f64::from(v) * brightness) as u8);
                colors.extend([r, g, b, 255]);
            } else {
                colors.extend([0, 0, 0, 0]);
            }
        }
    }
    crate::annotation::RgbaImage::from_rgba(w.get(), h.get(), colors)
}

#[cfg(all(test, feature = "runtime-fma-resize", target_arch = "x86_64"))]
mod runtime_resize_tests {
    use super::*;

    #[test]
    fn shipping_dispatch_matches_software_and_preserves_bounds() {
        let expected_dispatch = std::is_x86_feature_detected!("avx")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("sse4.1");
        let bounds = MapBounds::from_degrees([60., -90., -20., 45.], 1.0, [5, 7, 11]);
        assert!(bounds.is_some());
        for (sw, sh) in [(1, 1), (1, 9), (11, 1), (3, 5), (17, 19), (64, 33)] {
            let tex = (0..sw * sh * 3)
                .map(|i| ((i * 31 + (i / 7) * 13) % 256) as u8)
                .collect::<Vec<_>>();
            for map_bounds in [None, bounds] {
                let original = RgbImage::from_rgb_bytes(sw, sh, tex.clone())
                    .unwrap()
                    .with_map_bounds(map_bounds);
                for (w, h) in [(1, 2), (2, 1), (7, 9), (31, 64), (513, 177)] {
                    for rounding in [Rounding::Shipping, Rounding::Diagnostic] {
                        let (expected, portable_used_hardware) = original
                            .resized_legacy_impl(w, h, rounding, usize::MAX, false)
                            .unwrap();
                        assert!(!portable_used_hardware);
                        let (actual, used_hardware) = original
                            .resized_legacy_impl(w, h, rounding, usize::MAX, true)
                            .unwrap();
                        assert_eq!(
                            used_hardware,
                            expected_dispatch && rounding == Rounding::Shipping
                        );
                        assert_eq!(actual.map_bounds(), map_bounds);
                        assert_eq!(actual, expected, "{sw}x{sh} -> {w}x{h} ({rounding:?})");
                    }
                }
            }
        }
    }
}
