//! Geometry for the renderer's map projections.

#![allow(
    clippy::manual_is_multiple_of,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]
#![allow(
    clippy::too_many_arguments,
    reason = "Keep the existing parity interfaces; parameter-object refactors are separate work."
)]

use xplanet_native_math::LegacyFma;

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::num::NonZeroU32;

pub use crate::math::Rounding;
use crate::math::multiply_add;

/// Rectangular equirectangular projection with the legacy longitude seam.
#[derive(Clone, Copy, Debug)]
pub struct Rectangular {
    width: f64,
    height: f64,
    west: f64,
    north: f64,
    dlon: f64,
    dlat: f64,
    wraps: bool,
    rounding: Rounding,
}

impl Rectangular {
    /// Builds a whole-body map. The central longitude is in radians.
    pub fn global(
        width: NonZeroU32,
        height: NonZeroU32,
        center_lon: f64,
        rounding: Rounding,
    ) -> Self {
        let (width, height) = (f64::from(width.get()), f64::from(height.get()));
        Self {
            width,
            height,
            west: center_lon - PI,
            north: FRAC_PI_2,
            dlon: TAU / width,
            dlat: PI / height,
            wraps: true,
            rounding,
        }
    }

    /// Builds a non-wrapping map patch. All angles are in radians; the
    /// east-west extent can be negative for a flipped body.
    pub fn bounded(
        dimensions: (NonZeroU32, NonZeroU32),
        north_west: (f64, f64),
        span_lon_lat: (f64, f64),
        rounding: Rounding,
    ) -> Self {
        let (width, height) = (f64::from(dimensions.0.get()), f64::from(dimensions.1.get()));
        Self {
            width,
            height,
            west: north_west.1,
            north: north_west.0,
            dlon: span_lon_lat.0 / width,
            dlat: span_lon_lat.1 / height,
            wraps: false,
            rounding,
        }
    }

    /// Returns longitude and latitude in radians for a pixel coordinate.
    #[inline(always)]
    pub fn pixel_to_spherical(self, x: f64, y: f64) -> (f64, f64) {
        match self.rounding {
            Rounding::Shipping => (
                x.legacy_fma(self.dlon, self.west),
                (-y).legacy_fma(self.dlat, self.north),
            ),
            Rounding::Diagnostic => (x * self.dlon + self.west, self.north - y * self.dlat),
        }
    }

    /// Returns a fractional pixel coordinate, preserving the one-wrap and
    /// south-pole rules of the 1.6.2 projection.
    pub fn spherical_to_pixel(self, lon: f64, lat: f64) -> (f64, f64) {
        let lon = if lon > PI {
            lon - TAU
        } else if lon < -PI {
            lon + TAU
        } else {
            lon
        };
        let mut x = (lon - self.west) / self.dlon;
        let mut y = (self.north - lat) / self.dlat;
        if self.wraps {
            if x >= self.width {
                x -= self.width;
            } else if x < 0.0 {
                x += self.width;
            }
            if y >= self.height {
                y = self.height - 1.0;
            }
        }
        (x, y)
    }
}

/// Lambert cylindrical equal-area projection used by 1.6.2.
#[derive(Clone, Copy, Debug)]
pub struct Lambert {
    width: u32,
    height: u32,
    rotation: Option<SphereRotation>,
}

impl Lambert {
    /// Initializes the east-positive map for the given spherical observer
    /// center and roll (all angles in radians).
    pub fn new(
        width: NonZeroU32,
        height: NonZeroU32,
        center_lat: f64,
        center_lon: f64,
        roll: f64,
        rounding: Rounding,
    ) -> Self {
        Self {
            width: width.get(),
            height: height.get(),
            rotation: (center_lat != 0.0 || center_lon != 0.0 || roll != 0.0)
                .then(|| SphereRotation::new(roll, center_lat, -center_lon, rounding)),
        }
    }

    /// Returns longitude and latitude in radians for a pixel coordinate.
    #[inline(always)]
    pub fn pixel_to_spherical(self, x: f64, y: f64) -> (f64, f64) {
        let lon = (x - f64::from(self.width / 2)) * TAU / f64::from(self.width);
        let lat = (1.0 - 2.0 * y / f64::from(self.height))
            .clamp(-1.0, 1.0)
            .asin();
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |r| r.rotate(r.to_surface, lon, lat));
        (wrap_once(lon, false), lat)
    }

    /// Returns a fractional pixel coordinate and whether its row is visible.
    pub fn spherical_to_pixel(self, lon: f64, lat: f64) -> (f64, f64, bool) {
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |r| r.rotate(r.to_map, lon, lat));
        let x = f64::from(self.width) * wrap_once(lon, true) / TAU + f64::from(self.width / 2);
        let y = (1.0 - lat.sin()) * f64::from(self.height) / 2.0;
        (x, y, !(y < 0.0 || y >= f64::from(self.height)))
    }
}

