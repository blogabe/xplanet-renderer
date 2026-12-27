//! Evaluated body state, lighting and observer geometry for a dated scene.

use crate::math::{dot3 as dot, multiply_add as madd};

pub use crate::{
    astro::{bodies::SceneBody, ephemeris::source::SceneEphemeris},
    geometry::coordinates::Geographic,
};

use crate::{
    astro::AU_KM,
    clock::SceneTime,
    distant_bodies,
    earth_ephemeris::{self, AnalyticPlanet},
    jupiter_moons, mars_moons,
    math::Rounding,
    saturn_moons::{self, SaturnMoon},
    uranus_moons,
};
use std::f64::consts::{PI, TAU};

const SHAPE: f64 = (1.0 - 1.0 / 298.257_223_563) * (1.0 - 1.0 / 298.257_223_563);

impl SceneEphemeris {
    /// Center an orbit stroke at the apparent body's light-travel epoch.
    pub(crate) fn orbit_trail_day(
        &self,
        body: SceneBody,
        time: SceneTime,
        observer: [f64; 3],
        mode: Rounding,
    ) -> Option<f64> {
        let day = time.julian_day();
        if !self.uses_light_time() {
            return Some(day);
        }
        let geo = Geographic {
            latitude: 0.,
            longitude: 0.,
        };
        let center = body_scene_with_ephemeris(body, time, geo, mode, self)?.center;
        let [x, y, z] = std::array::from_fn(|i| center[i] - observer[i]);
        let distance = madd(mode, z, z, madd(mode, y, y, x * x)).sqrt();
        Some(day - distance * AU_KM / 299792.458 / 86400.)
    }
}

impl SceneBody {
    /// A relative orbit is drawn around the primary at the trail's center
    /// epoch, using the same primary provider as its relative coordinates.
    /// The unselected native JPL Moon is an absolute JPL body even when
    /// another provider supplies Earth: shifting its trail to SPICE Earth
    /// would place it away from its own rendered body.
    pub(crate) fn orbit_anchor(
        self,
        jd: f64,
        mode: Rounding,
        ephemeris: &SceneEphemeris,
    ) -> Option<[f64; 3]> {
        let primary = EarthGeometry::system_primary(self);
        if primary == self {
            Some([0.; 3])
        } else if self == Self::Moon
            && ephemeris.has_jpl()
            && !ephemeris.replaces_spice_body(self)
            && ephemeris.replaces_spice_body(primary)
        {
            ephemeris.position(primary, ephemeris.orbit_ephemeris_day(jd, mode), mode)
        } else {
            primary.orbit_point(jd, mode, ephemeris)
        }
    }

    pub(crate) fn orbit_point(
        self,
        jd: f64,
        mode: Rounding,
        ephemeris: &SceneEphemeris,
    ) -> Option<[f64; 3]> {
        let day = ephemeris.orbit_ephemeris_day(jd, mode);
        if ephemeris.replaces_spice_body(self) {
            let primary = EarthGeometry::system_primary(self);
            let p = ephemeris.selected_spice_position(self.naif_id(), day)?;
            if self != primary {
                let ref_geo = Geographic {
                    latitude: 0.,
                    longitude: 0.,
                };
                let instant = SceneTime::from_julian_day(jd).ok()?;
                let q = body_scene_at_epoch(primary, instant, ref_geo, mode, ephemeris)?.center;
                return Some(std::array::from_fn(|i| p[i] - q[i]));
            }
            return Some(p);
        }

        if ephemeris.has_jpl() {
            if self == Self::Moon {
                let moon = ephemeris.position(Self::Moon, day, mode)?;
                let earth = ephemeris.position(Self::Earth, day, mode)?;
                return Some(std::array::from_fn(|i| moon[i] - earth[i]));
            }
            if EarthGeometry::system_primary(self) == self {
                return ephemeris.position(self, day, mode);
            }
        }
        match self {
            Self::Sun => Some([0.; 3]),
            Self::Mercury => earth_ephemeris::planet_position(AnalyticPlanet::Mercury, day, mode),
            Self::Venus => earth_ephemeris::planet_position(AnalyticPlanet::Venus, day, mode),
            Self::Earth => earth_ephemeris::planet_position(AnalyticPlanet::Earth, day, mode),
            Self::Mars => earth_ephemeris::planet_position(AnalyticPlanet::Mars, day, mode),
            Self::Jupiter => earth_ephemeris::planet_position(AnalyticPlanet::Jupiter, day, mode),
            Self::Saturn => earth_ephemeris::planet_position(AnalyticPlanet::Saturn, day, mode),
            Self::Uranus => earth_ephemeris::planet_position(AnalyticPlanet::Uranus, day, mode),
            Self::Neptune => earth_ephemeris::planet_position(AnalyticPlanet::Neptune, day, mode),
            Self::Pluto => distant_bodies::pluto(day, mode),
            Self::Moon => crate::lunar_ephemeris::moon_relative(day, mode),
            Self::MarsMoon(m) => mars_moons::relative_position(m, day, mode),
            Self::JupiterMoon(m) => jupiter_moons::relative_position(m, day, mode),
            Self::SaturnMoon(m) => saturn_moons::relative_position(m, day, mode),
            Self::UranusMoon(m) => uranus_moons::relative_position(m, day, mode),
            Self::NeptuneMoon(m) => distant_bodies::neptune_moon(m, day, mode),
            Self::Charon => distant_bodies::charon(day, mode),
        }
    }

    // Hyperion has a stationary prime meridian in the legacy orientation.
    // Its map convention follows Saturn, but planetographic longitude does not.
    fn geographic_flip(self) -> f64 {
        if matches!(
            self,
            Self::SaturnMoon(SaturnMoon::Hyperion) | Self::NeptuneMoon(_)
        ) {
            1.0
        } else {
            self.flip()
        }
    }
}

