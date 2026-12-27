//! Additional fixed-camera projections from the 1.6.2 renderer.

#![allow(
    clippy::manual_is_multiple_of,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]

use crate::{
    annotation::{RgbaImage, len_rgba},
    arcs::ArcStyle,
    earth_geometry::Geographic,
    math::{Rounding, multiply_add},
    projection::{SphereRotation, photo_lookup, sin_cos, wrap_once},
    raster::RgbImage,
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// A non-perspective legacy map style.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapStyle {
    /// Split azimuthal hemispheres in the style of an antique map.
    Ancient,
    /// Azimuthal equidistant.
    Azimuthal,
    /// Azimuthal equal area.
    EqualArea,
    /// Bonne, with a sinusoidal limit at zero standard parallel.
    Bonne,
    /// Gnomonic.
    Gnomonic,
    /// Two side-by-side hemispheres.
    Hemisphere,
    /// Icosahedral gnomonic net with the legacy clipped triangles.
    Icosagnomonic,
    /// Mollweide.
    Mollweide,
    /// Peters as implemented by the legacy renderer.
    Peters,
    /// American polyconic.
    Polyconic,
    /// Tangential spherical cube (printable cube net).
    Tsc,
}

/// A validated map lens with a forward and inverse transform.
#[derive(Clone, Debug)]
pub struct MapLens {
    style: MapStyle,
    size: [u32; 2],
    center: [f64; 2],
    radius: f64,
    scale: f64,
    parallel: f64,
    origin_y: f64,
    offset_y: f64,
    cube: Option<Cube>,
    icosa: Option<crate::icosa::Icosa>,
    rotation: Option<SphereRotation>,
    mode: Rounding,
}

impl MapLens {
    /// Initializes the lens. Radius is a fraction; latitude parameters
    /// and the geographic orientation are in radians.
    pub fn new(
        style: MapStyle,
        size: (u32, u32),
        observer: Geographic,
        roll: f64,
        mut radius: f64,
        parameter: Option<f64>,
        mode: Rounding,
    ) -> Option<Self> {
        let (w, h) = size;
        if w == 0
            || h == 0
            || radius <= 0.0
            || !radius.is_finite()
            || !observer.latitude.is_finite()
            || !observer.longitude.is_finite()
            || !roll.is_finite()
        {
            return None;
        }
        let center = |n: u32| f64::from(n / 2) - if n % 2 == 0 { 0.5 } else { 0.0 };
        let (mut origin_y, mut offset_y) = (0.0, 0.0);
        let parallel = parameter.unwrap_or(50.0_f64.to_radians());
        let m = |a, b, c| multiply_add(mode, a, b, c);
        let scale = match style {
            MapStyle::Azimuthal | MapStyle::EqualArea => {
                radius = (2.0 * radius).sqrt();
                (radius * f64::from(h)).trunc()
            }
            MapStyle::Gnomonic => {
                let parameter = parameter.unwrap_or(PI / 4.0);
                if !parameter.is_finite() || parameter == 0.0 || parameter.abs() >= FRAC_PI_2 {
                    return None;
                }
                1.0 / parameter.tan()
            }
            MapStyle::Hemisphere => {
                radius /= 2.0;
                2.0 * f64::from((w / 2).min(h))
            }
            MapStyle::Peters => (2.0 * f64::from(w) * radius).trunc(),
            MapStyle::Ancient => f64::from((w / 2).min(h)),
            MapStyle::Mollweide | MapStyle::Tsc | MapStyle::Icosagnomonic => 1.0,
            MapStyle::Bonne => {
                let tangent = parallel.tan();
                if !parallel.is_finite() || parallel.abs() >= FRAC_PI_2 {
                    return None;
                }
                if tangent == 0.0 {
                    2.0 * radius
                } else {
                    if h < 2 {
                        return None;
                    }
                    origin_y = 1.0 / tangent + parallel;
                    let (mut top, mut bottom) = (0.0_f64, f64::from(h));
                    for j in 0..h {
                        let lat = f64::from(j) * PI / f64::from(h - 1) - FRAC_PI_2;
                        let r = origin_y - lat;
                        let a = PI * lat.cos() / r;
                        let y = f64::from(h) * (0.5 - m(-r, a.cos(), origin_y) / PI);
                        top = top.min(y);
                        bottom = bottom.max(y);
                    }
                    let fit = f64::from(h) / (bottom - top);
                    offset_y = 0.5 * (fit * (f64::from(h) - bottom - top));
                    fit * (2.0 * radius)
                }
            }
            MapStyle::Polyconic => {
                if h < 2 {
                    return None;
                }
                let mut top = 0.0_f64;
                for j in 0..h {
                    let lat = f64::from(j) * PI / f64::from(h - 1) - FRAC_PI_2;
                    if lat == 0.0 {
                        continue;
                    }
                    let y = lat + (1.0 - (PI * lat.sin()).cos()) / lat.tan();
                    top = top.min(f64::from(h) * (0.5 - y / PI));
                }
                (f64::from(h) / m(-2.0, top, f64::from(h))) * (2.0 * radius)
            }
        };
        if scale == 0.0 {
            return None;
        }
        let cube = if style == MapStyle::Tsc {
            Some(Cube::new(w, h, mode)?)
        } else {
            None
        };
        Some(Self {
            style,
            size: [w, h],
            center: [center(w), center(h)],
            radius,
            scale,
            parallel,
            origin_y,
            offset_y,
            cube,
            icosa: if style == MapStyle::Icosagnomonic {
                Some(crate::icosa::Icosa::new(w, h, mode)?)
            } else {
                None
            },
            mode,
            rotation: (observer.latitude != 0.0 || observer.longitude != 0.0 || roll != 0.0)
                .then(|| SphereRotation::new(roll, observer.latitude, -observer.longitude, mode)),
        })
    }

