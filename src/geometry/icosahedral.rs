//! The clipped icosagnomonic net contributed by Ian Turner to Xplanet.

#![allow(
    clippy::manual_is_multiple_of,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use crate::math::{Rounding, multiply_add};
use crate::projection::{SphereRotation, sin_cos, wrap_once};
use std::f64::consts::{FRAC_PI_2, PI};

type Point = [f64; 2];
type Cartesian = [f64; 3];
const DEG: f64 = PI / 180.0;

// Vertices are expressed as latitude, longitude in degrees.
const SURFACE: [Point; 12] = [
    [64.700000, 10.536200],
    [2.300882, -5.245390],
    [10.447378, 58.157710],
    [39.100000, 122.300000],
    [50.103201, -143.478490],
    [23.717925, -67.132330],
    [-39.100000, -57.700000],
    [-50.103200, 36.521500],
    [-23.717925, 112.867670],
    [-2.300900, 174.754600],
    [-10.447345, -121.842290],
    [-64.700000, -169.463800],
];
const PLANE: [(Point, usize); 25] = [
    ([0.5, 0.0], 7),
    ([1.5, 0.0], 1),
    ([2.5, 0.0], 5),
    ([3.5, 0.0], 1),
    ([4.5, 0.0], 1),
    ([0.0, 1.0], 7),
    ([1.0, 1.0], 2),
    ([2.0, 1.0], 0),
    ([3.0, 1.0], 5),
    ([4.0, 1.0], 6),
    ([5.0, 1.0], 7),
    ([-0.5, 2.0], 7),
    ([0.5, 2.0], 8),
    ([1.5, 2.0], 3),
    ([2.5, 2.0], 4),
    ([3.5, 2.0], 10),
    ([4.5, 2.0], 11),
    ([5.5, 2.0], 8),
    ([0.0, 3.0], 11),
    ([1.0, 3.0], 9),
    ([2.0, 3.0], 9),
    ([3.0, 3.0], 9),
    ([4.0, 3.0], 9),
    ([5.0, 3.0], 9),
    ([1.0, 3.0], 8),
];
const TRIANGLES: [([usize; 3], isize); 23] = [
    ([0, 1, 6], -1),
    ([1, 6, 7], -1),
    ([1, 2, 7], -1),
    ([3, 8, 9], -1),
    ([4, 9, 10], -1),
    ([5, 6, 12], -1),
    ([6, 12, 13], -1),
    ([6, 7, 13], -1),
    ([7, 13, 14], -1),
    ([7, 8, 14], -1),
    ([8, 14, 15], -1),
    ([8, 9, 15], -1),
    ([9, 10, 16], -1),
    ([9, 15, 16], -1),
    ([10, 16, 17], 3),
    ([11, 12, 18], 2),
    ([12, 18, 19], 4),
    ([12, 13, 19], 0),
    ([13, 14, 20], -1),
    ([13, 24, 20], 1),
    ([14, 15, 21], -1),
    ([15, 16, 22], -1),
    ([16, 17, 23], 5),
];
const CLIP: [&[Point]; 6] = [
    &[[0.5, 2.0], [1.0, 3.0], [1.0, 2.0 + 1.0 / 3.0], [1.5, 2.0]],
    &[[1.5, 2.0], [1.5, 2.0 + 2.0 / 3.0], [2.0, 3.0]],
    &[[0.0, 2.0], [0.25, 2.5], [0.5, 2.0]],
    &[[5.0, 1.0], [5.25, 1.5], [5.0, 2.0], [4.5, 2.0]],
    &[[0.5, 2.0], [0.25, 2.5], [0.3, 3.0], [1.0, 3.0]],
    &[[4.5, 2.0], [5.0, 2.0], [4.65, 2.3]],
];

#[derive(Clone, Debug)]
pub(crate) struct Icosa {
    offset: Point,
    base: Point,
    faces: Vec<Face>,
    finder: [[Vec<usize>; 3]; 12],
}

#[derive(Clone, Debug)]
struct Face {
    plane: [Point; 3],
    space: [Cartesian; 3],
    center: Point,
    rotation: f64,
    orientation: SphereRotation,
    dimension: f64,
    middle: f64,
    scale: f64,
    clip: Vec<Point>,
    mode: Rounding,
}

