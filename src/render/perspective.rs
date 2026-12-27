//! Perspective disks with the legacy ray intersections and limb shading.

#![allow(
    clippy::chunks_exact_to_as_chunks,
    clippy::manual_is_multiple_of,
    reason = "Keep existing slice traversal and avoid raising the unqualified Rust API floor."
)]
#![allow(
    clippy::large_enum_variant,
    reason = "Keep existing allocation behavior; change representation separately."
)]
#![allow(
    clippy::too_many_arguments,
    reason = "Keep the existing parity interfaces; parameter-object refactors are separate work."
)]

use crate::math::{dot3 as dot, multiply_add as madd};

use crate::{
    annotation::{PreparedMarker, RgbaImage, RgbaRow},
    arcs::{Arc, ArcStyle, Stroke},
    clock::SceneTime,
    earth_geometry::{self, EarthGeometry, Geographic, SceneBody},
    grid::Grid,
    illumination::{day_night, Sunlight},
    layout::{self, Placement},
    math::Rounding,
    parallel,
    raster::RgbImage,
    rayleigh::{Family, Tables},
    saturn::RingScreen,
    stars::{self, Star},
    view::View,
};
use std::num::NonZeroU32;

/// Perspective camera shared by Earth shading and depth-tested overlays.
struct Camera {
    width: u32,
    height: u32,
    center: [f64; 2],
    view: View,
    geometry: EarthGeometry,
    distance_vector: [f64; 3],
    radius_pixels: f64,
    pixels_per_radian: f64,
    radians_per_pixel: f64,
    limb_depth: f64,
    back: [f64; 3],
    c: f64,
    center_det: f64,
    flattened: Option<Flattened>,
    rounding: Rounding,
}

struct Flattened {
    origin: [f64; 3],
    ratio: f64,
    c: f64,
    center_det: f64,
}

impl Camera {
    fn new(
        dimensions: (NonZeroU32, NonZeroU32),
        geometry: EarthGeometry,
        radius: f64,
        rounding: Rounding,
    ) -> Option<Self> {
        let (width, height) = (dimensions.0.get(), dimensions.1.get());
        if !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let origin = geometry.camera;
        let target = geometry.center;
        let distance_vector = sub(
            if geometry.stepped_aim {
                geometry.aim.unwrap_or(target)
            } else {
                target
            },
            origin,
        );
        let distance = dot(distance_vector, distance_vector, rounding).sqrt();
        let angular_radius = geometry.radius_au / distance;
        let radius_pixels = radius * f64::from(height) / geometry.render_scale;
        let radius_pixels = if geometry.body == SceneBody::Saturn {
            radius_pixels / 2.32166
        } else {
            radius_pixels
        };
        let pixels_per_radian = geometry
            .field_of_view
            .map_or(radius_pixels / angular_radius, |fov| f64::from(width) / fov);
        let dist_per_pixel = distance / pixels_per_radian;
        let view = View::new(
            origin,
            geometry.aim.unwrap_or(target),
            geometry.up,
            dist_per_pixel,
            geometry.screen_roll,
            rounding,
        )?;
        let mid = |n: u32| f64::from(n / 2) - if n % 2 == 0 { 0.5 } else { 0.0 };
        let center = geometry
            .perspective_center
            .unwrap_or([mid(width), mid(height)]);
        Self::in_view(
            width,
            height,
            center,
            view,
            geometry,
            (
                pixels_per_radian,
                geometry
                    .field_of_view
                    .unwrap_or(f64::from(width) / pixels_per_radian)
                    / f64::from(width),
            ),
            rounding,
        )
    }

    fn in_view(
        width: u32,
        height: u32,
        center: [f64; 2],
        view: View,
        geometry: EarthGeometry,
        angular_scale: (f64, f64),
        rounding: Rounding,
    ) -> Option<Self> {
        let (pixels_per_radian, radians_per_pixel) = angular_scale;
        let target = geometry.center;
        let distance_vector = sub(target, geometry.camera);
        let distance = dot(distance_vector, distance_vector, rounding).sqrt();
        let radius_pixels =
            geometry.radius_au / distance * pixels_per_radian * geometry.render_scale;
        let sphere_radius = geometry.radius_au * geometry.render_scale;
        let planet = view.to_pixel(target)?;
        let limb_depth = planet[2] - geometry.radius_au * geometry.radius_au / planet[2];
        let center_view = view.to_view(target);
        let back = center_view.map(|n| 0.0 - n);
        let c = 2.0
            * madd(
                rounding,
                -sphere_radius,
                sphere_radius,
                dot(back, back, rounding),
            );
        let mut camera = Self {
            width,
            height,
            center,
            view,
            geometry,
            distance_vector,
            radius_pixels,
            pixels_per_radian,
            radians_per_pixel,
            limb_depth,
            back,
            c,
            center_det: 0.0,
            flattened: None,
            rounding,
        };
        let [cx, cy] = center;
        let (px, py) = (planet[0] + cx, planet[1] + cy);
        camera.center_det = camera.coeff(view.pixel_at_target_plane(cx - px, cy - py)).2;
        if let Some(ratio) = geometry.ellipsoid_ratio() {
            let mut origin = geometry.world_to_body(geometry.camera);
            origin[2] *= ratio;
            let c = 2.0
                * (dot(origin, origin, rounding) - geometry.render_scale * geometry.render_scale);
            let mut flat = Flattened {
                origin,
                ratio,
                c,
                center_det: 0.0,
            };
            let ray = camera.flattened_ray(cx - px, cy - py, &flat);
            flat.center_det = camera.ellipsoid_coeff(ray, &flat).2;
            camera.flattened = Some(flat);
        }
        Some(camera)
    }

    #[inline(always)]
    fn coeff(&self, plane: [f64; 3]) -> (f64, f64, f64) {
        let a = 2.0 * dot(plane, plane, self.rounding);
        let b = 2.0 * dot(plane, self.back, self.rounding);
        // The shipping build contracts the b² term, not the a*c term.
        (a, b, madd(self.rounding, b, b, -(a * self.c)))
    }

    #[inline(always)]
    fn flattened_ray(&self, x: f64, y: f64, flat: &Flattened) -> [f64; 3] {
        let p = self.view.to_world(self.view.pixel_at_target_plane(x, y));
        let mut p = self.geometry.world_to_body(p);
        p[2] *= flat.ratio;
        sub(p, flat.origin)
    }

    #[inline(always)]
    fn ellipsoid_coeff(&self, ray: [f64; 3], flat: &Flattened) -> (f64, f64, f64) {
        let a = 2.0 * dot(ray, ray, self.rounding);
        let b = 2.0 * dot(ray, flat.origin, self.rounding);
        (a, b, madd(self.rounding, b, b, -(a * flat.c)))
    }

    #[inline(always)]
    fn surface_with_atmosphere(
        &self,
        map: &RgbImage,
        x: u32,
        y: u32,
        atmosphere: Option<&mut Atmosphere>,
    ) -> Option<([u8; 3], f64)> {
        let [cx, cy] = self.center;
        let (point, det, center_det) = if let Some(flat) = &self.flattened {
            let ray = self.flattened_ray(cx - f64::from(x), cy - f64::from(y), flat);
            let (a, b, det) = self.ellipsoid_coeff(ray, flat);
            if det < 0.0 {
                return None;
            }
            let u = -(b + det.sqrt()) / a;
            if u < 0.0 {
                return None;
            }
            let mut p = std::array::from_fn(|i| madd(self.rounding, u, ray[i], flat.origin[i]));
            p[2] /= flat.ratio;
            (self.geometry.body_to_world(p), det, flat.center_det)
        } else {
            let ray = self
                .view
                .pixel_at_target_plane(cx - f64::from(x), cy - f64::from(y));
            let (a, b, det) = self.coeff(ray);
            if det < 0.0 {
                return None;
            }
            let u = -(b + det.sqrt()) / a;
            if u < 0.0 {
                return None;
            }
            (self.view.to_world(ray.map(|n| n * u)), det, self.center_det)
        };
        let coordinate = self.geometry.world_to_geographic(point);
        let longitude = if self.geometry.body.flip() < 0.0 {
            let lon = coordinate.longitude % std::f64::consts::TAU;
            -(if lon > std::f64::consts::PI {
                lon - std::f64::consts::TAU
            } else {
                lon
            })
        } else {
            coordinate.longitude
        };
        let mut color = map.sample_global(longitude, coordinate.latitude)?;
        let normal = sub(self.geometry.center, point);
        let dot = |a, b| dot(a, b, self.rounding);
        let norm = dot(normal, self.distance_vector)
            / (dot(normal, normal) * dot(self.distance_vector, self.distance_vector)).sqrt();
        let dark = if let Some(air) = atmosphere.filter(|_| self.flattened.is_none()) {
            let normal = sub(point, self.geometry.center);
            let light = point.map(|n| -n);
            let observer = sub(self.geometry.camera, point);
            let inc = angle(normal, light, self.rounding);
            let ems = angle(normal, observer, self.rounding);
            let phase = angle(observer, light, self.rounding);
            let scatter = air
                .tables
                .sample(Family::Disk, inc, ems, phase, self.rounding);
            let ems_scale = if air.emission_weight > 0. {
                ems.sin().powf(air.emission_weight)
            } else {
                1.
            };
            for (current, sample) in color.iter_mut().zip(scatter) {
                *current = madd(
                    self.rounding,
                    air.scale * 255.,
                    sample * ems_scale,
                    f64::from(*current),
                )
                .min(255.) as u8;
            }
            1.0
        } else if self.geometry.body == SceneBody::Sun {
            1.0
        } else {
            norm.max(0.0).sqrt()
        };
        let limb = det / center_det;
        let alpha = if self.radius_pixels * det / center_det < 10.0 {
            // Off-axis rays can have a larger discriminant than the center ray.
            // Beyond full coverage the base must stay nonnegative for fractional radii.
            1.0 - (1.0 - limb).max(0.0).powf(self.radius_pixels)
        } else {
            1.0
        };
        Some((
            color.map(|channel| (f64::from(channel) * dark) as u8),
            alpha,
        ))
    }

