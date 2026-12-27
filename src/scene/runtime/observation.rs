//! Camera paths, time-dependent observer state, and ephemeris output.

use super::*;
use crate::astro::ephemeris::source::ProviderFault;

pub(super) fn load_origin(
    path: &Path,
    mode: crate::origin_path::OriginMode,
) -> io::Result<crate::origin_path::OriginFile> {
    let file = crate::origin_path::OriginFile::read(path, mode)?;
    for problem in &file.problems {
        eprintln!("{}:{}: {}", path.display(), problem.line, problem.reason);
    }
    if file.rows.is_empty() {
        return Err(invalid(format!(
            "No usable records in origin file {}",
            path.display()
        )));
    }
    Ok(file)
}

pub(super) fn read_dynamic_origin(path: &Path) -> io::Result<(Geographic, f64, Option<f64>)> {
    use crate::origin_path::OriginMode;
    let file = load_origin(path, OriginMode::Dynamic)?;
    let position = file
        .rows
        .last()
        .and_then(|p| p.position)
        .ok_or_else(|| invalid("dynamic origin file has no usable rows"))?;
    Ok((position.coordinates, position.range, position.hour))
}

pub(super) fn scene_ephemeris(opts: &Options) -> io::Result<earth_geometry::SceneEphemeris> {
    let mut source = match &opts.ephemeris {
        Some(path) if opts.scene.declared_assets.is_some() => {
            earth_geometry::SceneEphemeris::from_authored_jpl(path)
                .map_err(|e| ProviderFault::Jpl.error(format!("ephemeris.jpl_file: {e}")))?
        }
        Some(path) => {
            let path = resolve(&opts.search, "ephemeris", path);
            earth_geometry::SceneEphemeris::from_jpl(&path).map_err(|e| {
                invalid(format!(
                    "could not initialize ephemeris {}: {e}",
                    path.display()
                ))
            })?
        }
        None => earth_geometry::SceneEphemeris::default(),
    };
    if !opts.authored_spice.is_empty()
        || !opts.spice_files.is_empty()
        || !opts.spice_ids.is_empty()
        || matches!(opts.scene.camera.origin, Some(Observer::Naif(_)))
        || matches!(opts.scene.camera.aim_target, Some(AimTarget::Naif(_)))
    {
        #[cfg(feature = "cspice")]
        {
            let mut kernels = opts.authored_spice.clone();
            for kernel in &kernels {
                if kernel
                    .canonicalize()
                    .map_err(|e| ProviderFault::SpiceKernel.error(e.to_string()))?
                    != *kernel
                {
                    return Err(ProviderFault::SpiceKernel
                        .error("an authored SPICE kernel path has changed"));
                }
                super::document::check_spk(kernel)
                    .map_err(|e| ProviderFault::SpiceKernel.error(e.to_string()))?;
            }
            for path in &opts.spice_files {
                let mut list = path.as_os_str().to_owned();
                list.push(".krn");
                let list = resolve(&opts.search, "spice", Path::new(&list));
                let mut text = String::new();
                File::open(&list)?
                    .take(4 * 1024 * 1024 + 1)
                    .read_to_string(&mut text)?;
                if text.len() > 4 * 1024 * 1024 {
                    return Err(invalid("kernel list exceeds 4 MiB"));
                }
                for row in text.lines() {
                    let row = row.split_once('#').map_or(row, |(s, _)| s);
                    if let Some(name) = row.split_whitespace().next() {
                        let path = resolve(&opts.search, "spice", Path::new(name));
                        if !path.is_file() {
                            return Err(invalid(format!(
                                "missing SPICE kernel {}",
                                path.display()
                            )));
                        }
                        kernels.push(path);
                    }
                }
            }
            source
                .configure_spice(&kernels, &opts.spice_ids)
                .map_err(|e| {
                    if opts.scene.declared_assets.is_some() {
                        ProviderFault::SpiceKernel
                            .error(format!("SPICE kernel initialization: {e}"))
                    } else {
                        e
                    }
                })?;
            if !opts.authored_spice.is_empty() {
                let day = source.ephemeris_day(opts.scene.clock.date, Rounding::Shipping);
                for &id in &opts.spice_ids {
                    source.naif_au(id, day, 10).map_err(|error| {
                        ProviderFault::SpiceBody.error(format!(
                            "SPICE has no data for NAIF body {id} at the scene time: {error}"
                        ))
                    })?;
                }
            }
        }
        #[cfg(not(feature = "cspice"))]
        return Err(
            ProviderFault::SpiceKernel.error("SPICE requires a build with the cspice feature")
        );
    }
    source.set_jupiter_system_two(opts.grs_longitude.is_some());
    source.set_terrestrial_clock(opts.terrestrial_clock);
    Ok(source)
}