impl Icosa {
    pub(crate) fn new(w: u32, h: u32, mode: Rounding) -> Option<Self> {
        let aspect = ((3.0 * 3.0_f64.sqrt()) / 2.0) / 5.25;
        let (w_f, h_f) = (f64::from(w), f64::from(h));
        let (width, height) = if w_f * aspect > h_f {
            (h_f / aspect, h_f)
        } else {
            (w_f, w_f * aspect)
        };
        let base = [width / 5.25, height / 3.0];
        let mid = |n: u32| f64::from(n / 2) - if n % 2 == 0 { 0.5 } else { 0.0 };
        let scale = |p: Point| [p[0] * base[0], p[1] * base[1]];
        let mut finder: [[Vec<usize>; 3]; 12] =
            std::array::from_fn(|_| std::array::from_fn(|_| Vec::new()));
        let mut faces = Vec::with_capacity(TRIANGLES.len());
        let m = |a, b, c| multiply_add(mode, a, b, c);
        for (index, (verts, clip)) in TRIANGLES.into_iter().enumerate() {
            let coordinates = verts.map(|i| PLANE[i].0);
            let plane = coordinates.map(scale);
            let angular = verts.map(|i| SURFACE[PLANE[i].1].map(|v| v * DEG));
            let space = angular.map(xyz);
            let center = std::array::from_fn(|i| (plane[0][i] + plane[1][i] + plane[2][i]) / 3.0);
            let mean: Cartesian =
                std::array::from_fn(|i| (space[0][i] + space[1][i] + space[2][i]) / 3.0);
            let norm = dot(mean, mean, mode).sqrt();
            let lat = (mean[2] / norm).asin();
            let lon = (mean[1] / norm).atan2(mean[0] / norm);
            let [a, b, _] = plane;
            let dp = [b[0] - a[0], b[1] - a[1]];
            let dimension = m(dp[0], dp[0], dp[1] * dp[1]).sqrt().trunc();
            if dimension == 0.0 {
                return None;
            }
            let d1 = (center[1] - a[1]).atan2(a[0] - center[0]) - FRAC_PI_2;
            let [target_lat, target_lon] = angular[0];
            let (sl, cl) = sin_cos(lat);
            let (st, ct) = sin_cos(target_lat);
            let (sn, cn) = sin_cos(target_lon - lon);
            let d2 = (sn * ct).atan2(m(cl, st, -(sl * ct * cn)));
            faces.push(Face {
                plane,
                space,
                center,
                rotation: d1 + d2,
                orientation: SphereRotation::new(0.0, lat, -lon, mode),
                dimension,
                middle: (dimension / 2.0).trunc(),
                scale: 1.0 / (33.5 * DEG).tan(),
                clip: usize::try_from(clip)
                    .ok()
                    .map_or_else(Vec::new, |i| CLIP[i].iter().copied().map(scale).collect()),
                mode,
            });
            let posmin = |[a, b, c]: [i32; 3]| {
                if a < b && a < c && a >= 0 {
                    a
                } else if b < c && b >= 0 {
                    b
                } else if c >= 0 {
                    c
                } else {
                    0
                }
            };
            let x = posmin(coordinates.map(|p| (2.0 * p[0]) as i32)) as usize;
            let y = posmin(coordinates.map(|p| p[1] as i32)) as usize;
            finder[x][y].push(index);
            finder[x + 1][y].push(index);
        }
        Some(Self {
            offset: [mid(w) - width / 2.0, mid(h) - height / 2.0],
            base,
            faces,
            finder,
        })
    }

    pub(crate) fn shift_center(&mut self, delta: [f64; 2]) {
        self.offset[0] += delta[0];
        self.offset[1] += delta[1];
    }

