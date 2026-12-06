//! Font metrics and grayscale glyph drawing compatible with the FreeType path.

#![allow(
    clippy::unnecessary_cast,
    clippy::useless_conversion,
    reason = "FreeType integer widths depend on the target C ABI."
)]

use std::{io, path::Path};

use freetype::{
    Library, RenderMode, Vector,
    bitmap::PixelMode,
    face::{KerningMode, LoadFlag},
};

use crate::{annotation::RgbaImage, math::Rounding};

fn fault(error: freetype::Error) -> io::Error {
    io::Error::other(format!("FreeType: {error:?}"))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

struct GlyphBitmap {
    left: i64,
    top: i64,
    width: usize,
    opacity: Vec<u8>,
}

/// A fixed-size run of Unicode glyphs, with legacy integer placement.
pub struct TextRun {
    bounds: (i64, i64),
    font_height: i64,
    glyphs: Vec<GlyphBitmap>,
    text: String,
}

impl TextRun {
    /// Rasterizes a valid UTF-8 label; the font must be an outline OpenType
    /// or TrueType face. Limits apply before asking FreeType to rasterize.
    pub fn load(path: &Path, size: u32, text: &str) -> io::Result<Self> {
        if !(1..=256).contains(&size) || text.len() > 4096 {
            return Err(invalid("font size or label exceeds preview limit"));
        }
        let library = Library::init().map_err(fault)?;
        let face = library.new_face(path, 0).map_err(fault)?;
        if !face.is_scalable() {
            return Err(invalid("expected a scalable font"));
        }
        // Opening a FreeType face selects its preferred Unicode cmap. Use
        // that map rather than picking the first BMP-only table ourselves.
        face.set_pixel_sizes(0, size).map_err(fault)?;
        let metrics = face
            .size_metrics()
            .ok_or_else(|| invalid("missing font size metrics"))?;
        let font_height = i64::from(metrics.y_ppem) * 5 / 4;
        let mut bounds: Option<(i64, i64, i64, i64)> = None;
        let mut pen = 0_i64;
        let mut previous = 0;
        let mut glyphs = Vec::new();
        for ch in text.chars() {
            let index = face.get_char_index(ch as usize).unwrap_or(0);
            if face.has_kerning() && previous != 0 && index != 0 {
                let delta = face
                    .get_kerning(previous, index, KerningMode::KerningDefault)
                    .map_err(fault)?;
                pen += (delta.x >> 6) as i64;
            }
            face.load_glyph(index, LoadFlag::DEFAULT).map_err(fault)?;
            let slot = face.glyph();
            let glyph = slot.get_glyph().map_err(fault)?;
            let b = glyph.get_cbox(freetype::ffi::FT_GLYPH_BBOX_PIXELS);
            let (x0, y0, x1, y1) = (
                b.xMin as i64 + pen,
                b.yMin as i64,
                b.xMax as i64 + pen,
                b.yMax as i64,
            );
            bounds = Some(if let Some((a, b, c, d)) = bounds {
                (a.min(x0), b.min(y0), c.max(x1), d.max(y1))
            } else {
                (x0, y0, x1, y1)
            });
            // Legacy passes the integer pen to FreeType as 26.6, then adds
            // the same integer origin in whole pixels. Preserve both.
            let raster = glyph
                .to_bitmap(
                    RenderMode::Normal,
                    Some(Vector {
                        x: pen
                            .try_into()
                            .map_err(|_| invalid("pen exceeds coordinate range"))?,
                        y: 0,
                    }),
                )
                .map_err(fault)?;
            let bitmap = raster.bitmap();
            let w = usize::try_from(bitmap.width()).map_err(io::Error::other)?;
            let h = usize::try_from(bitmap.rows()).map_err(io::Error::other)?;
            if w != 0 && h != 0 {
                if bitmap.pixel_mode().map_err(fault)? != PixelMode::Gray
                    || bitmap.pitch() != bitmap.width()
                {
                    return Err(invalid("expected contiguous grayscale FreeType glyphs"));
                }
                glyphs.push(GlyphBitmap {
                    left: pen + i64::from(raster.left()),
                    top: i64::from(raster.top()),
                    width: w,
                    opacity: bitmap.buffer().to_vec(),
                });
            }
            pen += (slot.advance().x >> 6) as i64;
            previous = index;
        }
        let (x0, y0, x1, y1) = bounds.unwrap_or_default();
        Ok(Self {
            bounds: (x1 - x0, y1 - y0),
            font_height,
            glyphs,
            text: text.to_owned(),
        })
    }

    /// Text supplied when this glyph run was prepared.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The width and height of the outline run used by marker alignment.
    pub fn bounds(&self) -> (i64, i64) {
        self.bounds
    }

    /// Line spacing for legacy informational labels.
    pub fn font_height(&self) -> i64 {
        self.font_height
    }

    /// Draws at a center-left anchor, including the four black outline passes
    /// when requested. Opacity must be finite and between zero and one.
    pub fn draw(
        &self,
        frame: &mut RgbaImage,
        center_left: (i32, i32),
        color: [u8; 3],
        opacity: f64,
        outlined: bool,
        mode: Rounding,
    ) -> Option<()> {
        if !(0.0..=1.0).contains(&opacity) {
            return None;
        }
        let (x, y) = (
            i64::from(center_left.0),
            i64::from(center_left.1) + self.bounds.1 / 2,
        );
        let mut paint = |px, py, c| {
            for glyph in &self.glyphs {
                let left = px + glyph.left;
                let top = py - glyph.top;
                for (i, &alpha) in glyph.opacity.iter().enumerate() {
                    if alpha != 0 {
                        frame.blend_pixel(
                            left + (i % glyph.width) as i64,
                            top + (i / glyph.width) as i64,
                            c,
                            opacity * f64::from(alpha) / 255.0,
                            mode,
                        );
                    }
                }
            }
        };
        if outlined {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                paint(x + dx, y + dy, [0; 3]);
            }
        }
        paint(x, y, color);
        Some(())
    }
}
