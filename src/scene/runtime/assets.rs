//! Ordered packaged and user asset lookup, with bounded input decoding.

use super::*;
use crate::image::resample::SampleSpace;

// Resolve from the real binary: Unix packages use bin/, portable ZIPs do not.
/// Resolve the packaged asset directory beside the running renderer.
#[doc(hidden)]
pub fn installed_share() -> io::Result<PathBuf> {
    let executable = std::env::current_exe()?.canonicalize()?;
    let parent = executable
        .parent()
        .ok_or_else(|| invalid("cannot locate the installed data directory"))?;
    let package = if parent.file_name().is_some_and(|name| name == "bin") {
        parent
            .parent()
            .ok_or_else(|| invalid("cannot locate the installed data directory"))?
    } else {
        parent
    };
    Ok(package.join("share/xplanet"))
}

// A missing stock reference may use its installed counterpart. Never mask
// an existing local entry (even a broken link) or follow a linked share asset.
pub(super) fn installed_stock_fallback(root: &Path, relative: &str) -> Option<PathBuf> {
    let components: &[&str] = match relative {
        "rgb.txt" => &["rgb.txt"],
        "fonts/FreeMonoBold.ttf" => &["fonts", "FreeMonoBold.ttf"],
        _ => return None,
    };
    let mut local = root.to_owned();
    for (index, component) in components.iter().enumerate() {
        local.push(component);
        match local.symlink_metadata() {
            Ok(meta) if index + 1 < components.len() && meta.is_dir() => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            _ => return None,
        }
    }
    let candidate = installed_share().ok()?.join(relative);
    (candidate.canonicalize().ok()? == candidate && candidate.is_file()).then_some(candidate)
}

pub(super) fn add_packaged_data_root(roots: &mut Vec<PathBuf>) {
    let package = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent().map(|dir| dir.join("share/xplanet")));
    if let Some(package) = package.filter(|dir| dir.is_dir()) {
        roots.insert(0, package);
    }
}

pub(super) fn asset_stems(root: &[PathBuf], category: &str, name: &Path) -> Vec<PathBuf> {
    let mut list = vec![name.to_owned()];
    if !name.is_absolute() {
        for dir in root.iter().rev() {
            list.push(dir.join(name));
            if !category.is_empty() {
                list.push(dir.join(category).join(name));
            }
        }
    }
    list
}

pub(super) fn resolve(root: &[PathBuf], category: &str, file: &Path) -> PathBuf {
    let list = asset_stems(root, category, file);
    list.iter()
        .find(|p| p.is_file())
        .cloned()
        .unwrap_or_else(|| {
            list.into_iter()
                .next_back()
                .expect("at least one candidate")
        })
}

// Implicit assets in authored scenes must not depend on the process's
// working directory. Compatibility command lookup retains its old order.
pub(super) fn render_asset(opts: &Options, category: &str, name: &Path) -> PathBuf {
    if name.is_absolute() || opts.scene.declared_assets.is_none() {
        return resolve(&opts.search, category, name);
    }
    authored_asset(&opts.search[0], category, name)
}

pub(super) fn authored_asset(root: &Path, category: &str, name: &Path) -> PathBuf {
    let from_project = [root.join(name), root.join(category).join(name)];
    for candidate in &from_project {
        match candidate.symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return candidate.clone(),
        }
    }
    if let Ok(package) = installed_share() {
        for candidate in [package.join(name), package.join(category).join(name)] {
            if candidate
                .canonicalize()
                .is_ok_and(|canonical| canonical == candidate)
                && candidate.is_file()
            {
                return candidate;
            }
        }
    }
    from_project[1].clone()
}

/// The exact logical day selection, including a missing implicit candidate.
/// Validation and dependency collection must not silently choose another file.
pub(super) fn body_day_path(root: &Path, body: SceneBody, style: &BodyMap) -> Option<PathBuf> {
    if let Some(path) = &style.day {
        return Some(path.clone());
    }
    if style.no_default_map {
        return None;
    }
    Some(authored_asset(
        root,
        "images",
        Path::new(&format!("{}.jpg", body.name().to_ascii_lowercase())),
    ))
}

