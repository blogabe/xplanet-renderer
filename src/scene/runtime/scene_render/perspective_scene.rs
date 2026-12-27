//! Assemble the legacy perspective frame and its overlays.

use super::{
    ArcStyle, BufReader, Frame, Geographic, Grid, Maps, MAX_PIXELS, Options, Palette, Path,
    RgbImage, Rounding, SceneBody, SceneTime, BodyAppearance, arcs, earth_geometry, invalid, io,
    markers, open_marker_overlay, open_optional_overlay, open_scene_overlay, orbit_track, BodyMap,
    read_scene_markers, read_scene_ground_arcs, prepare_located_marker,
    prepare_located_satellite_marker, prepare_textures, projected_background, resolve,
    resolve_companion, resolve_named_marker, scale_pixel_label_anchor, spice_layers, MapInputs,
    NamedMarkerFrame,
};
use crate::{annotation::MarkerReport, satellite_layers::SatelliteOverlays};
use std::{cell::RefCell, num::NonZeroU32};

pub(super) struct PerspectiveScene<'a, 'cache> {
    pub(super) inputs: &'a MapInputs<'cache>,
    pub(super) opts: &'a Options,
    pub(super) maps: &'a Maps,
    pub(super) palette: &'a Palette,
    pub(super) geom: earth_geometry::BodyGeometry,
    pub(super) profile: Rounding,
    pub(super) map_date: SceneTime,
    pub(super) source: &'a earth_geometry::SceneEphemeris,
    pub(super) marker_report: Option<&'a RefCell<MarkerReport>>,
    pub(super) spice: spice_layers::Layer,
    pub(super) scene_radius: f64,
    pub(super) target_visible: bool,
    pub(super) physical_anchor: Option<earth_geometry::BodyGeometry>,
    pub(super) satellites: SatelliteOverlays,
    pub(super) map: &'a RgbImage,
    pub(super) appearance: BodyAppearance<'a>,
}

fn prepare_atmosphere(
    appearance: &super::super::AtmosphereInputs,
    body: SceneBody,
    assets: &super::super::SceneAssets,
    authored: bool,
) -> io::Result<Option<crate::globe::Atmosphere>> {
    if appearance.scale == 0.0 || matches!(body, SceneBody::Jupiter | SceneBody::Saturn) {
        return Ok(None);
    }
    let path = appearance
        .tables
        .as_ref()
        .ok_or_else(|| invalid("rayleigh_scale requires a scattering recipe"))?;
    let tables = if authored {
        assets
            .atmospheres
            .get(path)
            .ok_or_else(|| invalid("active Rayleigh recipe was not prepared"))?
            .tables
            .as_ref()
            .clone()
    } else {
        crate::rayleigh::Tables::load(path)?
    };
    Ok(Some(crate::globe::Atmosphere {
        tables,
        scale: appearance.scale,
        limb_scale: appearance.limb_scale,
        emission_weight: appearance.emission_weight,
    }))
}

