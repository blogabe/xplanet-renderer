//! Native review inventory: resolve typed scene inputs, not TOML spellings.
use super::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Component};

const MAX_ITEMS: usize = 4096;
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 4 * 1024 * 1024 * 1024;
const MAX_REPORT: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
/// One resolved file selection, including an explicit missing optional input.
pub struct DependencyEntry {
    role: String,
    scope: &'static str,
    /// Portable path relative to project or the canonical installed share.
    path: String,
    /// Present when a contained link (including a linked parent) selects a different path.
    #[serde(skip_serializing_if = "Option::is_none")]
    resolved_path: Option<String>,
    /// A missing optional input is a selection, not an omitted dependency.
    sha256: Option<String>,
    size: Option<u64>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
/// Bounded native dependency manifest used by strict review receipts.
pub struct DependencyInventory {
    /// Native dependency manifest format version.
    pub schema_version: u8,
    /// Number of selected dependency entries, including absent entries.
    pub count: usize,
    /// Total bytes hashed (includes repeated selections).
    pub total_bytes: u64,
    /// SHA-256 of the canonical compact JSON entries array.
    pub sha256: String,
    /// Ordered native selections, portable paths and byte stamps.
    pub entries: Vec<DependencyEntry>,
}

#[derive(Debug, PartialEq, Eq)]
struct FileStamp {
    identity: [u64; 8],
    size: u64,
    sha256: String,
}

struct CapturedFile {
    logical: PathBuf,
    base: PathBuf,
    allow_links: bool,
    selection: xplanet_receipt_fs::ContainedSelection,
    stamp: FileStamp,
}

struct AbsentFile {
    logical: PathBuf,
    base: PathBuf,
    allow_links: bool,
    selection: xplanet_receipt_fs::ContainedSelection,
}

struct Inventory {
    root: PathBuf,
    share: Option<PathBuf>,
    entries: Vec<DependencyEntry>,
    total: u64,
    captured: Vec<CapturedFile>,
    absent: Vec<AbsentFile>,
}

fn relative(root: &Path, path: &Path) -> io::Result<String> {
    let path = path
        .strip_prefix(root)
        .map_err(|_| invalid("dependency outside its project or installed share"))?;
    let parts = path
        .components()
        .map(|part| match part {
            Component::Normal(value) => value
                .to_str()
                .filter(|s| {
                    !s.is_empty() && !s.contains(['\\', ':']) && !s.chars().any(char::is_control)
                })
                .ok_or_else(|| invalid("nonportable dependency path")),
            _ => Err(invalid("nonportable dependency path")),
        })
        .collect::<io::Result<Vec<_>>>()?;
    if parts.is_empty() {
        return Err(invalid("empty dependency path"));
    }
    Ok(parts.join("/"))
}

/// Re-open the selected canonical regular file without following its leaf.
/// Bound each read by the caller's remaining byte budget, and seal the
/// identity/path checks on both sides of hashing. Metadata alone is not a
/// content stamp (e.g. same-size writes can retain Windows' write time).
fn capture_file(logical: &Path, real: &Path, limit: u64) -> io::Result<FileStamp> {
    let changed = || invalid("dependency changed while reading");
    if logical.canonicalize().ok().as_deref() != Some(real)
        || real.canonicalize().ok().as_deref() != Some(real)
    {
        return Err(changed());
    }
    let mut file = xplanet_receipt_fs::open(real)?;
    let before = xplanet_receipt_fs::identity(&file)?;
    let size = file.metadata()?.len();
    if size > limit {
        return Err(invalid("dependency byte budget exceeded"));
    }
    let mut hash = Sha256::new();
    let mut count = 0u64;
    let mut buf = [0; 32 * 1024];
    // Reading at most the initial length plus one detects growth without
    // allowing a concurrently changing file to consume unbounded I/O.
    let mut bounded = (&mut file).take(size + 1);
    loop {
        let n = bounded.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > size {
            return Err(changed());
        }
        hash.update(&buf[..n]);
    }
    if count != size
        || file.metadata()?.len() != size
        || before != xplanet_receipt_fs::identity(&file)?
        || logical.canonicalize().ok().as_deref() != Some(real)
        || real.canonicalize().ok().as_deref() != Some(real)
        || before != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(real)?)?
    {
        return Err(changed());
    }
    Ok(FileStamp {
        identity: before,
        size,
        sha256: format!("{:x}", hash.finalize()),
    })
}