    pub(crate) fn inverse(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let p = [x - self.offset[0], y - self.offset[1]];
        let i = usize::try_from((p[0] / (self.base[0] / 2.0)) as i32).ok()?;
        let j = usize::try_from((p[1] / self.base[1]) as i32).ok()?;
        for &face in self.finder.get(i)?.get(j)? {
            let face = &self.faces[face];
            if !face.contains(p) {
                continue;
            }
            let [x, y] = rotate(
                [p[0] - face.center[0], p[1] - face.center[1]],
                face.rotation,
                face.mode,
            );
            let u = (x + face.middle) / face.dimension - 0.5;
            let v = 0.5 - (y + face.middle) / face.dimension;
            let lon = (2.0 * u / face.scale).atan();
            let lat = (2.0 * v / face.scale * lon.cos()).atan();
            let (lon, lat) = face
                .orientation
                .rotate(face.orientation.to_surface, lon, lat);
            return Some((wrap_once(lon, false), lat));
        }
        None
    }

    pub(crate) fn forward(&self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        let point = xyz([lat, lon]);
        for face in &self.faces {
            if !face.spherical_contains(point) {
                continue;
            }
            let (lon, lat) = face.orientation.rotate(face.orientation.to_map, lon, lat);
            let u = 0.5 * face.scale * lon.tan();
            let v = 0.5 * face.scale * lat.tan() / lon.cos();
            let p = [
                face.dimension * (u + 0.5) - face.middle,
                face.dimension * (0.5 - v) - face.middle,
            ];
            let [x, y] = rotate(p, -face.rotation, face.mode);
            let (x, y) = (x + face.center[0], y + face.center[1]);
            if face.contains([x, y]) {
                return Some((x + self.offset[0], y + self.offset[1]));
            }
        }
        None
    }
}

impl Face {
    fn contains(&self, p: Point) -> bool {
        let side = |p: Point, a: Point, b: Point| cross2(p, a, b, self.mode);
        let same = |p: Point, q: Point, a: Point, b: Point| {
            let (c, d) = (side(p, a, b), side(q, a, b));
            (c < 0.0 && d < 0.0) || (c > 0.0 && d > 0.0)
        };
        let [a, b, c] = self.plane;
        if !same(p, a, b, c) || !same(p, b, a, c) || !same(p, c, a, b) {
            return false;
        }
        if self.clip.is_empty() {
            return true;
        }
        let mut winding = 0;
        for (a, b) in self
            .clip
            .iter()
            .copied()
            .zip(self.clip.iter().copied().cycle().skip(1))
            .take(self.clip.len())
        {
            let side = || cross2(p, a, b, self.mode);
            if a[1] <= p[1] {
                if b[1] > p[1] && side() > 0.0 {
                    winding += 1;
                }
            } else if b[1] <= p[1] && side() < 0.0 {
                winding -= 1;
            }
        }
        winding != 0
    }

    fn spherical_contains(&self, p: Cartesian) -> bool {
        let same = |q, a, b| {
            let n = cross3(a, b, self.mode);
            dot(n, p, self.mode) * dot(n, q, self.mode) >= 0.0
        };
        let [a, b, c] = self.space;
        same(a, b, c) && same(b, a, c) && same(c, a, b)
    }
}

fn xyz([lat, lon]: Point) -> Cartesian {
    let (sn, cn) = sin_cos(lon);
    let (sl, cl) = sin_cos(lat);
    [cn * cl, sn * cl, sl]
}

fn rotate([x, y]: Point, arc: f64, mode: Rounding) -> Point {
    let mag = multiply_add(mode, x, x, y * y).sqrt();
    let (sn, cn) = sin_cos(y.atan2(x) + arc);
    [mag * cn, mag * sn]
}

fn cross2(p: Point, a: Point, b: Point, mode: Rounding) -> f64 {
    multiply_add(
        mode,
        b[0] - a[0],
        p[1] - a[1],
        -(p[0] - a[0]) * (b[1] - a[1]),
    )
}

fn cross3(a: Cartesian, b: Cartesian, mode: Rounding) -> Cartesian {
    std::array::from_fn(|i| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        multiply_add(mode, a[j], b[k], -b[j] * a[k])
    })
}

fn dot(a: Cartesian, b: Cartesian, mode: Rounding) -> f64 {
    multiply_add(
        mode,
        a[2],
        b[2],
        multiply_add(mode, a[0], b[0], a[1] * b[1]),
    )
}
