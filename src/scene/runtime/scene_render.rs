//! Scene preparation, layer assembly, and dispatch to drawing backends.

#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "Keep the existing parity interfaces; parameter-object refactors are separate work."
)]

use super::*;
use super::warm::MapInputs;
use crate::{image::resample::SampleSpace, raster::MapQuality};
mod body_appearance;
use body_appearance::{BodyAppearance, TextureRecipe};
mod perspective_scene;
use perspective_scene::{PerspectiveScene, render_perspective_scene};

// The same prepared geometry drives validation, dependency review and pixels.
// Keep the ephemeris instance (including geometric light-time observer) alive
// for located named-body preflight; never reconstruct a nominal camera.
struct PreparedGeometry {
    host: earth_geometry::BodyGeometry,
    source: earth_geometry::SceneEphemeris,
    date: SceneTime,
    profile: Rounding,
    spice_warnings: Vec<crate::records::RecordProblem>,
}

enum RenderOutcome {
    Frame(Frame),
    Geometry(Box<PreparedGeometry>),
}
impl RenderOutcome {
    fn frame(self) -> io::Result<Frame> {
        match self {
            Self::Frame(frame) => Ok(frame),
            Self::Geometry(_) => Err(invalid("render did not produce a frame")),
        }
    }
}

pub(super) fn render(opts: &mut Options) -> io::Result<Frame> {
    render_with_inputs(opts, &MapInputs::cold())
}

pub(super) fn render_with_inputs(opts: &mut Options, inputs: &MapInputs<'_>) -> io::Result<Frame> {
    let declared_assets = opts.scene.declared_assets.clone();
    let disk_config;
    let asset_source = if let Some(assets) = &declared_assets {
        AssetSource::Declared(assets)
    } else {
        disk_config = config_syntax::read_config(&opts.config)?;
        AssetSource::LegacyConfig(&disk_config)
    };
    render_source(opts, inputs, asset_source, false)?.frame()
}

pub(super) fn render_legacy_config(opts: &mut Options, config: &str) -> io::Result<Frame> {
    render_source(
        opts,
        &MapInputs::cold(),
        AssetSource::LegacyConfig(config),
        false,
    )?
    .frame()
}

// Validate the real camera and retarded epoch path, without rasterization.
// This intentionally shares the preparation used by actual authored frames.
pub(super) fn validate_authored_geometry(opts: &Options) -> io::Result<()> {
    prepare_authored_geometry(opts).map(|_| ())
}
pub(super) fn authored_geometry_warnings(
    opts: &Options,
) -> io::Result<Vec<crate::records::RecordProblem>> {
    prepare_authored_geometry(opts).map(|geometry| geometry.spice_warnings)
}
fn prepare_authored_geometry(opts: &Options) -> io::Result<Box<PreparedGeometry>> {
    let mut opts = opts.clone();
    let assets = opts
        .scene
        .declared_assets
        .clone()
        .ok_or_else(|| invalid("expected an authored scene"))?;
    match render_source(
        &mut opts,
        &MapInputs::cold(),
        AssetSource::Declared(&assets),
        true,
    )? {
        RenderOutcome::Geometry(geometry) => Ok(geometry),
        RenderOutcome::Frame(_) => Err(invalid("geometry preflight unexpectedly rendered a frame")),
    }
}

fn render_source(
    opts: &mut Options,
    inputs: &MapInputs<'_>,
    asset_source: AssetSource<'_>,
    geometry_only: bool,
) -> io::Result<RenderOutcome> {
    let typed_input_stamps = match asset_source {
        AssetSource::Declared(assets) => Some(assets.typed_input_frame_stamps()?),
        AssetSource::LegacyConfig(_) => None,
    };
    if opts.target_choice.is_some() || opts.origin_choice.is_some() {
        let AssetSource::LegacyConfig(config) = asset_source else {
            return Err(invalid(
                "random targets and observers require legacy configuration",
            ));
        };
        let (targets, origins) = random_permissions(config);
        let rng = opts.random.get_mut();
        if let Some(mode) = opts.target_choice {
            opts.scene.camera.body = choice_body(mode, &targets, None, rng)?;
        }
        if let Some((mode, opposite)) = opts.origin_choice {
            let b = choice_body(mode, &origins, Some(opts.scene.camera.body), rng)?;
            opts.scene.camera.origin = Some(if opposite {
                Observer::Opposite(b)
            } else {
                Observer::Body(b)
            });
        }
    }
    if opts.random_observer
        && matches!(
            opts.scene.camera.origin,
            None | Some(Observer::Naif(_) | Observer::Norad(_))
        )
    {
        [
            opts.scene.camera.coordinates.latitude,
            opts.scene.camera.coordinates.longitude,
            opts.scene.camera.roll,
        ] = opts.random.get_mut().observer();
    }
    let fixed_icosa = opts.scene.camera.projection == Projection::Extended(MapStyle::Icosagnomonic);
    let random_backdrop = if opts.random_projection || fixed_icosa {
        let rng = opts.random.get_mut();
        // The reference display draws background stars before constructing
        // its projection. A placed ROOT subframe instead draws stars last
        // on the full canvas.
        let backdrop = if opts.background.is_none() && opts.canvas.is_none() {
            let start = rng.clone();
            let count = (f64::from(opts.dimensions.0)
                * f64::from(opts.dimensions.1)
                * opts.star_frequency) as usize;
            rng.skip_stars(count);
            Some(start)
        } else {
            None
        };
        if opts.random_projection {
            opts.scene.camera.projection = choose_projection(rng);
        }
        backdrop
    } else {
        None
    };
    if opts.scene.camera.projection == Projection::Extended(MapStyle::Icosagnomonic) {
        // 1.6.2 constructs a temporary Options object for the icosahedral
        // faces. That constructor reseeds the process generator from the
        // current second after the background and the projection draw.
        let seed = match opts.scene.clock.embedded_seed {
            Some(seed) => seed,
            None => SceneTime::now().map_err(io::Error::other)?.unix_seconds() as u32,
        };
        *opts.random.get_mut() = stars::LegacyRandom::new(seed);
    }
    let original_parameter = opts.projection_parameter;
    let result = render_with_projection_parameter(
        opts,
        asset_source,
        random_backdrop,
        inputs,
        geometry_only,
    );
    opts.projection_parameter = original_parameter;
    if result.is_ok() {
        if let (AssetSource::Declared(assets), Some(before)) = (asset_source, typed_input_stamps) {
            if assets.typed_input_frame_stamps()? != before {
                return Err(invalid(
                    "typed input file changed while preparing the frame",
                ));
            }
        }
    }
    result
}

fn ephemeris_geometry_error(
    opts: &Options,
    source: &earth_geometry::SceneEphemeris,
    reason: &str,
) -> io::Error {
    if opts.scene.declared_assets.is_some() {
        if let Err(error) = source.check_ephemeris_error() {
            return error;
        }
    }
    invalid(reason)
}