    /// Override the center for map lenses that honor -center. Peters
    /// deliberately keeps the legacy whole-frame placement.
    pub fn with_pixel_center(mut self, center: Option<[f64; 2]>) -> Self {
        if self.style != MapStyle::Peters {
            if let Some(center) = center {
                if let Some(icosa) = &mut self.icosa {
                    icosa.shift_center([center[0] - self.center[0], center[1] - self.center[1]]);
                }
                if let Some(cube) = &mut self.cube {
                    let delta = [center[0] - self.center[0], center[1] - self.center[1]];
                    for (i, shift) in delta.into_iter().enumerate() {
                        cube.shift[i] += shift;
                        for face in &mut cube.centers {
                            face[i] += shift;
                        }
                    }
                }
                self.center = center;
            }
        }
        self
    }

    /// Returns longitude, latitude and limb brightness at a screen pixel.
    pub fn pixel_to_surface(&self, x: f64, y: f64) -> Option<(f64, f64, f64)> {
        let [w, h] = self.size.map(f64::from);
        let [iw, ih] = self.size.map(|n| f64::from(n / 2));
        let [cx, cy] = self.center;
        let s = self.scale;
        let r = self.radius;
        let m = |a, b, c| multiply_add(self.mode, a, b, c);
        let (lon, lat, dark) = match self.style {
            MapStyle::Ancient => {
                let x = (x - cx) / s;
                let y = -(y - cy) / s;
                let left = x < 0.0;
                let x = if left { x + r } else { x - r };
                let rho = m(x, x, y * y).sqrt();
                if rho > r {
                    return None;
                }
                let (lon, lat) = if rho == 0.0 {
                    (0.0, 0.0)
                } else {
                    let (sn, cn) = sin_cos(FRAC_PI_2 * rho / r);
                    let lon = (x * sn).atan2(rho * cn);
                    (
                        if left {
                            lon - FRAC_PI_2
                        } else {
                            lon + FRAC_PI_2
                        },
                        (y * sn / rho).asin(),
                    )
                };
                (lon - FRAC_PI_2, lat, 1.0)
            }
            MapStyle::Icosagnomonic => {
                let (lon, lat) = self.icosa.as_ref()?.inverse(x, y)?;
                (lon, lat, 1.0)
            }
            MapStyle::Tsc => {
                let (lon, lat) = self.cube?.inverse(x + iw - cx, y + ih - cy, self.mode)?;
                (lon, lat, 1.0)
            }
            MapStyle::Azimuthal | MapStyle::EqualArea => {
                let x = 2.0 * (x - cx) / s;
                let y = -2.0 * (y - cy) / s;
                let rho = m(x, x, y * y).sqrt();
                if self.style == MapStyle::EqualArea {
                    if rho > 1.0 {
                        return None;
                    }
                    let (lon, lat) =
                        rotate_equal_area((-x).atan2(y), m(-2.0, rho.asin(), FRAC_PI_2), self.mode);
                    (lon, lat, 1.0)
                } else {
                    if rho > r {
                        return None;
                    }
                    if rho == 0.0 {
                        (0.0, 0.0, 1.0)
                    } else {
                        let (sc, cc) = sin_cos(PI * rho / r);
                        ((x * sc).atan2(rho * cc), (y * sc / rho).asin(), 1.0)
                    }
                }
            }
            MapStyle::Gnomonic => {
                let u = (x + iw - cx) / w - 0.5;
                let v = 0.5 - (y + ih - cy) / h;
                let lon = (2.0 * u / s).atan();
                (lon, (2.0 * v / s * lon.cos()).atan(), 1.0)
            }
            MapStyle::Hemisphere => {
                let x = (x - cx) / s;
                let y = -(y - cy) / s;
                let lat = checked_asin(y / r)?;
                let coast = if x < 0.0 { x + 0.25 } else { x - 0.25 };
                let arg = -coast / (r * crate::projection::axis_cos(lat));
                if arg.abs() > 1.0 {
                    return None;
                }
                let mut lon = arg.acos();
                if x < 0.0 {
                    lon -= PI;
                }
                lon -= FRAC_PI_2;
                let brightness = photo_lookup(
                    (crate::projection::axis_cos(lon) * crate::projection::axis_cos(lat)).abs(),
                    self.mode,
                );
                (lon, lat, brightness)
            }
            MapStyle::Mollweide => {
                let u = 2.0 * (x + iw - cx) / w - 1.0;
                let v = 1.0 - 2.0 * (y + ih - cy) / h;
                let theta = checked_asin(v / r)?;
                let doubled = 2.0 * theta;
                let lat = checked_asin((doubled + doubled.sin()) / PI)?;
                let lon = PI * u / (2.0 * r * theta.cos());
                if lon.abs() > PI {
                    return None;
                }
                (lon, lat, 1.0)
            }
            MapStyle::Peters => {
                let height = (s / 2.0).trunc();
                if height == 0.0 {
                    return None;
                }
                (
                    (x - iw) * TAU / s,
                    checked_asin(m(-2.0, y, h) / height)?,
                    1.0,
                )
            }
            MapStyle::Bonne | MapStyle::Polyconic => {
                let u = TAU * ((x + iw - cx) / w - 0.5) / s;
                let v = PI * (0.5 - (y + ih - cy - self.offset_y) / h) / s;
                let (lon, lat) = if self.style == MapStyle::Bonne {
                    let v = self.origin_y - v;
                    if self.parallel == 0.0 {
                        let lat = -v;
                        if lat.abs() > FRAC_PI_2 {
                            return None;
                        }
                        let cl = lat.cos();
                        (if cl == 0.0 { 0.0 } else { u / cl }, lat)
                    } else {
                        let r = self.parallel.signum() * m(u, u, v * v).sqrt();
                        let lat = self.origin_y - r;
                        if lat.abs() > FRAC_PI_2 {
                            return None;
                        }
                        let cl = lat.cos();
                        (
                            if cl == 0.0 {
                                0.0
                            } else {
                                (u / r).atan2(v / r) * r / cl
                            },
                            lat,
                        )
                    }
                } else {
                    let lat = polyconic_root(u, v, self.mode);
                    if lat.abs() > FRAC_PI_2 {
                        return None;
                    }
                    let sl = lat.sin();
                    let t = lat.tan();
                    (
                        if sl == 0.0 {
                            u
                        } else {
                            (u * t).atan2(m(-(v - lat), t, 1.0)) / sl
                        },
                        lat,
                    )
                };
                if lon.abs() > PI {
                    return None;
                }
                (lon, lat, 1.0)
            }
        };
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |a| a.rotate(a.to_surface, lon, lat));
        (lon.is_finite() && lat.is_finite()).then_some((wrap_once(lon, false), lat, dark))
    }

    /// Returns the fractional screen location of a geographic annotation.
    pub fn spherical_to_pixel(&self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        let (lon, lat) = self
            .rotation
            .map_or((lon, lat), |a| a.rotate(a.to_map, lon, lat));
        let [w, h] = self.size.map(f64::from);
        let [iw, ih] = self.size.map(|n| f64::from(n / 2));
        let [cx, cy] = self.center;
        let s = self.scale;
        let r = self.radius;
        let m = |a, b, c| multiply_add(self.mode, a, b, c);
        let disk = |x: f64, y: f64| (cx + x * s / 2.0, cy - y * s / 2.0);
        let (x, y) = match self.style {
            MapStyle::Ancient => {
                let lon = lon + FRAC_PI_2;
                let lon = if lon > PI { lon - TAU } else { lon };
                let left = lon < 0.0;
                let lon = if left {
                    lon + FRAC_PI_2
                } else {
                    lon - FRAC_PI_2
                };
                let cl = crate::projection::axis_cos(lat);
                let c = (cl * crate::projection::axis_cos(lon)).acos();
                let mut k = 2.0 * r / PI;
                if c != 0.0 {
                    k *= c / scalar_sin(c);
                }
                let x = m(k * cl, scalar_sin(lon), if left { -r } else { r });
                (m(s, x, cx), m(-s, k * scalar_sin(lat), cy))
            }
            MapStyle::Icosagnomonic => return self.icosa.as_ref()?.forward(lon, lat),
            MapStyle::Tsc => {
                let (x, y) = self.cube?.forward(lon, lat, self.mode)?;
                (x, y)
            }
            MapStyle::Azimuthal => {
                let cl = crate::projection::axis_cos(lat);
                let cn = crate::projection::axis_cos(lon);
                let c = (cl * cn).acos();
                if c == PI {
                    return None;
                }
                let k = if c == 0.0 {
                    r / PI
                } else {
                    (r / PI) * (c / c.sin())
                };
                disk(k * cl * scalar_sin(lon), k * scalar_sin(lat))
            }
            MapStyle::EqualArea => {
                let (lon, lat) = rotate_equal_area(lon, lat, self.mode);
                let (sn, cn) = sin_cos(lon);
                let r = ((FRAC_PI_2 - lat) / 2.0).sin();
                disk(-sn * r, cn * r)
            }
            MapStyle::Gnomonic => {
                if lon.abs() > FRAC_PI_2 {
                    return None;
                }
                let x = 0.5 * s * lon.tan();
                let y = 0.5 * s * lat.tan() / lon.cos();
                (w * (x + 0.5) + (cx - iw), h * (0.5 - y) + (cy - ih))
            }
            MapStyle::Hemisphere => {
                let shifted = lon + FRAC_PI_2;
                let lon = if shifted > PI { shifted - TAU } else { shifted };
                let (sl, cl) = sin_cos(lat);
                let x = if lon < 0.0 {
                    m(r * cl, (lon - 3.0 * FRAC_PI_2).sin(), -0.25)
                } else {
                    m(r * cl, (lon - FRAC_PI_2).sin(), 0.25)
                };
                (m(s, x, cx), m(-s, r * sl, cy))
            }
            MapStyle::Mollweide => {
                let mut theta = lat;
                let v = scalar_sin(lat);
                // Bound the reference's Newton solve at the singular poles.
                for _ in 0..64 {
                    let (sn, cn) = sin_cos(theta);
                    let d = -m(-PI, v, theta + sn) / (1.0 + cn);
                    theta += d;
                    if !d.is_finite() {
                        return None;
                    }
                    if d.abs() <= 1e-5 {
                        break;
                    }
                }
                let angle = theta / 2.0;
                let x = (2.0 * r / PI) * wrap_once(lon, false) * crate::projection::axis_cos(angle);
                let y = r * scalar_sin(angle);
                ((x + 1.0) * w / 2.0 + cx - iw, m(ih, 1.0 - y, cy) - ih)
            }
            MapStyle::Peters => (
                s * wrap_once(lon, true) / TAU + iw,
                ih - (scalar_sin(lat) * (s / 2.0).trunc() / 2.0),
            ),
            MapStyle::Bonne | MapStyle::Polyconic => {
                let (u, v) = if self.style == MapStyle::Bonne {
                    if self.parallel == 0.0 {
                        (lon * lat.cos(), lat)
                    } else {
                        let r = self.origin_y - lat;
                        let (sn, cn) = sin_cos(lon * lat.cos() / r);
                        (r * sn, m(-r, cn, self.origin_y))
                    }
                } else {
                    let t = lat.tan();
                    if t == 0.0 {
                        (lon, 0.0)
                    } else {
                        let (sn, cn) = sin_cos(lon * lat.sin());
                        (sn / t, lat + (1.0 - cn) / t)
                    }
                };
                (
                    w * (u * s / TAU + 0.5) + (cx - iw),
                    h * (0.5 - v * s / PI) + (self.offset_y + cy - ih),
                )
            }
        };
        let check_x = !matches!(
            self.style,
            MapStyle::Gnomonic | MapStyle::Bonne | MapStyle::Polyconic | MapStyle::Tsc
        );
        (x.is_finite() && (!check_x || (0.0..w).contains(&x)) && (0.0..h).contains(&y))
            .then_some((x, y))
    }

    /// Draws the black fold tabs for the tangential spherical cube net.
    /// The other map styles have no tabs.
    pub fn draw_tabs(&self, canvas: &mut RgbaImage) {
        if self.style != MapStyle::Tsc {
            return;
        }
        let [w, h] = self.size.map(|n| n as i32);
        let block = w / 4;
        let hp0 = (h + block) / 2;
        let hm0 = (h - block) / 2;
        let style = ArcStyle {
            color: [0; 3],
            thickness: 3,
            ..ArcStyle::default()
        };
        for i in [0, 2, 3] {
            let left = i * block;
            for (y0, y1) in [(hp0, hp0 + h / 30), (hm0, hm0 - h / 30)] {
                for (a, b) in [
                    ([left, y0], [left + w / 40, y1]),
                    ([left + w / 4, y0], [left + 9 * w / 40, y1]),
                    ([left + w / 40, y1], [left + 9 * w / 40, y1]),
                ] {
                    style.draw_line(canvas, a.map(f64::from), b.map(f64::from), self.mode);
                }
            }
        }
    }

    /// Renders a geographic map with transparent pixels outside the lens.
    pub fn render(&self, map: &RgbImage, max_output_bytes: usize) -> Option<RgbaImage> {
        let [w, h] = self.size;
        let count = len_rgba(w, h)?;
        if count > max_output_bytes {
            return None;
        }
        let mut pixels = crate::raster::zeroed(count)?;
        crate::parallel::try_rows(&mut pixels, w as usize * 4, |y, row| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if let Some((lon, lat, dark)) = self.pixel_to_surface(x as f64, y as f64) {
                    let [r, g, b] = map
                        .sample_global(lon, lat)?
                        .map(|v| (f64::from(v) * dark) as u8);
                    *pixel = [r, g, b, 255];
                }
            }
            Some(())
        })?;
        RgbaImage::from_rgba(w, h, pixels)
    }
}