/// Mercator projection with the legacy maximum unrotated latitude.
#[derive(Clone, Copy, Debug)]
pub struct Mercator {
    width: u32,
    height: u32,
    vertical_scale: f64,
    rotation: Option<SphereRotation>,
}

impl Mercator {
    /// Builds an east-positive map; all angles are in radians.
    /// The magnitude of the latitude limit must be between zero and π/2.
    pub fn new(
        width: NonZeroU32,
        height: NonZeroU32,
        center: crate::earth_geometry::Geographic,
        roll: f64,
        latitude_limit: f64,
        rounding: Rounding,
    ) -> Option<Self> {
        let limit = latitude_limit.abs();
        if !(0.0 < limit && limit < FRAC_PI_2)
            || !center.latitude.is_finite()
            || !center.longitude.is_finite()
            || !roll.is_finite()
        {
            return None;
        }
        Some(Self {
            width: width.get(),
            height: height.get(),
            vertical_scale: (PI / 4.0 + limit / 2.0).tan().ln() / FRAC_PI_2,
            rotation: (center.latitude != 0.0 || center.longitude != 0.0 || roll != 0.0)
                .then(|| SphereRotation::new(roll, center.latitude, -center.longitude, rounding)),
        })
    }

    /// Returns longitude and latitude in radians using legacy pixel centers.
    #[inline(always)]
    pub fn pixel_to_spherical(self, x: f64, y: f64) -> (f64, f64) {
        let lon = (x - f64::from(self.width / 2)) * TAU / f64::from(self.width);
        let y =
            (f64::from(self.height / 2) - y) * self.vertical_scale * PI / f64::from(self.height);
        let lat = y.sinh().atan();
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |r| r.rotate(r.to_surface, lon, lat));
        (wrap_once(lon, false), lat)
    }
    /// Returns fractional screen coordinates for a visible point.
    pub fn spherical_to_pixel(self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |r| r.rotate(r.to_map, lon, lat));
        let x = f64::from(self.width) * wrap_once(lon, true) / TAU + f64::from(self.width / 2);
        let y = f64::from(self.height / 2)
            - f64::from(self.height) * (PI / 4.0 + lat / 2.0).tan().ln()
                / (self.vertical_scale * PI);
        (0.0..f64::from(self.height)).contains(&y).then_some((x, y))
    }
}