fn render_with_projection_parameter(
    opts: &mut Options,
    asset_source: AssetSource<'_>,
    random_backdrop: Option<stars::LegacyRandom>,
    inputs: &MapInputs<'_>,
    geometry_only: bool,
) -> io::Result<RenderOutcome> {
    let profile = Rounding::Shipping;
    let direct_norad_light = opts.light_time
        && (matches!(opts.scene.camera.origin, Some(Observer::Norad(_)))
            || matches!(opts.scene.camera.aim_target, Some(AimTarget::Norad(_)))
            || matches!(opts.path_relative_to, PathBody::Norad(_)));
    let initial_norad_origin = if opts.scene.declared_assets.is_none() {
        opts.previous_norad_light_origin
    } else {
        [0.; 3]
    };
    let direct_naif_light = opts.light_time
        && (matches!(opts.scene.camera.origin, Some(Observer::Naif(_)))
            || matches!(opts.scene.camera.aim_target, Some(AimTarget::Naif(_)))
            || matches!(opts.path_relative_to, PathBody::Naif(_)));
    let initial_naif_origin = if opts.scene.declared_assets.is_none() {
        opts.previous_naif_light_origin
    } else {
        [0.; 3]
    };
    if !opts.pipe {
        let lens = match opts.scene.camera.projection {
            Projection::Mercator => Some(("Mercator", 80., false)),
            Projection::Extended(MapStyle::Gnomonic) => Some(("Gnomonic", 45., false)),
            Projection::Extended(MapStyle::Bonne) => Some(("Bonne", 50., true)),
            _ => None,
        };
        opts.projection_parameter = match (lens, opts.projection_parameter) {
            (Some((name, default, allow_zero)), Some(angle))
                if angle.abs() >= std::f64::consts::FRAC_PI_2 || (!allow_zero && angle == 0.) =>
            {
                eprintln!(
                    "Warning: Projection latitude of {:.1} degrees is out of range for {name} Projection.  Using {default:.1} degrees.",
                    angle.to_degrees()
                );
                None
            }
            (Some(_), parameter) => parameter,
            (None, _) => None,
        };
    }
    let camera = Geographic {
        latitude: opts.scene.camera.coordinates.latitude,
        longitude: opts.scene.camera.coordinates.longitude,
    };
    let mut source = scene_ephemeris(opts)?;
    super::observation::check_pluto_epochs(opts, &source)?;
    let map_date = opts.scene.clock.map_date.unwrap_or(opts.scene.clock.date);
    if let Some((lo, hi)) = source.range() {
        let julian = source.ephemeris_day(map_date, profile);
        if !(lo..=hi).contains(&julian) {
            return Err(invalid(format!(
                "date out of range of ephemeris file ({lo} to {hi})"
            )));
        }
    }
    let mut geom = earth_geometry::body_scene_with_ephemeris(
        opts.scene.camera.body,
        map_date,
        camera,
        profile,
        &source,
    )
    .ok_or_else(|| ephemeris_geometry_error(opts, &source, "no body geometry for that date"))?;
    let palette = assets::load_scene_palette(&opts.search, opts.scene.declared_assets.as_deref())?;
    let mut maps = Maps::parse(
        asset_source,
        &opts.search,
        &palette,
        opts.scene.camera.body,
        if opts.scene.declared_assets.is_none() {
            opts.status.size
        } else {
            12
        },
    )?;
    apply_target_marker_label_defaults(opts, &mut maps)?;
    validate_authored_annotation_styles(opts, &maps)?;
    opts.scene.lighting.apply(&mut maps.lighting);
    maps.arc_style.spacing = opts.arc_spacing;
    if opts.scene.declared_assets.is_some() && opts.scene.camera.projection != Projection::Globe {
        for (body, style) in &maps.body_maps {
            read_companion_ground_layers(opts, &maps, &palette, *body, style, None)?;
        }
    }

    if opts.scene.declared_assets.is_none() {
        maps.assets
            .layers
            .markers
            .retain(|path| overlay_exists(path, "marker"));
        maps.assets
            .layers
            .arcs
            .retain(|path| overlay_exists(path, "arc"));
    }

    let other_earth_catalogs = if opts.scene.declared_assets.is_none()
        && opts.scene.camera.body != SceneBody::Earth
        && (matches!(opts.scene.camera.origin, Some(Observer::Norad(_)))
            || matches!(opts.scene.camera.aim_target, Some(AimTarget::Norad(_)))
            || matches!(opts.path_relative_to, PathBody::Norad(_)))
    {
        maps.body_maps
            .iter()
            .find(|(body, _)| *body == SceneBody::Earth)
            .map(|(_, style)| resolve_satellite_sources(&opts.search, &style.satellites))
    } else {
        None
    };
    let camera_catalogs = other_earth_catalogs
        .as_deref()
        .unwrap_or(&maps.satellite_files);
    // Both observer and aim use the same immutable catalog snapshot for a frame.
    let catalog_rows = maps
        .assets
        .camera_catalog
        .as_ref()
        .map(|input| {
            super::observation::read_camera_catalog(input).map_err(|error| {
                invalid(format!(
                    "camera.norad_catalog: {}: {error}",
                    input.logical.display()
                ))
            })
        })
        .transpose()?;
    let norad_point = |id, source: &earth_geometry::SceneEphemeris, field, observer| {
        if let Some(rows) = catalog_rows.as_deref() {
            super::observation::authored_norad_position(
                rows,
                id,
                opts.scene.clock.date,
                source,
                profile,
                observer,
            )
            .map_err(|error| invalid(format!("camera.{field} {id}: {error}")))
        } else {
            super::observation::legacy_norad_position(
                camera_catalogs,
                id,
                opts.scene.clock.date,
                source,
                profile,
                observer,
            )
        }
    };
    let naif_point = |id, source: &earth_geometry::SceneEphemeris, field, observer| {
        path_position(
            PathBody::Naif(id),
            opts.scene.clock.date,
            opts.scene.clock.date,
            source,
            camera_catalogs,
            catalog_rows.as_deref(),
            profile,
            observer,
        )
        .map_err(|error| {
            if opts.scene.declared_assets.is_some() {
                invalid(format!("camera.{field} {id}: {error}"))
            } else {
                error
            }
        })
    };
    let aim_point = |target, source: &earth_geometry::SceneEphemeris, observer| match target {
        AimTarget::Naif(id) => naif_point(id, source, "aim_naif_id", observer),
        AimTarget::Norad(id) => norad_point(id, source, "aim_norad_id", observer),
        AimTarget::AlongPath => path_velocity(
            opts.scene.camera.origin,
            opts.path_relative_to,
            opts.scene.clock.date,
            source,
            camera_catalogs,
            catalog_rows.as_deref(),
            profile,
            observer,
        )
        .map(|v| v.map(|x| x * 1e6)),
    };
    if let Some(target) = opts.scene.camera.aim_target {
        if matches!(target, AimTarget::AlongPath) && opts.scene.camera.origin.is_none() {
            return Err(invalid("-target path requires an origin"));
        }
        geom = geom
            .with_scene_aim(
                aim_point(
                    target,
                    &source,
                    if opts.light_time {
                        match target {
                            AimTarget::Norad(_) => Some(initial_norad_origin),
                            AimTarget::Naif(_) => Some(initial_naif_origin),
                            AimTarget::AlongPath if direct_norad_light => {
                                Some(initial_norad_origin)
                            }
                            AimTarget::AlongPath if direct_naif_light => Some(initial_naif_origin),
                            _ => None,
                        }
                    } else {
                        None
                    },
                )?,
                opts.scene.camera.fov.unwrap_or(45_f64.to_radians()),
            )
            .ok_or_else(|| invalid("invalid non-body camera target"))?;
    }
    let external_camera = opts.origin_file.is_some() || opts.dynamic_origin.is_some();
    let physical_origin = match opts.scene.camera.origin {
        Some(Observer::Norad(id)) => {
            let point = norad_point(
                id,
                &source,
                "observer_norad_id",
                opts.light_time.then_some(initial_norad_origin),
            )?;
            geom = geom
                .from_position(point)
                .ok_or_else(|| invalid("invalid NORAD origin"))?;
            None
        }
        Some(Observer::Naif(id)) => {
            let origin = naif_point(
                id,
                &source,
                "observer_naif_id",
                opts.light_time.then_some(initial_naif_origin),
            )?;
            geom = geom
                .from_position(origin)
                .ok_or_else(|| invalid("invalid camera.observer_naif_id origin"))?;
            None
        }
        Some(Observer::OrbitalPlane { below }) => {
            if external_camera {
                return Err(invalid("an orbital-plane view cannot take a camera file"));
            }
            geom = geom
                .from_orbital_plane(
                    opts.scene.clock.date,
                    below,
                    opts.scene.camera.projection == Projection::Globe
                        && opts.scene.camera.fov.is_none()
                        && !opts.scene.camera.radius_explicit,
                    &source,
                )
                .ok_or_else(|| invalid("could not place camera relative to the orbital plane"))?;
            None
        }
        Some(Observer::Body(origin) | Observer::Opposite(origin)) => Some(origin),
        None => external_camera.then_some(SceneBody::Sun),
    };
    if let Some(origin) = physical_origin {
        let from = earth_geometry::body_scene_with_ephemeris(
            origin,
            opts.scene.clock.date,
            camera,
            profile,
            &source,
        )
        .ok_or_else(|| {
            ephemeris_geometry_error(opts, &source, "no observer geometry for that date")
        })?;
        geom = if external_camera {
            let (coords, radius, hour) = if let Some(ref location) = opts.dynamic_origin {
                let path = resolve(&opts.search, "origin", location);
                read_dynamic_origin(&path)?
            } else if let Some(p) = opts.origin_position {
                (p.coordinates, p.range, p.hour)
            } else {
                (
                    camera,
                    opts.scene.camera.range.unwrap_or(1000.),
                    opts.scene.camera.local_time,
                )
            };
            geom.from_body_location(from, coords, radius, hour)
        } else if matches!(opts.scene.camera.origin, Some(Observer::Opposite(_))) {
            geom.opposite_body(from)
        } else {
            geom.from_body(from)
        }
        .ok_or_else(|| invalid("invalid observer location for this target"))?;
    }
    if opts.scene.camera.origin.is_none() && !external_camera {
        if let Some(hour) = opts.scene.camera.local_time {
            geom = geom
                .with_local_time(opts.scene.camera.coordinates.latitude, hour)
                .ok_or_else(|| invalid("could not set local solar time"))?;
        }
    }
    if let Some(range) = opts
        .scene
        .camera
        .range
        .filter(|_| !external_camera && opts.scene.camera.aim_target.is_none())
    {
        geom = geom
            .with_range(
                range,
                (opts.scene.camera.origin.is_none() && opts.scene.camera.local_time.is_none())
                    .then_some(camera),
            )
            .ok_or_else(|| invalid("could not set camera range"))?;
    }
    if let Some((other, angle)) = opts.separation {
        let secondary = earth_geometry::body_scene_with_ephemeris(
            other,
            opts.scene.clock.date,
            camera,
            profile,
            &source,
        )
        .ok_or_else(|| {
            ephemeris_geometry_error(opts, &source, "no geometry for the separation body")
        })?;
        geom = geom
            .with_separation(secondary, angle)
            .ok_or_else(|| invalid("could not set the requested angular separation"))?;
    }
    let map_date = if opts.light_time {
        // Original setPositions first computes the NORAD observer using the
        // preceding origin (zero on a fresh request), then builds the retarded planet map from that initial point.
        // Its second observer calculation samples against the first point; the
        // map is NOT rebuilt again. XYZ targets are sampled again after this.
        let initial_observer = geom.observer_position();
        source.set_light_observer(initial_observer);
        if let Some(Observer::Norad(id)) = opts.scene.camera.origin {
            let final_point =
                norad_point(id, &source, "observer_norad_id", Some(initial_observer))?;
            geom = geom
                .from_position(final_point)
                .ok_or_else(|| invalid("invalid apparent NORAD origin"))?;
        } else if let Some(Observer::Naif(id)) = opts.scene.camera.origin {
            let final_point = naif_point(id, &source, "observer_naif_id", Some(initial_observer))?;
            geom = geom
                .from_position(final_point)
                .ok_or_else(|| invalid("invalid apparent camera.observer_naif_id origin"))?;
        }
        if let Some(target) = opts.scene.camera.aim_target {
            let point = aim_point(target, &source, Some(geom.observer_position()))?;
            geom = geom
                .with_scene_aim(point, opts.scene.camera.fov.unwrap_or(45_f64.to_radians()))
                .ok_or_else(|| {
                    ephemeris_geometry_error(
                        opts,
                        &source,
                        "could not calculate apparent camera target",
                    )
                })?;
        } else {
            geom = earth_geometry::body_scene_with_ephemeris(
                opts.scene.camera.body,
                opts.scene.clock.date,
                camera,
                profile,
                &source,
            )
            .and_then(|apparent| apparent.with_observer_from(geom))
            .ok_or_else(|| {
                ephemeris_geometry_error(
                    opts,
                    &source,
                    "could not calculate apparent target geometry",
                )
            })?;
        }
        opts.scene.clock.date
    } else {
        map_date
    };
    if opts.scene.camera.projection == Projection::Globe
        && opts.scene.clock.map_date.is_some()
        && map_date != opts.scene.clock.date
        && !opts.light_time
        && opts.scene.camera.aim_target.is_none()
    {
        let target = earth_geometry::body_scene_with_ephemeris(
            opts.scene.camera.body,
            opts.scene.clock.date,
            camera,
            profile,
            &source,
        )
        .ok_or_else(|| {
            ephemeris_geometry_error(opts, &source, "invalid stepped target geometry")
        })?;
        geom = geom.with_stepped_body_aim(target.target_position());
    }
    if let Some(center) = opts.center {
        geom = geom.with_center(center.x, center.y);
    }
    geom = geom
        .with_screen_roll(opts.scene.camera.roll)
        .ok_or_else(|| invalid("could not set camera roll"))?;

    geom = match opts.scene.camera.north {
        North::Body => Some(geom),
        North::Orbit => geom.with_ephemeris_orbit_north(map_date, &source),
        North::Galactic => geom.with_north(192.25_f64.to_radians(), 27.4_f64.to_radians()),
        North::Terrestrial => geom.with_north(0., std::f64::consts::FRAC_PI_2),
        North::Separation => {
            if let Some((other, angle)) = opts.separation {
                // Original setPositions uses the secondary body at the true frame
                // epoch, even when the target geometry is retarded.
                earth_geometry::geometric_scene(other, map_date, camera, profile, &source)
                    .and_then(|secondary| geom.with_separation_north(secondary, angle))
            } else {
                Some(geom)
            }
        }
        North::Path => geom.with_velocity_north(path_velocity(
            opts.scene.camera.origin,
            opts.path_relative_to,
            opts.scene.clock.date,
            &source,
            camera_catalogs,
            catalog_rows.as_deref(),
            profile,
            opts.light_time.then(|| geom.observer_position()),
        )?),
    }
    .ok_or_else(|| {
        ephemeris_geometry_error(opts, &source, "could not set the camera north reference")
    })?;

    if let Some(fov) = opts
        .scene
        .camera
        .fov
        .filter(|_| opts.scene.camera.projection == Projection::Globe)
    {
        geom = geom
            .with_field_of_view(fov)
            .ok_or_else(|| invalid("could not set the field of view"))?;
    }
    if opts.scene.camera.projection == Projection::Globe && opts.scene.camera.aim_target.is_none() {
        geom = geom.with_render_scale(maps.magnify);
    }
    let status_info = if opts.status.enabled && !opts.make_cloud_maps {
        let label_body = opts.status.body.unwrap_or(opts.scene.camera.body);
        let label = if opts.light_time
            && matches!(opts.scene.camera.origin, Some(Observer::Naif(_)))
            && opts.scene.camera.aim_target.is_none()
        {
            // DisplayBase independently computes the status planet from the
            // FINAL observer, unlike the apparent planet map from the first
            // pass in setPositions. Keep the actual rendered view/FOV separate.
            let time = opts.scene.clock.date;
            let solve = |instant| {
                earth_geometry::geometric_scene(label_body, instant, camera, profile, &source)
            };
            let actual = solve(time).ok_or_else(|| {
                ephemeris_geometry_error(
                    opts,
                    &source,
                    "invalid geometry for apparent NAIF camera label body",
                )
            })?;
            let observer = geom.observer_position();
            let d = std::array::from_fn(|i| actual.target_position()[i] - observer[i]);
            let distance = crate::math::dot3(d, d, profile).sqrt() * crate::astro::AU_KM;
            let at =
                SceneTime::from_julian_day(time.julian_day() - distance / (299792.458 * 86400.))
                    .map_err(io::Error::other)?;
            solve(at)
                .and_then(|g| g.with_label_observer_from(geom))
                .ok_or_else(|| {
                    ephemeris_geometry_error(
                        opts,
                        &source,
                        "invalid retarded geometry for apparent NAIF camera label body",
                    )
                })?
        } else if label_body == opts.scene.camera.body && opts.scene.clock.map_date.is_none() {
            geom
        } else {
            earth_geometry::body_scene_with_ephemeris(
                label_body,
                opts.scene.clock.date,
                camera,
                profile,
                &source,
            )
            .and_then(|g| g.with_label_observer_from(geom))
            .ok_or_else(|| {
                ephemeris_geometry_error(opts, &source, "invalid geometry for label body")
            })?
        };
        let name_for = |body: SceneBody| {
            if body == opts.scene.camera.body {
                maps.name.clone().unwrap_or_else(|| body.name().to_owned())
            } else {
                maps.body_maps
                    .iter()
                    .find_map(|(b, m)| (*b == body).then(|| m.name.clone()).flatten())
                    .unwrap_or_else(|| body.name().to_owned())
            }
        };
        let origin_name = match opts.scene.camera.origin {
            Some(Observer::Body(body) | Observer::Opposite(body)) => Some(name_for(body)),
            Some(Observer::Norad(_) | Observer::Naif(_) | Observer::OrbitalPlane { .. }) => None,
            None => Some(name_for(SceneBody::Sun)),
        };
        Some((label, name_for(label_body), origin_name))
    } else {
        None
    };
    if opts.scene.declared_assets.is_some() && (source.has_jpl() || !opts.spice_ids.is_empty()) {
        // Every implicit occulting body selected by the actual shadow pass
        // must be valid at its own retarded epoch, even on a flat map. The
        // globe preflight also covers companions which can be drawn later.
        let mut verified = Vec::new();
        crate::eclipses::preflight_shadow_dependencies(
            geom.body,
            map_date,
            profile,
            &source,
            &mut verified,
        )?;
        if opts.scene.camera.projection == Projection::Globe {
            // Companions may be culled later: validate their physical epochs
            // and every requested orbit sample before rasterization.
            for (body, _) in &maps.body_maps {
                let companion = earth_geometry::body_scene_with_ephemeris(
                    *body, map_date, camera, profile, &source,
                );
                source.check_ephemeris_error()?;
                if companion.is_some() {
                    if !verified.contains(body) {
                        verified.push(*body);
                    }
                } else if source.replaces_spice_body(*body) {
                    return Err(invalid(format!(
                        "selected SPICE geometry unavailable for {}",
                        body.name()
                    )));
                }
            }
            for (body, _) in &maps.body_maps {
                crate::eclipses::preflight_shadow_dependencies(
                    *body,
                    map_date,
                    profile,
                    &source,
                    &mut verified,
                )?;
            }
            for (body, style) in maps.body_maps.iter().chain(std::iter::once(&(
                opts.scene.camera.body,
                maps.target_orbit.clone(),
            ))) {
                if let Some(orbit) = orbit_track(style, &maps.default_orbit, 1) {
                    crate::globe::validate_ephemeris_orbit_samples(
                        *body,
                        orbit,
                        opts.scene.clock.date,
                        geom.observer_position(),
                        profile,
                        &source,
                    )?;
                }
            }
        }
        source.check_ephemeris_error()?;
    }
    if geometry_only {
        let spice_warnings = if !opts.authored_spice_annotations.is_empty() {
            spice_layers::Layer::load(opts, &source, geom)?.warnings
        } else {
            Vec::new()
        };
        let host =
            physical_annotation_anchor(opts, geom, map_date, profile, &source)?.unwrap_or(geom);
        return Ok(RenderOutcome::Geometry(Box::new(PreparedGeometry {
            host,
            source,
            date: map_date,
            profile,
            spice_warnings,
        })));
    }
    if opts.scene.declared_assets.is_some() && opts.scene.camera.projection != Projection::Globe {
        if let Some((_, style)) = maps
            .body_maps
            .iter()
            .find(|(body, style)| *body == SceneBody::Earth && !style.satellites.is_empty())
        {
            let at = Geographic {
                latitude: 0.,
                longitude: 0.,
            };
            let earth = earth_geometry::body_scene_with_ephemeris(
                SceneBody::Earth,
                map_date,
                at,
                profile,
                &source,
            )
            .ok_or_else(|| invalid("missing physical Earth satellite host"))?;
            let files = super::assets::resolve_satellite_sources(&opts.search, &style.satellites);
            let (marker_style, arc_style) = companion_ground_styles(opts, &maps, style)?;
            let sat = crate::satellite_layers::load_styled(
                &files,
                opts.scene.clock.date,
                earth,
                &palette,
                satellite_overlay_style(opts, arc_style, marker_style.color),
                profile,
                !opts.pipe,
                Some(opts.search[0].as_path()),
            )?;
            for ((record, _), (path, line)) in sat.markers.into_iter().zip(sat.marker_locations) {
                prepare_located_satellite_marker(record, opts, &path, line)?;
            }
        }
    }
    let bounds = opts
        .marker_bounds
        .as_ref()
        .map(|_| std::cell::RefCell::new(crate::annotation::MarkerReport::default()));
    let frame = render_picture(
        opts,
        maps,
        palette,
        geom,
        profile,
        map_date,
        &source,
        bounds.as_ref(),
        random_backdrop,
        inputs,
    );
    // A named marker can surface a provider failure with its row and path.
    // Do not replace that more precise report with a bare provider error.
    if let Err(error) = &frame {
        if crate::records::record_problem(error).is_some() {
            return frame.map(RenderOutcome::Frame);
        }
    }
    if opts.scene.declared_assets.is_some() && (source.has_jpl() || !opts.spice_ids.is_empty()) {
        source.check_ephemeris_error()?;
    }
    let frame = frame?;
    if let (Some(bounds), Some(path)) = (bounds, opts.marker_bounds.as_ref()) {
        let bounds = bounds.into_inner();
        let bytes = bounds.bytes()?;
        if bytes.is_empty() {
            match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.is_file() => std::fs::remove_file(path)?,
                Ok(_) => return Err(invalid("marker-bound output is not a regular file")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        } else {
            crate::output_file::write_atomically(path, |f| f.write_all(bytes))?;
        }
    }
    let frame = if let Some((label, name, origin)) = status_info {
        draw_status(frame, opts, geom, label, &name, origin.as_deref())?
    } else {
        frame
    };
    // The original loop feeds getObsLatLon() back into its next LBR frame.
    // Even a tiny change around zero can affect the rectangular map seam.
    if (opts.scene.camera.origin.is_none() || external_camera) && opts.repetitions != 1 {
        opts.scene.camera.coordinates.latitude = geom.observer.latitude;
        opts.scene.camera.coordinates.longitude = geom.observer.longitude;
    }
    if direct_norad_light && opts.scene.declared_assets.is_none() {
        opts.previous_norad_light_origin = geom.observer_position();
    }
    if direct_naif_light && opts.scene.declared_assets.is_none() {
        opts.previous_naif_light_origin = geom.observer_position();
    }
    Ok(RenderOutcome::Frame(frame))
}

/// How far below the end of twilight, as a sine of solar elevation, the day
/// map may stay unshaded. Day and night are chosen for tiles of up to 3.6
/// degrees, so this keeps every texel that can still show daylight.
const DARK_SIDE_MARGIN: f64 = 0.1;

#[allow(clippy::too_many_arguments)]
fn prepare_textures(
    inputs: &MapInputs<'_>,
    recipe: TextureRecipe<'_>,
    geom: earth_geometry::BodyGeometry,
    width_limit: u32,
    pixel_radius: f64,
    grs_longitude: Option<f64>,
    profile: Rounding,
    quality: MapQuality,
    // The twilight that will replace the dark side of the day map with the
    // night map, or `None` if the caller uses the day map by itself.
    twilight: Option<f64>,
) -> io::Result<crate::globe::CompanionTextures> {
    let flip = geom.body.flip();
    let sun = Geographic {
        longitude: geom.sun.longitude * flip,
        ..geom.sun
    };
    let observer = Geographic {
        longitude: geom.observer.longitude * flip,
        ..geom.observer
    };
    let mapped = recipe.day.is_some();
    let shade = recipe.cloud_settings.shade;
    let night_path = recipe.night.filter(|_| mapped && shade > 0. && shade < 1.);
    let layers: Vec<(&Path, SampleSpace)> = [
        (night_path, SampleSpace::Srgb),
        (recipe.bump, SampleSpace::Data),
        (recipe.specular, SampleSpace::Data),
        (
            recipe.cloud.filter(|_| !recipe.cloud_ssec),
            SampleSpace::Data,
        ),
    ]
    .into_iter()
    .filter_map(|(path, space)| Some((path.filter(|_| mapped)?, space)))
    .collect();
    let requests = |size| {
        layers.iter().map(move |&(path, space)| {
            let area = (quality == MapQuality::Linear).then_some(space);
            let fit = assets::LayerFit {
                size,
                area,
                rounding: profile,
            };
            (path, Some(fit))
        })
    };
    let mut decoded = std::collections::VecDeque::new();
    let mut day = if let Some(path) = recipe.day {
        // Decode every layer beside the day map when its header already gives
        // the size they must fit; otherwise read them once it is decoded.
        let expected = (!layers.is_empty())
            .then(|| assets::map_dimensions(path))
            .flatten();
        let mut batch = vec![(path, None)];
        batch.extend(expected.into_iter().flat_map(&requests));
        decoded.extend(inputs.read_all(&batch));
        let day = decoded
            .pop_front()
            .expect("the day map was requested")?
            .image;
        if expected != Some(day.dimensions()) {
            let batch: Vec<_> = requests(day.dimensions()).collect();
            decoded = inputs.read_all(&batch).into();
        }
        day
    } else {
        let width = ((4. * pixel_radius) as u32)
            .max(128)
            .min(width_limit)
            .max(2);
        let length = RgbImage::rgb_byte_count(width, width / 2)
            .filter(|len| *len <= MAX_TEXTURE_BYTES)
            .ok_or_else(|| invalid("solid fallback map exceeds size limit"))?;
        RgbImage::from_rgb_bytes(width, width / 2, recipe.color.repeat(length / 3))
            .ok_or_else(|| invalid("could not create fallback map"))?
    };
    let bounds = recipe
        .bounds
        .map(|b| {
            crate::raster::MapBounds::from_degrees(b, flip, recipe.bounds_color)
                .ok_or_else(|| invalid("invalid regional map bounds"))
        })
        .transpose()?;
    day = day.with_map_bounds(bounds);
    let size = day.dimensions();
    let shift = if mapped && geom.body == SceneBody::Jupiter {
        grs_longitude.map_or(0, |longitude| {
            -(((flip * (longitude / 360.0 + 0.5)) % 1.0) * f64::from(size.0)) as i32
        })
    } else {
        0
    };
    day.rotate_longitude(shift);
    let mut layer = |path: &Path, kind: &str| -> io::Result<Option<RgbImage>> {
        let map = match decoded.pop_front().expect("every layer was requested") {
            Ok(map) => map,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                eprintln!("Warning: Can't load map file {}", path.display());
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        if map.resized {
            eprintln!(
                "Warning: Resizing {kind} map\nFor better performance, all image maps should be the same size as the day map"
            );
        }
        let mut result = map.image;
        result.rotate_longitude(shift);
        Ok(Some(result.with_map_bounds(bounds)))
    };
    let authored_night = match night_path {
        Some(path) => layer(path, "night")?,
        None => None,
    };
    let mut night = if let Some(night) = authored_night {
        night
    } else {
        let scaled: [u8; 256] = std::array::from_fn(|n| (n as f64 * shade) as u8);
        let rgb = day
            .rgb_bytes()
            .iter()
            .map(|&n| scaled[usize::from(n)])
            .collect();
        RgbImage::from_rgb_bytes(size.0, size.1, rgb)
            .ok_or_else(|| invalid("invalid night map size"))?
            .with_map_bounds(bounds)
    };
    if let Some(path) = recipe.bump.filter(|_| mapped) {
        if let Some(bump) = layer(path, "bump")? {
            // A sharp terminator is placed by whole columns, so only a blended
            // one gives an exact bound for the texels that become night.
            let unlit = twilight
                .filter(|&degrees| degrees > 0. && flip == 1. && bounds.is_none())
                .map(|degrees| -degrees.to_radians().sin() - DARK_SIDE_MARGIN);
            day = terrain::bump_lit(
                &day,
                &night,
                &bump,
                sun,
                recipe.bump_settings,
                unlit,
                profile,
            )
            .ok_or_else(|| invalid("incompatible bump layer"))?;
        }
    }
    if let Some(path) = recipe.specular.filter(|_| mapped) {
        if let Some(specular) = layer(path, "specular")? {
            day = terrain::specular(&day, &specular, sun, observer, profile)
                .ok_or_else(|| invalid("incompatible specular layer"))?;
        }
    }
    if let Some(path) = recipe.cloud.filter(|_| mapped) {
        let cloud = if recipe.cloud_ssec {
            match inputs.read(path, None) {
                Ok(source) => Some(
                    clouds::normalize_ssec(&source.image)
                        .and_then(|m| resize_surface(&m, size, quality, SampleSpace::Data, profile))
                        .ok_or_else(|| {
                            invalid("invalid or incompatible 640x350 SSEC cloud image")
                        })?,
                ),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if recipe.require_ssec {
                        return Err(invalid(format!(
                            "maps.cloud_ssec cloud file is missing: {}",
                            path.display()
                        )));
                    }
                    eprintln!("Warning: Can't load map file {}", path.display());
                    None
                }
                Err(e) => return Err(e),
            }
        } else {
            layer(path, "cloud")?
        };
        if let Some(cloud) = cloud {
            (day, night) = clouds::overlay(&day, &night, &cloud, recipe.cloud_settings, profile)
                .ok_or_else(|| invalid("incompatible cloud layer"))?;
        }
    }
    Ok(crate::globe::CompanionTextures {
        day: day.with_map_quality(quality),
        night,
        mapped,
    })
}

fn physical_annotation_anchor(
    opts: &Options,
    geom: earth_geometry::BodyGeometry,
    map_date: SceneTime,
    profile: Rounding,
    source: &earth_geometry::SceneEphemeris,
) -> io::Result<Option<earth_geometry::BodyGeometry>> {
    if opts.scene.camera.aim_target.is_none() {
        return Ok(None);
    }
    earth_geometry::body_scene_with_ephemeris(
        geom.body,
        map_date,
        Geographic {
            latitude: 0.,
            longitude: 0.,
        },
        profile,
        source,
    )
    .map(Some)
    .ok_or_else(|| {
        ephemeris_geometry_error(opts, source, "cannot locate the physical annotation body")
    })
}

fn render_picture(
    opts: &Options,
    maps: Maps,
    palette: Palette,
    geom: earth_geometry::BodyGeometry,
    profile: Rounding,
    map_date: SceneTime,
    source: &earth_geometry::SceneEphemeris,
    marker_report: Option<&std::cell::RefCell<crate::annotation::MarkerReport>>,
    random_backdrop: Option<stars::LegacyRandom>,
    inputs: &MapInputs<'_>,
) -> io::Result<Frame> {
    let spice = spice_layers::Layer::load(opts, source, geom)?;
    let scene_radius = geom.effective_radius(
        opts.dimensions.0,
        opts.dimensions.1,
        opts.scene.camera.radius,
    );

    let flip = opts.scene.camera.body.flip();
    let sun = Geographic {
        longitude: geom.sun.longitude * flip,
        ..geom.sun
    };
    let observer = Geographic {
        longitude: geom.observer.longitude * flip,
        ..geom.observer
    };
    let mut pixel_radius = scene_radius * f64::from(opts.dimensions.1);
    if opts.scene.camera.projection == Projection::Globe
        && opts.scene.camera.body == SceneBody::Saturn
    {
        pixel_radius /= 2.32166;
    }
    let mut appearance = BodyAppearance::primary(&maps, opts.scene.declared_assets.is_some());
    let (target_visible, target_uses_map) = if opts.scene.camera.projection == Projection::Globe
        && opts.scene.camera.aim_target.is_none()
        && !opts.make_cloud_maps
    {
        let (w, h) = opts.dimensions;
        crate::globe::perspective_target_detail(
            (
                std::num::NonZeroU32::new(w).unwrap(),
                std::num::NonZeroU32::new(h).unwrap(),
            ),
            geom,
            opts.scene.camera.radius,
            profile,
        )
        .ok_or_else(|| invalid("could not locate the perspective target"))?
    } else {
        (true, true)
    };
    if !target_uses_map {
        // 1.6.2 does not load a surface texture (or export a flat map)
        // when the perspective target is an unresolved point or is culled.
        appearance.texture.day = None;
        appearance.texture.bounds = None;
    }
    let recipe = appearance.texture;
    let has_cloud = recipe.day.is_some() && recipe.cloud.is_some_and(Path::is_file);
    let crate::globe::CompanionTextures { day, night, mapped } = prepare_textures(
        inputs,
        recipe,
        geom,
        opts.dimensions.0,
        pixel_radius,
        opts.grs_longitude,
        profile,
        opts.map_quality,
        (!opts.make_cloud_maps).then_some(appearance.twilight),
    )?;
    if opts.make_cloud_maps {
        if !has_cloud {
            return Err(invalid(
                "-make_cloud_maps requires a configured cloud texture",
            ));
        }
        let directory = opts.tmpdir.clone().unwrap_or_else(std::env::temp_dir);
        let template = opts.output.as_deref().unwrap_or(Path::new("clouds.jpg"));
        let kind = output_format(template)?;
        let name = template
            .file_name()
            .ok_or_else(|| invalid("invalid cloud map output filename"))?;
        for (tag, image) in [("day_", &day), ("night_", &night)] {
            let mut file = std::ffi::OsString::from(tag);
            file.push(name);
            let path = directory.join(file);
            crate::output_file::write_atomically(&path, |f| {
                write_rgb_file(BufWriter::new(f), kind, image, opts.image_quality)
            })?;
        }
        return Ok(Frame::Rgb(day));
    }
    let day = crate::eclipses::earth_moon_shadow_with_ephemeris(
        day,
        &night,
        geom,
        map_date,
        appearance.twilight,
        profile,
        source,
    )
    .ok_or_else(|| invalid("incompatible eclipse map"))?;
    let day = crate::eclipses::natural_system_shadows_with_ephemeris(
        day,
        &night,
        geom,
        map_date,
        appearance.twilight,
        profile,
        source,
    )
    .ok_or_else(|| invalid("incompatible natural-satellite eclipse map"))?;
    let light = Sunlight {
        latitude: sun.latitude,
        longitude: geom.sun.longitude,
        twilight_degrees: appearance.twilight,
    };
    let physical_anchor = physical_annotation_anchor(opts, geom, map_date, profile, source)?;
    let mut satellites = crate::satellite_layers::load_styled(
        &maps.satellite_files,
        opts.scene.clock.date,
        physical_anchor.unwrap_or(geom),
        &palette,
        satellite_overlay_style(opts, maps.arc_style, maps.marker_style.color),
        profile,
        !opts.pipe,
        opts.scene
            .declared_assets
            .as_ref()
            .map(|_| opts.search[0].as_path()),
    )?;
    if opts.scene.clock.embedded_seed.is_none() {
        satellites.append_trail_reports();
    }
    let map = day_night(&day, &night, light, flip, profile)
        .ok_or_else(|| invalid("incompatible day and night maps or illumination"))?;
    let map = if opts.scene.camera.body == SceneBody::Saturn {
        crate::saturn::surface_shadow(map, &night, geom, appearance.twilight, profile)
            .ok_or_else(|| invalid("incompatible Saturn shadow map"))?
    } else {
        map
    };
    let map = map.with_map_quality(opts.map_quality);
    let map = if mapped {
        map.reduce_for_radius(pixel_radius)
            .ok_or_else(|| invalid("could not reduce illuminated texture"))?
    } else {
        map
    };
    if let Some(path) = opts
        .illuminated_map
        .as_ref()
        .filter(|_| opts.scene.camera.aim_target.is_none() && target_uses_map)
    {
        let export = output_format(path).and_then(|format| {
            crate::output_file::write_atomically(path, |file| {
                write_rgb_file(BufWriter::new(file), format, &map, opts.image_quality)
            })
        });
        if export.is_err() {
            // The auxiliary export is optional. Preserve the primary frame
            // and any last-good map when this separate publication fails.
            eprintln!("Warning: Can't create {}", path.display());
        }
    }
    let (w, h) = opts.dimensions;
    let (w, h) = (
        std::num::NonZeroU32::new(w).unwrap(),
        std::num::NonZeroU32::new(h).unwrap(),
    );
    let limit = MAX_PIXELS as usize * 3;
    let opaque = |frame: Option<RgbImage>| frame.map(Frame::Rgb);
    let extended = |style| {
        MapLens::new(
            style,
            (w.get(), h.get()),
            observer,
            geom.north_roll,
            opts.scene.camera.radius,
            opts.projection_parameter,
            profile,
        )
        .map(|lens| lens.with_pixel_center(geom.requested_pixel_center()))
    };

    let frame = match opts.scene.camera.projection {
        Projection::Rectangular => {
            opaque(render_body_rectangular(&map, w, h, geom, profile, limit))
        }
        Projection::Lambert => opaque(render_lambert(&map, w, h, geom, profile, limit)),
        Projection::Mercator => opaque(render_mercator(
            &map,
            (w, h),
            geom,
            opts.projection_parameter
                .map_or(80.0_f64.to_radians(), f64::abs),
            profile,
            limit,
        )),
        Projection::Orthographic => render_orthographic(
            &map,
            (w, h),
            geom,
            opts.scene.camera.radius,
            profile,
            MAX_PIXELS as usize * 4,
        )
        .map(Frame::Rgba),
        Projection::Extended(style) => extended(style)
            .and_then(|lens| lens.render(&map, MAX_PIXELS as usize * 4))
            .map(Frame::Rgba),
        Projection::Globe => {
            return render_perspective_scene(PerspectiveScene {
                inputs,
                opts,
                maps: &maps,
                palette: &palette,
                geom,
                profile,
                map_date,
                source,
                marker_report,
                spice,
                scene_radius,
                target_visible,
                physical_anchor,
                satellites,
                map: &map,
                appearance,
            });
        }
    }
    .ok_or_else(|| invalid("could not render frame"))?;
    let frame = if let Frame::Rgba(mut rgba) = frame {
        let backdrop = if let Some(mut before_projection) = random_backdrop {
            let (w, h) = rgba.dimensions();
            stars::background_from(&mut before_projection, w, h, opts.star_frequency)
                .ok_or_else(|| invalid("invalid background dimensions"))?
        } else if (opts.random_projection
            || opts.scene.camera.projection == Projection::Extended(MapStyle::Icosagnomonic))
            && opts.canvas.is_some()
            && opts.background.is_none()
        {
            let (w, h) = rgba.dimensions();
            stars::background_from(&mut opts.random.borrow_mut(), w, h, 0.)
                .ok_or_else(|| invalid("invalid background dimensions"))?
        } else {
            projected_background(opts, &palette, rgba.dimensions(), 0)?
        };
        rgba.fill_clear_background(&backdrop)
            .ok_or_else(|| invalid("background size differs from projection"))?;
        Frame::Rgba(rgba)
    } else {
        if !opts.random_projection
            && opts.scene.camera.projection != Projection::Extended(MapStyle::Icosagnomonic)
            && opts.scene.camera.projection != Projection::Globe
            && opts.background.is_none()
        {
            let count = (f64::from(opts.dimensions.0)
                * f64::from(opts.dimensions.1)
                * opts.star_frequency) as usize;
            opts.random.borrow_mut().skip_stars(count);
        }
        frame
    };
    if opts.scene.camera.projection != Projection::Extended(MapStyle::Tsc)
        && maps.assets.layers.markers.is_empty()
        && maps.assets.layers.optional_markers.is_empty()
        && maps.satellite_files.is_empty()
        && maps.assets.layers.arcs.is_empty()
        && maps.grid.is_none()
        && spice.points.is_empty()
        && spice.segments.is_empty()
    {
        return Ok(frame);
    }
    let locate: Box<dyn Fn(f64, f64) -> Option<(f64, f64)>> = match opts.scene.camera.projection {
        Projection::Rectangular => {
            let lens = map.map_bounds().map_or_else(
                || Rectangular::global(w, h, observer.longitude, profile),
                |b| b.projection((w, h), profile),
            );
            Box::new(move |lon, lat| Some(lens.spherical_to_pixel(lon * flip, lat)))
        }
        Projection::Lambert => {
            let lens = Lambert::new(
                w,
                h,
                observer.latitude,
                observer.longitude,
                geom.north_roll,
                profile,
            );
            Box::new(move |lon, lat| {
                let (x, y, visible) = lens.spherical_to_pixel(lon * flip, lat);
                visible.then_some((x, y))
            })
        }
        Projection::Mercator => {
            let lens = Mercator::new(
                w,
                h,
                observer,
                geom.north_roll,
                opts.projection_parameter
                    .map_or(80.0_f64.to_radians(), f64::abs),
                profile,
            )
            .ok_or_else(|| invalid("invalid Mercator lens"))?;
            Box::new(move |lon, lat| lens.spherical_to_pixel(lon * flip, lat))
        }
        Projection::Orthographic => {
            let lens = Orthographic::new(
                w,
                h,
                observer.latitude,
                observer.longitude,
                geom.north_roll,
                opts.scene.camera.radius,
                geom.projection_range(),
                profile,
            )
            .ok_or_else(|| invalid("invalid orthographic lens"))?
            .with_pixel_center(geom.requested_pixel_center());
            Box::new(move |lon, lat| lens.spherical_to_pixel(lon * flip, lat))
        }
        Projection::Extended(style) => {
            let lens = extended(style).ok_or_else(|| invalid("invalid projected map lens"))?;
            Box::new(move |lon, lat| lens.spherical_to_pixel(lon * flip, lat))
        }
        Projection::Globe => return Err(invalid("unsupported perspective annotations")),
    };
    let mut rgba = match frame {
        Frame::Rgb(rgb) => promote(rgb)?,
        Frame::Rgba(rgba) => rgba,
    };
    if let Some(grid) = maps.grid {
        grid.draw(&mut rgba, &locate, profile)
            .ok_or_else(|| invalid("invalid grid density"))?;
    }
    // A bounded rectangular map has two crop edges, not a shared seam.
    // The legacy projection does not replay annotations across those edges.
    let wraps = match opts.scene.camera.projection {
        Projection::Rectangular => map.map_bounds().is_none(),
        Projection::Lambert | Projection::Mercator | Projection::Extended(MapStyle::Peters) => true,
        _ => false,
    };
    let locate_world = |reference: earth_geometry::BodyGeometry, world: [f64; 3]| {
        let geo = reference.from_position(world)?.observer;
        locate(geo.longitude * (reference.body.flip() / flip), geo.latitude)
    };
    let mut projected_tracks = vec![Vec::new(); spice.points.len()];
    for segment in spice.segments {
        if let (Some((x, y)), Some((a, b))) = (
            locate_world(segment.reference, segment.to),
            locate_world(segment.reference, segment.from),
        ) {
            projected_tracks[segment.owner].push(([x, y], [a, b], segment.style));
        }
    }
    let mut markers_to_draw = Vec::new();
    let mut owners = Vec::new();
    for (owner, spot) in spice.points.into_iter().enumerate() {
        if let Some((x, y)) = spot
            .position
            .and_then(|position| locate_world(spot.reference, position))
        {
            markers_to_draw.push((
                ((x + 0.5).floor() as i32, (y + 0.5).floor() as i32),
                spot.mark,
            ));
            owners.push(owner);
        }
    }
    let spice_markers = markers_to_draw.len();
    // In the original projected-map path the marker limits use
    // ProjectionBase::Radius(), not magnification or perspective range.
    let marker_projection_radius = match opts.scene.camera.projection {
        Projection::Extended(MapStyle::Azimuthal | MapStyle::EqualArea) => {
            (2.0 * opts.scene.camera.radius).sqrt()
        }
        Projection::Extended(MapStyle::Hemisphere) => opts.scene.camera.radius / 2.,
        _ => opts.scene.camera.radius,
    } * f64::from(h.get());
    for (path, optional) in maps
        .assets
        .layers
        .markers
        .iter()
        .map(|path| (path, false))
        .chain(
            maps.assets
                .layers
                .optional_markers
                .iter()
                .map(|path| (path, true)),
        )
    {
        let Some(reader) = open_marker_overlay(opts, path, optional)? else {
            continue;
        };
        for mut row in read_scene_markers(opts, path, reader, &palette, &maps.marker_style)? {
            if let Err(error) = resolve_named_marker(
                &mut row,
                opts,
                NamedMarkerFrame {
                    host: Some(geom),
                    source,
                    date: map_date,
                    profile,
                },
                path,
                "marker",
            ) {
                if opts.scene.declared_assets.is_some() {
                    return Err(error);
                }
                eprintln!("Warning: {error}; skipping record.");
                continue;
            }
            scale_pixel_label_anchor(&mut row.value, opts.display_label_scale);
            let center = row
                .value
                .marker
                .controls
                .visible_at_body_radius(marker_projection_radius, h.get())
                .then(|| row.value.marker.pixel_center(w.get(), h.get(), &locate))
                .flatten();
            if center.is_none() && opts.scene.declared_assets.is_none() {
                continue;
            }
            let prepared = prepare_located_marker(row, opts, path, "marker")?;
            if let Some(center) = center {
                markers_to_draw.push((center, prepared));
            }
        }
    }
    let ordinary_markers = markers_to_draw.len() - spice_markers;
    let mut satellite_sections = Vec::new();
    let mut current_satellites = satellites
        .markers
        .into_iter()
        .zip(satellites.marker_locations);
    for (section, has_current_marker) in satellites.paint_sections {
        let mut with_visible_marker = false;
        if has_current_marker {
            if let Some(((record, _), (path, line))) = current_satellites.next() {
                let center = record.marker.pixel_center(w.get(), h.get(), &locate);
                if center.is_some() || opts.scene.declared_assets.is_some() {
                    let mark = prepare_located_satellite_marker(record, opts, &path, line)?;
                    if let Some(center) = center {
                        markers_to_draw.push((center, mark));
                        with_visible_marker = true;
                    }
                }
            }
        }
        satellite_sections.push((section, with_visible_marker));
    }
    let mut labels: Vec<_> = markers_to_draw
        .iter()
        .map(|(center, mark)| mark.placement(*center))
        .collect();
    crate::layout::arrange((w.get(), h.get()), &mut labels)
        .ok_or_else(|| invalid("label layout exceeds the overlap budget"))?;
    let mut marks = markers_to_draw.into_iter().zip(labels);
    let mut owners = owners.into_iter().peekable();
    for (index, trail) in projected_tracks.into_iter().enumerate() {
        if owners.peek() == Some(&index) {
            if let Some(((center, mark), label)) = marks.next() {
                if let Some(report) = marker_report {
                    mark.record_bounds(&mut report.borrow_mut(), center, w.get(), wraps, label);
                }
                mark.draw(&mut rgba, center, wraps, label, profile);
            }
            owners.next();
        }
        for (from, to, style) in trail {
            arcs::draw_pixel_segment(&mut rgba, from, to, style, profile);
        }
    }
    for path in maps.assets.layers.arcs {
        let Some(reader) = open_scene_overlay(opts, &path, "arc")? else {
            continue;
        };
        for arc in read_scene_ground_arcs(opts, &path, reader, maps.arc_style, &palette)? {
            arc.draw_projected(&mut rgba, &locate, wraps, profile);
        }
    }
    let paint_mark = |frame: &mut RgbaImage, ((center, mark), label): ((_, PreparedMarker), _)| {
        if let Some(report) = marker_report {
            mark.record_bounds(&mut report.borrow_mut(), center, w.get(), wraps, label);
        }
        mark.draw(frame, center, wraps, label, profile);
    };
    for mark in marks.by_ref().take(ordinary_markers) {
        paint_mark(&mut rgba, mark);
    }
    // At the same projected depth 1.6.2 draws each satellite's track,
    // then its marker, then any altitude circles.
    for ([start, trail, end], with_marker) in satellite_sections {
        for arc in &satellites.arcs[start..trail] {
            arc.draw_projected(&mut rgba, &locate, wraps, profile);
        }
        if with_marker {
            if let Some(mark) = marks.next() {
                paint_mark(&mut rgba, mark);
            }
        }
        for arc in &satellites.arcs[trail..end] {
            arc.draw_projected(&mut rgba, &locate, wraps, profile);
        }
    }
    if opts.scene.camera.projection == Projection::Extended(MapStyle::Tsc) {
        extended(MapStyle::Tsc)
            .ok_or_else(|| invalid("invalid cube lens"))?
            .draw_tabs(&mut rgba);
    }
    Ok(Frame::Rgba(rgba))
}

fn overlay_exists(path: &Path, layer: &str) -> bool {
    if path.is_file() {
        true
    } else {
        eprintln!("Warning: cannot find {layer} file {}", path.display());
        false
    }
}

fn open_marker_overlay(
    opts: &Options,
    path: &Path,
    compatibility_optional: bool,
) -> io::Result<Option<BufReader<File>>> {
    // Keep the existing diagnostic wording for compatibility entries.
    let layer = if compatibility_optional {
        "optional marker"
    } else {
        "marker"
    };
    open_scene_overlay(opts, path, layer)
}

fn open_scene_overlay(
    opts: &Options,
    path: &Path,
    layer: &str,
) -> io::Result<Option<BufReader<File>>> {
    if opts.scene.declared_assets.is_none() {
        return Ok(open_optional_overlay(path, layer));
    }
    let file = assets::open_authored_overlay(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("{layer} file {}: {error}", path.display()),
        )
    })?;
    if file.is_none() {
        eprintln!(
            "Warning: {layer} file {} is not present; layer skipped.",
            path.display()
        );
    }
    Ok(file.map(BufReader::new))
}