/// Reference geometry for the default analytic Earth ephemeris and camera.
#[derive(Clone, Copy, Debug)]
pub struct BodyGeometry {
    /// Body whose map is being rendered.
    pub body: SceneBody,
    pub(crate) radius_au: f64,
    pub(crate) render_scale: f64,
    shape: Option<f64>,
    /// Solar position above the surface.
    pub sun: Geographic,
    /// Observer position after the legacy geographic / Cartesian round trip.
    pub observer: Geographic,
    /// Rotation used to place the body's north at the top of a map.
    pub north_roll: f64,
    pub(crate) screen_roll: f64,
    pub(crate) projection_range: f64,
    pub(crate) field_of_view: Option<f64>,
    pub(crate) aim: Option<[f64; 3]>,
    pub(crate) stepped_aim: bool,
    pub(crate) xyz_view: bool,
    pub(crate) perspective_center: Option<[f64; 2]>,
    pub(crate) center: [f64; 3],
    pub(crate) camera: [f64; 3],
    pub(crate) up: [f64; 3],
    body_rotation: [[f64; 3]; 3],
    inverse_rotation: [[f64; 3]; 3],
    rounding: Rounding,
}

/// Backward-compatible name for the Earth-oriented fixture interface.
pub type EarthGeometry = BodyGeometry;

impl BodyGeometry {
    pub(crate) fn with_observer(mut self, lon: f64, lat: f64, radius: f64) -> Option<Self> {
        if !lon.is_finite() || !lat.is_finite() || !radius.is_finite() || radius <= 1.0 {
            return None;
        }
        self.camera = self.surface_point(lon, lat, radius);
        self.observer = self.world_to_geographic(self.camera);
        let north = self.world_to_geographic(self.up);
        self.north_roll = map_roll(self.body, self.observer, north, self.rounding);
        Some(self)
    }
    /// Set the finite camera range in equatorial radii, preserving its direction.
    /// Supply geographic coordinates to set a literal surface viewpoint first.
    pub fn with_range(self, range: f64, literal: Option<Geographic>) -> Option<Self> {
        let geometry = if let Some(location) = literal {
            self.with_observer(location.longitude, location.latitude, range)?
        } else {
            self
        };
        let direction = geometry.observer;
        let mut sized = geometry.with_observer(direction.longitude, direction.latitude, range)?;
        sized.projection_range = range;
        Some(sized)
    }

    /// Add the explicit rotation in radians after the north alignment.
    pub fn with_screen_roll(mut self, roll: f64) -> Option<Self> {
        if !roll.is_finite() {
            return None;
        }
        self.north_roll += roll;
        self.screen_roll = roll;
        Some(self)
    }

    /// Use a horizontal perspective field of view, in radians.
    pub fn with_field_of_view(mut self, radians: f64) -> Option<Self> {
        if !radians.is_finite() || radians <= 0.0 {
            return None;
        }
        self.field_of_view = Some(radians);
        Some(self)
    }

    /// Scale the displayed globe without moving the observer or changing ephemerides.
    pub fn with_render_scale(mut self, scale: f64) -> Self {
        self.render_scale = scale;
        self
    }

    /// The optional screen center requested explicitly by the caller.
    pub fn requested_pixel_center(self) -> Option<[f64; 2]> {
        self.perspective_center
    }

    /// Apparent radius as a fraction of height, with the historic Saturn ring framing.
    /// When no explicit field of view was set, use the requested radius unchanged.
    pub fn effective_radius(self, width: u32, height: u32, requested: f64) -> f64 {
        let Some(fov) = self.field_of_view else {
            return requested;
        };
        let distance = std::array::from_fn(|i| self.center[i] - self.camera[i]);
        let distance = dot(distance, distance, self.rounding).sqrt();
        let radius = self.radius_au / distance * (f64::from(width) / fov) * self.render_scale;
        if self.body == SceneBody::Saturn {
            2.32166 * radius / f64::from(height)
        } else {
            radius / f64::from(height)
        }
    }

    /// The camera point at the given local solar time and requested latitude.
    pub fn with_local_time(self, latitude: f64, hour: f64) -> Option<Self> {
        if !hour.is_finite() {
            return None;
        }
        let longitude = self.sun.longitude - PI + self.body.flip() * hour * PI / 12.0;
        self.with_observer(longitude, latitude, 1000.0)
    }

    /// Use an equatorial north vector represented by its right ascension and
    /// declination, in radians, instead of the target's rotation axis.
    pub fn with_north(self, ra: f64, dec: f64) -> Option<Self> {
        if !ra.is_finite() || !dec.is_finite() {
            return None;
        }
        let (s, c) = sin_cos(dec);
        let (sa, ca) = sin_cos(ra);
        let up = if dec.abs() == std::f64::consts::FRAC_PI_2 {
            [0., 0., dec.signum()]
        } else {
            [c * ca, c * sa, s]
        };
        self.with_up_vector(up)
    }

    fn with_up_vector(mut self, up: [f64; 3]) -> Option<Self> {
        let mag = dot(up, up, self.rounding).sqrt();
        if !mag.is_finite() || mag <= 0.0 {
            return None;
        }
        self.up = up.map(|v| v / mag * 1e6);
        self.north_roll = map_roll(
            self.body,
            self.observer,
            self.world_to_geographic(self.up),
            self.rounding,
        ) + self.screen_roll;
        Some(self)
    }

    /// Orthographic projection's range in equatorial radii.
    pub fn projection_range(self) -> f64 {
        self.projection_range
    }

