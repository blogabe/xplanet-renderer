//! PNG image data compressed in independent bands of rows.
//!
//! Every band is filtered against the real row above it and deflated on its
//! own, then ended on a byte boundary, so the bands join into one ordinary
//! zlib stream. Band height depends only on the image, which keeps the file
//! identical for any number of threads.

use flate2::{Compress, Compression, FlushCompress, Status};
use std::io;

/// Filtered bytes per band. A new band cannot refer back to earlier rows, so
/// much smaller bands would cost compression.
const BAND_BYTES: usize = 1 << 20;

/// The data of consecutive IDAT chunks for tightly packed 8-bit samples.
pub(super) fn image_data(
    pixels: &[u8],
    stride: usize,
    bytes_per_pixel: usize,
    level: u32,
) -> io::Result<Vec<Vec<u8>>> {
    let rows = pixels.len() / stride;
    let band_rows = (BAND_BYTES / (stride + 1)).max(1);
    let starts: Vec<usize> = (0..rows).step_by(band_rows).collect();
    let bands = crate::parallel::map(&starts, |&start| {
        let count = band_rows.min(rows - start);
        let above = start
            .checked_sub(1)
            .map(|y| &pixels[y * stride..][..stride]);
        let filtered = xplanet_native_math::accelerated(
            #[inline(always)]
            || {
                filter_rows(
                    &pixels[start * stride..][..count * stride],
                    above,
                    stride,
                    bytes_per_pixel,
                )
            },
        );
        let mut adler = simd_adler32::Adler32::new();
        adler.write(&filtered);
        deflate(&filtered, level, start + count == rows)
            .map(|data| (data, adler.finish(), filtered.len()))
    });
    let mut checksum = 1;
    let mut chunks = Vec::with_capacity(bands.len());
    for (index, band) in bands.into_iter().enumerate() {
        let (mut data, adler, len) = band?;
        checksum = join_adler(checksum, adler, len);
        if index == 0 {
            // zlib header: deflate, 32 KiB window, and the level hint.
            data.splice(
                ..0,
                if level < 2 {
                    [0x78, 0x01]
                } else {
                    [0x78, 0x9c]
                },
            );
        }
        chunks.push(data);
    }
    if let Some(last) = chunks.last_mut() {
        last.extend(checksum.to_be_bytes());
    }
    Ok(chunks)
}

fn deflate(input: &[u8], level: u32, last: bool) -> io::Result<Vec<u8>> {
    let mut state = Compress::new(Compression::new(level), false);
    let mut output = Vec::new();
    output
        .try_reserve(input.len() / 2 + 1024)
        .map_err(io::Error::other)?;
    let flush = if last {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    loop {
        let rest = &input[state.total_in() as usize..];
        let status = state
            .compress_vec(rest, &mut output, flush)
            .map_err(io::Error::other)?;
        let consumed = state.total_in() as usize == input.len();
        let finished = if last {
            status == Status::StreamEnd
        } else {
            // Spare room after a flush means that nothing is still pending.
            consumed && output.len() < output.capacity()
        };
        if finished {
            return Ok(output);
        }
        output
            .try_reserve((input.len() / 4).max(4096))
            .map_err(io::Error::other)?;
    }
}

/// The Adler-32 of two joined parts, given the second part's length.
fn join_adler(first: u32, second: u32, second_len: usize) -> u32 {
    const BASE: u64 = 65521;
    let (a1, b1) = (u64::from(first & 0xffff), u64::from(first >> 16));
    let (a2, b2) = (u64::from(second & 0xffff), u64::from(second >> 16));
    let len = second_len as u64 % BASE;
    let a = (a1 + a2 + BASE - 1) % BASE;
    let b = (b1 + b2 + len * (a1 + BASE - 1)) % BASE;
    (b << 16 | a) as u32
}

/// Prefix each row with its filter type, choosing the filter whose residuals
/// have the smallest sum of magnitudes.
#[inline(always)]
fn filter_rows(pixels: &[u8], above: Option<&[u8]>, stride: usize, bpp: usize) -> Vec<u8> {
    let rows = pixels.len() / stride;
    let mut output = Vec::with_capacity(rows * (stride + 1));
    let blank = vec![0; stride];
    let mut above = above.unwrap_or(&blank);
    let mut trials = [(); 5].map(|()| vec![0u8; stride]);
    for row in pixels.chunks_exact(stride) {
        let (head, tail) = row.split_at(bpp.min(stride));
        let (up_head, up_tail) = above.split_at(head.len());
        let left = &row[..tail.len()];
        let corner = &above[..tail.len()];
        let [none, sub, up, average, paeth] = &mut trials;
        none.copy_from_slice(row);
        for i in 0..head.len() {
            sub[i] = head[i];
            up[i] = head[i].wrapping_sub(up_head[i]);
            average[i] = head[i].wrapping_sub(up_head[i] / 2);
            paeth[i] = head[i].wrapping_sub(up_head[i]);
        }
        for ((out, &x), &a) in sub[head.len()..].iter_mut().zip(tail).zip(left) {
            *out = x.wrapping_sub(a);
        }
        for ((out, &x), &b) in up[head.len()..].iter_mut().zip(tail).zip(up_tail) {
            *out = x.wrapping_sub(b);
        }
        for (((out, &x), &a), &b) in average[head.len()..]
            .iter_mut()
            .zip(tail)
            .zip(left)
            .zip(up_tail)
        {
            *out = x.wrapping_sub(((u16::from(a) + u16::from(b)) / 2) as u8);
        }
        for ((((out, &x), &a), &b), &c) in paeth[head.len()..]
            .iter_mut()
            .zip(tail)
            .zip(left)
            .zip(up_tail)
            .zip(corner)
        {
            *out = x.wrapping_sub(predict(a, b, c));
        }
        let mut best = (u64::MAX, 0);
        for (kind, trial) in trials.iter().enumerate() {
            let cost = trial
                .iter()
                .map(|&v| u64::from((v as i8).unsigned_abs()))
                .sum();
            if cost < best.0 {
                best = (cost, kind);
            }
        }
        output.push(best.1 as u8);
        output.extend_from_slice(&trials[best.1]);
        above = row;
    }
    output
}

/// The PNG Paeth predictor for left, above and above-left samples.
#[inline(always)]
fn predict(a: u8, b: u8, c: u8) -> u8 {
    let (x, y, z) = (i16::from(a), i16::from(b), i16::from(c));
    let to_a = (y - z).abs();
    let to_b = (x - z).abs();
    let to_c = (x + y - 2 * z).abs();
    if to_a <= to_b && to_a <= to_c {
        a
    } else if to_b <= to_c {
        b
    } else {
        c
    }
}