pub(super) fn companion_ground_styles(
    opts: &Options,
    maps: &Maps,
    style: &BodyMap,
) -> io::Result<(markers::MarkerStyle, ArcStyle)> {
    let mut local = markers::MarkerStyle {
        font_size: style
            .marker_size
            .unwrap_or(maps.inherited_marker_style.font_size),
        accent_font_size: maps.inherited_marker_style.accent_font_size,
        font: style
            .marker_font
            .clone()
            .or_else(|| maps.inherited_marker_style.font.clone()),
        color: style
            .marker_color
            .unwrap_or(maps.inherited_marker_style.color),
    };
    apply_marker_label_defaults(opts, &mut local);
    if opts.scene.declared_assets.is_some() {
        override_body_marker_size(
            opts,
            &mut local,
            style.marker_size.or(maps.default_orbit.marker_size),
        )?;
    }
    let arc_style = ArcStyle {
        color: style.arc_color.unwrap_or(maps.inherited_arc.0.color),
        thickness: style
            .orbit_thickness
            .unwrap_or(maps.inherited_arc.0.thickness),
        spacing: opts.arc_spacing,
    };
    Ok((local, arc_style))
}

// Body-scoped authored named directions require separately qualified companion
// host and retarded preflight. The target shorthand keeps its existing shared
// named resolver; do not silently prepare an unresolved companion record.
pub(super) fn refuse_unqualified_companion_named(
    row: &crate::records::Located<markers::Record>,
    path: &Path,
    layer: &str,
) -> io::Result<()> {
    if matches!(row.value.marker.position, markers::Position::Body { .. }) {
        return Err(crate::records::locate_record_error(
            crate::records::record_error("invalid_annotation", row.line, "position",
                "named-body marker positions on companion ground layers require qualified companion host geometry"),
            path, layer));
    }
    Ok(())
}

