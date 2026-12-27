//! Legacy annotation pixels with distinct RGB and output-opacity accounting.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use xplanet_native_math::LegacyFma;

use crate::{math::Rounding, parallel};

/// Packed RGBA raster. For rendered canvases, the RGB values have been blended
/// independently of the stored output alpha, as in the legacy renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbaImage {
    /// Validates nonzero dimensions and the exact required RGBA byte length.
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        if len_rgba(width, height)? != pixels.len() {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Allocates a transparent black canvas up to the caller's byte budget.
    pub fn transparent(width: u32, height: u32, budget: usize) -> Option<Self> {
        let bytes = len_rgba(width, height)?;
        if bytes > budget {
            return None;
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(bytes).ok()?;
        pixels.resize(bytes, 0);
        Self::from_rgba(width, height, pixels)
    }

    /// Returns dimensions in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the stored RGBA bytes, with no alpha conversion.
    pub fn rgba_bytes(&self) -> &[u8] {
        &self.pixels
    }

    /// Place RGB background content in untouched pixels without changing alpha.
    pub fn fill_clear_background(&mut self, image: &crate::raster::RgbImage) -> Option<()> {
        if self.dimensions() != image.dimensions() {
            return None;
        }
        for (pixel, rgb) in self
            .pixels
            .chunks_exact_mut(4)
            .zip(image.rgb_bytes().chunks_exact(3))
        {
            if pixel[3] == 0 {
                pixel[..3].copy_from_slice(rgb);
            }
        }
        Some(())
    }

    /// Visit every row in parallel. A row can only change its own pixels.
    pub(crate) fn for_each_row(&mut self, paint: impl Fn(u32, &mut RgbaRow<'_>) + Sync) {
        self.for_each_row_with(|| (), |(), y, row| paint(y, row));
    }

    /// As [`Self::for_each_row`], with one mutable `init` state per worker.
    pub(crate) fn for_each_row_with<S>(
        &mut self,
        init: impl Fn() -> S + Sync,
        paint: impl Fn(&mut S, u32, &mut RgbaRow<'_>) + Sync,
    ) {
        let stride = self.width as usize * 4;
        parallel::rows_with(&mut self.pixels, stride, init, |state, y, pixels| {
            paint(
                state,
                y as u32,
                &mut RgbaRow {
                    y: y as u32,
                    pixels,
                },
            );
        });
    }

    /// Drop the opacity channel.
    pub(crate) fn to_rgb(&self) -> Option<crate::raster::RgbImage> {
        let mut rgb = crate::raster::zeroed(self.pixels.len() / 4 * 3)?;
        let stride = self.width as usize;
        parallel::rows(&mut rgb, stride * 3, |y, row| {
            let source = &self.pixels[y * stride * 4..][..stride * 4];
            for (out, pixel) in row.chunks_exact_mut(3).zip(source.chunks_exact(4)) {
                out.copy_from_slice(&pixel[..3]);
            }
        });
        crate::raster::RgbImage::from_rgb_bytes(self.width, self.height, rgb)
    }

    pub(crate) fn store_rgb(&mut self, x: u32, y: u32, rgb: [u8; 3]) {
        let start = 4 * (y as usize * self.width as usize + x as usize);
        self.pixels[start..start + 3].copy_from_slice(&rgb);
    }

    /// Composites a centered RGBA icon. With a color key, ignore opacity from
    /// the PNG and treat only the exact RGB key as transparent.
    pub fn draw_icon(
        &mut self,
        center: (i32, i32),
        icon: &Self,
        key: Option<[u8; 3]>,
        mode: Rounding,
    ) {
        let left = i64::from(center.0) - i64::from(icon.width / 2);
        let top = i64::from(center.1) - i64::from(icon.height / 2);
        for (index, p) in icon.pixels.chunks_exact(4).enumerate() {
            let x = left + (index % icon.width as usize) as i64;
            let y = top + (index / icon.width as usize) as i64;
            let color = [p[0], p[1], p[2]];
            let opacity = key.map_or(p[3], |k| if k == color { 0 } else { 255 });
            self.blend_pixel(x, y, color, f64::from(opacity) / 255.0, mode);
        }
    }
    pub(crate) fn blend_subpixel(&mut self, x: f64, y: f64, color: [u8; 3], mode: Rounding) {
        if !(0.0..f64::from(self.width)).contains(&x) || !(0.0..f64::from(self.height)).contains(&y)
        {
            return;
        }
        let (x0, y0) = (x.floor(), y.floor());
        let (t, u) = (x - x0, 1.0 - (y - y0));
        let p = t * u;
        let (ix, iy) = (x0 as i64, y0 as i64);
        for (xx, yy, alpha) in [
            (ix, iy, u - p),
            (ix + 1, iy, p),
            (ix, iy + 1, 1.0 - t - u + p),
            (ix + 1, iy + 1, t - p),
        ] {
            self.blend_pixel(xx, yy, color, alpha, mode);
        }
    }

    pub(crate) fn blend_pixel(
        &mut self,
        x: i64,
        y: i64,
        color: [u8; 3],
        alpha: f64,
        mode: Rounding,
    ) {
        if !(0..i64::from(self.width)).contains(&x) || !(0..i64::from(self.height)).contains(&y) {
            return;
        }
        let start = (y as usize * self.width as usize + x as usize) * 4;
        blend(&mut self.pixels[start..start + 4], color, alpha, mode);
    }
}

/// One canvas row, addressed with canvas coordinates.
pub(crate) struct RgbaRow<'a> {
    y: u32,
    pixels: &'a mut [u8],
}

impl RgbaRow<'_> {
    pub(crate) fn width(&self) -> u32 {
        (self.pixels.len() / 4) as u32
    }

    #[inline]
    pub(crate) fn rgb_at(&self, x: u32) -> [u8; 3] {
        let pixel = &self.pixels[4 * x as usize..][..4];
        [pixel[0], pixel[1], pixel[2]]
    }

    #[inline]
    pub(crate) fn store_rgb(&mut self, x: u32, rgb: [u8; 3]) {
        self.pixels[4 * x as usize..][..3].copy_from_slice(&rgb);
    }

    pub(crate) fn blend_pixel_channels(
        &mut self,
        x: u32,
        color: [u8; 3],
        alpha: [f64; 3],
        mode: Rounding,
    ) {
        let start = x as usize * 4;
        let output = &mut self.pixels[start..start + 4];
        let madd = |a: f64, b: f64, c: f64| match mode {
            Rounding::Shipping => a.legacy_fma(b, c),
            Rounding::Diagnostic => a * b + c,
        };
        let mean = ((alpha[0] + alpha[1]) + alpha[2]) / 3.;
        if mean >= 1.0 {
            output.copy_from_slice(&[color[0], color[1], color[2], 255]);
            return;
        }
        for k in 0..3 {
            output[k] = madd(
                alpha[k],
                f64::from(color[k]),
                (1. - alpha[k]) * f64::from(output[k]),
            ) as u8;
        }
        output[3] = madd(mean, 255., f64::from(output[3])).min(255.) as u8;
    }

    #[inline]
    pub(crate) fn blend_pixel(
        &mut self,
        x: i64,
        y: i64,
        color: [u8; 3],
        alpha: f64,
        mode: Rounding,
    ) {
        debug_assert_eq!(y, i64::from(self.y));
        if !(0..i64::from(self.width())).contains(&x) {
            return;
        }
        let start = x as usize * 4;
        blend(&mut self.pixels[start..start + 4], color, alpha, mode);
    }
}

#[inline]
fn blend(output: &mut [u8], color: [u8; 3], alpha: f64, mode: Rounding) {
    if alpha >= 1.0 {
        output.copy_from_slice(&[color[0], color[1], color[2], 255]);
        return;
    }
    let rest = 1.0 - alpha;
    let madd = |a: f64, b: f64, c: f64| match mode {
        Rounding::Shipping => a.legacy_fma(b, c),
        Rounding::Diagnostic => a * b + c,
    };
    for k in 0..3 {
        output[k] = madd(alpha, f64::from(color[k]), rest * f64::from(output[k])) as u8;
    }
    // The legacy output adds coverage instead of using source-over alpha.
    output[3] = madd(alpha, 255.0, f64::from(output[3])).min(255.0) as u8;
}

pub(crate) fn len_rgba(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(4)
}

/// Ready-to-draw foreground glyphs and their placement around a marker.
#[cfg(feature = "freetype-text")]
pub struct PlacedLabel {
    /// Rasterized glyphs.
    pub run: crate::text::TextRun,
    /// Requested alignment.
    pub align: crate::markers::Align,
    /// Text foreground color.
    pub color: [u8; 3],
    /// Foreground and outline opacity.
    pub opacity: f64,
    /// Whether to draw the black outline.
    pub outlined: bool,
}

/// The hollow marker symbol drawn when no image is specified.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    /// Radius in pixels.
    pub radius: u32,
    /// Foreground RGB.
    pub color: [u8; 3],
    /// Draw smaller and larger black rings behind the colored ring.
    pub outlined: bool,
}

