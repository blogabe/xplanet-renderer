//! Typed primary scene inputs shared by declarative JSON and legacy configuration.

use std::{io, path::PathBuf, sync::Arc};
use super::{invalid, BumpSettings, CloudSettings, Geographic, MapStyle, SceneBody, SceneTime};

#[derive(Clone)]
pub(super) struct SurfaceAssets {
    pub(super) day: Option<PathBuf>,
    pub(super) night: Option<PathBuf>,
    pub(super) bump: Option<PathBuf>,
    pub(super) specular: Option<PathBuf>,
    pub(super) cloud: Option<PathBuf>,
    pub(super) fallback_color: [u8; 3],
    pub(super) bounds_deg: Option<[f64; 4]>,
    pub(super) cloud_ssec: bool,
}

#[derive(Clone, Default)]
pub(super) struct LayerAssets {
    pub(super) markers: Vec<PathBuf>,
    pub(super) optional_markers: Vec<PathBuf>,
    pub(super) arcs: Vec<PathBuf>,
    // Selectors retain their original stems, since the renderer re-resolves
    // the TLE/OMM companion each frame.
    pub(super) satellites: Vec<PathBuf>,
}

#[derive(Clone)]
pub(super) struct SceneAssets {
    pub(super) camera_catalog: Option<super::typed_input::TypedInput>,
    pub(super) typed_inputs: Vec<super::typed_input::TypedInput>,
    pub(super) palette: Option<PathBuf>,
    pub(super) surface: SurfaceAssets,
    pub(super) layers: LayerAssets,
    pub(super) grid: Option<super::Grid>,
    pub(super) system: Option<BodySystemStyles>,
    pub(super) atmospheres: std::collections::BTreeMap<PathBuf, crate::rayleigh::PreparedTables>,
}

impl SceneAssets {
    pub(super) fn earth_satellite_stems(&self, target: SceneBody) -> Vec<PathBuf> {
        if target == SceneBody::Earth {
            return self.layers.satellites.clone();
        }
        let Some(styles) = &self.system else {
            return Vec::new();
        };
        let mut stems = styles.default_orbit.satellites.clone();
        if let Some((_, earth)) = styles
            .bodies
            .iter()
            .find(|(body, _)| *body == SceneBody::Earth)
        {
            stems.extend(earth.satellites.iter().cloned());
        }
        stems
    }

    pub(super) fn selected_typed_inputs(
        &self,
    ) -> impl Iterator<Item = &super::typed_input::TypedInput> {
        self.camera_catalog.iter().chain(&self.typed_inputs)
    }
    pub(super) fn typed_input_frame_stamps(&self) -> io::Result<Vec<Option<[u64; 8]>>> {
        self.selected_typed_inputs()
            .map(|input| input.frame_stamp())
            .collect()
    }
}

#[derive(Clone, Default)]
pub(super) struct BodySystemStyles {
    pub(super) default_magnify: Option<f64>,
    pub(super) default_color: Option<[u8; 3]>,
    pub(super) default_orbit: super::BodyMap,
    pub(super) bodies: Vec<(SceneBody, super::BodyMap)>,
}