fn checked_asin(v: f64) -> Option<f64> {
    (v.abs() <= 1.0).then(|| v.asin())
}

fn rotate_equal_area(lon: f64, lat: f64, mode: Rounding) -> (f64, f64) {
    let (sn, cn) = sin_cos(lon);
    let (sl, cl) = sin_cos(lat);
    let x = cl * cn;
    let r = multiply_add(mode, -x, x, 1.0).sqrt();
    let arg = if sl.abs() < r {
        sl / r
    } else if sl > 0.0 {
        1.0
    } else {
        -1.0
    };
    (if sn < 0.0 { arg.acos() } else { -arg.acos() }, x.asin())
}

fn polyconic_root(x: f64, y: f64, mode: Rounding) -> f64 {
    const START: f64 = 0.001;
    let f = |lat: f64| {
        let t = y - lat;
        multiply_add(mode, t, t - 2.0 / lat.tan(), x * x)
    };
    if y.abs() < START {
        return 0.0;
    }
    let mut lat = if f(START) * f(FRAC_PI_2) < 0.0 {
        START
    } else if f(-START) * f(-FRAC_PI_2) < 0.0 {
        -START
    } else {
        return 0.0;
    };
    // The reference terminates on convergence. A finite bound also allows
    // rejection of a singular/non-converging input instead of hanging.
    for _ in 0..64 {
        let t = lat.tan();
        let fp = 2.0 * (1.0 + (y - lat) / t) / t;
        let step = -f(lat) / fp;
        lat += step;
        if lat.abs() > FRAC_PI_2 {
            return FRAC_PI_2;
        }
        if step.abs() <= 1e-5 {
            return lat;
        }
        if !step.is_finite() {
            return f64::NAN;
        }
    }
    f64::NAN
}