/// Explicit body-scoped assets may use contained project links, but never
/// external links. Installed fallback data retains its no-link contract.
pub(super) fn checked_body_asset(root: &Path, path: &Path, optional: bool) -> io::Result<bool> {
    let share = installed_share().ok();
    let (base, allow_links) = if path.starts_with(root) {
        (root, true)
    } else if let Some(base) = share.as_ref().filter(|base| path.starts_with(base)) {
        (base.as_path(), false)
    } else {
        return Err(invalid(
            "body asset escapes its project or installed data root",
        ));
    };
    Ok(xplanet_receipt_fs::select_contained(base, path, optional, allow_links)?.present)
}

pub(super) fn selected_body_day(
    root: &Path,
    body: SceneBody,
    style: &BodyMap,
) -> io::Result<Option<PathBuf>> {
    let Some(path) = body_day_path(root, body, style) else {
        return Ok(None);
    };
    if style.day.is_none() {
        // The original authored 2.2.4 implicit companion lookup follows
        // regular file and directory links, even outside the project. Its
        // missing/dangling implicit name falls back to the body color. The
        // static inventory separately refuses unsafe selections.
        return Ok(path.is_file().then_some(path));
    }
    Ok(checked_body_asset(root, &path, false)?.then_some(path))
}

pub(super) fn bundled_marker_asset(
    root: &[PathBuf],
    category: &str,
    file: &Path,
) -> io::Result<PathBuf> {
    bundled_marker_selection(root, category, file).map(|(_, resolved)| resolved)
}

// The native inventory needs the actual selected logical file as well as
// the existing canonical target used by annotation reads.
pub(super) fn bundled_marker_selection(
    root: &[PathBuf],
    category: &str,
    file: &Path,
) -> io::Result<(PathBuf, PathBuf)> {
    let [directory] = root else {
        return Err(invalid("expected a single scene directory"));
    };
    let relative = file
        .to_str()
        .ok_or_else(|| invalid("non-UTF-8 marker asset"))?;
    let direct = PathBuf::from(super::document::bundle_path(
        directory,
        relative,
        "marker asset",
    )?);
    let fallback = directory.join(category).join(relative);
    let boundary = directory.canonicalize()?;
    for path in [direct, fallback] {
        let selected = xplanet_receipt_fs::select_contained(&boundary, &path, true, true).map_err(
            |error| {
                if error.to_string().contains("outside its declared root") {
                    invalid(format!(
                        "marker asset {} must remain inside the scene directory",
                        file.display()
                    ))
                } else {
                    invalid(format!("marker asset {}: {error}", file.display()))
                }
            },
        )?;
        if selected.present {
            return Ok((path, selected.resolved));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("cannot resolve marker asset {}", file.display()),
    ))
}

#[cfg(feature = "freetype-text")]
pub(super) fn authored_marker_font(root: &[PathBuf], path: &Path) -> io::Result<PathBuf> {
    match bundled_marker_asset(root, "fonts", path) {
        Ok(local) => Ok(local),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && matches!(
                    path.to_str(),
                    Some("FreeMonoBold.ttf" | "fonts/FreeMonoBold.ttf")
                ) =>
        {
            let [directory] = root else { return Err(error) };
            // Marker records may use either form. A missing bare name
            // must not hide an existing or dangling root override.
            if path == Path::new("FreeMonoBold.ttf")
                && !directory
                    .join(path)
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                return Err(error);
            }
            installed_stock_fallback(directory, "fonts/FreeMonoBold.ttf").ok_or(error)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn load_palette(roots: &[PathBuf]) -> io::Result<Palette> {
    match File::open(resolve(roots, "", Path::new("rgb.txt"))) {
        Ok(file) => Palette::read(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Palette::default()),
        Err(error) => Err(error),
    }
}

// Check the canonical target so a local symlink cannot escape the bundle.
// Only the exact missing stock reference may use the installed palette.
pub(super) fn load_scene_palette(
    roots: &[PathBuf],
    declared: Option<&SceneAssets>,
) -> io::Result<Palette> {
    let Some(assets) = declared else {
        return load_palette(roots);
    };
    let Some(logical) = &assets.palette else {
        return Ok(Palette::authored_default());
    };
    let load = || {
        let root = roots
            .first()
            .ok_or_else(|| invalid("missing authored scene directory"))?;
        let bundle = root.canonicalize()?;
        let installed = (logical == &root.join("rgb.txt"))
            .then(|| installed_stock_fallback(&bundle, "rgb.txt"))
            .flatten();
        let file_path = if let Some(installed) = installed {
            installed
        } else {
            let local = logical.canonicalize()?;
            if !local.starts_with(&bundle) {
                return Err(invalid(
                    "the scene palette resolves outside the scene directory",
                ));
            }
            local
        };
        Palette::read_authored(xplanet_receipt_fs::open_regular_data(&file_path)?)
    };
    load().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("palette {}: {error}", logical.display()),
        )
    })
}

