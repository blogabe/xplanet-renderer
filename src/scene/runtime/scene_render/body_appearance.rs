//! Effective texture and illumination inputs for the existing body adapters.
//!
//! The legacy configuration parser owns inheritance and the authored document
//! owns validation. This module only assembles their already-effective values;
//! it does not introduce new settings, change lookup, or alter pixel math.

use super::{AtmosphereInputs, BodyMap, BumpSettings, CloudSettings, Maps, Path, SceneLighting};

#[derive(Clone, Copy)]
pub(super) struct TextureRecipe<'a> {
    pub(super) day: Option<&'a Path>,
    pub(super) night: Option<&'a Path>,
    pub(super) bump: Option<&'a Path>,
    pub(super) specular: Option<&'a Path>,
    pub(super) cloud: Option<&'a Path>,
    pub(super) cloud_ssec: bool,
    pub(super) require_ssec: bool,
    pub(super) bounds: Option<[f64; 4]>,
    pub(super) color: [u8; 3],
    pub(super) bounds_color: [u8; 3],
    pub(super) bump_settings: BumpSettings,
    pub(super) cloud_settings: CloudSettings,
}

/// Both the surface texture recipe and the appearance of an unresolved point
/// come from the same effective body settings. Keep the two colors explicit:
/// today the legacy and primary authored adapters select the same color for
/// both, but a point is not a map sample.
#[derive(Clone)]
pub(super) struct BodyAppearance<'a> {
    pub(super) texture: TextureRecipe<'a>,
    pub(super) point_color: [u8; 3],
    pub(super) twilight: f64,
    pub(super) atmosphere: AtmosphereInputs,
}

impl<'a> BodyAppearance<'a> {
    pub(super) fn primary(maps: &'a Maps, authored: bool) -> Self {
        let surface = &maps.assets.surface;
        Self {
            point_color: if authored && maps.target_orbit.authored_maps {
                maps.target_orbit
                    .color
                    .or(maps.point_color)
                    .unwrap_or([255; 3])
            } else if authored && surface.day.is_some() {
                maps.target_orbit
                    .color
                    .or(maps.point_color)
                    .unwrap_or(surface.fallback_color)
            } else {
                surface.fallback_color
            },
            twilight: maps.lighting.twilight,
            atmosphere: maps.lighting.atmosphere.clone(),
            texture: TextureRecipe {
                day: surface.day.as_deref(),
                night: surface.night.as_deref(),
                bump: surface.bump.as_deref(),
                specular: surface.specular.as_deref(),
                cloud: surface.cloud.as_deref(),
                cloud_ssec: maps.cloud_ssec,
                require_ssec: authored && maps.cloud_ssec,
                bounds: maps.map_bounds,
                color: if authored && maps.target_orbit.authored_maps {
                    maps.target_orbit
                        .color
                        .or(maps.point_color)
                        .unwrap_or([255; 3])
                } else {
                    surface.fallback_color
                },
                bounds_color: surface.fallback_color,
                bump_settings: maps.lighting.bump,
                cloud_settings: maps.lighting.cloud,
            },
        }
    }

