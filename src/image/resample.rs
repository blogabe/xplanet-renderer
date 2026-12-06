//! Area filtering for opaque 8-bit textures, including streamed input rows.

use std::sync::OnceLock;

use crate::raster::RgbImage;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum SampleSpace {
    Srgb,
    #[cfg(feature = "png-codec")]
    Data,
}

fn srgb_to_linear(code: f64) -> f64 {
    let s = code / 255.;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_sample(code: u8) -> f64 {
    static LINEAR: OnceLock<[f64; 256]> = OnceLock::new();
    LINEAR.get_or_init(|| std::array::from_fn(|n| srgb_to_linear(n as f64)))[usize::from(code)]
}

pub(crate) fn srgb_code(linear: f64) -> u8 {
    // Compare in linear light against the exact half-code thresholds rather
    // than calling the inverse power function for every output sample.
    static THRESHOLDS: OnceLock<[f64; 255]> = OnceLock::new();
    THRESHOLDS
        .get_or_init(|| std::array::from_fn(|n| srgb_to_linear(n as f64 + 0.5)))
        .partition_point(|&threshold| threshold <= linear) as u8
}

impl SampleSpace {
    fn decode(self, code: u8) -> f64 {
        match self {
            Self::Srgb => linear_sample(code),
            #[cfg(feature = "png-codec")]
            Self::Data => f64::from(code),
        }
    }

    fn encode(self, value: f64) -> u8 {
        match self {
            Self::Srgb => srgb_code(value),
            #[cfg(feature = "png-codec")]
            Self::Data => value.round() as u8,
        }
    }
}

/// Streaming box filter that keeps one horizontally filtered row and one
/// vertical accumulator. Every destination cell covers the exact geometric
/// intersection with source pixel boxes, including odd ratios and upscaling.
/// Integer-scaled edges avoid fractional-boundary gaps or double counting.
pub(crate) struct AreaRows {
    source: (u32, u32),
    target: (u32, u32),
    output: Vec<u8>,
    horizontal: Vec<[f64; 3]>,
    vertical: Vec<[f64; 3]>,
    next_source: u32,
    next_target: u32,
    space: SampleSpace,
}

impl AreaRows {
    pub(crate) fn new(
        source: (u32, u32),
        target: (u32, u32),
        space: SampleSpace,
        max_bytes: usize,
    ) -> Option<Self> {
        RgbImage::rgb_byte_count(source.0, source.1)?;
        let len = RgbImage::rgb_byte_count(target.0, target.1)?;
        if len > max_bytes {
            return None;
        }
        fn row(width: u32) -> Option<Vec<[f64; 3]>> {
            let mut row = Vec::new();
            row.try_reserve_exact(width as usize).ok()?;
            row.resize(width as usize, [0.; 3]);
            Some(row)
        }
        let mut output = Vec::new();
        output.try_reserve_exact(len).ok()?;
        Some(Self {
            source,
            target,
            output,
            horizontal: row(target.0)?,
            vertical: row(target.0)?,
            next_source: 0,
            next_target: 0,
            space,
        })
    }

    pub(crate) fn push(&mut self, pixel: impl Fn(usize) -> [u8; 3]) -> Option<()> {
        if self.next_source >= self.source.1 {
            return None;
        }
        let sw = u64::from(self.source.0);
        let dw = u64::from(self.target.0);
        for (x, h) in self.horizontal.iter_mut().enumerate() {
            let start = x as u64 * sw;
            let end = start + sw;
            let first = start / dw;
            let past = end.div_ceil(dw);
            *h = [0.; 3];
            for i in first..past {
                let overlap = end.min((i + 1) * dw) - start.max(i * dw);
                for (sum, sample) in h.iter_mut().zip(pixel(i as usize)) {
                    *sum += overlap as f64 * self.space.decode(sample);
                }
            }
        }

        let sh = u64::from(self.source.1);
        let dh = u64::from(self.target.1);
        let source_top = u64::from(self.next_source) * dh;
        let source_bottom = source_top + dh;
        let normalization = (sw * sh) as f64;
        while self.next_target < self.target.1 {
            let target_top = u64::from(self.next_target) * sh;
            let target_bottom = target_top + sh;
            if target_top >= source_bottom {
                break;
            }
            let overlap = target_bottom.min(source_bottom) - target_top.max(source_top);
            for (a, b) in self.vertical.iter_mut().zip(&self.horizontal) {
                for (acc, value) in a.iter_mut().zip(b) {
                    *acc += overlap as f64 * value;
                }
            }
            if target_bottom > source_bottom {
                break;
            }
            for column in &mut self.vertical {
                self.output
                    .extend(column.map(|value| self.space.encode(value / normalization)));
                *column = [0.; 3];
            }
            self.next_target += 1;
        }
        self.next_source += 1;
        Some(())
    }

    pub(crate) fn finish(self) -> Option<RgbImage> {
        (self.next_source == self.source.1 && self.next_target == self.target.1).then_some(())?;
        RgbImage::from_rgb_bytes(self.target.0, self.target.1, self.output)
    }
}