pub(super) fn resolve_companion(root: &[PathBuf], category: &str, stem: &Path) -> Option<PathBuf> {
    asset_stems(root, category, stem)
        .into_iter()
        .find_map(|stem| {
            [".tle", ".omm.csv"]
                .into_iter()
                .map(|suffix| {
                    let mut p = stem.as_os_str().to_owned();
                    p.push(suffix);
                    PathBuf::from(p)
                })
                .find(|p| p.is_file())
        })
}

pub(super) fn resolve_satellite_sources(
    roots: &[PathBuf],
    stems: &[PathBuf],
) -> Vec<crate::satellite_layers::Source> {
    stems
        .iter()
        .map(|stem| crate::satellite_layers::Source {
            selector: resolve(roots, "satellites", stem),
            catalog: resolve_companion(roots, "satellites", stem),
        })
        .collect()
}

pub(super) fn read_surface(path: &Path, target: Option<(u32, u32)>) -> io::Result<RgbImage> {
    let input = open_image(path)?;
    decode_surface(input, path, target, MAX_TEXTURE_BYTES)
}

pub(super) fn read_surface_area(
    path: &Path,
    target: (u32, u32),
    space: SampleSpace,
) -> io::Result<RgbImage> {
    decode_map(
        open_image(path)?,
        path,
        Some(target),
        Some(space),
        MAX_TEXTURE_BYTES,
    )
}

pub(super) fn resize_surface(
    image: &RgbImage,
    target: (u32, u32),
    quality: crate::raster::MapQuality,
    space: SampleSpace,
    rounding: Rounding,
) -> Option<RgbImage> {
    match quality {
        crate::raster::MapQuality::Legacy => {
            image.resized_legacy(target.0, target.1, rounding, MAX_TEXTURE_BYTES)
        }
        crate::raster::MapQuality::Linear => {
            image.resized_area(target.0, target.1, MAX_TEXTURE_BYTES, space)
        }
    }
}

pub(super) fn open_image(path: &Path) -> io::Result<BufReader<File>> {
    Ok(BufReader::new(
        xplanet_receipt_fs::open_regular_data(path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?,
    ))
}

pub(super) fn decode_surface(
    input: impl BufRead + std::io::Seek,
    path: &Path,
    target: Option<(u32, u32)>,
    budget: usize,
) -> io::Result<RgbImage> {
    decode_map(input, path, target, None, budget)
}

/// How a layer is fitted to the day map.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct LayerFit {
    pub(super) size: (u32, u32),
    /// Filter by area in this space instead of the legacy bilinear resize.
    pub(super) area: Option<SampleSpace>,
    pub(super) rounding: Rounding,
}

/// A decoded surface map, at the requested size when a fit was given.
#[derive(Clone)]
pub(super) struct LoadedMap {
    pub(super) image: RgbImage,
    /// The stored map differs in size from the day map, beyond the exact
    /// reductions that decoders perform without a diagnostic.
    pub(super) resized: bool,
}

pub(super) fn load_map(
    mut input: impl BufRead + std::io::Seek,
    path: &Path,
    fit: Option<LayerFit>,
) -> io::Result<LoadedMap> {
    let Some(LayerFit {
        size,
        area,
        rounding,
    }) = fit
    else {
        return Ok(LoadedMap {
            image: decode_map(input, path, None, None, MAX_TEXTURE_BYTES)?,
            resized: false,
        });
    };
    let mut signature = [0; 4];
    input.read_exact(&mut signature)?;
    input.rewind()?;
    let (image, resized) = if area.is_none() && signature == *b"\x89PNG" {
        crate::png_codec::read_map_layer(input, size, rounding, MAX_TEXTURE_BYTES)?
    } else {
        (
            decode_map(input, path, Some(size), area, MAX_TEXTURE_BYTES)?,
            false,
        )
    };
    if image.dimensions() == size {
        return Ok(LoadedMap { image, resized });
    }
    let fitted = match area {
        None => image.resized_legacy(size.0, size.1, rounding, MAX_TEXTURE_BYTES),
        Some(space) => image.resized_area(size.0, size.1, MAX_TEXTURE_BYTES, space),
    };
    Ok(LoadedMap {
        image: fitted.ok_or_else(|| invalid("could not resize layer"))?,
        resized: true,
    })
}