impl Ring {
    fn draw(self, frame: &mut RgbaImage, center: (i32, i32), mode: Rounding) {
        use std::f64::consts::FRAC_PI_2;
        if self.radius == 0 || self.radius > 1024 {
            return;
        }
        let (x, y) = (i64::from(center.0), i64::from(center.1));
        let mut draw = |r: u32, color| {
            if r == 0 {
                return;
            }
            let r = f64::from(r);
            let stride = 1.0 / (FRAC_PI_2 * r);
            let mut angle: f64 = 0.0;
            let round = |a: f64, b: f64| match mode {
                Rounding::Shipping => a.legacy_fma(b, 0.5) as i64,
                Rounding::Diagnostic => (a * b + 0.5) as i64,
            };
            while angle < FRAC_PI_2 {
                let (sin, cos) = angle.sin_cos();
                let dx = round(cos, r);
                let dy = round(sin, r);
                let q = (dx * dx + dy * dy) as f64 / (r * r);
                let alpha = if q > 1.0 { 1.0 / q } else { q };
                for (sx, sy) in [(dx, dy), (-dx, dy), (dx, -dy), (-dx, -dy)] {
                    frame.blend_pixel(x + sx, y + sy, color, alpha, mode);
                }
                angle += stride;
            }
            frame.blend_pixel(x, y + r as i64, color, 1.0, mode);
            frame.blend_pixel(x, y - r as i64, color, 1.0, mode);
        };
        if self.outlined {
            draw(self.radius - 1, [0; 3]);
            draw(self.radius + 1, [0; 3]);
        }
        draw(self.radius, self.color);
    }
}