fn check_companion_named_lighttime(
    row: &crate::records::Located<markers::Record>,
    opts: &Options,
    path: &Path,
    layer: &str,
) -> io::Result<()> {
    // Separate from the target-only extended camera qualification.
    if opts.light_time
        && matches!(row.value.marker.position, markers::Position::Body { .. })
        && (opts.scene.camera.aim_target.is_some()
            || !matches!(opts.scene.camera.origin, None | Some(Observer::Body(_)))
            // An authored track with no explicit observer_body has the same
            // Sun anchor as observer_body = "sun". Numeric/opposite observers
            // are still excluded by the preceding condition.
            || (opts.origin_file.is_some() && opts.authored_track.is_none())
            || opts.dynamic_origin.is_some()
            || opts.scene.clock.map_date.is_some()
            || opts.scene.camera.projection != Projection::Globe)
    {
        return Err(crate::records::locate_record_error(
            crate::records::record_error("invalid_annotation", row.line, "position",
                "companion named positions with camera.light_time require an ordinary fixed or named-body globe camera (including qualified named-body latest/interpolated tracks), without indirect aim, numeric/opposite observer or stepped map epoch"),
            path, layer));
    }
    Ok(())
}

pub(super) fn read_companion_ground_layers(
    opts: &Options,
    maps: &Maps,
    palette: &Palette,
    body: SceneBody,
    style: &BodyMap,
    frame: Option<NamedMarkerFrame<'_>>,
) -> io::Result<(Vec<PreparedMarker>, Vec<arcs::Arc>)> {
    let (local, arc_style) = companion_ground_styles(opts, maps, style)?;
    let mut marks = Vec::new();
    let mut tracks = Vec::new();
    let owner = format!("system.bodies.{}.layers", body.name().to_ascii_lowercase());
    for path in &style.marker_files {
        if opts.scene.declared_assets.is_none() && !path.is_file() {
            continue;
        }
        let field = format!("{owner}.markers");
        let Some(reader) = open_scene_overlay(opts, path, &field)? else {
            continue;
        };
        let rows = if opts.scene.declared_assets.is_some() {
            markers::read_authored_markers_located(reader, palette, &local)
                .map_err(|error| crate::records::locate_record_error(error, path, &field))?
        } else {
            read_scene_markers(opts, path, reader, palette, &local)?
        };
        for mut row in rows {
            if opts.scene.declared_assets.is_some() {
                check_companion_named_lighttime(&row, opts, path, &field)?;
                if let Some(ref frame) = frame {
                    resolve_named_marker(
                        &mut row,
                        opts,
                        NamedMarkerFrame {
                            host: frame.host,
                            source: frame.source,
                            date: frame.date,
                            profile: frame.profile,
                        },
                        path,
                        &field,
                    )?;
                } else {
                    refuse_unqualified_companion_named(&row, path, &field)?;
                }
                if let Some(message) = marker_language_warning(&row.value) {
                    eprintln!(
                        "Warning: {}:{}: [unsupported_marker_language] {message}",
                        path.display(),
                        row.line
                    );
                }
            } else if let Some(ref frame) = frame {
                if let Err(error) = resolve_named_marker(
                    &mut row,
                    opts,
                    NamedMarkerFrame {
                        host: frame.host,
                        source: frame.source,
                        date: frame.date,
                        profile: frame.profile,
                    },
                    path,
                    "marker",
                ) {
                    eprintln!("Warning: {error}; skipping record.");
                    continue;
                }
            }
            scale_pixel_label_anchor(&mut row.value, opts.display_label_scale);
            marks.push(prepare_located_marker(row, opts, path, &field)?);
        }
    }
    for path in &style.arc_files {
        if opts.scene.declared_assets.is_none() && !path.is_file() {
            continue;
        }
        let field = format!("{owner}.arcs");
        let Some(reader) = open_scene_overlay(opts, path, &field)? else {
            continue;
        };
        if opts.scene.declared_assets.is_some() {
            tracks.extend(
                arcs::read_authored_ground_arcs(reader, arc_style, palette)
                    .map_err(|error| crate::records::locate_record_error(error, path, &field))?,
            );
        } else {
            tracks.extend(read_scene_ground_arcs(
                opts, path, reader, arc_style, palette,
            )?);
        }
    }
    Ok((marks, tracks))
}