    /// Offset the target center to an explicit pixel coordinate.
    pub fn with_center(mut self, x: i32, y: i32) -> Self {
        self.perspective_center = Some([f64::from(x), f64::from(y)]);
        self
    }
    /// Move to a geographic location around the origin body, retaining the target.
    pub fn from_body_location(
        self,
        origin: Self,
        location: Geographic,
        range: f64,
        hour: Option<f64>,
    ) -> Option<Self> {
        if !range.is_finite() || range <= 0.0 {
            return None;
        }
        let longitude = hour.map_or(location.longitude, |h| {
            origin.sun.longitude - PI + origin.body.flip() * h * PI / 12.
        });
        let mut geom =
            self.with_world_observer(origin.surface_point(longitude, location.latitude, range))?;
        geom.projection_range = range;
        Some(geom)
    }
    /// Reflect the camera on the opposite side of the target from another body.
    pub fn opposite_body(self, origin: Self) -> Option<Self> {
        self.with_world_observer(std::array::from_fn(|i| {
            madd(self.rounding, 2., self.center[i], -origin.center[i])
        }))
    }

    /// The natural satellite's primary, or the body itself for planets and Sun.
    pub fn system_primary(body: SceneBody) -> SceneBody {
        match body {
            SceneBody::Moon => SceneBody::Earth,
            SceneBody::MarsMoon(_) => SceneBody::Mars,
            SceneBody::JupiterMoon(_) => SceneBody::Jupiter,
            SceneBody::SaturnMoon(_) => SceneBody::Saturn,
            SceneBody::UranusMoon(_) => SceneBody::Uranus,
            SceneBody::NeptuneMoon(_) => SceneBody::Neptune,
            SceneBody::Charon => SceneBody::Pluto,
            _ => body,
        }
    }