#[derive(Clone, Copy)]
pub(super) enum AssetSource<'a> {
    LegacyConfig(&'a str),
    Declared(&'a SceneAssets),
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Projection {
    #[default]
    Globe,
    Rectangular,
    Lambert,
    Mercator,
    Orthographic,
    Extended(MapStyle),
}

#[derive(Clone, Copy)]
pub(super) enum Observer {
    Body(SceneBody),
    Opposite(SceneBody),
    Norad(u32),
    Naif(i32),
    OrbitalPlane { below: bool },
}

// Units here are normalized radians and fractions of body dimensions. The
// adapters choose how to parse inputs; rendering never needs their spelling.
#[derive(Clone, Copy)]
pub(super) struct SceneCamera {
    pub(super) body: SceneBody,
    // Absent for a body-fixed viewpoint using coordinates below.
    pub(super) origin: Option<Observer>,
    pub(super) aim_target: Option<AimTarget>,
    pub(super) north: North,
    pub(super) projection: Projection,
    pub(super) coordinates: Geographic,
    pub(super) local_time: Option<f64>,
    pub(super) radius: f64,
    pub(super) radius_explicit: bool,
    pub(super) range: Option<f64>,
    pub(super) roll: f64,
    pub(super) fov: Option<f64>,
}

impl Default for SceneCamera {
    fn default() -> Self {
        Self {
            body: SceneBody::Earth,
            origin: None,
            aim_target: None,
            north: North::default(),
            projection: Projection::Globe,
            coordinates: Geographic {
                latitude: 0.0,
                longitude: 0.0,
            },
            local_time: None,
            radius: 0.45,
            radius_explicit: false,
            range: None,
            roll: 0.0,
            fov: None,
        }
    }
}

impl SceneCamera {
    pub(super) fn can_set_radius(projection: Projection) -> bool {
        matches!(
            projection,
            Projection::Globe | Projection::Orthographic | Projection::Extended(_)
        )
    }

    // Legacy dynamic origins may defer this check until rendering. Static
    // observers in either frontend use the same rule.
    pub(super) fn validate_direct_observer(
        body: SceneBody,
        origin: Option<Observer>,
    ) -> io::Result<()> {
        if matches!(origin, Some(Observer::Body(from)) if from == body) {
            return Err(invalid("invalid observer location for this target"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct SceneClock {
    pub(super) date: SceneTime,
    pub(super) map_date: Option<SceneTime>,
    pub(super) embedded_seed: Option<u32>,
}

#[derive(Clone)]
pub(super) struct SceneModel {
    pub(super) clock: SceneClock,
    pub(super) camera: SceneCamera,
    pub(super) lighting: LightingOverrides,
    // Legacy config assets are resolved into SceneAssets at frame time.
    // Declarative assets already describe the same typed inputs.
    pub(super) declared_assets: Option<Arc<SceneAssets>>,
}

#[derive(Clone, Copy)]
pub(super) enum AimTarget {
    Norad(u32),
    Naif(i32),
    AlongPath,
}

#[derive(Clone, Copy, Default)]
pub(super) enum North {
    #[default]
    Body,
    Galactic,
    Terrestrial,
    Orbit,
    Path,
    Separation,
}

// Optional authored controls over the existing surface-composition model.
// The Sun, eclipses, and scattering are still solved as before.
#[derive(Clone, Copy, Default)]
pub(super) struct LightingOverrides {
    pub(super) twilight: Option<f64>,
    pub(super) night_shade: Option<f64>,
    pub(super) cloud_threshold: Option<u8>,
    pub(super) cloud_gamma: Option<f64>,
    pub(super) bump_scale: Option<f64>,
    pub(super) bump_shade: Option<f64>,
}

impl LightingOverrides {
    pub(super) fn apply(self, lighting: &mut SceneLighting) {
        if let Some(twilight) = self.twilight {
            lighting.twilight = twilight;
        }
        if let Some(shade) = self.night_shade {
            lighting.cloud.shade = shade;
        }
        if let Some(value) = self.cloud_threshold {
            lighting.cloud.threshold = value;
        }
        if let Some(value) = self.cloud_gamma {
            lighting.cloud.gamma = value;
        }
        if let Some(value) = self.bump_scale {
            lighting.bump.scale = value;
        }
        if let Some(value) = self.bump_shade {
            lighting.bump.shade = value;
        }
    }

    pub(super) fn ignores_night_map(self) -> bool {
        matches!(self.night_shade, Some(0.0 | 1.0))
    }
}

// These are compatibility illumination controls, not camera geometry or
// presentation settings. Both input adapters can select the supported
// global surface-composition values through the same model.
pub(super) struct SceneLighting {
    pub(super) bump: BumpSettings,
    pub(super) cloud: CloudSettings,
    pub(super) twilight: f64,
    pub(super) solar_color: [u8; 3],
    pub(super) atmosphere: AtmosphereInputs,
}

#[derive(Clone, Default)]
pub(super) struct AtmosphereOverrides {
    pub(super) tables: Option<PathBuf>,
    pub(super) scale: Option<f64>,
    pub(super) limb_scale: Option<f64>,
    pub(super) emission_weight: Option<f64>,
}

impl AtmosphereOverrides {
    pub(super) fn inherit(&mut self, default: &Self) {
        self.tables = self.tables.take().or_else(|| default.tables.clone());
        self.scale = self.scale.or(default.scale);
        self.limb_scale = self.limb_scale.or(default.limb_scale);
        self.emission_weight = self.emission_weight.or(default.emission_weight);
    }

    pub(super) fn effective(&self) -> AtmosphereInputs {
        AtmosphereInputs {
            tables: self.tables.clone(),
            scale: self.scale.unwrap_or(0.0),
            limb_scale: self.limb_scale.unwrap_or(1.0),
            emission_weight: self.emission_weight.unwrap_or(0.0),
        }
    }
}

#[derive(Clone)]
pub(super) struct AtmosphereInputs {
    pub(super) tables: Option<PathBuf>,
    pub(super) scale: f64,
    pub(super) limb_scale: f64,
    pub(super) emission_weight: f64,
}

impl Default for SceneLighting {
    fn default() -> Self {
        Self {
            bump: BumpSettings {
                scale: 1.0,
                shade: -1.0,
            },
            cloud: CloudSettings {
                gamma: 1.0,
                threshold: 90,
                shade: 0.3,
            },
            twilight: 6.0,
            solar_color: [255; 3],
            atmosphere: AtmosphereInputs {
                tables: None,
                scale: 0.0,
                limb_scale: 1.0,
                emission_weight: 0.0,
            },
        }
    }
}