#[inline(always)]
pub(crate) fn wrap_once(lon: f64, wrap_edge: bool) -> f64 {
    if lon > PI || (wrap_edge && lon == PI) {
        lon - TAU
    } else if lon < -PI {
        lon + TAU
    } else {
        lon
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SphereRotation {
    pub(crate) to_surface: [[f64; 3]; 3],
    pub(crate) to_map: [[f64; 3]; 3],
    rounding: Rounding,
}

impl SphereRotation {
    pub(crate) fn new(x: f64, y: f64, z: f64, rounding: Rounding) -> Self {
        let m = |a, b, c| multiply_add(rounding, a, b, c);
        let (sx, cx) = sin_cos(x);
        let (sy, cy) = sin_cos(y);
        let (sz, cz) = sin_cos(z);
        let to_surface = [
            [cy * cz, m(sx * sy, cz, cx * sz), m(-cx * sy, cz, sx * sz)],
            [-cy * sz, m(-sx * sy, sz, cx * cz), m(cx * sy, sz, sx * cz)],
            [sy, -sx * cy, cx * cy],
        ];
        // Compute the reverse independently, not as a transpose: the legacy
        // trig and signed operations are evaluated for the negative angles.
        let (sx, cx) = sin_cos(-x);
        let (sy, cy) = sin_cos(-y);
        let (sz, cz) = sin_cos(-z);
        let to_map = [
            [cy * cz, cy * sz, -sy],
            [m(-cx, sz, sx * sy * cz), m(sx * sy, sz, cx * cz), sx * cy],
            [m(cx * sy, cz, sx * sz), m(-sx, cz, cx * sy * sz), cx * cy],
        ];
        Self {
            to_surface,
            to_map,
            rounding,
        }
    }

    #[inline(always)]
    pub(crate) fn rotate(self, rows: [[f64; 3]; 3], lon: f64, lat: f64) -> (f64, f64) {
        let (sin_lat, cos_lat) = sin_cos(lat);
        let (sin_lon, cos_lon) = sin_cos(lon);
        let v = [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat];
        let m = |a, b, c| multiply_add(self.rounding, a, b, c);
        let [x, y, z] = rows.map(|r| m(r[2], v[2], m(r[0], v[0], r[1] * v[1])));
        (y.atan2(x), z.asin())
    }
}

#[inline(never)]
pub(crate) fn sin_cos(radians: f64) -> (f64, f64) {
    radians.sin_cos()
}

/// The legacy finite-range orthographic projection.
#[derive(Clone, Copy, Debug)]
pub struct Orthographic {
    width: u32,
    height: u32,
    center: [f64; 2],
    display_scale: f64,
    range: f64,
    rotation: Option<SphereRotation>,
    mode: Rounding,
}

impl Orthographic {
    /// Creates a projection whose requested radius is a fraction of height.
    /// Range is measured in target radii and must exceed one.
    pub fn new(
        width: NonZeroU32,
        height: NonZeroU32,
        center_lat: f64,
        center_lon: f64,
        roll: f64,
        radius: f64,
        range: f64,
        mode: Rounding,
    ) -> Option<Self> {
        if !radius.is_finite() || radius <= 0.0 || !range.is_finite() || range <= 1.0 {
            return None;
        }
        let center = |size: u32| f64::from(size / 2) - if size % 2 == 0 { 0.5 } else { 0.0 };
        Some(Self {
            width: width.get(),
            height: height.get(),
            center: [center(width.get()), center(height.get())],
            display_scale: radius
                * f64::from(height.get())
                * ((range + 1.0) / (range - 1.0)).sqrt(),
            range,
            rotation: (center_lat != 0.0 || center_lon != 0.0 || roll != 0.0)
                .then(|| SphereRotation::new(roll, center_lat, -center_lon, mode)),
            mode,
        })
    }

    /// Override the pixel center set by the legacy -center option.
    pub fn with_pixel_center(mut self, center: Option<[f64; 2]>) -> Self {
        if let Some(center) = center {
            self.center = center;
        }
        self
    }

    /// Returns fractional coordinates for a visible geographic marker.
    pub fn spherical_to_pixel(self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        let m = |a, b, c| multiply_add(self.mode, a, b, c);
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |r| r.rotate(r.to_map, lon, lat));
        let coslat = axis_cos(lat);
        let facing = coslat * axis_cos(lon);
        if facing < 0.0 {
            return None;
        }
        let k = (self.range - 1.0) / (self.range - facing);
        let x = m((k * coslat) * lon.sin(), self.display_scale, self.center[0]);
        let y = m(-(k * lat.sin()), self.display_scale, self.center[1]);
        if !(0.0..f64::from(self.width)).contains(&x) || !(0.0..f64::from(self.height)).contains(&y)
        {
            return None;
        }
        // Preserve the 1.6.2 test in absolute screen coordinates near the limb.
        if self.range * facing < 1.0 && m(x, x, y * y).sqrt() < self.display_scale {
            return None;
        }
        Some((x, y))
    }

    /// Returns (longitude, latitude, limb brightness) for a pixel on the body.
    #[inline(always)]
    pub fn pixel_to_surface(self, x: f64, y: f64) -> Option<(f64, f64, f64)> {
        let m = |a, b, c| multiply_add(self.mode, a, b, c);
        let x = (x - self.center[0]) / self.display_scale;
        let y = (self.center[1] - y) / self.display_scale;
        let rho2 = m(x, x, y * y);
        if !rho2.is_finite() || rho2 > 1.0 {
            return None;
        }
        let rho = rho2.sqrt();
        let (lon, lat) = if rho == 0.0 {
            (0.0, 0.0)
        } else {
            let p = self.range - 1.0;
            let argument = p * m(-rho2, self.range + 1.0, p);
            if argument < 0.0 {
                return None;
            }
            let sinc = rho * (self.range * p - argument.sqrt()) / (p * p + rho2);
            let cosc = m(-sinc, sinc, 1.0).sqrt();
            let inner = y * sinc / rho;
            if inner.abs() > 1.0 {
                return None;
            }
            ((x * sinc).atan2(rho * cosc), inner.asin())
        };
        let cos_center = axis_cos(lat) * axis_cos(lon);
        let sin_center2 = m(-cos_center, cos_center, 1.0);
        let distance2 = m(-2.0 * self.range, cos_center, self.range * self.range) + 1.0;
        let sin_emission2 = self.range * self.range / distance2 * sin_center2;
        let brightness = photo_lookup((1.0 - sin_emission2).sqrt().abs(), self.mode);
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |r| r.rotate(r.to_surface, lon, lat));
        Some((wrap_once(lon, false), lat, brightness))
    }
}

#[inline(never)]
pub(crate) fn axis_cos(radians: f64) -> f64 {
    radians.cos()
}

pub(crate) fn photo_lookup(x: f64, mode: Rounding) -> f64 {
    if x < 0.0 {
        return 0.0;
    }
    for i in 1..10 {
        let hi = f64::from(i) / 9.0;
        if hi > x {
            let lo = f64::from(i - 1) / 9.0;
            let fraction = (x - lo) / (hi - lo);
            return multiply_add(mode, fraction, hi.sqrt() - lo.sqrt(), lo.sqrt());
        }
    }
    1.0
}