    /// Align the frame with the orbital pole calculated by the chosen ephemeris.
    pub fn with_ephemeris_orbit_north(
        self,
        time: SceneTime,
        source: &SceneEphemeris,
    ) -> Option<Self> {
        let body = Self::system_primary(self.body);
        if body == SceneBody::Sun {
            return Some(self);
        }
        let zero = Geographic {
            latitude: 0.,
            longitude: 0.,
        };
        let m = |a, b, c| madd(self.rounding, a, b, c);
        let t = time.unix_seconds();
        let a = body_scene_with_ephemeris(
            body,
            SceneTime::from_unix_seconds(t.checked_sub(43200)?).ok()?,
            zero,
            self.rounding,
            source,
        )?;
        let b = body_scene_with_ephemeris(
            body,
            SceneTime::from_unix_seconds(t.checked_add(43200)?).ok()?,
            zero,
            self.rounding,
            source,
        )?;
        let center = body_scene_with_ephemeris(body, time, zero, self.rounding, source)?.center;
        let velocity = std::array::from_fn::<_, 3, _>(|i| b.center[i] - a.center[i]);
        let pole = std::array::from_fn(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            m(center[j], velocity[k], -center[k] * velocity[j])
        });
        self.with_up_vector(pole)
    }

    /// Place the camera above or below the orbital plane of the target.
    /// The default field of view fits the entire orbit around its primary.
    pub fn from_orbital_plane(
        self,
        time: SceneTime,
        below: bool,
        fit_orbit: bool,
        source: &SceneEphemeris,
    ) -> Option<Self> {
        if self.body == SceneBody::Sun {
            return None;
        }
        let primary = Self::system_primary(self.body);
        let primary = if primary == self.body {
            SceneBody::Sun
        } else {
            primary
        };
        let center = Geographic {
            latitude: 0.,
            longitude: 0.,
        };
        let p = body_scene_with_ephemeris(primary, time, center, self.rounding, source)?;
        let mut relative = [0.0; 3];
        for i in 0..3 {
            relative[i] = self.center[i] - p.center[i];
        }
        let velocity = Self::body_velocity(self.body, primary, time, self.rounding, source)?;
        let pole = std::array::from_fn::<_, 3, _>(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            madd(
                self.rounding,
                relative[j],
                velocity[k],
                -(relative[k] * velocity[j]),
            )
        });
        let length = dot(pole, pole, self.rounding).sqrt();
        if length == 0. {
            return None;
        }
        let distance = 1e6 * p.radius_au;
        let mut view = std::array::from_fn(|i| distance * pole[i] / length + p.center[i]);
        if below {
            view = std::array::from_fn(|i| madd(self.rounding, 2.0, p.center[i], -view[i]));
        }
        let mut result = self.with_world_observer(view)?;
        result.aim = Some(p.center);
        if fit_orbit {
            let [x, y, z] = relative;
            let orbit = madd(self.rounding, z, z, madd(self.rounding, x, x, y * y)).sqrt();
            result.with_field_of_view(4. * orbit / distance)
        } else {
            Some(result)
        }
    }

    /// Place the camera at a requested signed apparent separation from a second body.
    pub fn with_separation(self, other: Self, angle: f64) -> Option<Self> {
        if self.body == other.body {
            return None;
        }
        let mode = self.rounding;
        let sub = |a: [f64; 3], b: [f64; 3]| std::array::from_fn(|i| a[i] - b[i]);
        let cross = |a: [f64; 3], b: [f64; 3]| {
            std::array::from_fn(|i| {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                madd(mode, a[j], b[k], -(b[j] * a[k]))
            })
        };
        let delta = sub(self.camera, self.center);
        let range = dot(delta, delta, mode).sqrt() / self.radius_au;
        let q: [f64; 3] = cross(sub(other.center, self.center), self.up.map(|v| v / 1e6));
        let point = self.world_to_geographic(std::array::from_fn(|i| self.center[i] + q[i]));
        let start = self.surface_point(point.longitude, point.latitude, range);
        let view = crate::view::View::new(self.center, start, other.center, 1., 0., mode)?;
        let [_, oy, oz] = view.to_view(start);
        let [sx, sy, sz] = view.to_view(other.center);
        let target = view.to_view(self.center);
        let or = madd(mode, oy, oy, oz * oz).sqrt();
        let sr = madd(mode, sy, sy, sz * sz).sqrt();
        let alpha0 = sy.atan2(sz);
        let calc = |alpha: f64| {
            let p = [0., or * alpha.sin(), or * alpha.cos()];
            let t = sub(target, p);
            let s = sub([sx, sy, sz], p);
            let c = dot(t, s, mode) / (dot(t, t, mode) * dot(s, s, mode)).sqrt();
            let mut sep = c.clamp(-1., 1.).acos();
            if cross(s, t)[0] > 0. {
                sep = -sep;
            }
            (sep, p)
        };
        let (mut lo, mut hi) = if angle < 0. {
            (alpha0, alpha0 + PI)
        } else {
            (alpha0 + PI, alpha0 + 2. * PI)
        };
        if or > sr {
            let ratio = sr / or;
            if angle > ratio.asin() {
                return self.with_world_observer(view.to_world(calc(alpha0 + PI / 2.).1));
            }
            if angle < 0. {
                hi = alpha0 + ratio.acos();
            } else {
                lo = alpha0 + 2. * PI - ratio.acos();
            }
        }
        let mut f = calc(lo).0 - angle;
        if lo == alpha0 && f > 0. {
            f = -(calc(lo).0 + angle);
        }
        if f > 0. {
            std::mem::swap(&mut lo, &mut hi);
        }
        let mut p = calc(lo).1;
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            let (sep, current) = calc(mid);
            p = current;
            let f = sep - angle;
            if f > 0. {
                hi = mid;
            } else {
                lo = mid;
            }
            if (lo - hi).abs() < 1e-10 || f == 0. {
                break;
            }
        }
        self.with_world_observer(view.to_world(p))
    }

    /// Align the camera with the two-body separation plane.
    pub fn with_separation_north(self, other: Self, angle: f64) -> Option<Self> {
        let p = std::array::from_fn::<_, 3, _>(|i| other.center[i] - self.camera[i]);
        let q = std::array::from_fn::<_, 3, _>(|i| self.center[i] - self.camera[i]);
        // Match the original strictly positive branch (zero is negative-side).
        let sign = if angle.sin() > 0. { 1. } else { -1. };
        let up = std::array::from_fn(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            sign * madd(self.rounding, p[j], q[k], -(q[j] * p[k]))
        });
        self.with_up_vector(up)
    }

    /// Finite-difference velocity relative to another body in AU per day.
    pub fn body_velocity(
        body: SceneBody,
        relative: SceneBody,
        time: SceneTime,
        rounding: Rounding,
        source: &SceneEphemeris,
    ) -> Option<[f64; 3]> {
        let center = Geographic {
            latitude: 0.,
            longitude: 0.,
        };
        let position = |instant| {
            let b = body_scene_with_ephemeris(body, instant, center, rounding, source)?.center;
            let r = body_scene_with_ephemeris(relative, instant, center, rounding, source)?.center;
            Some(std::array::from_fn::<_, 3, _>(|i| b[i] - r[i]))
        };
        let epoch = time.julian_day();
        let a = position(SceneTime::from_julian_day(epoch - 0.005).ok()?)?;
        let b = position(SceneTime::from_julian_day(epoch + 0.005).ok()?)?;
        Some(std::array::from_fn(|i| (b[i] - a[i]) / 0.01))
    }

    /// Tilt the camera toward a velocity vector in heliocentric coordinates.
    pub fn with_velocity_north(self, velocity: [f64; 3]) -> Option<Self> {
        self.with_up_vector(velocity)
    }

    /// Move the observer to the heliocentric center of another analytic body.
    pub fn from_body(self, origin: Self) -> Option<Self> {
        self.with_world_observer(origin.center)
    }

    /// Point the view at a heliocentric coordinate without drawing a target disk.
    pub fn with_scene_aim(mut self, aim: [f64; 3], angle: f64) -> Option<Self> {
        if !aim.into_iter().all(f64::is_finite) {
            return None;
        }
        self.center = aim;
        self.aim = Some(aim);
        self.xyz_view = true;
        self.with_field_of_view(angle)
    }

    /// A stepped origin scene calculates its target aim at the row date,
    /// after the 1.6.2 planet map has already been built at the frame date.
    pub fn with_stepped_body_aim(mut self, aim: [f64; 3]) -> Self {
        self.aim = Some(aim);
        self.stepped_aim = true;
        self
    }

    /// Move to a geometric heliocentric point in AU.
    pub fn from_position(self, coordinates: [f64; 3]) -> Option<Self> {
        self.with_world_observer(coordinates)
    }

    /// The target center’s heliocentric coordinates in AU.
    pub fn target_position(self) -> [f64; 3] {
        self.center
    }

    /// The observer’s heliocentric coordinates in AU.
    pub fn observer_position(self) -> [f64; 3] {
        self.camera
    }

    /// Carry a selected observer and perspective range into apparent geometry.
    pub fn with_observer_from(self, other: Self) -> Option<Self> {
        let mut result = self.with_world_observer(other.camera)?;
        result.projection_range = other.projection_range;
        result.field_of_view = other.field_of_view;
        result.aim = other.aim;
        Some(result)
    }

    /// Label-only geometry can report coordinates from the body's center,
    /// unlike a camera aimed at its own position.
    #[cfg(feature = "png-codec")]
    pub(crate) fn with_label_observer_from(mut self, other: Self) -> Option<Self> {
        if other.camera == self.center {
            self.camera = other.camera;
            self.observer = self.world_to_geographic(other.camera);
            Some(self)
        } else {
            self.with_observer_from(other)
        }
    }

    pub(crate) fn with_world_observer(mut self, camera: [f64; 3]) -> Option<Self> {
        if camera == self.center || !camera.iter().all(|v| v.is_finite()) {
            return None;
        }
        self.camera = camera;
        self.observer = self.world_to_geographic(camera);
        self.north_roll = map_roll(
            self.body,
            self.observer,
            self.world_to_geographic(self.up),
            self.rounding,
        );
        Some(self)
    }
    #[inline(always)]
    pub(crate) fn world_to_geographic(self, point: [f64; 3]) -> Geographic {
        geographic(
            self.body_rotation,
            std::array::from_fn(|i| point[i] - self.center[i]),
            self.shape,
            self.body.geographic_flip(),
            self.rounding,
        )
    }
    #[inline(always)]
    pub(crate) fn surface_point(self, longitude: f64, latitude: f64, radius: f64) -> [f64; 3] {
        let (sin_lat, cos_lat) = sin_cos(centric(latitude, self.shape));
        let (sin_lon, cos_lon) = sin_cos(longitude * self.body.geographic_flip());
        let direction = [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat];
        std::array::from_fn(|i| {
            dot(self.inverse_rotation[i], direction, self.rounding) * (radius * self.radius_au)
                + self.center[i]
        })
    }
    #[inline(always)]
    pub(crate) fn surface_radius(self, latitude: f64) -> f64 {
        let Some(ratio) = self.ellipsoid_ratio() else {
            return 1.0;
        };
        let (sin, cos) = sin_cos(centric(latitude, self.shape));
        let polar = self.radius_au / ratio;
        let x = polar * cos;
        let y = self.radius_au * sin;
        polar / madd(self.rounding, x, x, y * y).sqrt()
    }
    pub(crate) fn shadow_shape(self) -> f64 {
        self.shape.unwrap_or(1.)
    }

    #[inline(always)]
    pub(crate) fn ellipsoid_ratio(self) -> Option<f64> {
        match self.body {
            SceneBody::Jupiter => Some(1.0 / (1.0 - 0.06487)),
            SceneBody::Saturn => Some(1.0 / (1.0 - 0.09796)),
            _ => None,
        }
    }

    #[inline(always)]
    pub(crate) fn world_to_body(self, point: [f64; 3]) -> [f64; 3] {
        let delta = std::array::from_fn(|i| point[i] - self.center[i]);
        let geo = geographic(self.body_rotation, delta, None, 1.0, self.rounding);
        let length = dot(delta, delta, self.rounding).sqrt() / self.radius_au;
        let (sp, cp) = sin_cos(geo.latitude);
        let (sl, cl) = sin_cos(geo.longitude);
        [(length * cp) * cl, (length * cp) * sl, length * sp]
    }

    #[inline(always)]
    pub(crate) fn body_to_world(self, p: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = p;
        let latitude = (z / madd(self.rounding, x, x, y * y).sqrt()).atan();
        let longitude = if latitude.cos() > 1e-5 {
            y.atan2(x)
        } else {
            0.0
        };
        let radius = dot(p, p, self.rounding).sqrt() * self.radius_au;
        let (sl, cl) = sin_cos(longitude);
        let (sa, ca) = sin_cos(latitude);
        let r = [ca * cl, ca * sl, sa];
        std::array::from_fn(|i| {
            dot(self.inverse_rotation[i], r, self.rounding) * radius + self.center[i]
        })
    }

    #[cfg(feature = "freetype-text")]
    pub(crate) fn label_view(
        self,
        dimensions: (u32, u32),
        radius: f64,
        altitude: bool,
    ) -> (f64, f64, f64) {
        let observer_delta = std::array::from_fn(|i| self.center[i] - self.camera[i]);
        let distance = dot(observer_delta, observer_delta, self.rounding).sqrt();
        let width = f64::from(dimensions.0);
        let pixels_per_radian =
            (f64::from(dimensions.1) * radius / self.render_scale) / (self.radius_au / distance);
        // The perspective renderer's Radius includes Saturn's rings, but
        // the reported FOV is the requested angle or the fitted disk angle.
        let radians = self.field_of_view.unwrap_or_else(|| {
            width
                / if self.body == SceneBody::Saturn {
                    pixels_per_radian / 2.32166
                } else {
                    pixels_per_radian
                }
        });
        let fov = radians / (PI / 180.0);
        let surface = if altitude {
            self.radius_au * self.surface_radius(self.observer.latitude)
        } else {
            0.0
        };
        let distance_km = (distance - surface) * AU_KM;
        let d = |a, b| dot(a, b, self.rounding);
        let cosine = d(self.center, observer_delta)
            / (d(self.center, self.center) * d(observer_delta, observer_delta)).sqrt();
        (distance_km, fov, 50.0 * (cosine + 1.0))
    }
}