#[inline(never)]
fn scalar_sin(angle: f64) -> f64 {
    angle.sin()
}

#[derive(Clone, Copy, Debug)]
struct Cube {
    w: f64,
    h: f64,
    offset: [f64; 2],
    shift: [f64; 2],
    centers: [[f64; 2]; 6],
}

const CUBE_LENS: [(f64, f64); 6] = [
    (0.0, FRAC_PI_2),
    (0.0, 0.0),
    (FRAC_PI_2, 0.0),
    (PI, 0.0),
    (-FRAC_PI_2, 0.0),
    (0.0, -FRAC_PI_2),
];

impl Cube {
    fn new(w: u32, h: u32, mode: Rounding) -> Option<Self> {
        let (w, h) = (w as i32, h as i32);
        let scaled = (f64::from(w) * 0.75) as i32;
        if scaled < 1 {
            return None;
        }
        let mut cube = Self {
            w: f64::from(w),
            h: f64::from(scaled),
            offset: [f64::from(w / 8), f64::from((scaled - h) / 2)],
            shift: [
                if w % 2 == 0 { -0.5 } else { 0.0 },
                if h % 2 == 0 { -0.5 } else { 0.0 },
            ],
            centers: [[0.0; 2]; 6],
        };
        for (face, (lon, lat)) in CUBE_LENS.into_iter().enumerate() {
            let (x, y) = cube.forward(lon, lat, mode)?;
            cube.centers[face] = [x + cube.offset[0], y + cube.offset[1]];
        }
        Some(cube)
    }

