//! Legacy cloud-layer composition before day/night illumination.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use xplanet_native_math::LegacyFma;

use crate::{math::Rounding, parallel, raster::RgbImage};

/// Cloud layer controls as used by the 1.6.2 renderer.
#[derive(Clone, Copy, Debug)]
pub struct CloudSettings {
    /// The per-channel gamma curve; one leaves the source samples unchanged.
    pub gamma: f64,
    /// A pixel's gamma-adjusted red channel must meet this threshold.
    pub threshold: u8,
    /// Brightness of the clouds on the night side.
    pub shade: f64,
}

/// Overlays a same-sized cloud texture on both RGB inputs (not yet lit).
///
/// Returns `None` if dimensions differ or settings are nonfinite/out of range.
pub fn overlay(
    day: &RgbImage,
    night: &RgbImage,
    cloud: &RgbImage,
    settings: CloudSettings,
    rounding: Rounding,
) -> Option<(RgbImage, RgbImage)> {
    let (w, h) = day.dimensions();
    if cloud.dimensions() != (w, h)
        || night.dimensions() != (w, h)
        || !settings.gamma.is_finite()
        || !(0.0..=1.0).contains(&settings.shade)
    {
        return None;
    }
    let gamma_map: [u8; 256] = std::array::from_fn(|i| {
        if settings.gamma == 1.0 {
            i as u8
        } else if settings.gamma > 0.0 {
            ((i as f64 / 255.0).powf(1.0 / settings.gamma) * 255.0) as u8
        } else {
            0
        }
    });
    let mut morning = day.rgb_bytes().to_vec();
    let mut evening = night.rgb_bytes().to_vec();
    let blend = |cloud: u8, day: u8, night: u8| {
        let value = f64::from(gamma_map[usize::from(cloud)]);
        let opacity = value / 255.0;
        let background = 1.0 - opacity;
        let m = |a: f64, b, c| match rounding {
            Rounding::Shipping => a.legacy_fma(b, c),
            Rounding::Diagnostic => a * b + c,
        };
        (
            m(opacity, value, background * f64::from(day)) as u8,
            m(
                opacity * settings.shade,
                value,
                background * f64::from(night),
            ) as u8,
        )
    };
    let stride = w as usize * 3;
    let mut both: Vec<_> = morning
        .chunks_exact_mut(stride)
        .zip(evening.chunks_exact_mut(stride))
        .collect();
    parallel::row_groups(
        &mut both,
        stride,
        #[inline(always)]
        |y, (morning, evening)| {
            let cloud = &cloud.rgb_bytes()[y * stride..][..stride];
            for ((bright, dark), source) in morning
                .chunks_exact_mut(3)
                .zip(evening.chunks_exact_mut(3))
                .zip(cloud.chunks_exact(3))
            {
                if gamma_map[usize::from(source[0])] >= settings.threshold {
                    for channel in 0..3 {
                        (bright[channel], dark[channel]) =
                            blend(source[channel], bright[channel], dark[channel]);
                    }
                }
            }
        },
    );
    Some((
        RgbImage::from_rgb_bytes(w, h, morning)?.with_map_bounds(day.map_bounds()),
        RgbImage::from_rgb_bytes(w, h, evening)?.with_map_bounds(night.map_bounds()),
    ))
}

/// Normalize a classic 640×350 SSEC Mollweide composite before layer resizing.
///
/// The historical 620×310 work area has fixed 10×10 repair tiles. Refuse
/// other input sizes rather than reading past a cropped image.
pub fn normalize_ssec(source: &RgbImage) -> Option<RgbImage> {
    if source.dimensions() != (640, 350) {
        return None;
    }
    const W: usize = 620;
    const H: usize = 310;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};
    let mut data = vec![0; 3 * W * H];
    for y in 0..H {
        let lat = FRAC_PI_2 - (y as f64 + 0.5) * PI / (H as f64);
        let mut angle = lat;
        for _ in 0..64 {
            let delta = -(angle + angle.sin() - PI * lat.sin()) / (1. + angle.cos());
            angle += delta;
            if delta.abs() <= 1e-5 {
                break;
            }
        }
        angle /= 2.;
        let sy = ((H / 2) as f64 * (1. - angle.sin())) as usize;
        let cos = angle.cos();
        if sy >= H {
            return None;
        }
        for x in 0..W {
            let lon = (x as f64 + 0.5) * TAU / (W as f64) - PI;
            let sx = (((lon / PI * cos) + 1.) * (W as f64) / 2.) as usize;
            if sx >= W {
                return None;
            }
            let from = 3 * ((sy + 20) * 640 + sx + 10);
            let to = 3 * (y * W + x);
            data[to..to + 3].copy_from_slice(&source.rgb_bytes()[from..from + 3]);
        }
    }
    let pink = [255, 0, 255];
    let (mut total, mut n) = (0u64, 0u64);
    for y in (0..H).step_by(10) {
        for x in (0..W).step_by(10) {
            let (mut count, mut sum) = (0usize, 0usize);
            for j in y..y + 10 {
                for i in x..x + 10 {
                    let pos = 3 * (j * W + i);
                    if data[pos..pos + 3] != pink {
                        count += 1;
                        sum += usize::from(data[pos]);
                    }
                }
            }
            total += sum as u64;
            n += count as u64;
            let avg = sum.checked_div(count).unwrap_or(0) as u8;
            for j in y..y + 10 {
                for i in x..x + 10 {
                    let pos = 3 * (j * W + i);
                    if data[pos..pos + 3] == pink {
                        data[pos..pos + 3].fill(avg);
                    }
                }
            }
        }
    }
    let fill = total.checked_div(n).unwrap_or(0) as u8;
    for p in data.chunks_exact_mut(3) {
        if p[0] < 3 {
            p.fill(fill);
        }
    }
    for row in data.chunks_exact_mut(3 * W).take(H - 1) {
        let e = f64::from(row[3]);
        let w = f64::from(row[3 * (W - 2)]);
        row[..3].fill((e + (w - e) / 3.) as u8);
        row[3 * (W - 1)..].fill((w + (e - w) / 3.) as u8);
    }
    let mut counts = [0u32; 256];
    for p in data.chunks_exact(3) {
        counts[p[0] as usize] += 1;
    }
    let zero = counts[0];
    for i in 1..256 {
        counts[i] += counts[i - 1];
    }
    let covered = counts[255] - zero;
    if covered > 0 {
        let table = counts.map(|n| ((255 * (n - zero)) / covered) as u8);
        for value in &mut data {
            *value = table[*value as usize];
        }
    }
    RgbImage::from_rgb_bytes(W as u32, H as u32, data)
}