/// Computes the Sun and default observer for the reference Earth scene.
///
/// The default observer is at geographic latitude/longitude zero and
/// 1,000 equatorial radii. This is not a general camera interface yet.
pub fn default_scene(time: SceneTime, rounding: Rounding) -> Option<EarthGeometry> {
    scene_at(
        time,
        Geographic {
            latitude: 0.0,
            longitude: 0.0,
        },
        rounding,
    )
}

/// Computes Earth geometry with a chosen geographic observer position and
/// the default range of 1,000 equatorial radii.
pub fn scene_at(
    time: SceneTime,
    requested: Geographic,
    rounding: Rounding,
) -> Option<EarthGeometry> {
    body_scene_at(SceneBody::Earth, time, requested, rounding)
}

/// Computes a chosen body's solar position, surface rotation and camera at
/// a geographic observer 1,000 radii away.
pub fn body_scene_at(
    body: SceneBody,
    time: SceneTime,
    requested: Geographic,
    rounding: Rounding,
) -> Option<BodyGeometry> {
    body_scene_with_ephemeris(body, time, requested, rounding, &SceneEphemeris::default())
}

/// A geometric body state for resolving an observer or finite-difference path.
pub fn geometric_scene(
    body: SceneBody,
    time: SceneTime,
    observer: Geographic,
    mode: Rounding,
    source: &SceneEphemeris,
) -> Option<BodyGeometry> {
    body_scene_at_epoch(body, time, observer, mode, source)
}

