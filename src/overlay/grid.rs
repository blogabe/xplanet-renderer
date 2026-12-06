//! Bounded projected geographic grids with legacy subpixel coverage.

use crate::{annotation::RgbaImage, math::Rounding};
use std::f64::consts::{FRAC_PI_2, PI};

/// Latitude and longitude grid density and color.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// Major lines per 90 degrees, at most 90.
    pub major: u32,
    /// Requested minor density between major lines. The renderer caps this.
    pub minor: u32,
    /// RGB line color.
    pub color: [u8; 3],
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            major: 6,
            minor: 15,
            color: [255; 3],
        }
    }
}

impl Grid {
    /// Returns the major and minor step in radians, or rejects invalid major density.
    pub fn steps(self) -> Option<(f64, f64)> {
        if self.major > 90 {
            return None;
        }
        let g = self.major;
        if g == 0 {
            return Some((f64::INFINITY, f64::INFINITY));
        }
        let stride = FRAC_PI_2 / f64::from(g);
        if self.minor == 0 {
            return Some((stride, f64::INFINITY));
        }
        let cap = (2_100_000 - 6 * g - 2) / (g * (16 * g + 6));
        Some((
            stride,
            FRAC_PI_2 / (f64::from(g) * f64::from(self.minor.min(cap))),
        ))
    }

    /// Draws parallels then meridians, preserving the coordinate accumulation
    /// order because both rounding and repeated partial coverage affect pixels.
    pub fn draw(
        self,
        frame: &mut RgbaImage,
        locate: impl Fn(f64, f64) -> Option<(f64, f64)>,
        rounding: Rounding,
    ) -> Option<()> {
        let (major, minor) = self.steps()?;
        let mut point = |lon, lat| {
            if let Some((x, y)) = locate(lon, lat) {
                frame.blend_subpixel(x, y, self.color, rounding);
            }
        };
        for (dlat, dlon) in [(major, minor), (minor, major)] {
            let mut lat = -FRAC_PI_2;
            while lat <= FRAC_PI_2 {
                let mut lon = -PI;
                while lon <= PI {
                    point(lon, lat);
                    lon += dlon;
                }
                lat += dlat;
            }
        }
        Some(())
    }
}
