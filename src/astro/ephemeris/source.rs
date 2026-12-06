//! Ephemeris selection and adapters shared by scene geometry and orbit trails.

#[cfg(feature = "cspice")]
use crate::astro::AU_KM;

use crate::{
    astro::bodies::SceneBody, clock::SceneTime, ephemeris_time::ephemeris_julian_day,
    math::Rounding,
};

/// Ephemeris used consistently by the camera, bodies, trails and shadows.
#[derive(Default)]
pub struct SceneEphemeris {
    jpl: Option<std::cell::RefCell<crate::jpl_ephemeris::JplEphemeris>>,
    light_observer: Option<[f64; 3]>,
    jupiter_system_two: bool,
    terrestrial: bool,
    #[cfg(feature = "cspice")]
    spice: Option<(xplanet_cspice::KernelPool, Vec<i32>)>,
}

impl SceneEphemeris {
    pub(crate) fn has_jpl(&self) -> bool {
        self.jpl.is_some()
    }

    pub(crate) fn terrestrial_clock(&self) -> bool {
        self.terrestrial
    }

    pub(crate) fn light_observer(&self) -> Option<[f64; 3]> {
        self.light_observer
    }

    pub(crate) fn jupiter_system_two(&self) -> bool {
        self.jupiter_system_two
    }

    /// Opens a packed JPL DE file to replace the analytic planetary positions.
    pub fn from_jpl(path: &std::path::Path) -> std::io::Result<Self> {
        Ok(Self {
            light_observer: None,
            jupiter_system_two: false,
            terrestrial: false,
            #[cfg(feature = "cspice")]
            spice: None,
            jpl: Some(std::cell::RefCell::new(
                crate::jpl_ephemeris::JplEphemeris::open(path)?,
            )),
        })
    }

    /// Reports the bounds of a supplied ephemeris file; analytic models have none.
    pub fn range(&self) -> Option<(f64, f64)> {
        self.jpl.as_ref().map(|jpl| jpl.borrow().range())
    }

    /// Use Jupiter's System II rotation when a Great Red Spot longitude was supplied.
    pub fn set_jupiter_system_two(&mut self, enabled: bool) {
        self.jupiter_system_two = enabled;
    }

    /// Treat the supplied scene clock as terrestrial time rather than UTC.
    pub fn set_terrestrial_clock(&mut self, enabled: bool) {
        self.terrestrial = enabled;
    }

    /// Convert a scene instant to the clock used by planetary ephemerides.
    pub fn ephemeris_day(&self, time: SceneTime, round: Rounding) -> f64 {
        if self.terrestrial {
            time.julian_day()
        } else {
            ephemeris_julian_day(time, round)
        }
    }

    /// Uses the observer’s geometric position to sample retarded positions.
    pub fn set_light_observer(&mut self, camera: [f64; 3]) {
        self.light_observer = Some(camera);
    }

    /// Load a set of optional SPICE kernels and select replacement body IDs.
    #[cfg(feature = "cspice")]
    pub fn configure_spice(
        &mut self,
        kernels: &[std::path::PathBuf],
        ids: &[i32],
    ) -> std::io::Result<()> {
        let pool = xplanet_cspice::KernelPool::new()?;
        for kernel in kernels {
            pool.load(kernel)
                .map_err(|e| std::io::Error::other(format!("{}: {e}", kernel.display())))?;
        }
        self.spice = Some((pool, ids.to_vec()));
        Ok(())
    }

    /// Query a caller-supplied NAIF ID at the given ephemeris-frame date.
    pub fn naif_au(&self, id: i32, julian: f64, observer: i32) -> std::io::Result<[f64; 3]> {
        #[cfg(feature = "cspice")]
        if let Some((pool, _)) = &self.spice {
            return pool
                .position(id, (julian - 2451545.0) * 86400., observer)
                .map(|p| p.map(|km| km / AU_KM));
        }
        let _ = (id, julian, observer);
        Err(std::io::Error::other("no CSPICE kernels were selected"))
    }

    #[cfg(feature = "cspice")]
    pub(crate) fn replaces_spice_body(&self, body: SceneBody) -> bool {
        self.spice
            .as_ref()
            .is_some_and(|(_, ids)| ids.contains(&body.naif_id()))
    }

    #[cfg(not(feature = "cspice"))]
    pub(crate) fn replaces_spice_body(&self, _body: SceneBody) -> bool {
        false
    }

    /// Look up a known NAIF name in the loaded SPICE kernel pool.
    pub fn naif_name(&self, id: i32) -> Option<String> {
        #[cfg(feature = "cspice")]
        if let Some((pool, _)) = &self.spice {
            return pool.name(id);
        }
        let _ = id;
        None
    }

    /// Query a geometric position at a corrected SPICE epoch.
    pub fn naif_au_delayed(
        &self,
        id: i32,
        jd: f64,
        observer: i32,
        seconds: f64,
    ) -> std::io::Result<[f64; 3]> {
        #[cfg(feature = "cspice")]
        if let Some((pool, _)) = &self.spice {
            return pool
                .position(id, (jd - 2451545.0) * 86400. - seconds, observer)
                .map(|p| p.map(|km| km / AU_KM));
        }
        let _ = (id, jd, observer, seconds);
        Err(std::io::Error::other("no CSPICE kernels were selected"))
    }

    /// Whether optional SPICE kernels can be queried by this scene.
    pub fn has_spice(&self) -> bool {
        #[cfg(feature = "cspice")]
        {
            self.spice.is_some()
        }
        #[cfg(not(feature = "cspice"))]
        {
            false
        }
    }

    /// Whether body positions include the observer’s light-travel delay.
    pub fn uses_light_time(&self) -> bool {
        self.light_observer.is_some()
    }

    pub(crate) fn position(&self, body: SceneBody, jd: f64, mode: Rounding) -> Option<[f64; 3]> {
        let id = match body {
            SceneBody::Mercury => 1,
            SceneBody::Venus => 2,
            SceneBody::Earth => 3,
            SceneBody::Mars => 4,
            SceneBody::Jupiter => 5,
            SceneBody::Saturn => 6,
            SceneBody::Uranus => 7,
            SceneBody::Neptune => 8,
            SceneBody::Pluto => 9,
            SceneBody::Moon => 10,
            SceneBody::Sun => 11,
            _ => return None,
        };
        self.jpl
            .as_ref()?
            .borrow_mut()
            .heliocentric_au(id, jd, mode)
            .ok()
    }
}