pub(super) fn global_marker_style(opts: &Options, palette: &Palette) -> markers::MarkerStyle {
    markers::MarkerStyle {
        color: palette.parse(&opts.status.color).unwrap_or([255, 0, 0]),
        // A selected authored status font is already resolved, including
        // installed stock fallback. Inherited text must go through the
        // shared marker-label fallback rather than pretending that absolute
        // renderer-owned path was an explicit untrusted row font.
        font: if authored_marker_label_defaults(opts).is_some() {
            None
        } else {
            Some(opts.status.font.clone())
        },
        font_size: opts.status.size,
        accent_font_size: opts.status.accent_size,
    }
}

pub(super) fn refuse_sky_named(
    row: &crate::records::Located<markers::Record>,
    path: &Path,
    layer: &str,
) -> io::Result<()> {
    if matches!(row.value.marker.position, markers::Position::Body { .. }) {
        return Err(crate::records::locate_record_error(
            crate::records::record_error(
                "invalid_annotation",
                row.line,
                "position",
                "named marker positions require a host body",
            ),
            path,
            layer,
        ));
    }
    Ok(())
}

fn read_scene_markers(
    opts: &Options,
    path: &Path,
    reader: BufReader<File>,
    palette: &Palette,
    style: &markers::MarkerStyle,
) -> io::Result<Vec<crate::records::Located<markers::Record>>> {
    let rows = if opts.scene.declared_assets.is_some() {
        markers::read_authored_markers_located(reader, palette, style)
            .map_err(|error| crate::records::locate_record_error(error, path, "marker"))?
    } else {
        markers::read_legacy_markers_located(reader, palette, style)?
    };
    for row in &rows {
        if let Some(message) = marker_language_warning(&row.value) {
            eprintln!(
                "Warning: {}:{}: [unsupported_marker_language] {message}",
                path.display(),
                row.line
            );
        }
    }
    Ok(rows)
}