    /// The caller resolves the existing implicit/explicit day-map policy.
    /// No implicit texture is consulted here, and all legacy defaults have
    /// already been folded into the BodyMap by the parser.
    pub(super) fn companion(
        style: &'a BodyMap,
        day: Option<&'a Path>,
        inherited_color: Option<[u8; 3]>,
    ) -> Self {
        let lighting = SceneLighting::default();
        let color = style.color.or(inherited_color).unwrap_or([255; 3]);
        Self {
            point_color: color,
            twilight: style.twilight.unwrap_or(lighting.twilight),
            atmosphere: style.atmosphere.effective(),
            texture: TextureRecipe {
                day,
                night: style.night.as_deref(),
                bump: style.bump.as_deref(),
                specular: style.specular.as_deref(),
                cloud: style.cloud.as_deref(),
                bounds: style.bounds,
                color,
                bounds_color: style.bounds_fallback_rgb.unwrap_or(color),
                cloud_ssec: style.cloud_ssec.unwrap_or(false),
                // Companion maps are still the compatibility path. No new
                // authored secondary map controls are introduced here.
                require_ssec: style.authored_appearance && style.cloud_ssec.unwrap_or(false),
                bump_settings: BumpSettings {
                    scale: style.bump_scale.unwrap_or(lighting.bump.scale),
                    shade: style.bump_shade.unwrap_or(lighting.bump.shade),
                },
                cloud_settings: CloudSettings {
                    gamma: style.cloud_gamma.unwrap_or(lighting.cloud.gamma),
                    threshold: style.cloud_threshold.unwrap_or(lighting.cloud.threshold),
                    shade: style.shade.unwrap_or(lighting.cloud.shade),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::runtime::{AssetSource, Palette, SceneBody};

    #[test]
    fn primary_adapter_keeps_authored_ssec_requirement_and_selected_lighting() {
        let maps = Maps::parse(
            AssetSource::LegacyConfig(
                "[earth]\nmap=day.png\ncloud_map=cloud.png\ncloud_ssec=true\nshade=45\ntwilight=8\ncolor=0x14283c\n",
            ),
            &[Path::new(".").to_owned()],
            &Palette::authored_default(),
            SceneBody::Earth,
            12,
        ).unwrap();
        let legacy = BodyAppearance::primary(&maps, false);
        let authored = BodyAppearance::primary(&maps, true);
        assert!(legacy.texture.cloud_ssec);
        assert!(!legacy.texture.require_ssec);
        assert!(authored.texture.require_ssec);
        assert_eq!(legacy.point_color, [20, 40, 60]);
        assert_eq!(legacy.texture.color, [20, 40, 60]);
        assert_eq!(legacy.texture.cloud_settings.shade, 0.45);
        assert_eq!(legacy.twilight, 8.0);
    }

    #[test]
    fn companion_adapter_preserves_resolved_day_map_defaults_and_explicit_zero() {
        let body = BodyMap::default();
        let day = Some(Path::new("implicit-moon.jpg"));
        let inherited = BodyAppearance::companion(&body, day, Some([17, 33, 99]));
        let primary_defaults = SceneLighting::default();
        assert_eq!(inherited.texture.day, day);
        assert_eq!(inherited.point_color, [17, 33, 99]);
        assert_eq!(inherited.texture.color, [17, 33, 99]);
        assert_eq!(
            inherited.texture.cloud_settings.shade,
            primary_defaults.cloud.shade
        );
        assert_eq!(
            inherited.texture.cloud_settings.gamma,
            primary_defaults.cloud.gamma
        );
        assert_eq!(
            inherited.texture.cloud_settings.threshold,
            primary_defaults.cloud.threshold
        );
        assert_eq!(
            inherited.texture.bump_settings.scale,
            primary_defaults.bump.scale
        );
        assert_eq!(
            inherited.texture.bump_settings.shade,
            primary_defaults.bump.shade
        );
        assert_eq!(inherited.twilight, primary_defaults.twilight);

        let body = BodyMap {
            no_default_map: true,
            shade: Some(0.0),
            twilight: Some(0.0),
            bump_scale: Some(0.0),
            cloud_threshold: Some(0),
            cloud_ssec: Some(true),
            color: Some([1, 2, 3]),
            ..BodyMap::default()
        };
        let explicit = BodyAppearance::companion(&body, None, Some([17, 33, 99]));
        assert!(explicit.texture.day.is_none());
        assert_eq!(explicit.point_color, [1, 2, 3]);
        assert_eq!(explicit.texture.cloud_settings.shade, 0.0);
        assert_eq!(explicit.texture.cloud_settings.threshold, 0);
        assert_eq!(explicit.texture.bump_settings.scale, 0.0);
        assert_eq!(explicit.twilight, 0.0);
        assert!(explicit.texture.cloud_ssec);
        assert!(!explicit.texture.require_ssec);
    }
}