/// Renders a celestial body at the configured geometric or retarded epoch.
pub fn body_scene_with_ephemeris(
    body: SceneBody,
    time: SceneTime,
    requested: Geographic,
    rounding: Rounding,
    ephemeris: &SceneEphemeris,
) -> Option<BodyGeometry> {
    if let Some(camera) = ephemeris.light_observer() {
        let actual = body_scene_at_epoch(body, time, requested, rounding, ephemeris)?;
        let vector = std::array::from_fn::<_, 3, _>(|i| actual.center[i] - camera[i]);
        let [x, y, z] = vector;
        let distance = madd(rounding, x, x, madd(rounding, y, y, z * z)).sqrt();
        let delay_seconds = distance * AU_KM / 299792.458;
        return body_scene_at_epoch(
            body,
            time.advance(-delay_seconds).ok()?,
            requested,
            rounding,
            ephemeris,
        );
    }
    body_scene_at_epoch(body, time, requested, rounding, ephemeris)
}

fn body_scene_at_epoch(
    body: SceneBody,
    time: SceneTime,
    requested: Geographic,
    rounding: Rounding,
    ephemeris: &SceneEphemeris,
) -> Option<BodyGeometry> {
    if !(-std::f64::consts::FRAC_PI_2..=std::f64::consts::FRAC_PI_2).contains(&requested.latitude)
        || !requested.longitude.is_finite()
    {
        return None;
    }
    let jd = ephemeris.ephemeris_day(time, rounding);
    let planet = match body {
        SceneBody::Earth | SceneBody::Moon => AnalyticPlanet::Earth,
        SceneBody::Venus => AnalyticPlanet::Venus,
        SceneBody::Mercury => AnalyticPlanet::Mercury,
        SceneBody::Mars | SceneBody::MarsMoon(_) => AnalyticPlanet::Mars,
        SceneBody::Jupiter | SceneBody::JupiterMoon(_) => AnalyticPlanet::Jupiter,
        SceneBody::Saturn | SceneBody::SaturnMoon(_) => AnalyticPlanet::Saturn,
        SceneBody::Uranus | SceneBody::UranusMoon(_) => AnalyticPlanet::Uranus,
        SceneBody::Neptune | SceneBody::NeptuneMoon(_) => AnalyticPlanet::Neptune,
        SceneBody::Pluto | SceneBody::Charon | SceneBody::Sun => AnalyticPlanet::Earth,
    };
    let spice = ephemeris.replaces_spice_body(body);
    let mut p = if spice {
        ephemeris.selected_spice_position(body.naif_id(), jd)?
    } else if body != SceneBody::Moon
        && ephemeris.replaces_spice_body(EarthGeometry::system_primary(body))
    {
        ephemeris.selected_spice_position(EarthGeometry::system_primary(body).naif_id(), jd)?
    } else if body == SceneBody::Moon
        && !ephemeris.has_jpl()
        && ephemeris.replaces_spice_body(SceneBody::Earth)
    {
        ephemeris.selected_spice_position(399, jd)?
    } else if ephemeris.has_jpl() {
        let primary = if body == SceneBody::Moon {
            body
        } else {
            EarthGeometry::system_primary(body)
        };
        ephemeris.position(primary, jd, rounding)?
    } else {
        match body {
            SceneBody::Sun => [0.0; 3],
            SceneBody::Pluto | SceneBody::Charon => distant_bodies::pluto(jd, rounding)?,
            _ => earth_ephemeris::planet_position(planet, jd, rounding)?,
        }
    };
    if !spice {
        if body == SceneBody::Moon && !ephemeris.has_jpl() {
            let moon = crate::lunar_ephemeris::moon_relative(jd, rounding)?;
            for i in 0..3 {
                p[i] += moon[i];
            }
        }
        if let SceneBody::SaturnMoon(moon) = body {
            let relative = saturn_moons::relative_position(moon, jd, rounding)?;
            for i in 0..3 {
                p[i] += relative[i];
            }
        }
        if let SceneBody::MarsMoon(moon) = body {
            let relative = mars_moons::relative_position(moon, jd, rounding)?;
            for i in 0..3 {
                p[i] += relative[i];
            }
        }
        let other = match body {
            SceneBody::NeptuneMoon(moon) => Some(distant_bodies::neptune_moon(moon, jd, rounding)?),
            SceneBody::Charon => Some(distant_bodies::charon(jd, rounding)?),
            SceneBody::JupiterMoon(moon) => {
                Some(jupiter_moons::relative_position(moon, jd, rounding)?)
            }
            SceneBody::UranusMoon(moon) => {
                Some(uranus_moons::relative_position(moon, jd, rounding)?)
            }
            _ => None,
        };
        if let Some(rel) = other {
            for i in 0..3 {
                p[i] += rel[i];
            }
        }
    }
    let m = |a, b, c| madd(rounding, a, b, c);
    const RAD: f64 = PI / 180.0;
    let days = jd - 2_451_545.0;
    let centuries = days / 36_525.0;
    let (radius, shape, a, d, w) = match body {
        SceneBody::Earth => (
            6378.137,
            Some(SHAPE),
            0.0 - 0.641 * centuries,
            m(-0.557, centuries, 90.0),
            m(360.985_623_5, days, 190.147),
        ),
        SceneBody::Moon => {
            let [a, d, w] = lunar_rotation(days, centuries, rounding);
            (1737.5, Some(0.998_f64 * 0.998), a, d, w)
        }
        SceneBody::Venus => (6051.9, None, 272.76, 67.16, m(-1.4813688, days, 160.20)),
        SceneBody::Mercury => (
            2439.0,
            None,
            m(-0.033, centuries, 281.01),
            m(-0.005, centuries, 61.45),
            m(6.1385025, days, 329.548),
        ),
        SceneBody::Mars => (
            3397.0,
            Some(0.9935_f64 * 0.9935),
            m(-0.1061, centuries, 317.68143),
            m(-0.0609, centuries, 52.88650),
            m(350.89198226, days, 176.630),
        ),
        SceneBody::MarsMoon(moon) => {
            let (radius, [a, d, w]) = moon.orientation(days, centuries, rounding);
            (radius, None, a, d, w)
        }
        SceneBody::JupiterMoon(moon) => {
            let (radius, [a, d, w]) = moon.orientation(days, centuries, rounding);
            (radius, None, a, d, w)
        }
        SceneBody::Jupiter => (
            71492.0,
            Some(0.93513_f64 * 0.93513),
            m(-0.009, centuries, 268.05),
            m(0.003, centuries, 64.49),
            if ephemeris.jupiter_system_two() {
                m(870.270, days, 43.3)
            } else {
                m(870.5366420, days, 284.95)
            },
        ),
        SceneBody::Saturn => (
            60268.0,
            Some(0.90204_f64 * 0.90204),
            m(-0.036, centuries, 40.589),
            m(-0.004, centuries, 83.537),
            m(810.7939024, days, 38.90),
        ),
        SceneBody::SaturnMoon(moon) => {
            let [a, d, w] = moon.rotation(days, centuries, rounding);
            (moon.radius_km(), None, a, d, w)
        }
        SceneBody::UranusMoon(moon) => {
            let (radius, [a, d, w]) = moon.orientation(days, centuries, rounding);
            (radius, None, a, d, w)
        }
        SceneBody::Uranus => (
            25559.0,
            Some(0.97707_f64 * 0.97707),
            257.311,
            -15.175,
            m(-501.1600928, days, 203.81),
        ),
        SceneBody::Sun => (696000.0, None, 286.13, 63.87, m(14.1844, days, 84.10)),
        SceneBody::Pluto => (1151., None, 313.02, 9.09, m(-56.3623195, days, 236.77)),
        SceneBody::Charon => (593., None, 313.02, 9.09, m(-56.3623195, days, 56.77)),
        SceneBody::NeptuneMoon(moon) => {
            let (radius, [a, d, w]) = moon.orientation(days, centuries, rounding);
            (radius, None, a, d, w)
        }
        SceneBody::Neptune => {
            let (sn, cn) = sin_cos(m(52.316, centuries, 357.85) * RAD);
            (
                24764.0,
                Some(0.9829_f64 * 0.9829),
                m(0.70, sn, 299.36),
                m(-0.51, cn, 43.46),
                m(536.3128492, days, m(-0.48, sn, 253.18)),
            )
        }
    };
    let radius_au = radius / AU_KM;
    let (sw, cw) = sin_cos((w % 360.0) * RAD);
    let (sa, ca) = sin_cos(a * RAD);
    let (sd, cd) = sin_cos(d * RAD);
    let rot = [
        [
            m(-cw, sa, -ca * (sw * sd)),
            m(cw, ca, -sa * (sw * sd)),
            sw * cd,
        ],
        [
            m(sw, sa, -ca * (cw * sd)),
            m(-sw, ca, -sa * (cw * sd)),
            cw * cd,
        ],
        [cd * ca, cd * sa, sd],
    ];
    let [[a1, a2, a3], [b1, b2, b3], [c1, c2, c3]] = rot;
    let cofactor0 = [
        m(b2, c3, -(b3 * c2)),
        m(b3, c1, -(b1 * c3)),
        m(b1, c2, -(b2 * c1)),
    ];
    let det = m(a3, cofactor0[2], m(a1, cofactor0[0], a2 * cofactor0[1]));
    let cofactor1 = [
        m(a3, c2, -(a2 * c3)),
        m(a1, c3, -(a3 * c1)),
        m(a2, c1, -(a1 * c2)),
    ];
    let cofactor2 = [
        m(a2, b3, -(a3 * b2)),
        m(a3, b1, -(a1 * b3)),
        m(a1, b2, -(a2 * b1)),
    ];
    let inverse_rotation =
        std::array::from_fn(|i| [cofactor0[i] / det, cofactor1[i] / det, cofactor2[i] / det]);
    let observer = std::array::from_fn::<_, 3, _>(|i| {
        let lat = centric(requested.latitude, shape);
        let (sin_lat, cos_lat) = sin_cos(lat);
        let (sin_lon, cos_lon) = sin_cos(requested.longitude * body.geographic_flip());
        let direction = [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat];
        let projected = dot(inverse_rotation[i], direction, rounding);
        p[i] + projected * (1_000.0 * radius_au)
    });
    let coords = |r| geographic(rot, r, shape, body.geographic_flip(), rounding);
    let camera = observer;
    let observer = coords(std::array::from_fn(|i| observer[i] - p[i]));
    let north = [ca * cd, sa * cd, sd];
    // Xplanet's setUpXYZ normalizes the body pole with nested hypot.
    // This matters at a half-pixel label placement boundary.
    let norm = north[0].hypot(north[1]).hypot(north[2]);
    let north = north.map(|n| n / norm);
    let north_on_globe = coords(std::array::from_fn(|i| north[i] * 1e6 - p[i]));
    let north_roll = map_roll(body, observer, north_on_globe, rounding);
    Some(BodyGeometry {
        body,
        radius_au,
        render_scale: 1.,
        shape,
        sun: coords(p.map(|n| 0.0 - n)),
        observer,
        north_roll,
        screen_roll: 0.0,
        projection_range: 1000.0,
        field_of_view: None,
        aim: None,
        stepped_aim: false,
        xyz_view: false,
        perspective_center: None,
        center: p,
        camera,
        up: north.map(|n| n * 1e6),
        body_rotation: rot,
        inverse_rotation,
        rounding,
    })
}

