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
    /// Present only for the supported managed Earth-map alias.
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

struct Inventory {
    root: PathBuf,
    share: Option<PathBuf>,
    entries: Vec<DependencyEntry>,
    total: u64,
    captured: Vec<(PathBuf, PathBuf, [u64; 8])>,
    absent: Vec<PathBuf>,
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
        let canonical = match path.canonicalize() {
            Ok(real) => real,
            Err(error) if optional && error.kind() == io::ErrorKind::NotFound => {
                // Reject existing dangling links and linked ancestors, even if a
                // lower priority lookup would otherwise mask them.
                for ancestor in path.ancestors().take_while(|p| *p != base) {
                    match ancestor.symlink_metadata() {
                        Ok(meta) if meta.is_symlink() || ancestor == path => {
                            return Err(invalid(format!(
                                "{role}: invalid optional dependency {logical}"
                            )))
                        }
                        Ok(_) => {}
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e),
                    }
                }
                self.absent.push(path.to_owned());
                self.entries.push(row);
                return Ok(false);
            }
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{role}: {logical}: {error}"),
                ))
            }
        };
        // Only the managed Earth alias is an intentional project symlink.
        if canonical != path {
            if scope == "project" && role == "maps.day" && logical == "images/earth.png" {
                row.resolved_path = Some(relative(base, &canonical)?);
            } else {
                return Err(invalid(format!("{role}: linked dependency {logical}")));
            }
        }
        let mut file = xplanet_receipt_fs::open(&canonical)?;
        let before = xplanet_receipt_fs::identity(&file)?;
        let size = file.metadata()?.len();
        if size > MAX_FILE || self.total.checked_add(size).is_none_or(|n| n > MAX_TOTAL) {
            return Err(invalid(format!("{role}: dependency byte budget exceeded")));
        }
        let mut hash = Sha256::new();
        let mut count = 0u64;
        let mut buf = [0; 32 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > size {
                return Err(invalid("dependency changed while reading"));
            }
            hash.update(&buf[..n]);
        }
        if count != size
            || before != xplanet_receipt_fs::identity(&file)?
            || path.canonicalize()? != canonical
            || canonical.canonicalize()? != canonical
            || before != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(&canonical)?)?
        {
            return Err(invalid("dependency changed while reading"));
        }
        self.captured.push((path.to_owned(), canonical, before));
        self.total += size;
        row.sha256 = Some(format!("{:x}", hash.finalize()));
        row.size = Some(size);
        self.entries.push(row);
        Ok(true)
    }

    fn finish(self) -> io::Result<DependencyInventory> {
        for path in &self.absent {
            if !path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                return Err(invalid("optional dependency appeared while parsing"));
            }
        }
        for (logical, real, identity) in &self.captured {
            if logical.canonicalize()? != *real
                || real.canonicalize()? != *real
                || xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(real)?)? != *identity
            {
                return Err(invalid("dependency changed while parsing"));
            }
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
    scene_render::apply_marker_label_defaults(opts, &mut maps.marker_style);
    for (role, path, optional) in [
        ("maps.day", &assets.surface.day, false),
        ("maps.night", &assets.surface.night, true),
        ("maps.bump", &assets.surface.bump, true),
        ("maps.specular", &assets.surface.specular, true),
        (
            "maps.cloud",
            &assets.surface.cloud,
            !assets.surface.cloud_ssec,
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
    }
    for path in &scene.spice.0 {
        inv.add("spice.kernels", path, false)?;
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
    for path in &scene.sky_arc_paths {
        inv.add("layers.sky_arcs", path, false)?;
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
        for (body, style) in &maps.body_maps {
            let role = format!("system.{}.day", body.name().to_ascii_lowercase());
            if let Some(path) = &style.day {
                inv.add(&role, path, false)?;
            } else if !style.no_default_map {
                let path = render_asset(
                    opts,
                    "images",
                    Path::new(&format!("{}.jpg", body.name().to_ascii_lowercase())),
                );
                inv.add(&role, &path, true)?;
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
                        true,
                    )?;
                }
            }
            // Companion overlay sources are not representable in authored schema at this baseline.
            if !style.marker_files.is_empty()
                || !style.arc_files.is_empty()
                || !style.satellites.is_empty()
            {
                return Err(invalid("unbound secondary-body overlay dependencies"));
            }
        }
    } else if let Some(path) = &scene.star_map {
        inv.add("layers.stars", path, false)?;
    }
    for path in &assets.layers.arcs {
        inv.add("layers.arcs", path, true)?;
    }
    for (role, paths) in [
        ("layers.markers", &assets.layers.markers),
        ("layers.optional_markers", &assets.layers.optional_markers),
    ] {
        for path in paths {
            if !inv.add(role, path, true)? {
                continue;
            }
            let rows = markers::read_authored_markers_located(
                BufReader::new(
                    open_authored_overlay(path)?
                        .ok_or_else(|| invalid("marker dependency disappeared"))?,
                ),
                &palette,
                &maps.marker_style,
            )
            .map_err(|error| crate::records::locate_record_error(error, path, role))?;
            for row in rows {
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
                    overlay_image(
                        &mut inv,
                        opts,
                        "marker.image",
                        &row.value.marker.image,
                        false,
                    )
                    .map_err(|error| locate("image", error))?;
                }
                if let Some(label) = &row.value.label {
                    overlay_font(
                        &mut inv,
                        opts,
                        "marker.font",
                        label.font.as_deref(),
                        true,
                        false,
                    )
                    .map_err(|error| locate("font", error))?;
                }
                // The exact renderer preparation now owns all ordinary-row
                // decode, font, and timestamp checks. Inventory only selects
                // and stamps the files before that preparation.
                scene_render::prepare_located_marker(row, opts, path, role)?;
            }
        }
    }
    // Shared typed resolution is exactly the one used by Maps::parse.
    let mut known = BTreeMap::new();
    for source in &maps.satellite_files {
        inv.add("satellite.selector", &source.selector, false)?;
        let catalog = source
            .catalog
            .as_ref()
            .ok_or_else(|| invalid("missing satellite TLE/OMM companion"))?;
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
        if parsed.records.is_empty() {
            return Err(invalid("satellite catalog has no usable orbital records"));
        }
        for row in parsed.records {
            known.entry(row.id).or_insert(row);
        }
    }
    let defaults =
        scene_render::satellite_overlay_style(opts, maps.arc_style, maps.marker_style.color);
    for source in &maps.satellite_files {
        let report = crate::satellite_layers::read_selector(
            &source.selector,
            &known,
            &palette,
            &defaults,
            true,
            false,
        )?;
        if let Some(issue) = report.diagnostics.iter().find(|issue| issue.error) {
            return Err(invalid(format!(
                "satellite selector line {}: {}",
                issue.line, issue.message
            )));
        }
        for row in report.rows {
            if let Some(image) = row.image.as_deref().filter(|s| *s != "none") {
                overlay_image(&mut inv, opts, "satellite.image", Path::new(image), true)?;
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
        std::fs::write(&path, "new payload").unwrap();
        assert!(inv.finish().is_err());
        let missing = root.join("missing");
        let mut inv = Inventory::new(&root).unwrap();
        assert!(!inv.add("test", &missing, true).unwrap());
        std::fs::write(&missing, "new payload").unwrap();
        assert!(inv.finish().is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