    fn forward(self, lon: f64, lat: f64, _mode: Rounding) -> Option<(f64, f64)> {
        let (sn, cn) = sin_cos(lon);
        let (sl, cl) = sin_cos(lat);
        let (l, m, n) = (cl * cn, cl * sn, sl);
        let face = if l.abs() >= m.abs() && l.abs() >= n.abs() {
            if l < 0.0 {
                3
            } else {
                1
            }
        } else if m.abs() >= l.abs() && m.abs() >= n.abs() {
            if m < 0.0 {
                4
            } else {
                2
            }
        } else if n.abs() >= l.abs() && n.abs() >= m.abs() {
            if n < 0.0 {
                5
            } else {
                0
            }
        } else {
            return None;
        };
        let (xi, eta, zeta) = match face {
            0 => (m, -l, n),
            1 => (m, n, l),
            2 => (-l, n, m),
            3 => (-m, n, -l),
            4 => (l, n, -m),
            _ => (m, l, -n),
        };
        let (lon, lat) = CUBE_LENS[face];
        let x = lon + (xi / zeta) * PI / 4.0;
        let y = lat + (eta / zeta) * PI / 4.0;
        Some((
            self.w * (x / TAU + 0.5) + (self.shift[0] - self.offset[0]),
            self.h * (0.5 - y * (2.0 / 3.0) / PI) + (self.shift[1] - self.offset[1]),
        ))
    }