/// Optional legacy text bounding-box receipt from an annotation pass.
#[derive(Default)]
pub struct MarkerReport {
    data: String,
    exceeded: bool,
}

impl MarkerReport {
    /// Record one drawn label, using the reference's horizontal visibility rule.
    #[cfg(feature = "freetype-text")]
    pub fn record(
        &mut self,
        anchor: (i32, i32),
        offset: (i64, i64),
        label: &crate::text::TextRun,
        width: u32,
    ) {
        self.record_wrapped(anchor, anchor.0, offset, label, width);
    }

    #[cfg(feature = "freetype-text")]
    fn record_wrapped(
        &mut self,
        anchor: (i32, i32),
        visible_x: i32,
        offset: (i64, i64),
        label: &crate::text::TextRun,
        width: u32,
    ) {
        use std::fmt::Write;
        let (w, h) = label.bounds();
        let (x, y) = (i64::from(anchor.0), i64::from(anchor.1));
        let visible_x = i64::from(visible_x);
        if visible_x >= i64::from(width) || visible_x <= -(w + 1) {
            return;
        }
        let left = x + offset.0 - 1;
        let top = y + offset.1 - h / 2 - 1;
        if self.data.len() + label.text().len() + 100 > 16 * 1024 * 1024 {
            self.exceeded = true;
            return;
        }
        let _ = writeln!(
            self.data,
            "{left},{top} {},{}\t{}",
            left + w + 1,
            top + h + 1,
            label.text()
        );
    }

    /// Returns the complete bytes, or an error if the report exceeds its limit.
    pub fn bytes(&self) -> std::io::Result<&[u8]> {
        if self.exceeded {
            return Err(std::io::Error::other("marker bounds exceed size limit"));
        }
        Ok(self.data.as_bytes())
    }
}

