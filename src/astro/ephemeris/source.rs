//! Ephemeris selection and adapters shared by scene geometry and orbit trails.

#[cfg(feature = "cspice")]
use crate::astro::AU_KM;

use crate::{
    astro::bodies::SceneBody, clock::SceneTime, ephemeris_time::ephemeris_julian_day,
    math::Rounding,
};

/// Typed provider failure lets diagnostics report the actual failing source
/// even when both DE and CSPICE are selected in the same scene.
#[cfg(feature = "png-codec")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProviderFault {
    Jpl,
    SpiceKernel,
    SpiceBody,
}
#[cfg(feature = "png-codec")]
#[derive(Debug)]
struct ProviderError {
    provider: ProviderFault,
    message: String,
}
#[cfg(feature = "png-codec")]
impl std::fmt::Display for ProviderError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}
#[cfg(feature = "png-codec")]
impl std::error::Error for ProviderError {}
#[cfg(feature = "png-codec")]
impl ProviderFault {
    pub(crate) fn error(self, message: impl Into<String>) -> std::io::Error {
        std::io::Error::other(ProviderError {
            provider: self,
            message: message.into(),
        })
    }
    pub(crate) fn of(error: &std::io::Error) -> Option<Self> {
        error
            .get_ref()?
            .downcast_ref::<ProviderError>()
            .map(|error| error.provider)
    }
}

/// Ephemeris used consistently by the camera, bodies, trails and shadows.
#[derive(Default)]
pub struct SceneEphemeris {
    jpl: Option<std::cell::RefCell<crate::jpl_ephemeris::JplEphemeris>>,
    jpl_error: std::cell::RefCell<Option<String>>,
    spice_error: std::cell::RefCell<Option<String>>,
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
            jpl_error: Default::default(),
            spice_error: Default::default(),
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

    /// Open an authored local DE file, rejecting redirected or oversized inputs.
    #[cfg(feature = "png-codec")]
    pub(crate) fn from_authored_jpl(path: &std::path::Path) -> std::io::Result<Self> {
        Ok(Self {
            jpl: Some(std::cell::RefCell::new(
                crate::jpl_ephemeris::JplEphemeris::open_authored(path)?,
            )),
            ..Self::default()
        })
    }

    /// Probe all DE position columns at the required ephemeris instant.
    #[cfg(feature = "png-codec")]
    pub(crate) fn validate_jpl_day(&self, jd: f64, mode: Rounding) -> std::io::Result<()> {
        if let Some(jpl) = &self.jpl {
            let mut jpl = jpl.borrow_mut();
            for id in 1..=10 {
                jpl.heliocentric_au(id, jd, mode).map_err(|error| {
                    ProviderFault::Jpl.error(format!("JPL ephemeris body {id} at JD {jd}: {error}"))
                })?;
            }
        }
        Ok(())
    }

    /// Propagate errors from optional geometry/trail paths which use Option.
    #[cfg(feature = "png-codec")]
    pub(crate) fn check_ephemeris_error(&self) -> std::io::Result<()> {
        if let Some(error) = self.jpl_error.borrow().as_ref() {
            return Err(ProviderFault::Jpl.error(error.clone()));
        }
        if let Some(error) = self.spice_error.borrow().as_ref() {
            return Err(ProviderFault::SpiceBody.error(error.clone()));
        }
        Ok(())
    }

    /// Scope an optional annotation reference-geometry probe narrowly.
    /// A coverage gap at a trail sample must not poison the required
    /// scene provider's sticky error state. All pre-existing faults and
    /// other (e.g. corrupt input) failures remain fatal.
    #[cfg(feature = "png-codec")]
    pub(crate) fn optional_annotation_geometry<T>(
        &self,
        probe: impl FnOnce() -> Option<T>,
    ) -> std::io::Result<Option<T>> {
        self.check_ephemeris_error()?;
        let result = probe();
        if result.is_some() {
            self.check_ephemeris_error()?;
            return Ok(result);
        }
        let spice_gap = self
            .spice_error
            .borrow()
            .as_ref()
            .is_none_or(|error| error.ends_with(": SPICE(SPKINSUFFDATA)"));
        let jpl_gap = self
            .jpl_error
            .borrow()
            .as_ref()
            .is_none_or(|error| error.ends_with(": date outside JPL ephemeris range"));
        if spice_gap && jpl_gap {
            self.spice_error.borrow_mut().take();
            self.jpl_error.borrow_mut().take();
            Ok(None)
        } else {
            self.check_ephemeris_error()?;
            Ok(None)
        }
    }

    pub(crate) fn orbit_ephemeris_day(&self, jd: f64, mode: Rounding) -> f64 {
        if self.terrestrial_clock() {
            jd
        } else {
            jd + crate::ephemeris_time::delta_seconds_at_jd(jd, mode) / 86400.
        }
    }

    // Preserve selected SPICE coverage failures through the Option-returning
    // physical geometry and orbit code. NAIF camera/annotation callers retain
    // their own located errors from the direct Result-returning adapter.
    pub(crate) fn selected_spice_position(&self, id: i32, day: f64) -> Option<[f64; 3]> {
        match self.naif_au(id, day, 10) {
            Ok(position) => Some(position),
            Err(error) => {
                self.spice_error.borrow_mut().get_or_insert_with(|| {
                    format!("SPICE has no data for NAIF body {id} at JD {day}: {error}")
                });
                None
            }
        }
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
        match self
            .jpl
            .as_ref()?
            .borrow_mut()
            .heliocentric_au(id, jd, mode)
        {
            Ok(position) => Some(position),
            Err(error) => {
                self.jpl_error
                    .borrow_mut()
                    .get_or_insert_with(|| format!("JPL ephemeris body {id} at JD {jd}: {error}"));
                None
            }
        }
    }
}