    fn limb_scatter(&self, x: u32, y: u32, air: &mut Atmosphere) -> Option<([u8; 3], [f64; 3])> {
        if self.flattened.is_some() {
            return None;
        }
        // The original uses the Euclidean observer-to-body distance,
        // not its depth along the target camera axis (off-axis companions).
        if !limb_has_resolution(
            self.distance_vector,
            self.radians_per_pixel,
            air.tables.scale_height(),
            air.limb_scale,
            self.rounding,
        ) {
            return None;
        }
        let ray = self
            .view
            .pixel_at_target_plane(self.center[0] - f64::from(x), self.center[1] - f64::from(y));
        let (a, b, det) = self.coeff(ray);
        let point = self.view.to_world(ray.map(|n| (-b / a) * n));
        let surface = self.geometry.world_to_body(point);
        let rad = dot(surface, surface, self.rounding).sqrt();
        if rad < 1.0 && self.radius_pixels * det / self.center_det >= 10.0 {
            return None;
        }
        let light = point.map(|n| -n);
        let inc = angle(sub(point, self.geometry.center), light, self.rounding);
        let phase = angle(sub(self.geometry.camera, point), light, self.rounding);
        let height = (self.geometry.radius_au * 149597870.66 * 1000. * (rad - 1.)).max(0.);
        let height = if air.limb_scale > 0. {
            height / air.limb_scale
        } else {
            height
        };
        let scatter = air
            .tables
            .sample(Family::Limb, inc, height, phase, self.rounding);
        let channels = scatter.map(|v| (air.scale * 255. * v).min(255.));
        Some((channels.map(|v| v as u8), channels.map(|v| v / 255.)))
    }

    fn atmosphere_limb(&self, x: u32, y: u32, current: [u8; 3], air: &mut Atmosphere) -> [u8; 3] {
        let Some((color, coverage)) = self.limb_scatter(x, y, air) else {
            return current;
        };
        std::array::from_fn(|i| {
            let a = coverage[i];
            madd(
                self.rounding,
                a,
                f64::from(color[i]),
                (1. - a) * f64::from(current[i]),
            ) as u8
        })
    }

    fn surface_to_pixel(&self, longitude: f64, latitude: f64) -> Option<([f64; 3], [f64; 3])> {
        let world = self.geometry.surface_point(
            longitude,
            latitude,
            self.geometry.surface_radius(latitude) * self.geometry.render_scale,
        );
        Some((world, self.locate(world)?))
    }

    fn sky_pixel(&self, right_ascension: f64, declination: f64) -> Option<[f64; 3]> {
        let (sd, cd) = crate::projection::sin_cos(declination);
        let (sa, ca) = crate::projection::sin_cos(15.0 * right_ascension);
        self.locate([(1e6 * cd) * ca, (1e6 * cd) * sa, 1e6 * sd])
    }

    fn draw_grid(&self, grid: Grid, canvas: &mut RgbaImage) -> Option<()> {
        grid.draw(
            canvas,
            |lon, lat| {
                let world = self.geometry.surface_point(
                    lon,
                    lat,
                    self.geometry.surface_radius(lat) * self.geometry.render_scale,
                );
                let [x, y, z] = self.locate(world)?;
                (z < self.limb_depth).then_some((x, y))
            },
            self.rounding,
        )
    }

    fn target_visible(&self) -> bool {
        if self.geometry.xyz_view {
            return false;
        }
        let Some([x, y, depth]) = self.locate(self.geometry.center) else {
            return false;
        };
        self.original_screen_test(self.geometry, self.radius_pixels, [x, y, depth])
    }

    // Match Xplanet 1.6.2 drawMultipleBodies before any surface or halo work.
    // This deliberately uses the original approximate projected circle, not
    // a conservative perspective bounding box (which may reveal an extra limb).
    fn original_screen_test(
        &self,
        body: EarthGeometry,
        pixel_radius: f64,
        [x, y, depth]: [f64; 3],
    ) -> bool {
        let margin = (body.radius_au / depth).abs().max(1.);
        let margin = match body.body {
            SceneBody::Sun => 28.,
            SceneBody::Saturn => 5. * margin,
            _ => margin,
        };
        let span = pixel_radius * margin;
        depth >= -body.radius_au * margin
            && x >= -span
            && x <= f64::from(self.width) + span
            && y >= -span
            && y <= f64::from(self.height) + span
    }

    fn screen_center(&self, world: [f64; 3]) -> Option<[f64; 2]> {
        let [x, y, _] = self.locate(world)?;
        Some([x, y])
    }

    fn locate(&self, world: [f64; 3]) -> Option<[f64; 3]> {
        let [x, y, z] = self.view.to_pixel(world)?;
        Some([x + self.center[0], y + self.center[1], z])
    }
}

/// Visibility and surface detail of the named perspective target.
pub fn perspective_target_detail(
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: EarthGeometry,
    radius: f64,
    rounding: Rounding,
) -> Option<(bool, bool)> {
    let camera = Camera::new(dimensions, geometry, radius, rounding)?;
    let visible = camera.target_visible();
    Some((visible, visible && camera.radius_pixels > 1.))
}

/// Original 1.6.2 SPICE marker-only suppression. Planet centers are
/// the physical map-epoch positions (not magnified or culled disks) in
/// Sun-distance order. Trails are intentionally outside this filter.
pub(crate) struct SpiceMarkerFilter {
    camera: Camera,
    planets: Vec<([f64; 2], f64)>,
    field_of_view: f64,
}

impl SpiceMarkerFilter {
    pub(crate) fn new(
        dimensions: (NonZeroU32, NonZeroU32),
        geometry: EarthGeometry,
        radius: f64,
        date: SceneTime,
        mode: Rounding,
        source: &earth_geometry::SceneEphemeris,
    ) -> Option<Self> {
        let camera = Camera::new(dimensions, geometry, radius, mode)?;
        let field_of_view = geometry
            .field_of_view
            .unwrap_or(f64::from(camera.width) / camera.pixels_per_radian);
        let mut planets: Vec<_> = SceneBody::all()
            .filter_map(|body| {
                let g = earth_geometry::body_scene_with_ephemeris(
                    body,
                    date,
                    Geographic {
                        latitude: 0.,
                        longitude: 0.,
                    },
                    mode,
                    source,
                )?;
                let [x, y, z] = g.center;
                let sun_distance = (x * x + y * y + z * z).sqrt();
                let screen = camera.screen_center(g.center)?;
                Some((sun_distance, screen, g.radius_au))
            })
            .collect();
        planets.sort_by(|a, b| a.0.total_cmp(&b.0));
        planets.dedup_by(|a, b| a.0 == b.0);
        Some(Self {
            camera,
            field_of_view,
            planets: planets
                .into_iter()
                .map(|(_, screen, radius)| (screen, radius))
                .collect(),
        })
    }
    pub(crate) fn visible(&self, point: [f64; 3]) -> bool {
        let Some([x, y, z]) = self.camera.locate(point) else {
            return false;
        };
        if z <= 0. {
            return false;
        }
        let [dx, dy, dz] = std::array::from_fn(|i| point[i] - self.camera.geometry.camera[i]);
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        for (center, radius) in &self.planets {
            let (dx, dy) = (center[0] - x, center[1] - y);
            if (dx * dx + dy * dy).sqrt() < 1. {
                return (radius / distance) / self.field_of_view > 0.01;
            }
        }
        true
    }
}

