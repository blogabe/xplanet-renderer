//! Uncompressed Windows BMP output used by the legacy renderer.
#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use crate::raster::RgbImage;
use std::io::{self, Write};

/// Write bottom-up, 24-bit BGR rows with zeroed four-byte alignment padding.
pub fn write_rgb24(mut output: impl Write, image: &RgbImage) -> io::Result<()> {
    let (width, height) = image.dimensions();
    let (width, height) = (width as usize, height as usize);
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "BMP dimensions exceed format limits",
        )
    };
    let row = width
        .checked_mul(3)
        .and_then(|n| n.checked_add(3))
        .map(|n| n & !3)
        .ok_or_else(invalid)?;
    let pixels = height
        .checked_mul(row)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(invalid)?;
    let file = pixels
        .checked_add(54)
        .filter(|n| *n <= i32::MAX as u32)
        .ok_or_else(invalid)?;
    let mut header = [0u8; 54];
    header[..2].copy_from_slice(b"BM");
    for (offset, value) in [
        (2, file),
        (10, 54),
        (14, 40),
        (18, width as u32),
        (22, height as u32),
        (34, pixels),
    ] {
        header[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    header[26] = 1;
    header[28] = 24;
    output.write_all(&header)?;
    let mut encoded = vec![0; row];
    for rgb in image.rgb_bytes().chunks_exact(width * 3).rev() {
        for (dst, src) in encoded.chunks_exact_mut(3).zip(rgb.chunks_exact(3)) {
            dst.copy_from_slice(&[src[2], src[1], src[0]]);
        }
        output.write_all(&encoded)?;
    }
    Ok(())
}