pub(super) fn render_perspective_scene(scene: PerspectiveScene<'_, '_>) -> io::Result<Frame> {
    let PerspectiveScene {
        inputs,
        opts,
        maps,
        palette,
        geom,
        profile,
        map_date,
        source,
        marker_report,
        spice,
        scene_radius,
        target_visible,
        physical_anchor,
        mut satellites,
        map,
        appearance,
    } = scene;
    let recipe = appearance.texture;
    let shade = recipe.cloud_settings.shade;
    let (w, h) = (
        NonZeroU32::new(opts.dimensions.0).unwrap(),
        NonZeroU32::new(opts.dimensions.1).unwrap(),
    );
    let limit = MAX_PIXELS as usize * 3;

    let catalog = match &opts.star_map {
        Some(name) => super::assets::render_asset(opts, "stars", name),
        None => super::assets::render_asset(opts, "stars", Path::new("BSC")),
    };
    let stars = match xplanet_receipt_fs::open_regular_data(&catalog) {
        Ok(file) => crate::stars::read_catalog(BufReader::new(file))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound && opts.star_map.is_none() => Vec::new(),
        Err(e) => {
            return Err(io::Error::new(
                e.kind(),
                format!("star catalogue {}: {e}", catalog.display()),
            ))
        }
    };
    let mut icons = Vec::new();
    let mut tracks = Vec::new();
    let mut sky_arcs = opts.authored_sky_arcs.to_vec();
    let mut companion_arcs = Vec::new();
    let mut body_labels = Vec::new();
    let at = Geographic {
        latitude: 0.,
        longitude: 0.,
    };
    let font = super::assets::render_asset(opts, "fonts", &opts.status.font);
    if font.is_file() {
        let mut append_label = |body: SceneBody,
                                geometry: earth_geometry::BodyGeometry,
                                style: Option<&BodyMap>| {
            let local = style.map_or(maps.label_target, |m| {
                (m.label_min, m.label_max, m.text_color)
            });
            let min = local.0.unwrap_or(maps.label_default.0);
            let max = local.1.unwrap_or(maps.label_default.1);
            if min > max || max == 0. {
                return;
            }
            let name = style.map_or(maps.name.as_deref(), |m| m.name.as_deref());
            body_labels.push(crate::globe::BodyLabel {
                geometry,
                text: name.unwrap_or_else(|| body.name()).to_owned(),
                color: local.2.unwrap_or(maps.label_default.2),
                font: &font,
                size: opts.display_label_scale.font(opts.status.size),
                magnify: style.map_or(maps.magnify, |m| m.magnify.unwrap_or(maps.default_magnify)),
                limits: [min, max],
            });
        };
        if opts.scene.camera.aim_target.is_some() {
            if let Some(physical) =
                earth_geometry::body_scene_with_ephemeris(geom.body, map_date, at, profile, source)
            {
                append_label(geom.body, physical, None);
            }
        } else if target_visible {
            append_label(geom.body, geom, None);
        }
        // The catalogue includes the same bodies the legacy depth pass draws.
        for (body, style) in &maps.body_maps {
            if let Some(g) =
                earth_geometry::body_scene_with_ephemeris(*body, map_date, at, profile, source)
            {
                append_label(*body, g, Some(style));
            }
        }
    }
    let has_overlays = !body_labels.is_empty()
        || !spice.points.is_empty()
        || !spice.segments.is_empty()
        || opts.transparent
        || maps.grid.is_some()
        || !maps.assets.layers.arcs.is_empty()
        || !maps.assets.layers.markers.is_empty()
        || !maps.assets.layers.optional_markers.is_empty()
        || !maps.satellite_files.is_empty()
        || !opts.global_markers.is_empty()
        || !opts.global_arcs.is_empty()
        || !sky_arcs.is_empty();
    if has_overlays {
        let definitions = maps
            .assets
            .layers
            .markers
            .iter()
            .map(|p| (p.clone(), Some(maps.min_marker_radius), false))
            .chain(
                maps.assets
                    .layers
                    .optional_markers
                    .iter()
                    .map(|p| (p.clone(), Some(maps.min_marker_radius), true)),
            )
            .chain(
                opts.global_markers
                    .iter()
                    .map(|p| (resolve(&opts.search, "markers", p), None, false)),
            );
        for (path, minimum_body_radius, optional) in definitions {
            let hidden = physical_anchor.is_none()
                && minimum_body_radius.is_some_and(|min| min >= scene_radius * f64::from(h.get()));
            if hidden && opts.scene.declared_assets.is_none() {
                continue;
            }
            let sky = minimum_body_radius.is_none() && opts.scene.declared_assets.is_some();
            let role = if sky { "layers.sky_markers" } else { "marker" };
            let reader = if sky {
                super::assets::checked_body_asset(&opts.search[0], &path, true)?;
                super::open_scene_overlay(opts, &path, role)?
            } else {
                open_marker_overlay(opts, &path, optional)?
            };
            let Some(reader) = reader else { continue };
            let global_style = super::global_marker_style(opts, palette);
            let style = if minimum_body_radius.is_none() {
                &global_style
            } else {
                &maps.marker_style
            };
            let rows = if sky {
                markers::read_authored_markers_located(reader, palette, style)
                    .map_err(|error| crate::records::locate_record_error(error, &path, role))?
            } else {
                read_scene_markers(opts, &path, reader, palette, style)?
            };
            for mut row in rows {
                if sky {
                    super::refuse_sky_named(&row, &path, role)?;
                    if let Some(message) = super::marker_language_warning(&row.value) {
                        eprintln!(
                            "Warning: {}:{}: [unsupported_marker_language] {message}",
                            path.display(),
                            row.line
                        );
                    }
                }
                let host = minimum_body_radius.map(|_| physical_anchor.unwrap_or(geom));
                if let Err(error) = resolve_named_marker(
                    &mut row,
                    opts,
                    NamedMarkerFrame {
                        host,
                        source,
                        date: map_date,
                        profile,
                    },
                    &path,
                    role,
                ) {
                    if opts.scene.declared_assets.is_some() {
                        return Err(error);
                    }
                    eprintln!("Warning: {error}; skipping record.");
                    continue;
                }
                scale_pixel_label_anchor(&mut row.value, opts.display_label_scale);
                let mark = prepare_located_marker(row, opts, &path, role)?;
                if hidden {
                    continue;
                }
                icons.push(crate::globe::GlobeMarker {
                    mark,
                    minimum_body_radius,
                    companion: minimum_body_radius
                        .and(physical_anchor)
                        .map(|g| (g, maps.magnify)),
                    satellite_radius: None,
                    world_position: None,
                });
            }
        }
        let draw_arcs =
            physical_anchor.is_some() || scene_radius * f64::from(h.get()) > maps.min_marker_radius;
        if draw_arcs || opts.scene.declared_assets.is_some() {
            for path in &maps.assets.layers.arcs {
                let Some(reader) = open_scene_overlay(opts, path, "arc")? else {
                    continue;
                };
                let records = read_scene_ground_arcs(opts, path, reader, maps.arc_style, palette)?;
                if draw_arcs {
                    tracks.extend(records);
                }
            }
        }
        for ((record, rad), (path, line)) in satellites
            .markers
            .drain(..)
            .zip(satellites.marker_locations.drain(..))
        {
            icons.push(crate::globe::GlobeMarker {
                mark: prepare_located_satellite_marker(record, opts, &path, line)?,
                minimum_body_radius: Some(maps.min_marker_radius),
                companion: physical_anchor.map(|g| (g, maps.magnify)),
                satellite_radius: Some(rad),
                world_position: None,
            });
        }
        tracks.append(&mut satellites.arcs);
        if let Some(geometry) = physical_anchor {
            companion_arcs.extend(tracks.drain(..).map(|arc| crate::globe::CompanionArc {
                arc,
                geometry,
                magnify: 1.,
                minimum_radius: maps.min_marker_radius,
            }));
        }
        for path in &opts.global_arcs {
            let file = resolve(&opts.search, "arcs", path);
            let Some(reader) = open_optional_overlay(&file, "arc") else {
                continue;
            };
            sky_arcs.extend(arcs::read_sky_arcs(
                reader,
                ArcStyle {
                    color: [128; 3],
                    thickness: opts.arc_thickness,
                    spacing: opts.arc_spacing,
                },
                palette,
            )?);
        }
    }
    for (body, style) in &maps.body_maps {
        if style.marker_files.is_empty()
            && style.arc_files.is_empty()
            && style.satellites.is_empty()
        {
            continue;
        }
        let geometry =
            earth_geometry::body_scene_with_ephemeris(*body, map_date, at, profile, source);
        if geometry.is_none() && opts.scene.declared_assets.is_none() {
            continue;
        }
        let (ground_marks, ground_arcs) = super::read_companion_ground_layers(
            opts,
            maps,
            palette,
            *body,
            style,
            Some(NamedMarkerFrame {
                host: geometry,
                source,
                date: map_date,
                profile,
            }),
        )?;
        let Some(g) = geometry else {
            if opts.scene.declared_assets.is_some()
                && *body == SceneBody::Earth
                && !style.satellites.is_empty()
            {
                return Err(super::invalid("missing physical Earth satellite host"));
            }
            continue;
        };

        let magnify = style.magnify.unwrap_or(maps.default_magnify);
        let minimum = style.min_mark_radius.unwrap_or(maps.inherited_arc.1);
        let (local, arc_style) = super::companion_ground_styles(opts, maps, style)?;
        for mark in ground_marks {
            icons.push(crate::globe::GlobeMarker {
                mark,
                minimum_body_radius: Some(minimum),
                companion: Some((g, magnify)),
                world_position: None,
                satellite_radius: None,
            });
        }
        companion_arcs.extend(
            ground_arcs
                .into_iter()
                .map(|arc| crate::globe::CompanionArc {
                    arc,
                    geometry: g,
                    magnify,
                    minimum_radius: minimum,
                }),
        );
        if *body == SceneBody::Earth && !style.satellites.is_empty() {
            let files = style
                .satellites
                .iter()
                .map(|path| {
                    let selector = resolve(&opts.search, "satellites", path);
                    let catalog = resolve_companion(&opts.search, "satellites", path);
                    crate::satellite_layers::Source { selector, catalog }
                })
                .collect::<Vec<_>>();
            let mut sat = crate::satellite_layers::load_styled(
                &files,
                opts.scene.clock.date,
                g,
                palette,
                super::satellite_overlay_style(opts, arc_style, local.color),
                profile,
                !opts.pipe,
                opts.scene
                    .declared_assets
                    .as_ref()
                    .map(|_| opts.search[0].as_path()),
            )?;
            if opts.scene.clock.embedded_seed.is_none() {
                sat.append_trail_reports();
            }
            for ((record, rad), (path, line)) in sat.markers.into_iter().zip(sat.marker_locations) {
                icons.push(crate::globe::GlobeMarker {
                    mark: prepare_located_satellite_marker(record, opts, &path, line)?,
                    minimum_body_radius: Some(minimum),
                    companion: Some((g, magnify)),
                    world_position: None,
                    satellite_radius: Some(rad),
                });
            }
            companion_arcs.extend(sat.arcs.into_iter().map(|arc| crate::globe::CompanionArc {
                arc,
                geometry: g,
                magnify,
                minimum_radius: minimum,
            }));
        }
    }
    let spice_filter = if spice.points.iter().any(|spot| spot.position.is_some()) {
        Some(
            crate::globe::SpiceMarkerFilter::new(
                (w, h),
                geom,
                opts.scene.camera.radius,
                map_date,
                profile,
                source,
            )
            .ok_or_else(|| invalid("could not prepare SPICE marker projection"))?,
        )
    } else {
        None
    };
    for spot in spice.points {
        let Some(position) = spot.position else {
            continue;
        };
        if spice_filter
            .as_ref()
            .is_some_and(|filter| !filter.visible(position))
        {
            continue;
        }
        icons.push(crate::globe::GlobeMarker {
            mark: spot.mark,
            minimum_body_radius: None,
            companion: None,
            satellite_radius: None,
            world_position: Some(position),
        });
    }
    let world_segments: Vec<_> = spice
        .segments
        .into_iter()
        .map(|segment| crate::globe::WorldSegment {
            from: segment.from,
            to: segment.to,
            style: segment.style,
        })
        .collect();
    let overlays = (has_overlays || !icons.is_empty() || !companion_arcs.is_empty()).then_some(
        crate::globe::GlobeOverlays {
            markers: &icons,
            arcs: &tracks,
            companion_arcs: &companion_arcs,
            sky_arcs: &sky_arcs,
            world_segments: &world_segments,
            body_labels: &body_labels,
            marker_report,
            minimum_arc_radius: maps.min_marker_radius,
            grid: maps.grid.filter(|_| physical_anchor.is_none()),
        },
    );
    let authored = opts.scene.declared_assets.is_some();
    let mut atmosphere =
        prepare_atmosphere(&appearance.atmosphere, geom.body, &maps.assets, authored)?;
    let texture_error = std::cell::RefCell::new(None);
    let companion_paths: Vec<_> =
        maps.body_maps
            .iter()
            .map(|(body, style)| {
                if opts.scene.declared_assets.is_some() {
                    return super::assets::selected_body_day(&opts.search[0], *body, style)
                        .map_err(|error| {
                            invalid(format!(
                                "system.bodies.{}.maps.day: {error}",
                                body.name().to_ascii_lowercase()
                            ))
                        });
                }
                if let Some(path) = &style.day {
                    return Ok(Some(path.clone()));
                }
                if style.no_default_map {
                    return Ok(None);
                }
                let path = super::assets::render_asset(
                    opts,
                    "images",
                    Path::new(&format!("{}.jpg", body.name().to_ascii_lowercase())),
                );
                Ok(path.is_file().then_some(path))
            })
            .collect::<io::Result<Vec<_>>>()?;
    let companion_appearance: Vec<_> = maps
        .body_maps
        .iter()
        .zip(&companion_paths)
        .map(|((_, style), day)| BodyAppearance::companion(style, day.as_deref(), maps.point_color))
        .collect();
    let readers: Vec<_> = companion_appearance
        .iter()
        .map(|body| {
            let texture_error = &texture_error;
            let recipe = body.texture;
            let twilight = body.twilight;
            move |g, radius| {
                prepare_textures(
                    inputs,
                    recipe,
                    g,
                    opts.dimensions.0,
                    radius,
                    opts.grs_longitude,
                    profile,
                    opts.map_quality,
                    Some(twilight),
                )
                .map_err(|e| *texture_error.borrow_mut() = Some(e))
                .ok()
            }
        })
        .collect();
    let atmosphere_readers: Vec<_> = maps
        .body_maps
        .iter()
        .zip(&companion_appearance)
        .map(|((body, _), appearance)| {
            let texture_error = &texture_error;
            move || {
                prepare_atmosphere(&appearance.atmosphere, *body, &maps.assets, authored)
                    .map_err(|e| *texture_error.borrow_mut() = Some(e))
                    .ok()
                    .flatten()
            }
        })
        .collect();
    let mut companions: Vec<_> = maps
        .body_maps
        .iter()
        .zip(&companion_appearance)
        .zip(&readers)
        .zip(&atmosphere_readers)
        .map(
            |((((body, style), appearance), load), load_air)| crate::globe::CompanionStyle {
                body: *body,
                color: appearance.point_color,
                load_textures: load,
                load_atmosphere: (appearance.atmosphere.scale > 0.0
                    && !matches!(body, SceneBody::Jupiter | SceneBody::Saturn))
                .then_some(load_air as &dyn Fn() -> Option<crate::globe::Atmosphere>),
                grid: style
                    .grid_enabled
                    .unwrap_or(maps.inherited_grid.0)
                    .then(|| Grid {
                        major: style.grid_major.unwrap_or(maps.inherited_grid.1.major),
                        minor: style.grid_minor.unwrap_or(maps.inherited_grid.1.minor),
                        color: style.grid_color.unwrap_or(maps.inherited_grid.1.color),
                    }),
                shade: appearance.texture.cloud_settings.shade,
                twilight: appearance.twilight,
                magnify: style.magnify.unwrap_or(maps.default_magnify),
                glare: opts.glare,
                orbit: orbit_track(
                    style,
                    &maps.default_orbit,
                    style
                        .orbit_thickness
                        .unwrap_or(maps.inherited_arc.0.thickness),
                ),
            },
        )
        .collect();
    let read_anchor = |g, radius| {
        prepare_textures(
            inputs,
            recipe,
            g,
            opts.dimensions.0,
            radius,
            opts.grs_longitude,
            profile,
            opts.map_quality,
            Some(appearance.twilight),
        )
        .map_err(|e| *texture_error.borrow_mut() = Some(e))
        .ok()
    };
    let read_anchor_air = || {
        prepare_atmosphere(&appearance.atmosphere, geom.body, &maps.assets, authored)
            .map_err(|e| *texture_error.borrow_mut() = Some(e))
            .ok()
            .flatten()
    };
    let target_orbit = orbit_track(
        &maps.target_orbit,
        &maps.default_orbit,
        maps.arc_style.thickness,
    );
    if opts.scene.camera.aim_target.is_some() || target_orbit.is_some() {
        companions.push(crate::globe::CompanionStyle {
            body: geom.body,
            color: appearance.point_color,
            load_textures: &read_anchor,
            load_atmosphere: (appearance.atmosphere.scale > 0.0
                && !matches!(geom.body, SceneBody::Jupiter | SceneBody::Saturn))
            .then_some(&read_anchor_air),
            grid: maps.grid,
            shade,
            twilight: appearance.twilight,
            magnify: maps.magnify,
            orbit: target_orbit,
            glare: opts.glare,
        });
    }
    let background = opts
        .background
        .as_ref()
        .map(|_| projected_background(opts, palette, opts.dimensions, 0))
        .transpose()?;
    // The legacy planet map is built before stepping the camera file. Body
    // geometry and shadows use that map's epoch; orbit strokes use the row's
    // epoch after the camera is stepped.
    if opts.transparent {
        return crate::globe::render_transparent_disk_with_orbit_time(
            map,
            (w, h),
            geom,
            opts.scene.camera.radius,
            &stars,
            overlays.unwrap_or_default(),
            profile,
            MAX_PIXELS as usize * 4,
            crate::globe::TransparentEffects {
                ring_shade: (opts.scene.camera.body == SceneBody::Saturn).then_some(shade),
                solar: (opts.scene.camera.body == SceneBody::Sun)
                    .then_some((opts.glare, maps.lighting.solar_color)),
                atmosphere: atmosphere.as_mut(),
                background: background.as_ref(),
                companions: Some((map_date, &companions, source)),
                point_color: appearance.point_color,
                exposure: opts.star_exposure,
            },
            Some(opts.scene.clock.date),
        )
        .map(Frame::Rgba)
        .ok_or_else(|| {
            texture_error
                .borrow_mut()
                .take()
                .unwrap_or_else(|| invalid("could not draw the transparent frame"))
        });
    }
    crate::globe::render_body_system_with_orbit_time(
        map,
        (w, h),
        geom,
        opts.scene.camera.radius,
        &stars,
        profile,
        limit,
        (opts.scene.camera.body == SceneBody::Saturn).then_some(shade),
        (opts.scene.camera.body == SceneBody::Sun)
            .then_some((opts.glare, maps.lighting.solar_color)),
        map_date,
        opts.scene.clock.date,
        &companions,
        source,
        atmosphere.as_mut(),
        overlays,
        appearance.point_color,
        opts.star_exposure,
        background.as_ref(),
    )
    .map(Frame::Rgb)
    .ok_or_else(|| {
        texture_error
            .borrow_mut()
            .take()
            .unwrap_or_else(|| invalid("could not render perspective frame"))
    })
}