/// Optional atmosphere tables and per-target image settings.
#[derive(Clone)]
pub struct Atmosphere {
    /// Prepared and lazily cached scattering tables.
    pub tables: Tables,
    /// Strength of disk and limb scattering.
    pub scale: f64,
    /// Relative atmosphere thickness near the limb.
    pub limb_scale: f64,
    /// Exponent for the sine of the emission angle.
    pub emission_weight: f64,
}

/// Original 1.6.2 resolves the halo using real observer distance, not view depth.
fn limb_has_resolution(
    distance: [f64; 3],
    radians_per_pixel: f64,
    height_m: f64,
    limb_scale: f64,
    mode: Rounding,
) -> bool {
    let km = radians_per_pixel * dot(distance, distance, mode).sqrt() * 149597870.66;
    km <= 2. * (height_m / 1000.) * limb_scale
}

#[cfg(test)]
#[test]
fn off_axis_limb_threshold_is_euclidean() {
    // At 100 km/AU-pixel, [3,0,4] is 500 km/pixel while view
    // depth alone suggests 400. A 450 km threshold must reject it.
    let radians = 100. / 149597870.66;
    let mode = crate::math::Rounding::Shipping;
    assert!(!limb_has_resolution(
        [3., 0., 4.],
        radians,
        225_000.,
        1.,
        mode
    ));
    assert!(limb_has_resolution(
        [0., 0., 4.],
        radians,
        225_000.,
        1.,
        mode
    ));
    assert!(limb_has_resolution(
        [3., 0., 4.],
        radians,
        275_000.,
        1.,
        mode
    ));
}

fn angle(a: [f64; 3], b: [f64; 3], mode: Rounding) -> f64 {
    (dot(a, b, mode) / (dot(a, a, mode) * dot(b, b, mode)).sqrt()).acos()
}

/// A natural body's orbit trace, expressed as fractions of one revolution.
#[derive(Clone, Copy)]
pub struct OrbitTrack {
    /// Starting fraction relative to the frame time.
    pub start: f64,
    /// Ending fraction relative to the frame time.
    pub stop: f64,
    /// Angular sampling interval in degrees.
    pub step: f64,
    /// Pixel color and thickness (same rules as arcs).
    pub style: ArcStyle,
}

/// Geometry-dependent texture pair before shadowing and illumination.
pub struct CompanionTextures {
    /// Day texture, which may be a solid fallback.
    pub day: RgbImage,
    /// Night texture after composing any configured static layers.
    pub night: RgbImage,
    /// Whether the day texture was loaded from a file rather than synthesized.
    pub mapped: bool,
}

/// A visual style for a companion body. Textures load only for visible disks.
#[derive(Clone, Copy)]
pub struct CompanionStyle<'a> {
    /// The celestial body whose ephemeris supplies its position.
    pub body: SceneBody,
    /// The point and fallback map color.
    pub color: [u8; 3],
    /// Load layers only after culling and the point-versus-disk check.
    pub load_textures: &'a dyn Fn(earth_geometry::BodyGeometry, f64) -> Option<CompanionTextures>,
    /// Load this body's atmosphere only if its disk is resolved and retained.
    pub load_atmosphere: Option<&'a dyn Fn() -> Option<Atmosphere>>,
    /// Optional geographic grid drawn over the disk but behind the near rings.
    pub grid: Option<Grid>,
    /// Multiply the day texture by this value for the unlit side.
    pub shade: f64,
    /// The width of the terminator's transition, in degrees.
    pub twilight: f64,
    /// Visual exaggeration of this body’s disk radius, independent of gravity and shadows.
    pub magnify: f64,
    /// Solar glare multiplier if this is the Sun.
    pub glare: f64,
    /// A configured orbital path, even when the body’s disc is outside the frame.
    pub orbit: Option<OrbitTrack>,
}

enum CompanionLayer {
    Point {
        color: [u8; 3],
        fragments: [(i32, i32, f64); 4],
        glow: Option<Glow>,
    },
    Disk {
        camera: Box<Camera>,
        map: RgbImage,
        atmosphere: Option<Box<Atmosphere>>,
        center: [f64; 2],
        extent: [f64; 2],
        rings: Option<RingScreen>,
        grid: Option<Grid>,
        glow: Option<Glow>,
    },
}

#[derive(Clone, Copy)]
struct Glow {
    center: [f64; 2],
    radius: f64,
    ratio: f64,
    rgb: [u8; 3],
}
impl Glow {
    fn opacity(self, x: u32, y: u32, mode: Rounding) -> Option<f64> {
        if self.ratio == 0.0 {
            return None;
        }
        let dx = f64::from(x) - self.center[0];
        let dy = self.center[1] - f64::from(y);
        let distance = madd(mode, dx, dx, dy * dy).sqrt();
        let r = self.radius;
        if distance <= r - 3. || distance >= self.ratio * r {
            return None;
        }
        let radial = 0.05 * (19.0 + (12. * dy.atan2(dx)).cos());
        let glow = radial * ((1. - distance / r) / (self.ratio / 256.0_f64.ln())).exp();
        Some(glow)
    }

    #[inline]
    fn paint(self, x: u32, y: u32, dst: [u8; 3], mode: Rounding) -> [u8; 3] {
        self.opacity(x, y, mode).map_or(dst, |alpha| {
            if alpha >= 1.0 {
                self.rgb
            } else {
                blend_rgb(dst, self.rgb, alpha, mode)
            }
        })
    }
}

impl CompanionLayer {
    fn paint_alpha(
        &self,
        frame: &mut RgbaRow<'_>,
        x: u32,
        y: u32,
        mut air: Option<&mut Atmosphere>,
        mode: Rounding,
    ) {
        let glow = match self {
            Self::Point {
                color,
                fragments,
                glow,
            } => {
                if let Some(&(_, _, a)) = fragments
                    .iter()
                    .find(|&&(px, py, _)| px == x as i32 && py == y as i32)
                {
                    frame.blend_pixel(i64::from(x), i64::from(y), *color, a, mode);
                }
                glow.as_ref()
            }
            Self::Disk {
                camera,
                map,
                atmosphere,
                center,
                extent,
                rings,
                grid,
                glow,
            } => {
                // A retained atmosphere is sampled for the whole frame,
                // including halo pixels outside the solid disk's extent.
                if atmosphere.is_some()
                    || ((f64::from(x) - center[0]).abs() <= extent[0]
                        && (f64::from(y) - center[1]).abs() <= extent[1])
                {
                    let ring = rings.as_ref().and_then(|r| {
                        r.pixel(
                            camera.center[0] - f64::from(x),
                            camera.center[1] - f64::from(y),
                        )
                    });
                    if let Some((true, c, a)) = ring {
                        frame.blend_pixel(i64::from(x), i64::from(y), c, a, mode);
                    }
                    if let Some((rgb, coverage)) = air
                        .as_deref_mut()
                        .and_then(|air| camera.limb_scatter(x, y, air))
                    {
                        frame.blend_pixel_channels(x, rgb, coverage, mode);
                    }
                    if let Some((c, a)) = camera.surface_with_atmosphere(map, x, y, air) {
                        frame.blend_pixel(i64::from(x), i64::from(y), c, a, mode);
                    }
                    if let Some((false, c, a)) = ring.filter(|_| grid.is_none()) {
                        frame.blend_pixel(i64::from(x), i64::from(y), c, a, mode);
                    }
                }
                glow.as_ref().filter(|_| grid.is_none())
            }
        };
        if let Some(glow) = glow {
            if let Some(a) = glow.opacity(x, y, mode) {
                frame.blend_pixel(i64::from(x), i64::from(y), glow.rgb, a, mode);
            }
        }
    }

    fn air(&self) -> Option<Atmosphere> {
        match self {
            Self::Disk { atmosphere, .. } => atmosphere.as_deref().cloned(),
            Self::Point { .. } => None,
        }
    }