fn recheck_selection(
    logical: &Path,
    base: &Path,
    optional: bool,
    allow_links: bool,
    previous: &xplanet_receipt_fs::ContainedSelection,
) -> io::Result<()> {
    match xplanet_receipt_fs::select_contained(base, logical, optional, allow_links) {
        Ok(current) if &current == previous => Ok(()),
        _ => Err(invalid(format!(
            "dependency changed while parsing: {}",
            logical.display()
        ))),
    }
}

fn installed_allowed(role: &str) -> bool {
    matches!(
        role,
        "palette"
            | "label.font"
            | "layers.stars"
            | "system.default_font"
            | "marker.font"
            | "satellite.font"
            | "spice_annotation.font"
            | "maps.implicit_day"
            | "maps.day"
    ) || role
        .strip_prefix("system.")
        .and_then(|tail| tail.strip_suffix(".day"))
        .is_some_and(|body| SceneBody::all().any(|known| known.name().eq_ignore_ascii_case(body)))
}

impl Inventory {
    fn new(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let share = installed_share()
            .ok()
            .filter(|p| p.canonicalize().is_ok_and(|real| real == *p) && p.is_dir());
        Ok(Self {
            root,
            share,
            entries: Vec::new(),
            total: 0,
            captured: Vec::new(),
            absent: Vec::new(),
        })
    }

    fn add(&mut self, role: &str, path: &Path, optional: bool) -> io::Result<bool> {
        let (scope, base) = if path.starts_with(&self.root) {
            ("project", &self.root)
        } else if let Some(share) = self.share.as_ref().filter(|share| path.starts_with(share)) {
            ("installed", share)
        } else {
            return Err(invalid(format!(
                "{role}: dependency outside its project or installed share"
            )));
        };
        let logical = relative(base, path)?;
        if let Some(previous) = self
            .entries
            .iter()
            .find(|row| row.role == role && row.scope == scope && row.path == logical)
        {
            return Ok(previous.sha256.is_some());
        }
        if self.entries.len() >= MAX_ITEMS {
            return Err(invalid("dependency inventory exceeds 4096 entries"));
        }
        let mut row = DependencyEntry {
            role: role.to_owned(),
            scope,
            path: logical.clone(),
            resolved_path: None,
            sha256: None,
            size: None,
        };
        let allow_links = scope == "project";
        if !allow_links && !installed_allowed(role) {
            return Err(invalid(format!(
                "{role}: installed dependency role is not approved"
            )));
        }
        let selection = xplanet_receipt_fs::select_contained(base, path, optional, allow_links)
            .map_err(|error| invalid(format!("{role}: {logical}: {error}")))?;
        if selection.resolved != path {
            row.resolved_path = Some(relative(base, &selection.resolved)?);
        }
        if !selection.present {
            self.absent.push(AbsentFile {
                logical: path.to_owned(),
                base: base.to_owned(),
                allow_links,
                selection,
            });
            self.entries.push(row);
            return Ok(false);
        }
        let remaining = MAX_TOTAL
            .checked_sub(self.total)
            .ok_or_else(|| invalid("dependency byte budget exceeded"))?;
        let limit = if role == "ephemeris.jpl_file" {
            SceneDocument::JPL_FILE_LIMIT
        } else {
            MAX_FILE
        };
        let stamp = capture_file(path, &selection.resolved, limit.min(remaining))
            .map_err(|error| invalid(format!("{role}: {logical}: {error}")))?;
        recheck_selection(path, base, optional, allow_links, &selection)?;
        self.total += stamp.size;
        row.sha256 = Some(stamp.sha256.clone());
        row.size = Some(stamp.size);
        self.captured.push(CapturedFile {
            logical: path.to_owned(),
            base: base.to_owned(),
            allow_links,
            selection,
            stamp,
        });
        self.entries.push(row);
        Ok(true)
    }