/// The actual host and ephemeris selected for a marker's frame.
pub(super) struct NamedMarkerFrame<'a> {
    pub(super) host: Option<earth_geometry::BodyGeometry>,
    pub(super) source: &'a earth_geometry::SceneEphemeris,
    pub(super) date: SceneTime,
    pub(super) profile: Rounding,
}

fn named_lighttime_problem(opts: &Options) -> Option<&'static str> {
    if opts.scene.declared_assets.is_none() || !opts.light_time {
        return None;
    }
    // The independently pinned extended cases cover the original retarded
    // body geometry for numeric/indirect aim, opposite and track observers
    // and all projections. Along-path aim lacks a visible named-position
    // witness; stepped map epochs are also a distinct, unqualified geometry.
    if matches!(opts.scene.camera.aim_target, Some(AimTarget::AlongPath))
        || (matches!(
            opts.scene.camera.origin,
            Some(Observer::OrbitalPlane { .. })
        ) && opts.scene.camera.projection == Projection::Globe)
        || opts.scene.clock.map_date.is_some()
    {
        Some("named-body marker positions with camera.light_time are not supported for along-path aim, globe orbital-plane origins or stepped map epochs")
    } else {
        None
    }
}

/// Resolve an original named-body marker to the HOST planetographic surface
/// direction. This is intentionally not an annotation at the other body's
/// world position. Use the same geometry and ephemeris as the frame.
pub(super) fn resolve_named_marker(
    row: &mut crate::records::Located<markers::Record>,
    opts: &Options,
    frame: NamedMarkerFrame<'_>,
    path: &Path,
    layer: &str,
) -> io::Result<()> {
    let NamedMarkerFrame {
        host,
        source,
        date,
        profile,
    } = frame;
    let markers::Position::Body {
        body,
        coordinates,
        preceding,
    } = row.value.marker.position
    else {
        return Ok(());
    };
    let problem = |message: String| {
        crate::records::locate_record_error(
            crate::records::record_error("invalid_annotation", row.line, "position", message),
            path,
            layer,
        )
    };
    let host = host.ok_or_else(|| problem("named marker positions require a host body".into()))?;
    let authored = opts.scene.declared_assets.is_some();
    if let Some(message) = named_lighttime_problem(opts) {
        return Err(problem(message.into()));
    }
    let coordinates = if body == host.body {
        // The original leaves the explicitly supplied coordinates alone for
        // a same-body name. With no coordinates it has no defined placement.
        let [Some(latitude), Some(longitude)] = coordinates else {
            return Err(problem(format!(
                "position={} requires two coordinates on the same host body",
                body.name()
            )));
        };
        Geographic {
            latitude,
            longitude,
        }
    } else {
        if authored && coordinates.iter().any(Option::is_some) {
            return Err(problem(format!("position={} selects another body; omit explicit coordinates to avoid ambiguous legacy ordering", body.name())));
        }
        let other = earth_geometry::body_scene_with_ephemeris(
            body,
            date,
            Geographic {
                latitude: 0.0,
                longitude: 0.0,
            },
            profile,
            source,
        )
        .ok_or_else(|| {
            let cause = source
                .check_ephemeris_error()
                .err()
                .map(|error| format!(": {error}"))
                .unwrap_or_default();
            problem(format!(
                "no ephemeris geometry for named marker body {} at scene time {}{cause}",
                body.name(),
                date.to_iso_utc()
                    .unwrap_or_else(|_| format!("Unix second {}", date.unix_seconds()))
            ))
        })?;
        let point = other.target_position();
        if point == host.target_position() || !point.iter().all(|v| v.is_finite()) {
            return Err(problem(format!(
                "named marker body {} has no distinct finite direction from the host",
                body.name()
            )));
        }
        let mut at = host.world_to_geographic(point);
        // Original addMarkers converts from radians to degrees then back.
        let degree = std::f64::consts::PI / 180.0;
        at.latitude = (at.latitude / degree) * degree;
        at.longitude = (at.longitude / degree) * degree;
        // Development compatibility retains the original numeric token
        // overwrite after the position setting; authored rows refuse ambiguity.
        if !authored {
            if preceding == 0 {
                if let Some(latitude) = coordinates[0] {
                    at.latitude = latitude;
                }
            }
            if preceding <= 1 {
                if let Some(longitude) = coordinates[1] {
                    at.longitude = longitude;
                }
            }
        }
        at
    };
    row.value.marker.position = markers::Position::Surface {
        latitude: coordinates.latitude,
        longitude: coordinates.longitude,
    };
    Ok(())
}

/// Lazily prepare the actual camera, physical host, and chosen ephemeris.
/// Ordinary rows incur no extra ephemeris setup. Named rows share identical
/// observer/epoch state across validation, dependency inventory and drawing.
#[derive(Default)]
pub(super) struct NamedMarkerPreflight {
    context: Option<Box<PreparedGeometry>>,
}
impl NamedMarkerPreflight {
    pub(super) fn resolve_host(
        &mut self,
        row: &mut crate::records::Located<markers::Record>,
        opts: &Options,
        path: &Path,
        layer: &str,
        companion: Option<SceneBody>,
    ) -> io::Result<()> {
        if !matches!(row.value.marker.position, markers::Position::Body { .. }) {
            return Ok(());
        }
        if companion.is_some() && opts.scene.camera.projection != Projection::Globe {
            return refuse_unqualified_companion_named(row, path, layer);
        }
        if companion.is_some() {
            check_companion_named_lighttime(row, opts, path, layer)?;
        }
        let locate = |message: String| {
            crate::records::locate_record_error(
                crate::records::record_error("invalid_annotation", row.line, "position", message),
                path,
                layer,
            )
        };
        if let Some(message) = named_lighttime_problem(opts) {
            return Err(locate(message.into()));
        }
        if self.context.is_none() {
            self.context =
                Some(prepare_authored_geometry(opts).map_err(|error| locate(error.to_string()))?);
        }
        let ctx = self
            .context
            .as_ref()
            .expect("initialized named marker context");
        resolve_named_marker(
            row,
            opts,
            NamedMarkerFrame {
                host: if let Some(body) = companion {
                    earth_geometry::body_scene_with_ephemeris(
                        body,
                        ctx.date,
                        Geographic {
                            latitude: 0.,
                            longitude: 0.,
                        },
                        ctx.profile,
                        &ctx.source,
                    )
                } else {
                    Some(ctx.host)
                },
                source: &ctx.source,
                date: ctx.date,
                profile: ctx.profile,
            },
            path,
            layer,
        )
    }
}

pub(super) fn marker_language_warning(record: &markers::Record) -> Option<String> {
    record.marker.controls.language.as_ref().map(|locale| format!("Marker lang={locale} is not applied; timestamp labels use the renderer's existing locale behavior."))
}