    fn paint(
        &self,
        x: u32,
        y: u32,
        mut dst: [u8; 3],
        mut air: Option<&mut Atmosphere>,
        mode: Rounding,
    ) -> [u8; 3] {
        match self {
            Self::Point {
                color,
                fragments,
                glow,
            } => {
                if let Some(&(_, _, a)) = fragments
                    .iter()
                    .find(|&&(px, py, _)| px == x as i32 && py == y as i32)
                {
                    dst = blend_rgb(dst, *color, a, mode);
                }
                glow.map_or(dst, |g| g.paint(x, y, dst, mode))
            }
            Self::Disk {
                camera,
                map,
                atmosphere,
                center,
                extent,
                rings,
                grid,
                glow,
            } => {
                if atmosphere.is_some()
                    || ((f64::from(x) - center[0]).abs() <= extent[0]
                        && (f64::from(y) - center[1]).abs() <= extent[1])
                {
                    let ring = rings.as_ref().and_then(|r| {
                        r.pixel(
                            camera.center[0] - f64::from(x),
                            camera.center[1] - f64::from(y),
                        )
                    });
                    if let Some((true, rgb, a)) = ring {
                        dst = blend_rgb(dst, rgb, a, mode);
                    }
                    if let Some(air) = air.as_deref_mut() {
                        dst = camera.atmosphere_limb(x, y, dst, air);
                    }
                    if let Some((rgb, a)) = camera.surface_with_atmosphere(map, x, y, air) {
                        dst = blend_rgb(dst, rgb, a, mode);
                    }
                    if let Some((false, rgb, a)) = ring.filter(|_| grid.is_none()) {
                        dst = blend_rgb(dst, rgb, a, mode);
                    }
                }
                glow.filter(|_| grid.is_none())
                    .map_or(dst, |g| g.paint(x, y, dst, mode))
            }
        }
    }

    fn has_grid(&self) -> bool {
        matches!(self, Self::Disk { grid: Some(_), .. })
    }

    fn finish_grid(&self, frame: &mut RgbaImage, mode: Rounding) -> Option<()> {
        let Self::Disk {
            camera,
            grid: Some(grid),
            rings,
            glow,
            ..
        } = self
        else {
            return Some(());
        };
        camera.draw_grid(*grid, frame)?;
        if rings.is_none() && glow.is_none() {
            return Some(());
        }
        frame.for_each_row(|y, frame| {
            for x in 0..frame.width() {
                if let Some(glow) = glow {
                    if let Some(a) = glow.opacity(x, y, mode) {
                        frame.blend_pixel(i64::from(x), i64::from(y), glow.rgb, a, mode);
                    }
                }
                if let Some((false, c, a)) = rings.as_ref().and_then(|r| {
                    r.pixel(
                        camera.center[0] - f64::from(x),
                        camera.center[1] - f64::from(y),
                    )
                }) {
                    frame.blend_pixel(i64::from(x), i64::from(y), c, a, mode);
                }
            }
        });
        Some(())
    }
}

#[derive(Default)]
struct CompanionPasses {
    far: Vec<CompanionLayer>,
    near: Vec<CompanionLayer>,
}