// Shared by authored validation and actual frame preparation. SPICE and JPL
// positions are governed by their data, not by the fallback Chapront model.
pub(super) fn check_pluto_epochs(
    opts: &Options,
    source: &earth_geometry::SceneEphemeris,
) -> io::Result<()> {
    if source.has_jpl() {
        if opts.scene.declared_assets.is_some() {
            let mode = Rounding::Shipping;
            let time = opts.scene.clock.date;
            source.validate_jpl_day(source.ephemeris_day(time, mode), mode)?;
            if let Some(map_date) = opts.scene.clock.map_date.filter(|&date| date != time) {
                source.validate_jpl_day(source.ephemeris_day(map_date, mode), mode)?;
            }
        }
        return Ok(());
    }
    let check = |body: SceneBody, time: SceneTime| {
        if matches!(body, SceneBody::Pluto | SceneBody::Charon)
            && !source.replaces_spice_body(body)
            && !source.replaces_spice_body(SceneBody::Pluto)
            && !crate::distant_bodies::pluto_in_range(
                source.ephemeris_day(time, Rounding::Shipping),
            )
        {
            return Err(invalid(format!(
                "{} is outside the analytic Pluto ephemeris range (approximately 1700–2100); use a supported date or supply a covering ephemeris",
                body.name()
            )));
        }
        Ok(())
    };
    let clock = &opts.scene.clock;
    check(opts.scene.camera.body, clock.map_date.unwrap_or(clock.date))?;
    if opts.scene.camera.projection == Projection::Globe || opts.status.enabled {
        check(opts.scene.camera.body, clock.date)?;
    }
    if let Some(Observer::Body(body) | Observer::Opposite(body)) = opts.scene.camera.origin {
        check(body, clock.date)?;
    }
    if let Some((body, _)) = opts.separation {
        check(body, clock.date)?;
    }
    if let Some(body) = opts.status.body.filter(|_| opts.status.enabled) {
        check(body, clock.date)?;
    }
    // Only the globe renderer draws non-target bodies. Their styling
    // must not impose an ephemeris dependency on a projected surface map.
    if let Some(system) = opts
        .scene
        .declared_assets
        .as_ref()
        .and_then(|assets| assets.system.as_ref())
        .filter(|_| opts.scene.camera.projection == Projection::Globe)
    {
        for &(body, _) in &system.bodies {
            check(body, clock.date)?;
        }
    }
    Ok(())
}

pub(super) fn print_ephemeris(opts: &Options, mut out: impl Write) -> io::Result<()> {
    let source = scene_ephemeris(opts)?;
    let profile = Rounding::Shipping;
    let at = Geographic {
        latitude: 0.,
        longitude: 0.,
    };
    let jd = opts.scene.clock.date.julian_day();
    let fields = [
        "sun",
        "mercury",
        "venus",
        "earth",
        "moon",
        "mars",
        "phobos",
        "deimos",
        "jupiter",
        "io",
        "europa",
        "ganymede",
        "callisto",
        "saturn",
        "mimas",
        "enceladus",
        "tethys",
        "dione",
        "rhea",
        "titan",
        "hyperion",
        "iapetus",
        "phoebe",
        "uranus",
        "miranda",
        "ariel",
        "umbriel",
        "titania",
        "oberon",
        "neptune",
        "triton",
        "nereid",
        "pluto",
        "charon",
    ];
    let positions = fields
        .into_iter()
        .map(|name| {
            let body = scene_body(name)
                .ok_or_else(|| invalid(format!("unknown ephemeris body {name}")))?;
            let body = earth_geometry::body_scene_with_ephemeris(
                body,
                opts.scene.clock.date,
                at,
                profile,
                &source,
            )
            .ok_or_else(|| invalid(format!("no ephemeris position for {name} at {jd}")))?;
            Ok((name, body.target_position()))
        })
        .collect::<io::Result<Vec<_>>>()?;
    writeln!(
        out,
        "{:>10}: {:>12} {:>13} {:>13} {:>13} {:>13}",
        "Name", "Julian Day", "X", "Y", "Z", "R"
    )?;
    for (name, [x, y, z]) in positions.into_iter().chain([("origin", [0.; 3])]) {
        let r = z.legacy_fma(z, y.legacy_fma(y, x * x)).sqrt();
        writeln!(
            out,
            "{name:>10}: {jd:12.4} {x:13.9} {y:13.9} {z:13.9} {r:13.9}"
        )?;
    }
    Ok(())
}