/// A decoded sprite and/or fixed text, attached to one marker.
pub struct PreparedMarker {
    /// Geographic or screen anchor and sprite chroma key.
    pub marker: crate::markers::Marker,
    /// Image to paint before any text, if present.
    pub icon: Option<RgbaImage>,
    /// Ring instead of an explicit image.
    pub symbol: Option<Ring>,
    /// Use the satellite selector’s legacy half-dimension text anchor.
    pub satellite_offsets: bool,
    /// Text to paint after the sprite.
    #[cfg(feature = "freetype-text")]
    pub label: Option<PlacedLabel>,
}

impl PreparedMarker {
    /// Measure a marker text box for the overlap pass, if it has a label.
    pub fn placement(&self, center: (i32, i32)) -> Option<crate::layout::Placement> {
        #[cfg(feature = "freetype-text")]
        {
            let label = self.label.as_ref()?;
            Some(crate::layout::Placement::new(
                center,
                label.run.bounds(),
                self.shape_size(),
                label.align,
            ))
        }
        #[cfg(not(feature = "freetype-text"))]
        {
            let _ = center;
            None
        }
    }

    #[cfg(feature = "freetype-text")]
    fn shape_size(&self) -> (i64, i64) {
        let size = if let Some(icon) = &self.icon {
            let (w, h) = icon.dimensions();
            (i64::from(w), i64::from(h))
        } else {
            let size = self.symbol.map_or(0, |s| 2 * i64::from(s.radius));
            (size, size)
        };
        if self.satellite_offsets {
            (size.0 / 2, size.1 / 2)
        } else {
            size
        }
    }

    /// Record the same label extents that this marker will paint.
    pub fn record_bounds(
        &self,
        report: &mut MarkerReport,
        center: (i32, i32),
        width: u32,
        wraps: bool,
        placement: Option<crate::layout::Placement>,
    ) {
        #[cfg(feature = "freetype-text")]
        if let Some(label) = &self.label {
            let align = placement.map_or(label.align, |p| p.chosen);
            let offset = align.offset(label.run.bounds(), self.shape_size());
            report.record(center, offset, &label.run, width);
            if wraps {
                let x = center.0;
                for x in [x.checked_sub(width as i32), x.checked_add(width as i32)]
                    .into_iter()
                    .flatten()
                {
                    // Shift moves the drawing anchor in 1.6.2, but the
                    // recorded corners stay at the text's original layout.
                    report.record_wrapped(center, x, offset, &label.run, width);
                }
            }
        }
        #[cfg(not(feature = "freetype-text"))]
        let _ = (report, center, width, wraps, placement);
    }

    /// Paint one copy, or the original and two seam copies for a wrapping map.
    pub fn draw(
        &self,
        canvas: &mut RgbaImage,
        center: (i32, i32),
        wraps: bool,
        placement: Option<crate::layout::Placement>,
        mode: Rounding,
    ) {
        #[cfg(not(feature = "freetype-text"))]
        let _ = placement;
        let (x, y) = center;
        let width = canvas.dimensions().0 as i32;
        let xs = [
            Some(x),
            if wraps { x.checked_sub(width) } else { None },
            if wraps { x.checked_add(width) } else { None },
        ];
        if let Some(icon) = &self.icon {
            for x in xs.into_iter().flatten() {
                canvas.draw_icon((x, y), icon, self.marker.chroma_key, mode);
            }
        }
        if let Some(symbol) = self.symbol {
            for x in xs.into_iter().flatten() {
                symbol.draw(canvas, (x, y), mode);
            }
        }
        #[cfg(feature = "freetype-text")]
        if let Some(label) = &self.label {
            let align = placement.map_or(label.align, |p| p.chosen);
            let offset = align.offset(label.run.bounds(), self.shape_size());
            for x in xs.into_iter().flatten() {
                if let (Ok(px), Ok(py)) = (
                    i32::try_from(i64::from(x) + offset.0),
                    i32::try_from(i64::from(y) + offset.1),
                ) {
                    label.run.draw(
                        canvas,
                        (px, py),
                        label.color,
                        label.opacity,
                        label.outlined,
                        mode,
                    );
                }
            }
        }
    }
}