fn map_roll(body: SceneBody, observer: Geographic, north: Geographic, rounding: Rounding) -> f64 {
    let (so, co) = sin_cos(observer.latitude);
    let (sn, cn) = sin_cos(north.latitude);
    let (sl, cl) = sin_cos(body.flip() * (observer.longitude - north.longitude));
    -((sl * cn).atan2(madd(rounding, co, sn, -(so * cn * cl))) % TAU)
}

fn lunar_rotation(days: f64, centuries: f64, rounding: Rounding) -> [f64; 3] {
    let m = |a, b, c| madd(rounding, a, b, c);
    const RAD: f64 = PI / 180.0;
    let pairs = [
        (125.045, -0.0529921),
        (250.089, -0.1059842),
        (260.008, 13.0120009),
        (176.625, 13.3407154),
        (357.529, 0.9856003),
        (311.589, 26.4057084),
        (134.963, 13.0649930),
        (276.617, 0.3287146),
        (34.226, 1.7484877),
        (15.134, -0.1589763),
        (119.743, 0.0036096),
        (239.961, 0.1643573),
        (25.053, 12.9590088),
    ];
    let angles = pairs.map(|(offset, rate)| m(rate, days, offset) * RAD);
    // Model the measured paired calls for angles used with both functions.
    let trig: [(f64, f64); 13] = std::array::from_fn(|i| match i {
        0 | 1 | 2 | 3 | 5 | 6 | 9 | 12 => sin_cos(angles[i]),
        _ => (sin_only(angles[i]), 0.0),
    });
    let sin = trig.map(|v| v.0);
    let cos = trig.map(|v| v.1);
    let sum = |coefficients: &[(usize, f64)], trig: &[f64; 13], initial: f64| {
        coefficients
            .iter()
            .fold(initial, |a, &(i, c)| m(c, trig[i], a))
    };
    let a = 269.9949
        + sum(
            &[
                (1, -0.1204),
                (2, 0.0700),
                (3, -0.0172),
                (5, 0.0072),
                (9, -0.0052),
                (12, 0.0043),
            ],
            &sin,
            m(0.0031, centuries, -3.8787 * sin[0]),
        );
    let d = 66.5392
        + sum(
            &[
                (1, 0.0239),
                (2, -0.0278),
                (3, 0.0068),
                (5, -0.0029),
                (6, 0.0009),
                (9, 0.0008),
                (12, -0.0009),
            ],
            &cos,
            m(0.0130, centuries, 1.5419 * cos[0]),
        );
    let w = 38.3213
        + sum(
            &[
                (1, 0.1208),
                (2, -0.0642),
                (3, 0.0158),
                (4, 0.0252),
                (5, -0.0066),
                (6, -0.0047),
                (7, -0.0046),
                (8, 0.0028),
                (9, 0.0052),
                (10, 0.0040),
                (11, 0.0019),
                (12, -0.0044),
            ],
            &sin,
            m(days, m(-1.4e-12, days, 13.17635815), 3.5610 * sin[0]),
        );
    [a, d, w]
}

