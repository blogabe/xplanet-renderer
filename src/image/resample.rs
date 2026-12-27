//! Area filtering for opaque 8-bit textures, including streamed input rows.

use std::sync::OnceLock;

use xplanet_native_math::LegacyFma;

use crate::{math::Rounding, raster::RgbImage};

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

/// The bilinear overlay resize of the 1.6.2 image loader.
///
/// Longitude wraps to column zero, latitude clamps to the last row, and
/// each sample is rounded once after summing its four contributions.
pub(crate) struct LegacyGrid {
    columns: Vec<(u32, u32, f64)>,
    source_height: u32,
    vertical_scale: f64,
    rounding: Rounding,
}

impl LegacyGrid {
    pub(crate) fn new(source: (u32, u32), target: (u32, u32), rounding: Rounding) -> Option<Self> {
        let scale = f64::from(target.0) / f64::from(source.0);
        let mut columns = Vec::new();
        columns.try_reserve_exact(target.0 as usize).ok()?;
        columns.extend((0..target.0).map(|x| {
            let x = (f64::from(x) / scale).min(f64::from(source.0) - 0.5);
            let left = x.floor() as u32;
            (left, (left + 1) % source.0, x - x.floor())
        }));
        Some(Self {
            columns,
            source_height: source.1,
            vertical_scale: f64::from(target.1) / f64::from(source.1),
            rounding,
        })
    }

    /// The two source rows of a target row, and the weight of the first.
    pub(crate) fn source_rows(&self, y: u32) -> (u32, u32, f64) {
        let y = (f64::from(y) / self.vertical_scale).min(f64::from(self.source_height) - 0.5);
        let top = y.floor() as u32;
        (
            top,
            (top + 1).min(self.source_height - 1),
            1.0 - (y - y.floor()),
        )
    }

    /// Blend two source rows of `N` samples per pixel. Gray inputs repeat
    /// their first sample, whose three channel sums would be identical.
    #[inline(always)]
    pub(crate) fn blend_row<const N: usize>(
        &self,
        top: &[u8],
        bottom: &[u8],
        weight: f64,
        out: &mut [u8],
    ) {
        match self.rounding {
            Rounding::Shipping => {
                self.blend::<N>(top, bottom, weight, out, |a, b, c| a.legacy_fma(b, c));
            }
            Rounding::Diagnostic => {
                self.blend::<N>(top, bottom, weight, out, |a, b, c| a * b + c);
            }
        }
    }

    #[inline(always)]
    fn blend<const N: usize>(
        &self,
        top: &[u8],
        bottom: &[u8],
        u: f64,
        out: &mut [u8],
        madd: impl Fn(f64, f64, f64) -> f64,
    ) {
        let top = top.as_chunks::<N>().0;
        let bottom = bottom.as_chunks::<N>().0;
        for (&(left, right, t), pixel) in self.columns.iter().zip(out.as_chunks_mut::<3>().0) {
            let top_right = t * u;
            let weights = [
                u - top_right,
                top_right,
                1.0 - t - u + top_right,
                t - top_right,
            ];
            let (left, right) = (left as usize, right as usize);
            let corners = [&top[left], &top[right], &bottom[left], &bottom[right]];
            let sample = |channel: usize| {
                let mut sum = 0.0;
                for (weight, corner) in weights.iter().zip(corners) {
                    sum = madd(*weight, f64::from(corner[channel]), sum);
                }
                (sum + 0.5) as u8
            };
            *pixel = if N >= 3 {
                [sample(0), sample(1), sample(2)]
            } else {
                [sample(0); 3]
            };
        }
    }
}

/// Applies [`LegacyGrid`] to rows as they are decoded, so a large layer never
/// has to be stored at its own size.
#[cfg(feature = "png-codec")]
pub(crate) struct LegacyRows {
    grid: LegacyGrid,
    target: (u32, u32),
    channels: usize,
    previous: Vec<u8>,
    output: Vec<u8>,
    next_target: u32,
    next_source: u32,
}

#[cfg(feature = "png-codec")]
impl LegacyRows {
    pub(crate) fn new(
        source: (u32, u32),
        target: (u32, u32),
        channels: usize,
        rounding: Rounding,
        max_bytes: usize,
    ) -> Option<Self> {
        let len = RgbImage::rgb_byte_count(target.0, target.1).filter(|&n| n <= max_bytes)?;
        Some(Self {
            grid: LegacyGrid::new(source, target, rounding)?,
            target,
            channels,
            previous: crate::raster::zeroed(source.0 as usize * channels)?,
            output: crate::raster::zeroed(len)?,
            next_target: 0,
            next_source: 0,
        })
    }

    pub(crate) fn push(&mut self, row: &[u8]) -> Option<()> {
        if row.len() != self.previous.len() {
            return None;
        }
        let source = self.next_source;
        self.next_source += 1;
        let stride = self.target.0 as usize * 3;
        while self.next_target < self.target.1 {
            let (top, bottom, weight) = self.grid.source_rows(self.next_target);
            if bottom > source {
                if top == source {
                    self.previous.copy_from_slice(row);
                }
                break;
            }
            let out = &mut self.output[self.next_target as usize * stride..][..stride];
            let first = if top == source { row } else { &self.previous };
            let grid = &self.grid;
            let channels = self.channels;
            xplanet_native_math::accelerated(
                #[inline(always)]
                || match channels {
                    1 => grid.blend_row::<1>(first, row, weight, out),
                    2 => grid.blend_row::<2>(first, row, weight, out),
                    3 => grid.blend_row::<3>(first, row, weight, out),
                    _ => grid.blend_row::<4>(first, row, weight, out),
                },
            );
            self.next_target += 1;
        }
        Some(())
    }

    pub(crate) fn finish(self) -> Option<RgbImage> {
        (self.next_target == self.target.1).then_some(())?;
        RgbImage::from_rgb_bytes(self.target.0, self.target.1, self.output)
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