/// An authored camera catalog is explicit, bounded, and must not silently skip malformed records.
pub(super) fn read_camera_catalog(
    input: &super::typed_input::TypedInput,
) -> io::Result<Vec<crate::orbit_elements::OrbitElements>> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let name = input
        .logical
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("");
    if !name.ends_with(".tle") && !name.ends_with(".omm.csv") {
        return Err(invalid("camera.norad_catalog must end in .tle or .omm.csv"));
    }
    let bytes = input.read_bytes(LIMIT)?;
    let rows = if name.ends_with(".omm.csv") {
        crate::orbit_elements::read_omm(std::io::Cursor::new(bytes), Rounding::Shipping)?
    } else {
        crate::orbit_elements::read_tle(std::io::Cursor::new(bytes))?
    };
    if let Some(issue) = rows.diagnostics.first() {
        return Err(invalid(format!(
            "camera.norad_catalog line {}: {}",
            issue.line, issue.message
        )));
    }
    let mut unique = std::collections::BTreeSet::new();
    if rows.records.is_empty() || rows.records.iter().any(|row| !unique.insert(row.id)) {
        return Err(invalid(
            "camera.norad_catalog must contain usable records with unique IDs",
        ));
    }
    Ok(rows.records)
}

// Original calculateSatellitePosition subtracts the truncated light travel time
// to the Earth center, not the satellite, from the civil-second orbit sample.
// Earth orientation and heliocentric position retain the frame Julian date.
fn norad_sampled_time(
    time: SceneTime,
    earth: earth_geometry::BodyGeometry,
    observer: Option<[f64; 3]>,
    mode: Rounding,
) -> io::Result<SceneTime> {
    let delay = observer.map_or(0, |observer| {
        let d = std::array::from_fn(|i| earth.target_position()[i] - observer[i]);
        let distance = crate::math::dot3(d, d, mode).sqrt();
        (distance * 149597870.66 / 299792.458) as i64
    });
    let sampled = time
        .unix_seconds()
        .checked_sub(delay)
        .ok_or_else(|| invalid("NORAD apparent orbit time is outside the civil clock"))?;
    SceneTime::from_unix_seconds(sampled).map_err(io::Error::other)
}

pub(super) fn authored_norad_position(
    rows: &[crate::orbit_elements::OrbitElements],
    id: u32,
    time: SceneTime,
    source: &earth_geometry::SceneEphemeris,
    mode: Rounding,
    light_observer: Option<[f64; 3]>,
) -> io::Result<[f64; 3]> {
    let row = rows.iter().find(|row| row.id == id).ok_or_else(|| {
        invalid(format!(
            "No orbital record for NORAD {id} in camera.norad_catalog"
        ))
    })?;
    let earth = earth_geometry::geometric_scene(
        SceneBody::Earth,
        time,
        Geographic {
            latitude: 0.,
            longitude: 0.,
        },
        mode,
        source,
    )
    .ok_or_else(|| invalid("no Earth geometry for NORAD camera"))?;
    let sampled = norad_sampled_time(time, earth, light_observer, mode)?;
    crate::satellite_layers::camera_from_elements(row, sampled, earth, mode)
        .map(|g| g.observer_position())
}

pub(super) fn legacy_norad_position(
    catalogs: &[crate::satellite_layers::Source],
    id: u32,
    time: SceneTime,
    source: &earth_geometry::SceneEphemeris,
    mode: Rounding,
    light_observer: Option<[f64; 3]>,
) -> io::Result<[f64; 3]> {
    let earth = earth_geometry::geometric_scene(
        SceneBody::Earth,
        time,
        Geographic {
            latitude: 0.,
            longitude: 0.,
        },
        mode,
        source,
    )
    .ok_or_else(|| invalid("no Earth geometry for NORAD camera"))?;
    let sampled = norad_sampled_time(time, earth, light_observer, mode)?;
    crate::satellite_layers::camera_origin(catalogs, id, sampled, earth, mode)
        .map(|g| g.observer_position())
}