    fn finish(self) -> io::Result<DependencyInventory> {
        for absent in &self.absent {
            recheck_selection(
                &absent.logical,
                &absent.base,
                true,
                absent.allow_links,
                &absent.selection,
            )?;
        }
        // Every selection receives a full bounded content recheck, not just
        // directory metadata. The total re-read budget equals the initial
        // inventory budget (each stamp's size is the sole read limit).
        for captured in &self.captured {
            recheck_selection(
                &captured.logical,
                &captured.base,
                false,
                captured.allow_links,
                &captured.selection,
            )?;
            let again = capture_file(
                &captured.logical,
                &captured.selection.resolved,
                captured.stamp.size,
            )
            .map_err(|error| {
                invalid(format!(
                    "dependency changed while parsing: {}: {error}",
                    captured.logical.display()
                ))
            })?;
            recheck_selection(
                &captured.logical,
                &captured.base,
                false,
                captured.allow_links,
                &captured.selection,
            )?;
            if again != captured.stamp {
                return Err(invalid("dependency changed while parsing"));
            }
        }
        // Recheck negative selections after the positive content pass as well.
        for absent in &self.absent {
            recheck_selection(
                &absent.logical,
                &absent.base,
                true,
                absent.allow_links,
                &absent.selection,
            )?;
        }
        let encoded = serde_json::to_vec(&self.entries)?;
        if encoded.len() > MAX_REPORT {
            return Err(invalid("dependency inventory exceeds 2 MiB"));
        }
        Ok(DependencyInventory {
            schema_version: 1,
            count: self.entries.len(),
            total_bytes: self.total,
            sha256: format!("{:x}", Sha256::digest(encoded)),
            entries: self.entries,
        })
    }
}

fn overlay_image(
    inv: &mut Inventory,
    opts: &Options,
    role: &str,
    name: &Path,
    probe: bool,
) -> io::Result<()> {
    let (logical, path) = assets::bundled_marker_selection(&opts.search, "images", name)?;
    inv.add(role, &logical, false)?;
    if probe {
        scene_render::read_marker_image(&path)?;
    }
    Ok(())
}

