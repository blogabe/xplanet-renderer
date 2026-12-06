//! Runtime-dispatched fused RGB8 resampling for x86-64.

/// Append the fused legacy resize to an empty preallocated destination if
/// this CPU supports the kernel. On false, the destination is unchanged.
pub fn resize_rgb8_fma(
    source: &[u8],
    source_size: (u32, u32),
    size: (u32, u32),
    data: &mut Vec<u8>,
) -> bool {
    let bytes = |(w, h): (u32, u32)| {
        (w as usize)
            .checked_mul(h as usize)
            .and_then(|pixels| pixels.checked_mul(3))
            .filter(|n| *n != 0)
    };
    if bytes(source_size) != Some(source.len())
        || !data.is_empty()
        || !bytes(size).is_some_and(|n| n <= data.capacity())
        || !std::is_x86_feature_detected!("avx")
        || !std::is_x86_feature_detected!("fma")
        || !std::is_x86_feature_detected!("sse4.1")
    {
        return false;
    }
    // SAFETY: AVX OS state and required CPU features were checked above. The kernel uses only
    // checked slice indexing and ordinary Vec operations.
    unsafe { resize(source, source_size, size, data) };
    true
}

#[target_feature(enable = "fma,sse4.1")]
unsafe fn resize(source: &[u8], source_size: (u32, u32), size: (u32, u32), data: &mut Vec<u8>) {
    let (sw, sh) = source_size;
    let (width, height) = size;
    let sx = f64::from(width) / f64::from(sw);
    let sy = f64::from(height) / f64::from(sh);
    let stride = sw as usize;
    for y in 0..height {
        let row = (f64::from(y) / sy).clamp(-0.5, f64::from(sh) - 0.5);
        let row_floor = row.floor();
        let y0 = row_floor as i64;
        let y1 = ((y0 + 1) as usize).min(sh as usize - 1);
        let y0 = y0.max(0) as usize;
        let u = 1.0 - (row - row_floor);
        for x in 0..width {
            let col = (f64::from(x) / sx).clamp(-0.5, f64::from(sw) - 0.5);
            let col_floor = col.floor();
            let x0 = col_floor as i64;
            let x1 = ((x0 + 1) as usize) % stride;
            let x0 = if x0 < 0 { stride - 1 } else { x0 as usize };
            let t = col - col_floor;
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
            let mut pixel = [0_f64; 3];
            for (weight, offset) in weights.into_iter().zip(offsets) {
                for (dst, &src) in pixel.iter_mut().zip(&source[offset * 3..][..3]) {
                    *dst = weight.mul_add(f64::from(src), *dst);
                }
            }
            data.extend(pixel.map(|v| (v + 0.5).floor() as u8));
        }
    }
}