// The legacy camera differences two geometric samples 0.01 day apart.
// The orbit is sampled at the nearest civil second; heliocentric rotation
// uses the fractional day.
#[allow(
    clippy::too_many_arguments,
    reason = "Keep the explicit sample and frame epochs, ephemeris and catalog sources separate for original parity."
)]
pub(super) fn path_position(
    body: PathBody,
    time: SceneTime,
    frame_time: SceneTime,
    source: &earth_geometry::SceneEphemeris,
    catalogs: &[crate::satellite_layers::Source],
    authored_catalog: Option<&[crate::orbit_elements::OrbitElements]>,
    mode: Rounding,
    light_observer: Option<[f64; 3]>,
) -> io::Result<[f64; 3]> {
    let at = Geographic {
        latitude: 0.,
        longitude: 0.,
    };
    let named = |body| {
        earth_geometry::geometric_scene(body, time, at, mode, source)
            .ok_or_else(|| invalid("no geometry for the camera path reference"))
    };
    match body {
        PathBody::Named(b) => Ok(named(b)?.target_position()),
        PathBody::Naif(id) => {
            let pos = source.naif_au(id, time.julian_day(), 10)?;
            if let Some(observer) = light_observer {
                let [x, y, z] = std::array::from_fn(|i| pos[i] - observer[i]);
                let distance = match mode {
                    Rounding::Shipping => z.legacy_fma(z, x.legacy_fma(x, y * y)),
                    Rounding::Diagnostic => x * x + y * y + z * z,
                }
                .sqrt();
                source.naif_au_delayed(
                    id,
                    time.julian_day(),
                    10,
                    distance * 149597870.66 / 299792.458,
                )
            } else {
                Ok(pos)
            }
        }
        PathBody::Norad(id) => {
            let earth = named(SceneBody::Earth)?;
            // Original velocity samples two orbit epochs, but the apparent
            // satellite delay is calculated once at the frame's Julian day.
            let delay_earth = if light_observer.is_some() {
                earth_geometry::geometric_scene(SceneBody::Earth, frame_time, at, mode, source)
                    .ok_or_else(|| invalid("no Earth geometry for apparent path reference"))?
            } else {
                earth
            };
            let sampled = norad_sampled_time(time, delay_earth, light_observer, mode)?;
            if let Some(rows) = authored_catalog {
                let row = rows.iter().find(|row| row.id == id).ok_or_else(|| {
                    invalid(format!(
                        "no orbital record for NORAD {id} in camera.norad_catalog"
                    ))
                })?;
                crate::satellite_layers::camera_from_elements(row, sampled, earth, mode)
            } else {
                crate::satellite_layers::camera_origin(catalogs, id, sampled, earth, mode)
            }
            .map(|g| g.observer_position())
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Keep the explicit sample and frame epochs, ephemeris and catalog sources separate for original parity."
)]
pub(super) fn path_velocity(
    origin: Option<Observer>,
    relative: PathBody,
    time: SceneTime,
    source: &earth_geometry::SceneEphemeris,
    catalogs: &[crate::satellite_layers::Source],
    authored_catalog: Option<&[crate::orbit_elements::OrbitElements]>,
    mode: Rounding,
    light_observer: Option<[f64; 3]>,
) -> io::Result<[f64; 3]> {
    let origin = PathBody::observer(origin)?;
    let frame_time = time;
    let located = |body: PathBody, reference: bool, error: io::Error| {
        let field = match (body, reference) {
            (PathBody::Named(_), true) => "path_relative_to",
            (PathBody::Named(_), false) => "observer_body",
            (PathBody::Naif(_), true) => "path_relative_naif_id",
            (PathBody::Naif(_), false) => "observer_naif_id",
            (PathBody::Norad(_), true) => "path_relative_norad_id",
            (PathBody::Norad(_), false) => "observer_norad_id",
        };
        invalid(format!("camera.{field}: {error}"))
    };
    let position = |epoch| -> io::Result<[f64; 3]> {
        let time = SceneTime::from_julian_day(epoch).map_err(io::Error::other)?;
        let center = path_position(
            origin,
            time,
            frame_time,
            source,
            catalogs,
            authored_catalog,
            mode,
            light_observer,
        )
        .map_err(|error| located(origin, false, error))?;
        let ref_pos = path_position(
            relative,
            time,
            frame_time,
            source,
            catalogs,
            authored_catalog,
            mode,
            light_observer,
        )
        .map_err(|error| located(relative, true, error))?;
        Ok(std::array::from_fn(|i| center[i] - ref_pos[i]))
    };
    let before = position(time.julian_day() - 0.005)?;
    let after = position(time.julian_day() + 0.005)?;
    Ok(std::array::from_fn(|i| (after[i] - before[i]) / 0.01))
}