#[inline(always)]
fn geographic(
    rot: [[f64; 3]; 3],
    r: [f64; 3],
    shape: Option<f64>,
    flip: f64,
    rounding: Rounding,
) -> Geographic {
    let [x, y, z] = rot.map(|a| dot(a, r, rounding));
    let in_plane = madd(rounding, x, x, y * y).sqrt();
    let lat = if in_plane > 0.0 {
        (z / in_plane).atan()
    } else {
        0.0
    };
    // The original tests for a positive cosine of the latitude. Every value
    // an arctangent can return has one, so only an undefined angle fails.
    let lon = if lat.is_nan() { 0.0 } else { y.atan2(x) };
    // Xplanet first wraps the planetocentric angle, then applies the
    // planetographic sign and wraps again. Combining the wraps changes
    // the rounded zero at the meridian for west-positive bodies.
    let lon = (if lon < 0.0 { lon + TAU } else { lon }) * flip;
    Geographic {
        latitude: shape.map_or(lat, |s| (lat.tan() / s).atan()),
        longitude: if lon < 0.0 { lon + TAU } else { lon },
    }
}

fn centric(latitude: f64, shape: Option<f64>) -> f64 {
    shape.map_or(latitude, |s| (s * latitude.tan()).atan())
}

#[inline(never)]
fn sin_cos(x: f64) -> (f64, f64) {
    x.sin_cos()
}

#[inline(never)]
fn sin_only(angle: f64) -> f64 {
    angle.sin()
}