impl CompanionPasses {
    fn new(
        camera: &Camera,
        time: SceneTime,
        moons: &[CompanionStyle<'_>],
        source: &earth_geometry::SceneEphemeris,
        _max_bytes: usize,
    ) -> Option<Self> {
        let geometry = camera.geometry;
        let mode = camera.rounding;
        let mut result = Self::default();
        let mut layers = Vec::new();
        let zero = Geographic {
            latitude: 0.0,
            longitude: 0.0,
        };
        for moon in moons
            .iter()
            .filter(|m| m.body != geometry.body || geometry.xyz_view)
        {
            let Some(body) =
                earth_geometry::body_scene_with_ephemeris(moon.body, time, zero, mode, source)
                    .and_then(|b| b.with_world_observer(geometry.camera))
            else {
                continue;
            };
            let d = sub(body.center, geometry.camera);
            let pixel_radius =
                (body.radius_au / dot(d, d, mode).sqrt()) * camera.pixels_per_radian * moon.magnify;
            let Some([x, y, z]) = camera.locate(body.center) else {
                continue;
            };
            if !pixel_radius.is_finite()
                || !camera.original_screen_test(body, pixel_radius, [x, y, z])
            {
                continue;
            }
            let glow = (body.body == SceneBody::Sun && moon.glare > 0.0).then_some(Glow {
                center: [x, y],
                radius: pixel_radius.max(1.0),
                ratio: moon.glare,
                rgb: moon.color,
            });
            let layer = if pixel_radius <= 1.0 {
                let inside = x >= 0.
                    && x < f64::from(camera.width)
                    && y >= 0.
                    && y < f64::from(camera.height);
                let far_off = x < -28. * pixel_radius
                    || y < -28. * pixel_radius
                    || x > f64::from(camera.width) + 28. * pixel_radius
                    || y > f64::from(camera.height) + 28. * pixel_radius;
                if !inside && (glow.is_none() || far_off) {
                    continue;
                }
                let (ix, iy) = if inside {
                    (x.floor() as i32, y.floor() as i32)
                } else {
                    (-2, -2)
                };
                let t = x - f64::from(ix);
                let u = 1. - (y - f64::from(iy));
                let tr = t * u;
                CompanionLayer::Point {
                    color: moon.color,
                    glow,
                    fragments: [
                        (ix, iy, u - tr),
                        (ix + 1, iy, tr),
                        (ix, iy + 1, 1. - t - u + tr),
                        (ix + 1, iy + 1, t - tr),
                    ],
                }
            } else {
                // Conservative raster bounds after the original visibility
                // test; these only optimize drawing an already selected body.
                let center = [x, y];
                let render_radius = body.radius_au * moon.magnify;
                let extent = if z > render_radius {
                    std::array::from_fn(|i| {
                        1.0 + render_radius
                            * (camera.pixels_per_radian + (center[i] - camera.center[i]).abs())
                            / (z - render_radius)
                    })
                } else {
                    [f64::INFINITY; 2]
                };
                let extent = if body.body == SceneBody::Saturn {
                    extent.map(|v| v * 5.0)
                } else {
                    extent
                };
                let CompanionTextures { day, night, mapped } =
                    (moon.load_textures)(body, pixel_radius)?;
                let quality = day.map_quality();
                let sun = Sunlight {
                    latitude: body.sun.latitude,
                    longitude: body.sun.longitude,
                    twilight_degrees: moon.twilight,
                };
                let day = crate::eclipses::earth_moon_shadow_with_ephemeris(
                    day,
                    &night,
                    body,
                    time,
                    moon.twilight,
                    mode,
                    source,
                )?;
                let day = crate::eclipses::natural_system_shadows_with_ephemeris(
                    day,
                    &night,
                    body,
                    time,
                    moon.twilight,
                    mode,
                    source,
                )?;
                let map = day_night(&day, &night, sun, body.body.flip(), mode)?;
                let map = if body.body == SceneBody::Saturn {
                    crate::saturn::surface_shadow(
                        map,
                        &night,
                        body.with_render_scale(moon.magnify),
                        moon.twilight,
                        mode,
                    )?
                } else {
                    map
                };
                let map = map.with_map_quality(quality);
                let map = if mapped {
                    map.reduce_for_radius(pixel_radius)?
                } else {
                    map
                };
                let drawn = body.with_render_scale(moon.magnify);
                let lens = Camera::in_view(
                    camera.width,
                    camera.height,
                    camera.center,
                    camera.view,
                    drawn,
                    (camera.pixels_per_radian, camera.radians_per_pixel),
                    mode,
                )?;
                let rings = (body.body == SceneBody::Saturn).then(|| {
                    RingScreen::new(
                        body,
                        camera.view,
                        lens.radius_pixels,
                        moon.shade,
                        mode,
                        crate::saturn::satellite_occulters(time, source, mode),
                    )
                });
                let atmosphere = match moon.load_atmosphere {
                    Some(load) => Some(Box::new(load()?)),
                    None => None,
                };
                CompanionLayer::Disk {
                    camera: Box::new(lens),
                    rings,
                    grid: moon.grid,
                    glow,
                    map,
                    atmosphere,
                    center,
                    extent,
                }
            };
            layers.push((z, layer));
        }
        layers.sort_by(|a, b| b.0.total_cmp(&a.0));
        let target_depth = camera.view.to_view(geometry.center)[2];
        for (z, layer) in layers {
            if z > target_depth {
                result.far.push(layer);
            } else {
                result.near.push(layer);
            }
        }
        Some(result)
    }
}

// Keep the exact sampled epoch sequence shared by the authored DE preflight
// and the original drawing algorithm (including its final extra sample).
#[derive(Clone, Copy)]
struct OrbitInterval {
    lo: f64,
    step: f64,
    steps: u32,
}
impl OrbitInterval {
    fn epoch(self, index: u32, mode: Rounding) -> f64 {
        madd(mode, f64::from(index), self.step, self.lo)
    }
}
fn orbit_intervals(
    day: f64,
    period: f64,
    orbit: OrbitTrack,
    mode: Rounding,
) -> [Option<OrbitInterval>; 2] {
    let epoch = |a: f64| madd(mode, a, period, day);
    [
        (epoch(orbit.start), day, orbit.start),
        (day, epoch(orbit.stop), orbit.stop),
    ]
    .map(|(lo, hi, fraction)| {
        let steps = (360. * fraction / orbit.step + 0.5).abs() as u32;
        (steps != 0).then(|| OrbitInterval {
            lo,
            step: (hi - lo) / f64::from(steps),
            steps,
        })
    })
}
#[cfg(feature = "png-codec")]
pub(crate) fn validate_ephemeris_orbit_samples(
    body: SceneBody,
    orbit: OrbitTrack,
    time: SceneTime,
    observer: [f64; 3],
    mode: Rounding,
    source: &earth_geometry::SceneEphemeris,
) -> std::io::Result<()> {
    let unavailable = || {
        std::io::Error::other(format!(
            "JPL/SPICE orbit geometry unavailable for {}",
            body.name()
        ))
    };
    let period = body.period_days();
    if period == 0.0 {
        return Ok(());
    }
    let day = source.orbit_trail_day(body, time, observer, mode);
    source.check_ephemeris_error()?;
    let day = day.ok_or_else(unavailable)?;
    let offset = body.orbit_anchor(day, mode, source);
    source.check_ephemeris_error()?;
    offset.ok_or_else(unavailable)?;
    for interval in orbit_intervals(day, period, orbit, mode)
        .into_iter()
        .flatten()
    {
        if interval.steps > 8192 {
            return Err(std::io::Error::other(
                "ephemeris orbit sampling exceeds supported step limit",
            ));
        }
        for i in 0..=interval.steps + 1 {
            let position = body.orbit_point(interval.epoch(i, mode), mode, source);
            source.check_ephemeris_error()?;
            position.ok_or_else(unavailable)?;
        }
    }
    Ok(())
}

fn orbit_strokes(
    camera: &Camera,
    body: SceneBody,
    orbit: OrbitTrack,
    time: SceneTime,
    source: &earth_geometry::SceneEphemeris,
    result: &mut Vec<Stroke>,
) -> Option<()> {
    let period = body.period_days();
    if period == 0.0 {
        return Some(());
    }
    let mode = camera.rounding;
    let day = source.orbit_trail_day(body, time, camera.geometry.observer_position(), mode)?;
    let offset = body.orbit_anchor(day, mode, source)?;
    for interval in orbit_intervals(day, period, orbit, mode)
        .into_iter()
        .flatten()
    {
        let steps = interval.steps;
        if steps > 8192 || result.len() + steps as usize > 65536 {
            return None;
        }
        let locate = |i| {
            let position = body.orbit_point(interval.epoch(i, mode), mode, source)?;
            let p = std::array::from_fn(|idx| position[idx] + offset[idx]);
            let [x, y, z] = camera.locate(p)?;
            let (w, h) = (f64::from(camera.width), f64::from(camera.height));
            (-w <= x && x <= 2. * w && -h <= y && y <= 2. * h && z >= 0.).then_some([x, y, z])
        };
        let mut prior = locate(0);
        for n in 1..=steps + 1 {
            let next = locate(n);
            if let (Some([x, y, z]), Some([a, b, c])) = (prior, next) {
                result.push(Stroke {
                    from: [x, y],
                    to: [a, b],
                    depth: 0.5 * (z + c),
                    style: orbit.style,
                });
            }
            prior = next;
        }
    }
    Some(())
}

pub(crate) fn render_body_system_with_orbit_time(
    map: &RgbImage,
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: EarthGeometry,
    radius: f64,
    catalog: &[Star],
    rounding: Rounding,
    max_output_bytes: usize,
    ring_shade: Option<f64>,
    solar: Option<(f64, [u8; 3])>,
    body_time: SceneTime,
    orbit_time: SceneTime,
    moons: &[CompanionStyle<'_>],
    source: &earth_geometry::SceneEphemeris,
    atmosphere: Option<&mut Atmosphere>,
    overlays: Option<GlobeOverlays<'_>>,
    point_color: [u8; 3],
    exposure: stars::Exposure,
    background: Option<&RgbImage>,
) -> Option<RgbImage> {
    render_disk(
        map,
        dimensions,
        geometry,
        radius,
        catalog,
        rounding,
        max_output_bytes,
        ring_shade,
        Some((body_time, orbit_time, moons, source)),
        solar,
        atmosphere,
        overlays,
        point_color,
        exposure,
        background,
    )
}

/// Names a pixel shader's signature so its closure can be marked for inlining
/// into the row loops, where fused arithmetic is available.
fn inline_pixel<F>(shader: F) -> F
where
    F: Fn(u32, u32, [u8; 3], Option<&mut Atmosphere>) -> [u8; 3] + Sync,
{
    shader
}

fn render_disk(
    map: &RgbImage,
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: EarthGeometry,
    radius: f64,
    catalog: &[Star],
    rounding: Rounding,
    max_output_bytes: usize,
    ring_shade: Option<f64>,
    moon_styles: Option<(
        SceneTime,
        SceneTime,
        &[CompanionStyle<'_>],
        &earth_geometry::SceneEphemeris,
    )>,
    solar: Option<(f64, [u8; 3])>,
    atmosphere: Option<&mut Atmosphere>,
    overlays: Option<GlobeOverlays<'_>>,
    point_color: [u8; 3],
    exposure: stars::Exposure,
    background: Option<&RgbImage>,
) -> Option<RgbImage> {
    let camera = Camera::new(dimensions, geometry, radius, rounding)?;
    let (w, h) = (camera.width, camera.height);
    let len = RgbImage::rgb_byte_count(w, h)?;
    if len > max_output_bytes {
        return None;
    }
    if background.is_some_and(|image| image.dimensions() != (w, h)) {
        return None;
    }
    let backdrop = stars::background(
        catalog,
        w,
        h,
        camera.center,
        camera.view,
        rounding,
        exposure,
    );
    let rings = ring_shade.map(|shade| {
        RingScreen::new(
            geometry,
            camera.view,
            camera.radius_pixels,
            shade,
            rounding,
            moon_styles.map_or_else(Vec::new, |(time, _, _, source)| {
                crate::saturn::satellite_occulters(time, source, rounding)
            }),
        )
    });
    let moons = if let Some((time, _, styles, source)) = moon_styles {
        CompanionPasses::new(&camera, time, styles, source, max_output_bytes)?
    } else {
        CompanionPasses::default()
    };
    let mut tracks = Vec::new();
    if let Some((_, time, styles, source)) = moon_styles {
        for style in styles {
            if let Some(orbit) = style.orbit {
                orbit_strokes(&camera, style.body, orbit, time, source, &mut tracks)?;
            }
        }
    }
    let mut positioned = tracks
        .into_iter()
        .map(|s| (s.depth, Draw::Stroke(s)))
        .collect::<Vec<_>>();
    if let Some(ref overlays) = overlays {
        positioned.extend(project_overlays(&camera, overlays)?);
    }
    positioned.sort_by(|a, b| a.0.total_cmp(&b.0));
    let target_visible = camera.target_visible();
    let target_has_disk = target_visible && camera.radius_pixels > 1.;
    let defer_grid = overlays
        .as_ref()
        .and_then(|o| o.grid)
        .filter(|_| target_has_disk);

    let tiny = (camera.radius_pixels <= 1.)
        .then(|| camera.screen_center(geometry.center))
        .flatten();
    let atmosphere = atmosphere.as_deref();
    let target_pixel = inline_pixel(
        #[inline(always)]
        |x, y, mut background: [u8; 3], mut air: Option<&mut Atmosphere>| {
            if !target_visible {
                return background;
            }

            if let Some([cx, cy]) = tiny {
                if let Some(value) = point_coverage([cx, cy], [w, h], x, y) {
                    background = blend_rgb(background, point_color, value, rounding);
                }
                if let Some((ratio, rgb)) = solar {
                    background = Glow {
                        center: [cx, cy],
                        radius: 1.,
                        ratio,
                        rgb,
                    }
                    .paint(x, y, background, rounding);
                }
                return background;
            }
            let ring = rings.as_ref().and_then(|rings| {
                rings.pixel(
                    camera.center[0] - f64::from(x),
                    camera.center[1] - f64::from(y),
                )
            });
            if let Some((true, color, alpha)) = ring {
                background = blend_rgb(background, color, alpha, rounding);
            }
            if let Some(air) = air.as_deref_mut() {
                background = camera.atmosphere_limb(x, y, background, air);
            }
            if let Some((color, alpha)) = camera.surface_with_atmosphere(map, x, y, air) {
                background = blend_rgb(background, color, alpha, rounding);
            }
            if let Some((false, color, alpha)) = ring.filter(|_| defer_grid.is_none()) {
                background = blend_rgb(background, color, alpha, rounding);
            }
            if let Some((ratio, rgb)) = solar {
                background = Glow {
                    center: camera
                        .screen_center(geometry.center)
                        .unwrap_or(camera.center),
                    radius: camera.radius_pixels,
                    ratio,
                    rgb,
                }
                .paint(x, y, background, rounding);
            }
            background
        },
    );
    if !positioned.is_empty()
        || defer_grid.is_some()
        || moons
            .far
            .iter()
            .chain(&moons.near)
            .any(CompanionLayer::has_grid)
    {
        let mut canvas =
            RgbaImage::transparent(w, h, max_output_bytes.checked_div(3)?.checked_mul(4)?)?;
        if let Some(image) = background {
            canvas.fill_clear_background(image)?;
        }
        for (&i, &value) in &backdrop {
            canvas.store_rgb((i % w as usize) as u32, (i / w as usize) as u32, [value; 3]);
        }
        let mut labels = positioned
            .iter()
            .map(|(_, draw)| draw.placement())
            .collect::<Vec<_>>();
        layout::arrange((w, h), &mut labels)?;
        let draw_tracks = |frame: &mut RgbaImage, depth: f64| {
            for ((_, draw), label) in positioned
                .iter()
                .zip(labels.iter().copied())
                .take_while(|((z, _), _)| *z < depth)
            {
                draw.paint(
                    frame,
                    label,
                    rounding,
                    overlays.as_ref().and_then(|o| o.marker_report),
                );
            }
        };
        let draw_companion = |frame: &mut RgbaImage, layer: &CompanionLayer| {
            frame.for_each_row_with(
                || layer.air(),
                |air, y, row| {
                    for x in 0..w {
                        let color = layer.paint(x, y, row.rgb_at(x), air.as_mut(), rounding);
                        row.store_rgb(x, color);
                    }
                },
            );
            layer.finish_grid(frame, rounding)?;
            if let CompanionLayer::Disk { camera, .. } = layer {
                draw_tracks(frame, camera.limb_depth);
            }
            Some(())
        };
        draw_tracks(&mut canvas, f64::INFINITY);
        for layer in &moons.far {
            draw_companion(&mut canvas, layer)?;
        }
        canvas.for_each_row_with(
            || atmosphere.cloned(),
            |air, y, row| {
                for x in 0..w {
                    let color = target_pixel(x, y, row.rgb_at(x), air.as_mut());
                    row.store_rgb(x, color);
                }
            },
        );
        if let Some(grid) = defer_grid {
            camera.draw_grid(grid, &mut canvas)?;
            if let Some(rings) = &rings {
                canvas.for_each_row(|y, row| {
                    for x in 0..w {
                        if let Some((false, rgb, alpha)) = rings.pixel(
                            camera.center[0] - f64::from(x),
                            camera.center[1] - f64::from(y),
                        ) {
                            row.blend_pixel(i64::from(x), i64::from(y), rgb, alpha, rounding);
                        }
                    }
                });
            }
        }
        if target_has_disk {
            draw_tracks(&mut canvas, camera.limb_depth);
        }
        for layer in &moons.near {
            draw_companion(&mut canvas, layer)?;
        }
        return canvas.to_rgb();
    }
    let mut data = crate::raster::zeroed(len)?;
    let stride = w as usize * 3;
    if let Some(image) = background {
        data.copy_from_slice(image.rgb_bytes());
    }
    for (index, brightness) in backdrop {
        data[index * 3..][..3].fill(brightness);
    }
    let layer_air = || {
        let copies = |layers: &[CompanionLayer]| -> Vec<_> {
            layers.iter().map(CompanionLayer::air).collect()
        };
        (copies(&moons.far), atmosphere.cloned(), copies(&moons.near))
    };
    parallel::rows_with(
        &mut data,
        stride,
        layer_air,
        #[inline(always)]
        |(far, air, near), y, row| {
            let y = y as u32;
            for (x, pixel) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let x = x as u32;
                for (layer, air) in moons.far.iter().zip(far.iter_mut()) {
                    *pixel = layer.paint(x, y, *pixel, air.as_mut(), rounding);
                }
                *pixel = target_pixel(x, y, *pixel, air.as_mut());
                for (layer, air) in moons.near.iter().zip(near.iter_mut()) {
                    *pixel = layer.paint(x, y, *pixel, air.as_mut(), rounding);
                }
            }
        },
    );
    RgbImage::from_rgb_bytes(w, h, data)
}

fn point_coverage([cx, cy]: [f64; 2], [w, h]: [u32; 2], x: u32, y: u32) -> Option<f64> {
    if !(0.0..f64::from(w)).contains(&cx) || !(0.0..f64::from(h)).contains(&cy) {
        return None;
    }
    let (ix, iy) = (cx.floor(), cy.floor());
    let (t, u) = (cx - ix, 1.0 - (cy - iy));
    let p = t * u;
    match (i64::from(x) - ix as i64, i64::from(y) - iy as i64) {
        (0, 0) => Some(u - p),
        (1, 0) => Some(p),
        (0, 1) => Some(1. - t - u + p),
        (1, 1) => Some(t - p),
        _ => None,
    }
}

#[inline(always)]
fn blend_rgb(background: [u8; 3], color: [u8; 3], alpha: f64, rounding: Rounding) -> [u8; 3] {
    // Most of a disk is opaque, where the blend returns the color exactly.
    if alpha == 1.0 {
        return color;
    }
    std::array::from_fn(|i| {
        madd(
            rounding,
            alpha,
            f64::from(color[i]),
            (1.0 - alpha) * f64::from(background[i]),
        ) as u8
    })
}

/// A prepared marker and its visibility rules on the globe.
pub struct GlobeMarker {
    /// Drawable marker.
    pub mark: PreparedMarker,
    /// Draw this planet-specific marker only above the given radius in pixels.
    /// Use `None` for global pixel annotations.
    pub minimum_body_radius: Option<f64>,
    /// Apparent companion geometry and magnification, or the main body by default.
    pub companion: Option<(EarthGeometry, f64)>,
    /// Heliocentric position for an external ephemeris marker.
    pub world_position: Option<[f64; 3]>,
    /// Radius of a satellite anchor, if there is one.
    pub satellite_radius: Option<f64>,
}

/// Surface arc anchored to a companion rather than the main target.
pub struct CompanionArc {
    /// The appearance and sampling density of the arc.
    pub arc: Arc,
    /// The apparent body supplying coordinates.
    pub geometry: EarthGeometry,
    /// Configured disk scale.
    pub magnify: f64,
    /// Minimum rendered body radius in pixels.
    pub minimum_radius: f64,
}

/// A straight segment between external ephemeris positions in AU.
pub struct WorldSegment {
    /// Start of the segment.
    pub from: [f64; 3],
    /// End of the segment.
    pub to: [f64; 3],
    /// Stroke appearance.
    pub style: ArcStyle,
}

/// A rendered body eligible for the legacy automatic name label.
pub struct BodyLabel<'a> {
    /// The body’s center and radius.
    pub geometry: EarthGeometry,
    /// The configured or conventional body name.
    pub text: String,
    /// Glyph color.
    pub color: [u8; 3],
    /// FreeType face for the name.
    pub font: &'a std::path::Path,
    /// Font size in pixels.
    pub size: u32,
    /// Geometric radius multiplier from the scene.
    pub magnify: f64,
    /// Inclusive minimum and maximum disk radii in pixels.
    pub limits: [f64; 2],
}
/// Optional Earth overlay plan.
#[derive(Default)]
pub struct GlobeOverlays<'a> {
    /// Planet-specific or screen-space labels and icons.
    pub markers: &'a [GlobeMarker],
    /// Surface arcs in original file order.
    pub arcs: &'a [Arc],
    /// Surface arcs on other visible bodies.
    pub companion_arcs: &'a [CompanionArc],
    /// Optional receipt of painted label rectangles.
    pub marker_report: Option<&'a std::cell::RefCell<crate::annotation::MarkerReport>>,
    /// Named bodies the view can annotate when their size is in range.
    pub body_labels: &'a [BodyLabel<'a>],
    /// Three-dimensional segments from an external ephemeris file.
    pub world_segments: &'a [WorldSegment],
    /// Straight constellation segments in right ascension and declination.
    pub sky_arcs: &'a [Arc],
    /// Draw arcs only when Earth exceeds this radius in pixels.
    pub minimum_arc_radius: f64,
    /// Geographic grid, if requested.
    pub grid: Option<Grid>,
}