fn overlay_font(
    inv: &mut Inventory,
    opts: &Options,
    role: &str,
    name: Option<&Path>,
    titled: bool,
    probe: bool,
) -> io::Result<()> {
    #[cfg(feature = "freetype-text")]
    {
        if titled || name.is_some() {
            let path = scene_render::marker_label_font(opts, name)?;
            let requested =
                name.or_else(|| (!opts.status.enabled).then_some(Path::new("FreeMonoBold.ttf")));
            let logical = requested
                .and_then(|name| {
                    assets::bundled_marker_selection(&opts.search, "fonts", name)
                        .ok()
                        .map(|(logical, _)| logical)
                })
                .unwrap_or_else(|| path.clone());
            inv.add(role, &logical, false)?;
            if probe {
                crate::text::TextRun::load(&path, 12, "A")
                    .map_err(|error| invalid(format!("{role}: font could not load: {error}")))?;
            }
        }
    }
    #[cfg(not(feature = "freetype-text"))]
    {
        if titled && probe {
            return Err(invalid("reviewed labels require freetype-text"));
        }
        if let Some(name) = name {
            let (logical, _) = assets::bundled_marker_selection(&opts.search, "fonts", name)?;
            inv.add(role, &logical, false)?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn collect_marker_dependencies(
    inv: &mut Inventory,
    opts: &Options,
    palette: &Palette,
    style: &markers::MarkerStyle,
    role: &str,
    path: &Path,
    named: &mut scene_render::NamedMarkerPreflight,
    companion: Option<SceneBody>,
) -> io::Result<()> {
    if !inv.add(role, path, true)? {
        return Ok(());
    }
    let rows = markers::read_authored_markers_located(
        BufReader::new(
            open_authored_overlay(path)?.ok_or_else(|| invalid("marker dependency disappeared"))?,
        ),
        palette,
        style,
    )
    .map_err(|error| crate::records::locate_record_error(error, path, role))?;
    for mut row in rows {
        if role == "layers.sky_markers" {
            scene_render::refuse_sky_named(&row, path, role)?;
        } else {
            named.resolve_host(&mut row, opts, path, role, companion)?;
        }
        let locate = |field: &str, error: io::Error| {
            crate::records::locate_record_error(
                crate::records::record_error(
                    "invalid_annotation",
                    row.line,
                    field,
                    error.to_string(),
                ),
                path,
                role,
            )
        };
        if !row.value.marker.image.as_os_str().is_empty() {
            let name = &row.value.marker.image;
            match assets::bundled_marker_selection(&opts.search, "images", name) {
                Ok((logical, _)) => {
                    inv.add("marker.image", &logical, false)?;
                }
                Err(error)
                    if role == "layers.optional_markers"
                        && error.kind() == io::ErrorKind::NotFound =>
                {
                    for p in [
                        opts.search[0].join(name),
                        opts.search[0].join("images").join(name),
                    ] {
                        if inv.add("marker.image", &p, true)? {
                            return Err(invalid("optional marker image appeared while selecting"));
                        }
                    }
                }
                Err(error) => return Err(locate("image", error)),
            }
        }
        if let Some(label) = &row.value.label {
            overlay_font(inv, opts, "marker.font", label.font.as_deref(), true, false)
                .map_err(|error| locate("font", error))?;
        }
        // The exact renderer preparation now owns all ordinary-row
        // decode, font, and timestamp checks. Inventory only selects
        // and stamps the files before that preparation.
        scene_render::prepare_located_marker(row, opts, path, role)?;
    }
    Ok(())
}

pub(super) fn collect(
    scene: &document::AuthoredScene,
    request: SceneRequest,
) -> io::Result<DependencyInventory> {
    let opts = &request.options;
    let assets = &scene.assets;
    let mut inv = Inventory::new(&scene.root)?;
    if let Some(path) = &assets.palette {
        let installed = (path == &scene.root.join("rgb.txt"))
            .then(|| installed_stock_fallback(&inv.root, "rgb.txt"))
            .flatten();
        inv.add("palette", installed.as_deref().unwrap_or(path), false)?;
    }
    let palette = load_scene_palette(&opts.search, Some(assets))?;
    let mut maps = Maps::parse(
        AssetSource::Declared(assets),
        &opts.search,
        &palette,
        scene.camera.body,
        12,
    )?;
    scene_render::apply_target_marker_label_defaults(opts, &mut maps)?;
    if maps.target_orbit.authored_maps && maps.assets.surface.day.is_none() {
        if let Some(path) =
            super::assets::body_day_path(&opts.search[0], scene.camera.body, &maps.target_orbit)
        {
            inv.add("maps.implicit_day", &path, true)?;
        }
    }
    for (role, path, optional) in [
        ("maps.day", &maps.assets.surface.day, false),
        ("maps.night", &maps.assets.surface.night, true),
        ("maps.bump", &maps.assets.surface.bump, true),
        ("maps.specular", &maps.assets.surface.specular, true),
        (
            "maps.cloud",
            &maps.assets.surface.cloud,
            !maps.assets.surface.cloud_ssec,
        ),
    ] {
        if let Some(path) = path {
            inv.add(role, path, optional)?;
        }
    }
    if let Some(name) = &scene.background {
        if palette.parse(name).is_none() {
            inv.add("output.background_image", Path::new(name), false)?;
        }
    }
    if let Some((path, _)) = &scene.track {
        inv.add("camera.observer_track", path, false)?;
        let capture = scene
            .track_capture
            .as_ref()
            .ok_or_else(|| invalid("missing compiled observer track capture"))?;
        let selection = inv
            .captured
            .last()
            .ok_or_else(|| invalid("missing observer track dependency"))?;
        if selection.logical != *path
            || selection.selection != capture.selection
            || selection.stamp.size != capture.size
            || selection.stamp.sha256 != capture.sha256
        {
            return Err(invalid("camera.observer_track changed since preparation"));
        }
    }
    for input in assets.selected_typed_inputs() {
        let present = inv.add(input.role, &input.logical, input.optional)?;
        if present != input.selection.present {
            return Err(invalid(format!("{} changed since preparation", input.role)));
        }
        if present {
            let captured = inv
                .captured
                .iter()
                .rev()
                .find(|row| row.logical == input.logical)
                .ok_or_else(|| invalid("missing typed input dependency"))?;
            if captured.selection != input.selection
                || input.prepared.as_ref().is_some_and(|(size, digest)| {
                    captured.stamp.size != *size || captured.stamp.sha256 != *digest
                })
            {
                return Err(invalid(format!("{} changed since preparation", input.role)));
            }
        } else if !inv
            .absent
            .iter()
            .any(|row| row.logical == input.logical && row.selection == input.selection)
        {
            return Err(invalid(format!("{} changed since preparation", input.role)));
        }
    }
    for path in &scene.spice_annotations {
        inv.add("layers.spice_annotations", path, false)?;
        for row in super::spice_layers::read_rows(path, true)? {
            let locate = |field: &str, error: io::Error| {
                crate::records::locate_record_error(
                    crate::records::record_error(
                        "invalid_annotation",
                        row.line,
                        field,
                        error.to_string(),
                    ),
                    path,
                    "layers.spice_annotations",
                )
            };
            if let Some(image) = row
                .value
                .image
                .as_deref()
                .filter(|p| !p.as_os_str().is_empty())
            {
                overlay_image(&mut inv, opts, "spice_annotation.image", image, true)
                    .map_err(|error| locate("image", error))?;
            }
            // Default/explicit labels select the real resolved font. An
            // empty title after the ID explicitly suppresses the default.
            if row.value.has_label() {
                overlay_font(
                    &mut inv,
                    opts,
                    "spice_annotation.font",
                    row.value.font.as_deref(),
                    true,
                    true,
                )
                .map_err(|error| locate("font", error))?;
            }
        }
    }
    // Bind all selected source files before probing their real prepared
    // geometry, including implicit shadow dependencies. This is read-only
    // geometry, not a trial raster. Do it before lazily retaining a named-row
    // ephemeris context (CSPICE uses a single process kernel pool).
    if assets.camera_catalog.is_some()
        || opts.ephemeris.is_some()
        || !opts.authored_spice.is_empty()
        || matches!(opts.scene.camera.north, North::Path | North::Separation)
        || matches!(opts.scene.camera.aim_target, Some(AimTarget::AlongPath))
        || opts.separation.is_some()
        || matches!(
            opts.scene.camera.origin,
            Some(Observer::OrbitalPlane { .. })
        )
        || !opts.spice_ids.is_empty()
    {
        scene_render::validate_authored_geometry(opts)?;
    }
    if scene.status.enabled {
        #[cfg(not(feature = "freetype-text"))]
        return Err(invalid("reviewed status label requires freetype-text"));
        #[cfg(feature = "freetype-text")]
        {
            inv.add("label.font", &scene.status.font, false)?;
            crate::text::TextRun::load(&scene.status.font, 12, "A")
                .map_err(|error| invalid(format!("label.font: {error}")))?;
        }
    }
    if scene.camera.projection == Projection::Globe {
        let name = scene
            .star_map
            .as_deref()
            .unwrap_or_else(|| Path::new("BSC"));
        let path = render_asset(opts, "stars", name);
        if inv.add("layers.stars", &path, scene.star_map.is_none())? {
            stars::read_catalog(BufReader::new(xplanet_receipt_fs::open_regular_data(
                &path,
            )?))?;
        }
        let font = render_asset(opts, "fonts", &opts.status.font);
        inv.add("system.default_font", &font, true)?;
    } else if let Some(path) = &scene.star_map {
        inv.add("layers.stars", path, false)?;
    }
    for (owner, style) in std::iter::once(("system.defaults".to_owned(), &maps.default_orbit))
        .chain(std::iter::once((
            format!("system.{}", scene.camera.body.name().to_ascii_lowercase()),
            &maps.target_orbit,
        )))
        .chain(maps.body_maps.iter().map(|(body, style)| {
            (
                format!("system.{}", body.name().to_ascii_lowercase()),
                style,
            )
        }))
    {
        if let Some(font) = &style.marker_font {
            inv.add(
                &format!("{owner}.annotation.marker_font"),
                &opts.search[0].join(font),
                false,
            )?;
        }
    }
    if scene_render::explicit_body_labels_need_font(&maps) {
        let font = render_asset(opts, "fonts", &opts.status.font);
        inv.add("system.default_font", &font, false)?;
    }
    maps.arc_style.spacing = opts.arc_spacing;
    scene_render::validate_authored_annotation_styles(opts, &maps)?;
    let mut named = scene_render::NamedMarkerPreflight::default();
    for (body, style) in &maps.body_maps {
        if scene.camera.projection == Projection::Globe || style.authored_appearance {
            let role = format!("system.{}.day", body.name().to_ascii_lowercase());
            if let Some(path) = super::assets::body_day_path(&opts.search[0], *body, style) {
                inv.add(&role, &path, style.day.is_none())?;
            }
            for (field, path) in [
                ("night", &style.night),
                ("bump", &style.bump),
                ("cloud", &style.cloud),
                ("specular", &style.specular),
            ] {
                if let Some(path) = path {
                    inv.add(
                        &format!("system.{}.{field}", body.name().to_ascii_lowercase()),
                        path,
                        !(field == "cloud" && style.cloud_ssec == Some(true)),
                    )?;
                }
            }
        }
        let owner = format!("system.{}.layers", body.name().to_ascii_lowercase());
        let (local, arc_style) = scene_render::companion_ground_styles(opts, &maps, style)?;
        let role = format!("{owner}.arcs");
        for path in &style.arc_files {
            if inv.add(&role, path, true)? {
                crate::arcs::read_authored_ground_arcs(
                    BufReader::new(
                        open_authored_overlay(path)?
                            .ok_or_else(|| invalid("arc dependency disappeared"))?,
                    ),
                    arc_style,
                    &palette,
                )
                .map_err(|error| crate::records::locate_record_error(error, path, &role))?;
            }
        }
        let role = format!("{owner}.markers");
        for path in &style.marker_files {
            collect_marker_dependencies(
                &mut inv,
                opts,
                &palette,
                &local,
                &role,
                path,
                &mut named,
                Some(*body),
            )?;
        }
        if *body != SceneBody::Earth && !style.satellites.is_empty() {
            return Err(invalid("unbound secondary-body satellite dependencies"));
        }
    }
    for prepared in maps.assets.atmospheres.values() {
        for (index, dependency) in prepared.dependencies.iter().enumerate() {
            let role = if index == 0 {
                "rayleigh.recipe"
            } else {
                "rayleigh.table"
            };
            inv.add(role, &dependency.path, dependency.sha256.is_none())?;
            let relative = relative(&inv.root, &dependency.path)?;
            let entry = inv
                .entries
                .iter()
                .find(|entry| entry.role == role && entry.path == relative)
                .ok_or_else(|| {
                    invalid("Rayleigh dependency inventory lost a prepared selection")
                })?;
            if entry.sha256 != dependency.sha256
                || entry.size != dependency.size
                || xplanet_receipt_fs::select_contained(
                    &inv.root,
                    &dependency.path,
                    dependency.sha256.is_none(),
                    true,
                )? != dependency.selection
            {
                return Err(invalid(
                    "Rayleigh dependency bytes changed since preparation",
                ));
            }
        }
    }
    for path in &assets.layers.arcs {
        if inv.add("layers.arcs", path, true)? {
            crate::arcs::read_authored_ground_arcs(
                BufReader::new(
                    open_authored_overlay(path)?
                        .ok_or_else(|| invalid("arc dependency disappeared"))?,
                ),
                maps.arc_style,
                &palette,
            )
            .map_err(|error| crate::records::locate_record_error(error, path, "layers.arcs"))?;
        }
    }
    for (role, paths) in [
        ("layers.markers", &assets.layers.markers),
        ("layers.optional_markers", &assets.layers.optional_markers),
    ] {
        for path in paths {
            collect_marker_dependencies(
                &mut inv,
                opts,
                &palette,
                &maps.marker_style,
                role,
                path,
                &mut named,
                None,
            )?;
        }
    }
    let sky_style = scene_render::global_marker_style(opts, &palette);
    for path in &opts.global_markers {
        collect_marker_dependencies(
            &mut inv,
            opts,
            &palette,
            &sky_style,
            "layers.sky_markers",
            path,
            &mut named,
            None,
        )?;
    }
    drop(named);
    // Shared typed resolution is exactly the one used by Maps::parse.
    let satellite_files = super::assets::resolve_satellite_sources(
        &opts.search,
        &assets.earth_satellite_stems(opts.scene.camera.body),
    );
    let mut known = BTreeMap::new();
    for source in &satellite_files {
        inv.add("satellite.selector", &source.selector, true)?;
        let Some(catalog) = source.catalog.as_ref() else {
            for suffix in [".tle", ".omm.csv"] {
                let mut name = source.selector.as_os_str().to_owned();
                name.push(suffix);
                if inv.add("satellite.catalog", &PathBuf::from(name), true)? {
                    return Err(invalid("satellite companion appeared while selecting"));
                }
            }
            continue;
        };
        // Don't permit an invalid higher-priority sibling to masquerade as absent.
        for suffix in [".tle", ".omm.csv"] {
            let mut name = source.selector.as_os_str().to_owned();
            name.push(suffix);
            let candidate = PathBuf::from(name);
            if &candidate == catalog {
                break;
            }
            if candidate.symlink_metadata().is_ok() {
                return Err(invalid(
                    "unsafe or unselected higher-priority satellite companion",
                ));
            }
        }
        inv.add("satellite.catalog", catalog, false)?;
        let parsed =
            crate::satellite_layers::read_satellite_catalog(catalog, Rounding::Shipping, true)?;
        for row in parsed.records {
            known.entry(row.id).or_insert(row);
        }
    }
    let (marker_style, arc_style) = if opts.scene.camera.body == SceneBody::Earth {
        (maps.marker_style.clone(), maps.arc_style)
    } else if let Some((_, style)) = maps
        .body_maps
        .iter()
        .find(|(body, _)| *body == SceneBody::Earth)
    {
        scene_render::companion_ground_styles(opts, &maps, style)?
    } else {
        return Err(invalid("missing physical Earth satellite host"));
    };
    let defaults = scene_render::satellite_overlay_style(opts, arc_style, marker_style.color);
    for source in &satellite_files {
        let report = match crate::satellite_layers::read_selector(
            &source.selector,
            &known,
            &palette,
            &defaults,
            true,
            false,
        ) {
            Ok(report) => report,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if let Some(issue) = report.diagnostics.iter().find(|issue| issue.error) {
            return Err(invalid(format!(
                "satellite selector line {}: {}",
                issue.line, issue.message
            )));
        }
        for row in report.rows {
            if let Some(image) = row.image.as_deref().filter(|s| *s != "none") {
                overlay_image(&mut inv, opts, "satellite.image", Path::new(image), false)?;
            }
            overlay_font(
                &mut inv,
                opts,
                "satellite.font",
                row.font.as_deref(),
                row.title.as_ref().is_some_and(|s| !s.is_empty()),
                true,
            )?;
        }
    }
    inv.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn contained_alias_retarget_and_replacement_are_detected_before_finish() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("xp-native-link-selection-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        for name in ["first", "second"] {
            std::fs::create_dir(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("asset"), b"identical payload").unwrap();
        }
        let alias = root.join("alias");
        symlink("first", &alias).unwrap();
        let mut inv = Inventory::new(&root).unwrap();
        inv.add("test", &alias.join("asset"), false).unwrap();
        assert!(!inv.add("test", &alias.join("missing"), true).unwrap());
        std::fs::remove_file(&alias).unwrap();
        symlink("second", &alias).unwrap();
        assert!(inv.finish().is_err());
        let mut inv = Inventory::new(&root).unwrap();
        inv.add("test", &alias.join("asset"), false).unwrap();
        // ABA replacement points back at identical target/bytes, but the
        // live symlink's identity is not the previously observed one.
        let old = root.join("old-alias");
        std::fs::rename(&alias, &old).unwrap();
        symlink("second", &alias).unwrap();
        assert!(inv.finish().is_err());
        let indirect = root.join("indirect");
        symlink("alias", &indirect).unwrap();
        let mut inv = Inventory::new(&root).unwrap();
        inv.add("test", &indirect.join("asset"), false).unwrap();
        // Replacing an *intermediate* link also changes its observed
        // identity even though the outer alias and file remain identical.
        std::fs::rename(&alias, root.join("old-intermediate")).unwrap();
        symlink("second", &alias).unwrap();
        assert!(inv.finish().is_err());
        let mut stable = Inventory::new(&root).unwrap();
        assert!(!stable.add("test", &alias.join("missing"), true).unwrap());
        let report = stable.finish().unwrap();
        assert_eq!(
            report.entries[0].resolved_path.as_deref(),
            Some("second/missing")
        );
        assert!(report.entries[0].sha256.is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn refuse_mutation_and_appearance_after_hash_before_finish() {
        let root =
            std::env::temp_dir().join(format!("xp-native-dependency-race-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let path = root.join("asset");
        std::fs::write(&path, "old payload").unwrap();
        let mut inv = Inventory::new(&root).unwrap();
        inv.add("test", &path, false).unwrap();
        // Original regression remains unchanged: an immediate same-size write
        // must be detected even on a filesystem with coarse timestamps.
        std::fs::write(&path, "new payload").unwrap();
        assert!(inv.finish().is_err());
        std::fs::write(&path, "old payload").unwrap();
        let mut inv = Inventory::new(&root).unwrap();
        inv.add("test", &path, false).unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        std::fs::write(&path, "new payload").unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        drop(file);
        // The size is identical. Some filesystems (notably Windows) can
        // preserve the full identity for this rewrite; emulate that property
        // independently of Unix ctime while leaving the old digest sealed.
        assert_eq!(path.metadata().unwrap().len(), inv.captured[0].stamp.size);
        inv.captured[0].stamp.identity =
            xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(&path).unwrap()).unwrap();
        let error = inv.finish().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("dependency changed while parsing"),
            "{error}"
        );
        let mut stable = Inventory::new(&root).unwrap();
        stable.add("test", &path, false).unwrap();
        assert!(stable.finish().is_ok());
        let missing = root.join("missing");
        let mut inv = Inventory::new(&root).unwrap();
        assert!(!inv.add("test", &missing, true).unwrap());
        std::fs::write(&missing, "new payload").unwrap();
        assert!(inv.finish().is_err());
        #[cfg(unix)]
        {
            let ancestor = root.join("not-present");
            let mut inv = Inventory::new(&root).unwrap();
            assert!(!inv.add("test", &ancestor.join("optional"), true).unwrap());
            std::os::unix::fs::symlink(root.join("dangling"), &ancestor).unwrap();
            assert!(inv.finish().is_err());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