fn read_scene_ground_arcs(
    opts: &Options,
    path: &Path,
    reader: BufReader<File>,
    style: ArcStyle,
    palette: &Palette,
) -> io::Result<Vec<arcs::Arc>> {
    if opts.scene.declared_assets.is_some() {
        arcs::read_authored_ground_arcs(reader, style, palette)
            .map_err(|error| crate::records::locate_record_error(error, path, "arc"))
    } else {
        arcs::read_arcs_with_colors(reader, style, palette)
    }
}

fn open_optional_overlay(path: &Path, layer: &str) -> Option<BufReader<File>> {
    if !overlay_exists(path, layer) {
        return None;
    }
    match File::open(path) {
        Ok(file) => Some(BufReader::new(file)),
        Err(error) => {
            eprintln!(
                "Warning: cannot read {layer} file {}: {error}",
                path.display()
            );
            None
        }
    }
}

pub(super) fn read_marker_image(path: &Path) -> io::Result<RgbaImage> {
    const BUDGET: usize = 16 * 1024 * 1024;
    let mut input = open_image(path)?;
    let is_png = input.fill_buf()?.starts_with(b"\x89PNG");
    if is_png {
        return read_rgba8(input, BUDGET);
    }
    let rgb = decode_surface(input, path, None, (BUDGET / 4) * 3)?;
    promote(rgb)
}

// Compact HUD rows use edge-relative pixel coordinates. Their row and
// column gaps must scale with the glyphs, unlike map anchors or icon art.
fn scale_pixel_label_anchor(record: &mut markers::Record, scale: DisplayLabelScale) {
    if record.label.is_some()
        && record.symbol.is_none()
        && record.marker.image.as_os_str().is_empty()
    {
        if let markers::Position::Pixel {
            x,
            y,
            relative: true,
        } = &mut record.marker.position
        {
            *x = scale.pixel_coordinate(*x);
            *y = scale.pixel_coordinate(*y);
        }
    }
}

#[cfg(test)]
#[test]
fn fitted_hud_scales_row_and_column_gaps_without_moving_other_markers() {
    let data = b"-53 -255 {Quakes} image=none position=pixel
-68 -140 {Date} image=none position=pixel
-53 -255 {Fixed} image=none position=absolute
-53 -255 {Icon} image=iss.png position=pixel
-53 -255 {Ring} position=pixel
12 -34 {Surface} image=none
";
    let style = markers::MarkerStyle::default();
    let palette = crate::colors::Palette::default();
    let mut rows = markers::read_markers_with_style(&data[..], &palette, &style).unwrap();
    assert_eq!(rows.len(), 6);
    let original = rows
        .iter()
        .map(|row| row.marker.position)
        .collect::<Vec<_>>();
    for row in &mut rows {
        scale_pixel_label_anchor(row, DisplayLabelScale::default());
    }
    assert_eq!(
        rows.iter()
            .map(|row| row.marker.position)
            .collect::<Vec<_>>(),
        original
    );
    for row in &mut rows {
        scale_pixel_label_anchor(row, DisplayLabelScale::parse("2000").unwrap());
    }
    let anchor = |i: usize| rows[i].marker.pixel_center(6480, 3240, |_, _| None);
    assert_eq!(anchor(0), Some((5970, 3134)));
    assert_eq!(anchor(1), Some((6200, 3104)));
    for (row, old) in rows.iter().zip(original).skip(2) {
        assert_eq!(row.marker.position, old);
    }
}

fn authored_marker_label_defaults(opts: &Options) -> Option<&StatusOptions> {
    (opts.scene.declared_assets.is_some() && opts.status.enabled).then_some(&opts.status)
}

pub(super) fn satellite_overlay_style(
    opts: &Options,
    arc: ArcStyle,
    marker_color: [u8; 3],
) -> crate::satellite_layers::OverlayStyle {
    crate::satellite_layers::OverlayStyle {
        arc,
        caption_size: if opts.scene.declared_assets.is_some() && !opts.status.enabled {
            crate::satellite_layers::DEFAULT_CAPTION_SIZE
        } else {
            opts.status.size
        },
        marker_color,
    }
}

pub(super) fn apply_marker_label_defaults(opts: &Options, style: &mut markers::MarkerStyle) {
    if let Some(label) = authored_marker_label_defaults(opts) {
        style.font_size = label.size;
        style.accent_font_size = label.accent_size;
    }
}

fn override_body_marker_size(
    opts: &Options,
    style: &mut markers::MarkerStyle,
    size: Option<u32>,
) -> io::Result<()> {
    if let Some(size) = size {
        style.font_size = size;
        if let Some(label) = authored_marker_label_defaults(opts) {
            let accent = i64::from(size) + i64::from(label.accent_size.unwrap_or(label.size))
                - i64::from(label.size);
            if !(1..=256).contains(&accent) {
                return Err(invalid("body annotation marker_font_size plus label.accent_size_offset must be 1 through 256"));
            }
            style.accent_font_size = Some(accent as u32);
        }
    }
    Ok(())
}

pub(super) fn apply_target_marker_label_defaults(
    opts: &Options,
    maps: &mut Maps,
) -> io::Result<()> {
    apply_marker_label_defaults(opts, &mut maps.marker_style);
    if opts.scene.declared_assets.is_some() {
        override_body_marker_size(
            opts,
            &mut maps.marker_style,
            maps.target_orbit
                .marker_size
                .or(maps.default_orbit.marker_size),
        )?;
    }
    Ok(())
}

pub(super) fn explicit_body_labels_need_font(maps: &Maps) -> bool {
    let defaults = &maps.default_orbit;
    std::iter::once(&maps.target_orbit)
        .chain(maps.body_maps.iter().map(|(_, style)| style))
        .any(|style| {
            let minimum = style.label_min.or(defaults.label_min);
            let maximum = style.label_max.or(defaults.label_max);
            let color = style.text_color.or(defaults.text_color);
            (minimum.is_some() || maximum.is_some() || color.is_some())
                && maximum.unwrap_or(3.) > 0.
                && minimum.unwrap_or(0.01) <= maximum.unwrap_or(3.)
        })
}

/// Explicit annotation fonts are prepared even when the owner or its rows are
/// outside the frame. Reuse the exact project-local path before every render.
pub(super) fn validate_authored_annotation_styles(opts: &Options, maps: &Maps) -> io::Result<()> {
    if opts.scene.declared_assets.is_none() {
        return Ok(());
    }
    let mut fonts = std::collections::BTreeSet::new();
    for (owner, style) in std::iter::once(("system.defaults".to_owned(), &maps.default_orbit))
        .chain(std::iter::once((
            format!(
                "system.bodies.{}",
                opts.scene.camera.body.name().to_ascii_lowercase()
            ),
            &maps.target_orbit,
        )))
        .chain(maps.body_maps.iter().map(|(body, style)| {
            (
                format!("system.bodies.{}", body.name().to_ascii_lowercase()),
                style,
            )
        }))
    {
        if let Some(font) = &style.marker_font {
            let path = opts.search[0].join(font);
            if fonts.insert(path.clone()) {
                validate_body_annotation_font(
                    opts,
                    &path,
                    &format!("{owner}.annotation.marker_font"),
                )?;
            }
        }
        let mut marker = markers::MarkerStyle::default();
        override_body_marker_size(opts, &mut marker, style.marker_size)
            .map_err(|error| invalid(format!("{owner}.annotation.marker_font_size: {error}")))?;
    }
    if explicit_body_labels_need_font(maps) {
        let path = assets::render_asset(opts, "fonts", &opts.status.font);
        validate_body_annotation_font(opts, &path, "body label font")?;
    }
    Ok(())
}

fn validate_body_annotation_font(opts: &Options, path: &Path, field: &str) -> io::Result<()> {
    assets::checked_body_asset(&opts.search[0], path, false)
        .map_err(|error| invalid(format!("{field}: {error}")))?;
    #[cfg(feature = "freetype-text")]
    {
        crate::text::TextRun::load(path, 12, "A")
            .map_err(|error| invalid(format!("{field}: {error}")))?;
        Ok(())
    }
    #[cfg(not(feature = "freetype-text"))]
    Err(invalid(format!("{field} requires freetype-text")))
}

#[test]
fn body_annotation_font_size_overrides_global_default_and_preserves_accent_offset() -> io::Result<()>
{
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    let scene = br#"
schema_version=1
[camera]
body="earth"
[clock]
utc="2026-12-04T03:02:00Z"
[maps]
solid_rgb=[0,0,48]
[output]
width=128
height=96
[label]
font="tests/fixtures/unused.ttf"
offset="+3+3"
color_rgb=[1,2,3]
size=24
accent_size_offset=4
[system.defaults.annotation]
marker_font_size=15
marker_color_rgb=[17,31,43]
arc_thickness=3
[system.bodies.earth.annotation]
marker_font_size=20
[system.bodies.moon.annotation]
marker_font_size=18
arc_color_rgb=[2,4,8]
"#;
    let path = root.join("body-style-test.toml");
    let opts = document::SceneDocument::read_in_project(&scene[..], &path, &root)?
        .request()?
        .options;
    let palette = Palette::default();
    let mut maps = Maps::parse(
        AssetSource::Declared(opts.scene.declared_assets.as_ref().unwrap()),
        &opts.search,
        &palette,
        opts.scene.camera.body,
        12,
    )?;
    apply_target_marker_label_defaults(&opts, &mut maps)?;
    assert_eq!(maps.marker_style.font_size, 20);
    assert_eq!(maps.marker_style.accent_font_size, Some(24));
    assert_eq!(maps.marker_style.color, [17, 31, 43]);
    assert_eq!(maps.arc_style.thickness, 3);
    let moon = maps
        .body_maps
        .iter()
        .find(|(body, _)| *body == SceneBody::Moon)
        .unwrap();
    let (marker, arc) = companion_ground_styles(&opts, &maps, &moon.1)?;
    assert_eq!((marker.font_size, marker.accent_font_size), (18, Some(22)));
    assert_eq!(marker.color, [17, 31, 43]);
    assert_eq!((arc.color, arc.thickness), ([2, 4, 8], 3));
    Ok(())
}

#[test]
fn authored_marker_rows_inherit_label_typography_only_when_not_overridden() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    let scene = br#"
schema_version = 1
[camera]
body = "earth"
[clock]
utc = "2026-12-04T03:02:00Z"
seed = 91
[maps]
solid_rgb = [0, 0, 48]
[output]
width = 128
height = 96
[label]
font = "fonts/scene.ttf"
size = 24
accent_size_offset = 4
offset = "+10-10"
color_rgb = [255, 255, 255]
"#;
    let path = root.join("typography-test.toml");
    let document = document::SceneDocument::read_in_project(&scene[..], &path, &root)?;
    let mut opts = document.request()?.options;
    let mut style = markers::MarkerStyle::default();
    apply_marker_label_defaults(&opts, &mut style);
    let rows = markers::read_authored_markers(
        &b"0 0 {Default} image=none\n0 1 {Override} image=none fontsize=18 font=README.md\n0 2 {Accent} image=none fontrole=accent\n0 3 {Before} fontrole=accent fontsize=16\n0 4 {After} fontsize=17 fontrole=accent\n"[..],
        &Palette::default(),
        &style,
    )?;
    let inherited = rows[0].label.as_ref().unwrap();
    let explicit = rows[1].label.as_ref().unwrap();
    assert_eq!(inherited.font_size, 24);
    assert_eq!(explicit.font_size, 18);
    assert_eq!(rows[2].label.as_ref().unwrap().font_size, 28);
    assert_eq!(rows[3].label.as_ref().unwrap().font_size, 16);
    assert_eq!(rows[4].label.as_ref().unwrap().font_size, 17);
    for (offset, want) in [
        (None, Some(24)),
        (Some(-4), Some(20)),
        (Some(-24), None),
        (Some(233), None),
    ] {
        let original = std::str::from_utf8(scene).unwrap();
        let setting = offset.map_or(String::new(), |n| format!("accent_size_offset = {n}\n"));
        let wire = original.replace("accent_size_offset = 4\n", &setting);
        let result = document::SceneDocument::read_in_project(wire.as_bytes(), &path, &root);
        match want {
            Some(size) => assert_eq!(result?.request()?.options.status.accent_size, Some(size)),
            None => {
                assert!(result.is_err_and(|e| e.to_string().contains("label.accent_size_offset")))
            }
        }
    }
    assert_eq!(explicit.font.as_deref(), Some(Path::new("README.md")));
    assert_eq!(style.color, markers::MarkerStyle::default().color);
    let sat_style = satellite_overlay_style(&opts, ArcStyle::default(), style.color);
    assert_eq!(sat_style.caption_size, 24);
    assert_eq!(
        DisplayLabelScale::parse("2000")?.font(sat_style.caption_size),
        48
    );

    #[cfg(feature = "freetype-text")]
    {
        assert_eq!(
            marker_label_font(&opts, inherited.font.as_deref())?,
            root.join("fonts/scene.ttf")
        );
        assert_eq!(
            marker_label_font(&opts, explicit.font.as_deref())?,
            root.join("README.md")
        );
    }
    opts.status.enabled = false;
    let mut unstyled = markers::MarkerStyle::default();
    apply_marker_label_defaults(&opts, &mut unstyled);
    assert_eq!(unstyled.font_size, 12);
    assert_eq!(
        satellite_overlay_style(&opts, ArcStyle::default(), style.color).caption_size,
        12
    );
    opts.status.enabled = true;
    opts.scene.declared_assets = None;
    apply_marker_label_defaults(&opts, &mut unstyled);
    assert_eq!(unstyled.font_size, 12);
    assert_eq!(
        satellite_overlay_style(&opts, ArcStyle::default(), style.color).caption_size,
        24
    );
    Ok(())
}