enum Draw<'a> {
    Stroke(Stroke),
    Marker((i32, i32), &'a GlobeMarker),
    #[cfg(feature = "freetype-text")]
    BodyName {
        center: (i32, i32),
        glox: i64,
        run: crate::text::TextRun,
        color: [u8; 3],
    },
}

impl Draw<'_> {
    fn placement(&self) -> Option<Placement> {
        match self {
            Self::Marker(center, mark) => mark.mark.placement(*center),
            Self::Stroke(_) => None,
            #[cfg(feature = "freetype-text")]
            Self::BodyName {
                center, glox, run, ..
            } => Some(Placement::new(
                *center,
                run.bounds(),
                (*glox, *glox),
                crate::markers::Align::Auto,
            )),
        }
    }

    fn paint(
        &self,
        canvas: &mut RgbaImage,
        layout: Option<Placement>,
        mode: Rounding,
        report: Option<&std::cell::RefCell<crate::annotation::MarkerReport>>,
    ) {
        match self {
            Self::Stroke(stroke) => stroke.draw(canvas, false, mode),
            Self::Marker(center, marker) => {
                if let Some(report) = report {
                    marker.mark.record_bounds(
                        &mut report.borrow_mut(),
                        *center,
                        canvas.dimensions().0,
                        false,
                        layout,
                    );
                }
                marker.mark.draw(canvas, *center, false, layout, mode);
            }
            #[cfg(feature = "freetype-text")]
            Self::BodyName {
                center,
                glox,
                run,
                color,
            } => {
                let (dx, dy) = layout
                    .map_or(crate::markers::Align::Right, |p| p.chosen)
                    .offset(run.bounds(), (*glox, *glox));
                if let Some(report) = report {
                    report
                        .borrow_mut()
                        .record(*center, (dx, dy), run, canvas.dimensions().0);
                }
                let point = (i64::from(center.0) + dx, i64::from(center.1) + dy);
                if let (Ok(x), Ok(y)) = (i32::try_from(point.0), i32::try_from(point.1)) {
                    run.draw(canvas, (x, y), *color, 1.0, true, mode);
                }
            }
        }
    }
}