    fn inverse(self, x: f64, y: f64, mode: Rounding) -> Option<(f64, f64)> {
        let (x, y) = (x + self.offset[0], y + self.offset[1]);
        let f = |a, b, c| multiply_add(mode, a, b, c);
        let mut best = (self.w, None);
        for (face, [cx, cy]) in self.centers.into_iter().enumerate() {
            let (dx, dy) = (x - cx, y - cy);
            let d = f(dx, dx, dy * dy).sqrt();
            if d < best.0 {
                best = (d, Some(face));
            }
        }
        let face = best.1?;
        let [cx, cy] = self.centers[face];
        if (x - cx).abs() > (self.w / 8.0).trunc() || (y - cy).abs() > (self.h / 6.0).trunc() {
            return None;
        }
        let (lon, lat) = CUBE_LENS[face];
        let px = TAU * (x / self.w - 0.5);
        let py = PI * (0.5 - y / self.h) / (2.0 / 3.0);
        let u = 4.0 * (px - lon) / PI;
        let v = 4.0 * (py - lat) / PI;
        let z = 1.0 / f(v, v, f(u, u, 1.0)).sqrt();
        let (u, v) = (u * z, v * z);
        let (l, m, n) = match face {
            0 => (-v, u, z),
            1 => (z, u, v),
            2 => (-u, z, v),
            3 => (-z, -u, v),
            4 => (u, -z, v),
            _ => (v, u, -z),
        };
        Some((m.atan2(l), n.asin()))
    }
}
