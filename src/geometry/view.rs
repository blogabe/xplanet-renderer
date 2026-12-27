//! Heliocentric camera transforms used by the perspective globe renderer.

use crate::math::{dot3 as dot, multiply_add as madd};

use crate::math::Rounding;

/// Perspective view of a target in heliocentric Cartesian coordinates.
#[derive(Clone, Copy, Debug)]
pub struct View {
    origin: [f64; 3],
    rotation: [[f64; 3]; 3],
    inverse: [[f64; 3]; 3],
    plane_distance: f64,
    dist_per_pixel: f64,
    mode: Rounding,
}

impl View {
    /// Builds the camera basis from an origin, target and up reference point.
    /// `dist_per_pixel` is in world units at the target plane. `roll` is radians.
    pub fn new(
        origin: [f64; 3],
        target: [f64; 3],
        up: [f64; 3],
        dist_per_pixel: f64,
        roll: f64,
        mode: Rounding,
    ) -> Option<Self> {
        if !dist_per_pixel.is_finite() || dist_per_pixel <= 0.0 || !roll.is_finite() {
            return None;
        }
        let forward = difference(target, origin);
        let reference = difference(up, origin);
        let (z, plane_distance) = unit(forward, mode)?;
        let (x, _) = unit(cross(reference, forward, mode), mode)?;
        let (y, _) = unit(cross(z, x, mode), mode)?;
        let (sin, cos) = sine_cosine(roll);
        let m = |a, b, c| madd(mode, a, b, c);
        let rotation = [
            std::array::from_fn(|i| m(x[i], cos, y[i] * sin)),
            std::array::from_fn(|i| m(-x[i], sin, y[i] * cos)),
            z,
        ];
        let inverse = invert(rotation, mode)?;
        Some(Self {
            origin,
            rotation,
            inverse,
            plane_distance,
            dist_per_pixel,
            mode,
        })
    }

    /// Transforms a heliocentric point into view coordinates.
    pub fn to_view(self, point: [f64; 3]) -> [f64; 3] {
        let point = difference(point, self.origin);
        self.rotation.map(|row| dot(row, point, self.mode))
    }

    /// Transforms view coordinates back to heliocentric coordinates.
    #[inline(always)]
    pub fn to_world(self, point: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| dot(self.inverse[i], point, self.mode) + self.origin[i])
    }

    /// Projects a world point into pixel offsets and a view-space depth.
    /// Returns `None` if the world point projects to a non-finite value.
    pub fn to_pixel(self, point: [f64; 3]) -> Option<[f64; 3]> {
        let [x, y, z] = self.to_view(point);
        let factor = -(self.plane_distance / (z * self.dist_per_pixel));
        let result = [x * factor, y * factor, z];
        result.iter().all(|v| v.is_finite()).then_some(result)
    }

    /// Returns a screen offset in view coordinates at the target plane.
    #[inline(always)]
    pub fn pixel_at_target_plane(self, x: f64, y: f64) -> [f64; 3] {
        [
            x * self.dist_per_pixel,
            y * self.dist_per_pixel,
            self.plane_distance,
        ]
    }
}

#[inline(always)]
fn difference(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn unit(a: [f64; 3], mode: Rounding) -> Option<([f64; 3], f64)> {
    let length = dot(a, a, mode).sqrt();
    (length.is_finite() && length > 0.0).then(|| (a.map(|n| n / length), length))
}

fn cross(a: [f64; 3], b: [f64; 3], mode: Rounding) -> [f64; 3] {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        madd(mode, a[j], b[k], -(b[j] * a[k]))
    })
}

fn invert(matrix: [[f64; 3]; 3], mode: Rounding) -> Option<[[f64; 3]; 3]> {
    let [a, b, c] = matrix;
    let adj = [cross(b, c, mode), cross(c, a, mode), cross(a, b, mode)];
    let det = dot(a, adj[0], mode);
    (det.is_finite() && det != 0.0)
        .then(|| std::array::from_fn(|i| std::array::from_fn(|j| adj[j][i] / det)))
}

#[inline(never)]
fn sine_cosine(roll: f64) -> (f64, f64) {
    roll.sin_cos()
}