fn project_overlays<'a>(
    camera: &Camera,
    overlays: &GlobeOverlays<'a>,
) -> Option<Vec<(f64, Draw<'a>)>> {
    let (w, h) = (camera.width, camera.height);
    let geometry = camera.geometry;
    let rounding = camera.rounding;
    let mut positioned = Vec::new();
    if camera.radius_pixels > overlays.minimum_arc_radius {
        for arc in overlays.arcs {
            let arc = arc.with_surface_radii(|lat| geometry.surface_radius(lat));
            arc.segments(
                |lon, lat, radius| {
                    let screen = camera.locate(geometry.surface_point(
                        lon,
                        lat,
                        radius * geometry.render_scale,
                    ))?;
                    (screen[2] > 0.0).then_some(screen)
                },
                rounding,
                |stroke| {
                    if positioned.len() >= 1_000_000 {
                        return None;
                    }
                    positioned.push((stroke.depth, Draw::Stroke(stroke)));
                    Some(())
                },
            )?;
        }
    }
    // The original skips surface annotations (but not orbit tracks) when
    // the camera coincides with the body's center, before computing a radius.
    // Test the actual geometry, not the named observer: a camera offset from
    // that body, or a body at a different epoch, still has a finite distance.
    let companion_radius = |g: EarthGeometry, magnify| {
        let offset = sub(g.center, geometry.camera);
        let distance = dot(offset, offset, rounding).sqrt();
        (distance != 0.0).then(|| g.radius_au / distance * camera.pixels_per_radian * magnify)
    };
    for item in overlays.companion_arcs {
        let Some(pixels) = companion_radius(item.geometry, item.magnify) else {
            continue;
        };
        if item.minimum_radius >= pixels {
            continue;
        }
        let arc = item
            .arc
            .with_surface_radii(|lat| item.geometry.surface_radius(lat));
        arc.segments(
            |lon, lat, radius| {
                let point =
                    camera.locate(item.geometry.surface_point(lon, lat, radius * item.magnify))?;
                (point[2] > 0.).then_some(point)
            },
            rounding,
            |stroke| {
                if positioned.len() >= 1_000_000 {
                    return None;
                }
                positioned.push((stroke.depth, Draw::Stroke(stroke)));
                Some(())
            },
        )?;
    }
    for &arc in overlays.sky_arcs {
        if let Some(stroke) = arc.sky_stroke(|ra, dec| camera.sky_pixel(ra, dec)) {
            positioned.push((stroke.depth, Draw::Stroke(stroke)));
        }
    }
    for stroke in overlays.world_segments {
        let Some([x, y, z]) = camera.locate(stroke.to) else {
            continue;
        };
        let Some([a, b, c]) = camera.locate(stroke.from) else {
            continue;
        };
        if z >= 0. && c >= 0. {
            let stroke = Stroke {
                from: [x, y],
                to: [a, b],
                depth: 0.5 * (z + c),
                style: stroke.style,
            };
            positioned.push((stroke.depth, Draw::Stroke(stroke)));
        }
    }
    for icon in overlays.markers {
        if let Some(world) = icon.world_position {
            if let Some([x, y, z]) = camera.locate(world).filter(|p| p[2] > 0.) {
                let nearest = |p: f64| (p + 0.5).floor() as i32;
                positioned.push((z, Draw::Marker((nearest(x), nearest(y)), icon)));
            }
            continue;
        }
        let (anchor, magnify) = icon.companion.unwrap_or((geometry, geometry.render_scale));
        let pixels = if let Some((g, m)) = icon.companion {
            let Some(pixels) = companion_radius(g, m) else {
                continue;
            };
            pixels
        } else {
            camera.radius_pixels
        };
        if icon.minimum_body_radius.is_some_and(|min| min >= pixels)
            || !icon.mark.marker.controls.visible_at_body_radius(
                if icon.minimum_body_radius.is_some() {
                    pixels
                } else {
                    0.0
                },
                h,
            )
        {
            continue;
        }
        let mut depth = 0.0;
        let center = icon.mark.marker.pixel_center(w, h, |lon, lat| {
            if icon.minimum_body_radius.is_none() {
                let [x, y, z] = camera.sky_pixel(lon, lat)?;
                if z <= 0. {
                    return None;
                }
                depth = z;
                return Some((x, y));
            }
            if let Some(radius) = icon.satellite_radius {
                let [x, y, z] = camera.locate(anchor.surface_point(lon, lat, radius * magnify))?;
                if z <= 0.0 {
                    return None;
                }
                depth = z;
                return Some((x, y));
            }
            let (world, [x, y, z]) =
                if icon.companion.is_some() || icon.mark.marker.controls.radius.is_some() {
                    let radius = icon
                        .mark
                        .marker
                        .controls
                        .radius
                        .unwrap_or_else(|| anchor.surface_radius(lat));
                    let world = anchor.surface_point(lon, lat, radius * magnify);
                    (world, camera.locate(world)?)
                } else {
                    camera.surface_to_pixel(lon, lat)?
                };
            let below = sub(anchor.center, world);
            let to_viewer = sub(geometry.camera, world);
            if z <= 0.0 || dot(below, to_viewer, rounding) > 0.0 {
                return None;
            }
            depth = z;
            Some((x, y))
        });
        if let Some(center) = center {
            positioned.push((depth, Draw::Marker(center, icon)));
        }
    }
    #[cfg(feature = "freetype-text")]
    for label in overlays.body_labels {
        let delta = sub(label.geometry.center, camera.geometry.camera);
        let distance = dot(delta, delta, rounding).sqrt();
        if distance == 0. {
            continue;
        }
        let radius = label.geometry.radius_au / distance * camera.pixels_per_radian * label.magnify;
        let [min, max] = label.limits;
        if !(min..=max).contains(&radius) {
            continue;
        }
        let Some([x, y, z]) = camera.locate(label.geometry.center) else {
            continue;
        };
        let multiplier = match label.geometry.body {
            SceneBody::Sun => 28.,
            SceneBody::Saturn => 5.,
            _ => 1.,
        };
        let margin = radius * multiplier;
        if z < 0.
            || x < -margin
            || y < -margin
            || x > f64::from(w) + margin
            || y > f64::from(h) + margin
        {
            continue;
        }
        let Ok(run) = crate::text::TextRun::load(label.font, label.size, &label.text) else {
            continue;
        };
        let center = ((x + 0.5) as i32, (y + 0.5) as i32);
        positioned.push((
            z,
            Draw::BodyName {
                center,
                glox: (radius + 1.0) as i64,
                run,
                color: label.color,
            },
        ));
    }
    Some(positioned)
}