/// The declared size of a map, if it can be read without decoding the map.
/// This only allows layers to start decoding early; it is not a validation.
pub(super) fn map_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut input = open_image(path).ok()?;
    let mut signature = [0; 4];
    input.read_exact(&mut signature).ok()?;
    std::io::Seek::rewind(&mut input).ok()?;
    match signature {
        [0x89, b'P', b'N', b'G'] => crate::png_codec::dimensions(input),
        #[cfg(feature = "tiff-codec")]
        [b'I', b'I', 42, 0] | [b'M', b'M', 0, 42] => crate::surface_codecs::tiff_dimensions(input),
        #[cfg(feature = "jpeg-turbo-codec")]
        [0xff, 0xd8, _, _] => crate::surface_codecs::jpeg_dimensions(input),
        _ => None,
    }
}

pub(super) fn decode_map(
    mut input: impl BufRead + std::io::Seek,
    path: &Path,
    target: Option<(u32, u32)>,
    space: Option<SampleSpace>,
    budget: usize,
) -> io::Result<RgbImage> {
    let mut signature = [0; 4];
    input.read_exact(&mut signature)?;
    input.rewind()?;
    match signature {
        [0x89, b'P', b'N', b'G'] => match target.zip(space) {
            Some((target, space)) => crate::png_codec::read_map_area(input, target, space, budget),
            None => read_map_rgb(input, target, budget),
        },
        #[cfg(feature = "gif-codec")]
        [b'G', b'I', b'F', b'8'] => {
            crate::gif_codec::read_map(input, if space.is_none() { target } else { None }, budget)
        }
        #[cfg(feature = "pnm-codec")]
        [b'P', b'1'..=b'6', separator, _] if separator.is_ascii_whitespace() => {
            match target.zip(space) {
                Some((target, space)) => crate::pnm_codec::read_area(input, target, space, budget),
                None => crate::pnm_codec::read_rgb(input, budget),
            }
        }
        #[cfg(feature = "tiff-codec")]
        [b'I', b'I', 42, 0] | [b'M', b'M', 0, 42] => match target.zip(space) {
            Some((target, space)) => {
                crate::surface_codecs::read_tiff_area(input, target, space, budget)
            }
            None => crate::surface_codecs::read_tiff_rgb(input, budget),
        },
        #[cfg(feature = "jpeg-turbo-codec")]
        [0xff, 0xd8, _, _] => crate::surface_codecs::read_jpeg_rgb(input, budget),
        _ => Err(invalid(format!(
            "unsupported or disabled map codec: {}",
            path.display()
        ))),
    }
}

/// An absent authored ground overlay is not a scene failure. Broken
/// links, special files, and other I/O failures are distinct from absence.
pub(super) fn open_authored_overlay(path: &Path) -> io::Result<Option<File>> {
    match xplanet_receipt_fs::open_regular_data(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // The leaf and all missing ancestors must really be absent.
            // In particular, an existing symlink with a missing target
            // must not silently turn into a skipped overlay.
            for (index, candidate) in path.ancestors().enumerate() {
                match candidate.symlink_metadata() {
                    Err(missing) if missing.kind() == io::ErrorKind::NotFound => continue,
                    Err(_) => return Err(invalid(format!("overlay {} is unresolved or inaccessible",path.display()))),
                    Ok(meta) if meta.is_symlink() => {
                        candidate.metadata().map_err(|_| {
                            invalid(format!("overlay link {} is dangling, cyclic or unresolved",candidate.display()))
                        })?;
                        if index == 0 {
                            // The file appeared during the check; retry the
                            // normal regular-file open rather than skip it.
                            return xplanet_receipt_fs::open_regular_data(path).map(Some);
                        }
                        return Ok(None);
                    }
                    Ok(_) if index == 0 => {
                        return xplanet_receipt_fs::open_regular_data(path).map(Some);
                    }
                    Ok(_) => return Ok(None),
                }
            }
            Ok(None)
        }
        Err(_) => Err(invalid(format!("overlay {} could not be opened as a regular file; check for unresolved links or access",path.display()))),
    }
}