#[cfg(feature = "freetype-text")]
pub(super) fn marker_label_font(opts: &Options, row_font: Option<&Path>) -> io::Result<PathBuf> {
    if row_font.is_none() {
        if let Some(label) = authored_marker_label_defaults(opts) {
            // The scene document already resolved this path, including stock fallback.
            return Ok(label.font.clone());
        }
    }
    let path = row_font.unwrap_or_else(|| {
        if opts.scene.declared_assets.is_none() {
            &opts.status.font
        } else {
            Path::new("FreeMonoBold.ttf")
        }
    });
    if opts.scene.declared_assets.is_some() {
        assets::authored_marker_font(&opts.search, path)
    } else {
        Ok(resolve(&opts.search, "fonts", path))
    }
}

/// Optional icon data is different from malformed authored row settings.
/// Resolution/containment failures stay fatal; a selected file that cannot
/// decode has the same zero-sized icon behavior as the released renderer.
pub(super) fn read_authored_overlay_icon(
    roots: &[PathBuf],
    name: &Path,
    optional: bool,
) -> io::Result<(Option<RgbaImage>, Option<String>)> {
    let path = match assets::bundled_marker_asset(roots, "images", name) {
        Ok(path) => path,
        Err(error) if optional && error.kind() == io::ErrorKind::NotFound => {
            return Ok((
                None,
                Some(format!("marker image {}: {error}", name.display())),
            ))
        }
        Err(error) => return Err(error),
    };
    match read_marker_image(&path) {
        Ok(image) => Ok((Some(image), None)),
        Err(error) => Ok((
            None,
            Some(format!(
                "cannot load marker image {}: {error}",
                name.display()
            )),
        )),
    }
}

pub(super) fn prepare_located_satellite_marker(
    record: markers::Record,
    opts: &Options,
    path: &Path,
    line: usize,
) -> io::Result<PreparedMarker> {
    prepare_marker_impl(
        record,
        opts,
        true,
        Some((path, line, "earth.satellite_file")),
        &mut |message| eprintln!("Warning: {message}"),
    )
}

pub(super) fn prepare_marker(
    record: markers::Record,
    opts: &Options,
    satellite_offsets: bool,
) -> io::Result<PreparedMarker> {
    prepare_marker_impl(record, opts, satellite_offsets, None, &mut |message| {
        eprintln!("Warning: {message}")
    })
}

/// Resolve and decode authored row assets through the same path for validation
/// and rendering, including rows hidden by camera visibility or body size.
pub(super) fn prepare_located_marker(
    row: crate::records::Located<markers::Record>,
    opts: &Options,
    path: &Path,
    layer: &str,
) -> io::Result<PreparedMarker> {
    prepare_located_marker_with_warning(row, opts, path, layer, &mut |message| {
        eprintln!("Warning: {message}")
    })
}

pub(super) fn prepare_located_marker_with_warning(
    row: crate::records::Located<markers::Record>,
    opts: &Options,
    path: &Path,
    layer: &str,
    warn: &mut dyn FnMut(String),
) -> io::Result<PreparedMarker> {
    prepare_marker_impl(row.value, opts, false, Some((path, row.line, layer)), warn)
}

/// SPICE records retain the legacy satellite-style text offset while
/// sharing the authored marker asset decoding and physical diagnostics.
pub(super) fn prepare_located_spice_marker(
    row: crate::records::Located<markers::Record>,
    opts: &Options,
    path: &Path,
) -> io::Result<PreparedMarker> {
    prepare_marker_impl(
        row.value,
        opts,
        true,
        Some((path, row.line, "layers.spice_annotations")),
        &mut |message| eprintln!("Warning: {message}"),
    )
}

fn prepare_marker_impl(
    record: markers::Record,
    opts: &Options,
    satellite_offsets: bool,
    located: Option<(&Path, usize, &str)>,
    warn: &mut dyn FnMut(String),
) -> io::Result<PreparedMarker> {
    let root = &opts.search;
    let authored = opts.scene.declared_assets.is_some();
    let locate = |field: &str, error: io::Error| {
        if let Some((path, line, layer)) = located.filter(|_| authored) {
            crate::records::locate_record_error(
                crate::records::record_error("invalid_annotation", line, field, error.to_string()),
                path,
                layer,
            )
        } else {
            error
        }
    };
    let marker = record.marker;
    let icon = if marker.image.as_os_str().is_empty() {
        None
    } else {
        let strict_spice = located.is_some_and(|(_, _, layer)| layer == "layers.spice_annotations");
        let optional = located.is_some_and(|(path, _, _)| {
            opts.scene
                .declared_assets
                .as_ref()
                .is_some_and(|assets| assets.layers.optional_markers.iter().any(|p| p == path))
        });
        if authored && !strict_spice {
            let (icon, warning) = read_authored_overlay_icon(root, &marker.image, optional)
                .map_err(|error| locate("image", error))?;
            if let Some(message) = warning {
                warn(locate("image", io::Error::other(message)).to_string());
            }
            icon
        } else {
            let path = if authored {
                assets::bundled_marker_asset(root, "images", &marker.image)
                    .map_err(|error| locate("image", error))?
            } else {
                resolve(root, "images", &marker.image)
            };
            match read_marker_image(&path) {
                Ok(image) => Some(image),
                Err(error) if authored => return Err(locate("image", error)),
                Err(error) => {
                    warn(format!(
                        "cannot load marker image {}: {error}",
                        marker.image.display()
                    ));
                    None
                }
            }
        }
    };
    #[cfg(feature = "freetype-text")]
    let label = record
        .label
        .map(|label| {
            let text = if let Some(zone) = label.timezone.filter(|_| label.text.contains('%')) {
                crate::marker_time::format_named(
                    &label.text,
                    &zone,
                    opts.scene.clock.date.unix_seconds(),
                )
                .map_err(|error| locate("timezone", error))?
            } else {
                label.text
            };
            let path = marker_label_font(opts, label.font.as_deref())
                .map_err(|error| locate("font", error))?;
            let run = crate::text::TextRun::load(
                &path,
                opts.display_label_scale.font(label.font_size),
                &text,
            )
            .map_err(|error| {
                if authored && located.is_some() {
                    locate(
                        "font",
                        io::Error::new(
                            error.kind(),
                            format!("marker font {}: {error}", path.display()),
                        ),
                    )
                } else {
                    error
                }
            })?;
            Ok::<_, io::Error>(crate::annotation::PlacedLabel {
                run,
                align: label.align,
                color: label.color,
                opacity: label.opacity,
                outlined: label.outlined,
            })
        })
        .transpose()?;
    #[cfg(not(feature = "freetype-text"))]
    if record.label.is_some() {
        return Err(locate(
            "title",
            invalid("label rendering requires the freetype-text build feature"),
        ));
    }
    Ok(PreparedMarker {
        marker,
        icon,
        symbol: record.symbol,
        satellite_offsets,
        #[cfg(feature = "freetype-text")]
        label,
    })
}

#[cfg(feature = "freetype-text")]
fn draw_status(
    frame: Frame,
    opts: &Options,
    geometry: earth_geometry::BodyGeometry,
    label: earth_geometry::BodyGeometry,
    name: &str,
    origin: Option<&str>,
) -> io::Result<Frame> {
    use crate::{status_label, text::TextRun};
    let config = &opts.status;
    let scale = opts.display_label_scale;
    let palette = assets::load_scene_palette(&opts.search, opts.scene.declared_assets.as_deref())?;
    let color = palette.parse(&config.color).unwrap_or_else(|| {
        eprintln!("Warning: Unknown status-label color; using red");
        [255, 0, 0]
    });
    let instant = status_label::date_string(opts.scene.clock.date, &config.format, config.utc)?;
    let lines = if let Some(aim) = opts.scene.camera.aim_target {
        let fov = opts.scene.camera.fov.unwrap_or(45_f64.to_radians());
        let [x, y, z] = std::array::from_fn(|i| {
            geometry.target_position()[i] - geometry.observer_position()[i]
        });
        status_label::xyz_lines(
            instant,
            config.title.as_deref(),
            fov,
            (!matches!(aim, AimTarget::AlongPath))
                .then(|| z.legacy_fma(z, x.legacy_fma(x, y * y)).sqrt() * 149597870.66),
        )
    } else {
        status_label::lines(
            label,
            geometry,
            opts.dimensions,
            geometry.effective_radius(
                opts.dimensions.0,
                opts.dimensions.1,
                opts.scene.camera.radius,
            ),
            opts.scene.camera.projection == Projection::Globe,
            name,
            origin,
            matches!(
                opts.scene.camera.origin,
                Some(Observer::Body(_) | Observer::Opposite(_))
            ) && opts.dynamic_origin.is_none()
                && opts.origin_file.is_none(),
            matches!(opts.scene.camera.origin, Some(Observer::Opposite(_))),
            match opts.scene.camera.origin {
                Some(Observer::OrbitalPlane { below }) => Some(below),
                _ => None,
            },
            config.title.as_deref(),
            instant,
            config.altitude,
        )
    };
    let path = resolve(&opts.search, "fonts", &config.font);
    let runs = lines
        .iter()
        .map(|line| TextRun::load(&path, scale.font(config.size), line))
        .collect::<io::Result<Vec<_>>>()?;
    let mut frame = match frame {
        Frame::Rgb(rgb) => promote(rgb)?,
        Frame::Rgba(rgba) => rgba,
    };
    let height = runs.first().map_or(0, TextRun::font_height);
    let mut y = scale.offset(config.at.y) + height / 2;
    if config.at.bottom {
        y += i64::from(opts.dimensions.1) - height * lines.len() as i64;
    }
    for (run, line) in runs.iter().zip(lines) {
        if !line.is_empty() {
            let mut x = scale.offset(config.at.x);
            if config.at.right {
                x += i64::from(opts.dimensions.0) - scale.offset(2) - run.bounds().0;
            }
            let center = (
                i32::try_from(x).map_err(io::Error::other)?,
                i32::try_from(y).map_err(io::Error::other)?,
            );
            run.draw(&mut frame, center, color, 1.0, true, Rounding::Shipping);
            y += height;
        }
    }
    Ok(Frame::Rgba(frame))
}

#[cfg(not(feature = "freetype-text"))]
fn draw_status(
    _frame: Frame,
    _opts: &Options,
    _geometry: earth_geometry::BodyGeometry,
    _label: earth_geometry::BodyGeometry,
    _name: &str,
    _origin: Option<&str>,
) -> io::Result<Frame> {
    Err(invalid(
        "status label rendering requires the freetype-text build feature",
    ))
}