/// Optional effects on a transparent single-target disk.
#[derive(Default)]
pub struct TransparentEffects<'a> {
    /// Saturn’s ring shade, when the target is Saturn.
    pub ring_shade: Option<f64>,
    /// Catalogue exposure for the underlying star field.
    pub exposure: stars::Exposure,
    /// Color of an unresolved target.
    pub point_color: [u8; 3],
    /// Solar glare radius and color.
    pub solar: Option<(f64, [u8; 3])>,
    /// Optional atmosphere for a spherical target.
    pub atmosphere: Option<&'a mut Atmosphere>,
    /// Time, body styles and ephemeris for companion compositing.
    pub companions: Option<(
        SceneTime,
        &'a [CompanionStyle<'a>],
        &'a earth_geometry::SceneEphemeris,
    )>,
    /// RGB behind the rendered disk, without raising alpha.
    pub background: Option<&'a RgbImage>,
}

/// Render a single disk and its effects with the original additive alpha rule.
pub fn render_transparent_disk(
    map: &RgbImage,
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: EarthGeometry,
    radius: f64,
    catalog: &[Star],
    overlays: GlobeOverlays<'_>,
    rounding: Rounding,
    max_output_bytes: usize,
    effects: TransparentEffects<'_>,
) -> Option<RgbaImage> {
    render_transparent_disk_with_orbit_time(
        map,
        dimensions,
        geometry,
        radius,
        catalog,
        overlays,
        rounding,
        max_output_bytes,
        effects,
        None,
    )
}

pub(crate) fn render_transparent_disk_with_orbit_time(
    map: &RgbImage,
    dimensions: (NonZeroU32, NonZeroU32),
    geometry: EarthGeometry,
    radius: f64,
    catalog: &[Star],
    overlays: GlobeOverlays<'_>,
    rounding: Rounding,
    max_output_bytes: usize,
    effects: TransparentEffects<'_>,
    orbit_time: Option<SceneTime>,
) -> Option<RgbaImage> {
    let camera = Camera::new(dimensions, geometry, radius, rounding)?;
    let (w, h) = (camera.width, camera.height);
    let mut canvas = RgbaImage::transparent(w, h, max_output_bytes)?;
    if let Some(backdrop) = effects.background {
        canvas.fill_clear_background(backdrop)?;
    }
    let rings = effects.ring_shade.map(|shade| {
        RingScreen::new(
            geometry,
            camera.view,
            camera.radius_pixels,
            shade,
            rounding,
            effects
                .companions
                .map_or_else(Vec::new, |(time, _, source)| {
                    crate::saturn::satellite_occulters(time, source, rounding)
                }),
        )
    });
    let solar = effects.solar.map(|(ratio, rgb)| Glow {
        center: camera
            .screen_center(geometry.center)
            .unwrap_or(camera.center),
        radius: camera.radius_pixels,
        ratio,
        rgb,
    });
    let mut strokes = Vec::new();
    let layers = if let Some((time, styles, source)) = effects.companions {
        for style in styles {
            if let Some(orbit) = style.orbit {
                orbit_strokes(
                    &camera,
                    style.body,
                    orbit,
                    orbit_time.unwrap_or(time),
                    source,
                    &mut strokes,
                )?;
            }
        }
        CompanionPasses::new(&camera, time, styles, source, max_output_bytes)?
    } else {
        CompanionPasses::default()
    };
    let mut positioned = project_overlays(&camera, &overlays)?;
    positioned.extend(strokes.into_iter().map(|s| (s.depth, Draw::Stroke(s))));
    positioned.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut labels: Vec<_> = positioned
        .iter()
        .map(|(_, draw)| draw.placement())
        .collect();
    layout::arrange((w, h), &mut labels)?;
    for (i, star) in stars::background(
        catalog,
        w,
        h,
        camera.center,
        camera.view,
        rounding,
        effects.exposure,
    ) {
        canvas.blend_pixel(
            (i % w as usize) as i64,
            (i / w as usize) as i64,
            [star; 3],
            1.0,
            rounding,
        );
    }
    for ((_, draw), label) in positioned.iter().zip(labels.iter().copied()) {
        draw.paint(&mut canvas, label, rounding, overlays.marker_report);
    }
    let draw_layer = |frame: &mut RgbaImage, layer: &CompanionLayer| {
        frame.for_each_row_with(
            || layer.air(),
            |air, y, row| {
                for x in 0..w {
                    layer.paint_alpha(row, x, y, air.as_mut(), rounding);
                }
            },
        );
        layer.finish_grid(frame, rounding)?;
        if let CompanionLayer::Disk { camera, .. } = layer {
            for ((_, draw), label) in positioned
                .iter()
                .zip(labels.iter().copied())
                .take_while(|((z, _), _)| *z < camera.limb_depth)
            {
                draw.paint(frame, label, rounding, overlays.marker_report);
            }
        }
        Some(())
    };
    for layer in &layers.far {
        draw_layer(&mut canvas, layer)?;
    }
    let tiny = (camera.radius_pixels <= 1.)
        .then(|| camera.screen_center(geometry.center))
        .flatten();
    let ring_pixel = |x: u32, y: u32| {
        rings.as_ref().and_then(|r| {
            r.pixel(
                camera.center[0] - f64::from(x),
                camera.center[1] - f64::from(y),
            )
        })
    };
    let target_visible = camera.target_visible();
    let target_has_disk = target_visible && camera.radius_pixels > 1.;
    if target_visible {
        let atmosphere = effects.atmosphere.as_deref();
        canvas.for_each_row_with(
            || atmosphere.cloned(),
            |air, y, canvas| {
                for x in 0..w {
                    if let Some(center) = tiny {
                        if let Some(alpha) = point_coverage(center, [w, h], x, y) {
                            canvas.blend_pixel(
                                i64::from(x),
                                i64::from(y),
                                effects.point_color,
                                alpha,
                                rounding,
                            );
                        }
                        if let Some(mut glow) = solar {
                            glow.radius = 1.;
                            if let Some(alpha) = glow.opacity(x, y, rounding) {
                                canvas.blend_pixel(
                                    i64::from(x),
                                    i64::from(y),
                                    glow.rgb,
                                    alpha,
                                    rounding,
                                );
                            }
                        }
                        continue;
                    }
                    let ring = ring_pixel(x, y);
                    if let Some((true, rgb, coverage)) = ring {
                        canvas.blend_pixel(i64::from(x), i64::from(y), rgb, coverage, rounding);
                    }
                    if let Some((rgb, coverage)) =
                        air.as_mut().and_then(|air| camera.limb_scatter(x, y, air))
                    {
                        canvas.blend_pixel_channels(x, rgb, coverage, rounding);
                    }
                    if let Some((color, opacity)) =
                        camera.surface_with_atmosphere(map, x, y, air.as_mut())
                    {
                        canvas.blend_pixel(i64::from(x), i64::from(y), color, opacity, rounding);
                    }
                    if let Some((false, rgb, coverage)) = ring.filter(|_| overlays.grid.is_none()) {
                        canvas.blend_pixel(i64::from(x), i64::from(y), rgb, coverage, rounding);
                    }
                    if let Some(glow) = solar {
                        if let Some(coverage) = glow.opacity(x, y, rounding) {
                            canvas.blend_pixel(
                                i64::from(x),
                                i64::from(y),
                                glow.rgb,
                                coverage,
                                rounding,
                            );
                        }
                    }
                }
            },
        );
        if let Some(grid) = overlays.grid.filter(|_| target_has_disk) {
            camera.draw_grid(grid, &mut canvas)?;
            if rings.is_some() {
                canvas.for_each_row(|y, row| {
                    for x in 0..w {
                        if let Some((false, rgb, coverage)) = ring_pixel(x, y) {
                            row.blend_pixel(i64::from(x), i64::from(y), rgb, coverage, rounding);
                        }
                    }
                });
            }
        }
    }
    for ((depth, draw), label) in positioned.iter().zip(labels.iter().copied()) {
        if target_has_disk && *depth < camera.limb_depth {
            draw.paint(&mut canvas, label, rounding, overlays.marker_report);
        }
    }
    for layer in &layers.near {
        draw_layer(&mut canvas, layer)?;
    }
    Some(canvas)
}

#[inline(always)]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
