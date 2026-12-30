//! Versioned native Configurator review/verification. Never alters selections.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

const RECEIPT_LIMIT: u64 = 16 * 1024;
const SOURCE_LIMIT: u64 = 1024 * 1024;
const BINARY_LIMIT: u64 = 256 * 1024 * 1024;
const KERNEL_LIMIT: u64 = 128 * 1024 * 1024;
const SELECTOR: &str = "config/desktop-v2.scene";
const SCHEMA: u8 = 4;
const LEGACY_SCHEMA: u8 = 3;

/// The deployed v1 protocol binds scene/binary/kernels only; v2 explicitly
/// negotiates a native static dependency snapshot. Never infer a downgrade
/// from the receipt, a missing field, a failed inventory, or the renderer version.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Legacy,
    Native,
}

impl Protocol {
    fn schema(self) -> u8 {
        match self {
            Self::Legacy => LEGACY_SCHEMA,
            Self::Native => SCHEMA,
        }
    }

    fn usage(self) -> &'static str {
        match self {
            Self::Legacy => "expected --toml-handoff-v1 review|verify|verify-review PROJECT_ROOT",
            Self::Native => {
                "expected --toml-handoff-v2 review|dependencies|verify|verify-review PROJECT_ROOT"
            }
        }
    }
}
const INVALID: &str =
    "Invalid TOML handoff receipt; review and explicitly Apply again. No custom fallback.";
const STALE: &str = "Stale TOML Configurator review: renderer or scene changed. Review and explicitly Apply again. No custom fallback.";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stamp {
    sha256: String,
    size: u64,
    identity: [u64; 8],
}

// File identity is checked during capture, not saved as part of the scene
// review. An editor's atomic save of identical bytes need not change approval.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneStamp {
    sha256: String,
    size: u64,
}

impl From<Stamp> for SceneStamp {
    fn from(stamp: Stamp) -> Self {
        Self {
            sha256: stamp.sha256,
            size: stamp.size,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema: u8,
    root: String,
    scene: String,
    renderer: String,
    source: SceneStamp,
    binary: Stamp,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kernels: Vec<Stamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dependencies: Option<InventoryStamp>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryStamp {
    schema_version: u8,
    count: usize,
    total_bytes: u64,
    sha256: String,
}
impl From<&xplanet_renderer::DependencyInventory> for InventoryStamp {
    fn from(report: &xplanet_renderer::DependencyInventory) -> Self {
        Self {
            schema_version: report.schema_version,
            count: report.count,
            total_bytes: report.total_bytes,
            sha256: report.sha256.clone(),
        }
    }
}

fn error(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

// Stable reason tags for the resolver; old CLI diagnostics remain unchanged.
#[derive(Debug)]
struct ReviewIssue {
    reason: &'static str,
    message: String,
}

impl std::fmt::Display for ReviewIssue {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

impl std::error::Error for ReviewIssue {}

fn review_error(reason: &'static str, message: impl Into<String>) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        ReviewIssue {
            reason,
            message: message.into(),
        },
    )
}

pub(crate) fn review_reason(error: &io::Error) -> &'static str {
    error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<ReviewIssue>())
        .map_or("verification_failed", |issue| issue.reason)
}

fn clean(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_control)
}

fn name(path: &Path) -> io::Result<String> {
    path.to_str()
        .filter(|s| clean(s))
        .map(str::to_owned)
        .ok_or_else(|| error("expected a printable UTF-8 path"))
}

fn real(path: &Path) -> io::Result<()> {
    if path.canonicalize()? != path {
        return Err(error("linked or noncanonical receipt path"));
    }
    Ok(())
}

fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn check_mode(root: &Path) -> io::Result<()> {
    let config = root.join("config");
    real(&config)?;
    if !config.is_dir()
        || !(present(&config.join("xplanet.toml"))? || present(&config.join("launcher.toml"))?)
    {
        return Err(error(
            "A real project config directory and v2 TOML settings are required.",
        ));
    }
    if present(&config.join("desktop.scene"))? {
        return Err(error(
            "Clear the legacy Configurator selection before using TOML.",
        ));
    }
    Ok(())
}

fn scene_path(root: &Path, relative: &str) -> io::Result<PathBuf> {
    let local = Path::new(relative);
    if !clean(relative)
        || relative.contains(['\\', ':'])
        || relative.split('/').any(|p| matches!(p, "" | "." | ".."))
        || !local
            .components()
            .all(|p| matches!(p, Component::Normal(_)))
        || local.extension().is_none_or(|s| s != "toml")
        || local.starts_with(".state")
        || local == Path::new("config/launcher.toml")
    {
        return Err(error(
            "Choose a saved checkout TOML scene, not project policy or state.",
        ));
    }
    let scene = root.join(local);
    real(&scene)?;
    Ok(scene)
}

fn capture(path: &Path, limit: u64, keep: bool) -> io::Result<(Stamp, Vec<u8>)> {
    real(path)?;
    let mut f = xplanet_receipt_fs::open(path)?;
    let size = f.metadata()?.len();
    let before = xplanet_receipt_fs::identity(&f)?;
    if size > limit {
        return Err(error("handoff input exceeds its size limit"));
    }
    let mut digest = Sha256::new();
    let mut bytes = Vec::new();
    let mut buf = [0; 32 * 1024];
    let mut count = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > size {
            return Err(error("handoff input changed while reading"));
        }
        digest.update(&buf[..n]);
        if keep {
            bytes.extend(&buf[..n]);
        }
    }
    real(path)?;
    if size != count
        || before != xplanet_receipt_fs::identity(&f)?
        || before != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(path)?)?
    {
        return Err(error("handoff input changed while reading"));
    }
    Ok((
        Stamp {
            sha256: format!("{:x}", digest.finalize()),
            size,
            identity: before,
        },
        bytes,
    ))
}

fn encode(record: &Receipt) -> io::Result<Vec<u8>> {
    let mut raw = serde_json::to_vec(record)?;
    raw.push(b'\n');
    if raw.len() as u64 > RECEIPT_LIMIT {
        return Err(error("handoff receipt exceeds its size limit"));
    }
    Ok(raw)
}

fn decode(protocol: Protocol, raw: &[u8]) -> io::Result<Receipt> {
    let invalid = || review_error("invalid_receipt", INVALID);
    let record: Receipt = serde_json::from_slice(raw).map_err(|_| invalid())?;
    if record.schema != protocol.schema()
        || (record.schema == SCHEMA) != record.dependencies.is_some()
        || encode(&record)? != raw
    {
        return Err(invalid());
    }
    Ok(record)
}

fn verification_error(reason: &'static str, stage: &str, cause: io::Error) -> io::Error {
    review_error(reason, format!("{STALE} Could not verify {stage}: {cause}"))
}

fn verify(protocol: Protocol, root: &Path, binary: &Path, raw: &[u8]) -> io::Result<PathBuf> {
    let receipt = decode(protocol, raw)?;
    if receipt.root != name(root)? || receipt.renderer != name(binary)? {
        return Err(review_error("stale_review", STALE));
    }

    let scene = scene_path(root, &receipt.scene)
        .map_err(|cause| verification_error("scene_path", "the saved scene path", cause))?;
    let (source, bytes) = capture(&scene, SOURCE_LIMIT, true)
        .map_err(|cause| verification_error("scene_contents", "the saved scene contents", cause))?;
    if receipt.source != SceneStamp::from(source) {
        return Err(review_error("stale_review", STALE));
    }
    let (executable, _) = capture(binary, BINARY_LIMIT, false).map_err(|cause| {
        verification_error("renderer_executable", "the renderer executable", cause)
    })?;
    if receipt.binary != executable {
        return Err(review_error("stale_review", STALE));
    }
    let document = xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &scene, root)
        .map_err(|cause| {
            verification_error(
                "scene_dependencies",
                "the scene and its dependencies",
                cause,
            )
        })?;
    let kernels = capture_kernels(&document).map_err(|cause| {
        verification_error("spice_kernels", "the referenced SPICE kernels", cause)
    })?;
    if receipt.kernels != kernels {
        return Err(review_error("stale_review", STALE));
    }
    // Published 2.2.4 v1 never inspected or bound ordinary assets at
    // verification. Keep that contract even when the new inventory would
    // reject a link or mutable asset; callers must opt in to v2 explicitly.
    if protocol == Protocol::Legacy {
        return Ok(scene);
    }
    let dependencies = document
        .dependency_inventory()
        .map_err(|cause| verification_error("native_dependencies", "native dependencies", cause))?;
    if receipt.dependencies.as_ref() != Some(&InventoryStamp::from(&dependencies)) {
        return Err(review_error(
            "native_dependencies",
            format!("{STALE} Native dependencies changed."),
        ));
    }
    // Re-load and resolve from identical source bytes to detect dependency
    // changes during compilation, parser inspection, and hashing.
    let again = xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &scene, root)
        .and_then(|doc| doc.dependency_inventory())
        .map_err(|cause| {
            verification_error(
                "native_dependencies",
                "native dependencies on recheck",
                cause,
            )
        })?;
    if again != dependencies
        || SceneStamp::from(capture(&scene, SOURCE_LIMIT, false)?.0) != receipt.source
    {
        return Err(review_error(
            "native_dependencies",
            format!("{STALE} Native dependencies changed during verification."),
        ));
    }
    Ok(scene)
}

fn verify_selection(
    root: &Path,
    binary: &Path,
    select_protocol: impl FnOnce(&[u8]) -> io::Result<Protocol>,
) -> io::Result<(PathBuf, String)> {
    let selector = root.join(SELECTOR);
    let (identity, raw) = capture(&selector, RECEIPT_LIMIT, true)
        .map_err(|_| review_error("invalid_receipt", INVALID))?;
    let scene = verify(select_protocol(&raw)?, root, binary, &raw)?;
    let (after, _) = capture(&selector, RECEIPT_LIMIT, false)
        .map_err(|_| review_error("invalid_receipt", INVALID))?;
    if after != identity {
        return Err(review_error(
            "selection_changed",
            "TOML selection changed during startup. Retry explicitly.",
        ));
    }
    Ok((scene, identity.sha256))
}

/// Select the protocol from the actual receipt schema, never by fallback.
/// Explicit v1/v2 CLI callers continue to require their chosen schema.
pub(crate) fn resolve_selection(root: &Path, binary: &Path) -> io::Result<(PathBuf, String)> {
    check_mode(root)?;
    verify_selection(root, binary, |raw| {
        let wire: serde_json::Value =
            serde_json::from_slice(raw).map_err(|_| review_error("invalid_receipt", INVALID))?;
        match wire.get("schema").and_then(serde_json::Value::as_u64) {
            Some(3) => Ok(Protocol::Legacy),
            Some(4) => Ok(Protocol::Native),
            _ => Err(review_error("invalid_receipt", INVALID)),
        }
    })
}

fn capture_kernels(document: &xplanet_renderer::SceneDocument) -> io::Result<Vec<Stamp>> {
    document
        .spice_kernel_paths()
        .iter()
        .map(|path| capture(path, KERNEL_LIMIT, false).map(|(stamp, _)| stamp))
        .collect()
}

pub fn run(protocol: Protocol, args: &[String], mut out: impl Write) -> io::Result<bool> {
    let [operation, root, rest @ ..] = args else {
        return Err(error(protocol.usage()));
    };
    let root = Path::new(root).canonicalize()?;
    check_mode(&root)?;
    let binary = env::current_exe()?.canonicalize()?;
    match (operation.as_str(), rest) {
        ("dependencies", [relative]) if protocol == Protocol::Native => {
            let scene = scene_path(&root, relative)?;
            let (source, bytes) = capture(&scene, SOURCE_LIMIT, true)?;
            let document =
                xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &scene, &root)?;
            let report = document.dependency_inventory()?;
            let mut diagnostics = Vec::new();
            if !document.validate(&mut diagnostics)? {
                return Err(error(format!(
                    "Renderer rejected TOML scene: {}",
                    String::from_utf8_lossy(&diagnostics)
                )));
            }
            let again =
                xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &scene, &root)?
                    .dependency_inventory()?;
            if report != again || capture(&scene, SOURCE_LIMIT, false)?.0 != source {
                return Err(error("Native dependencies changed during inventory."));
            }
            serde_json::to_writer(&mut out, &report)?;
            writeln!(out)?;
        }
        ("review", [relative]) => {
            let scene = scene_path(&root, relative)?;
            let (source, bytes) = capture(&scene, SOURCE_LIMIT, true)?;
            let executable = capture(&binary, BINARY_LIMIT, false)?.0;
            let document =
                xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &scene, &root)?;
            if !document.has_fixed_clock() {
                return Err(error("a reviewed desktop snapshot requires clock.utc"));
            }
            let kernels = capture_kernels(&document)?;
            let dependencies = (protocol == Protocol::Native)
                .then(|| document.dependency_inventory())
                .transpose()?;
            let mut diagnostics = Vec::new();
            if !document.validate(&mut diagnostics)? {
                return Err(error(format!(
                    "Renderer rejected TOML scene: {}",
                    String::from_utf8_lossy(&diagnostics)
                )));
            }
            let receipt = encode(&Receipt {
                schema: protocol.schema(),
                root: name(&root)?,
                scene: relative.clone(),
                renderer: name(&binary)?,
                source: source.into(),
                binary: executable,
                kernels,
                dependencies: dependencies.as_ref().map(InventoryStamp::from),
            })?;
            verify(protocol, &root, &binary, &receipt)?;
            out.write_all(&receipt)?;
        }
        ("verify-review", []) => {
            let mut raw = Vec::new();
            io::stdin()
                .lock()
                .take(RECEIPT_LIMIT + 1)
                .read_to_end(&mut raw)?;
            if raw.len() as u64 > RECEIPT_LIMIT {
                return Err(error(INVALID));
            }
            writeln!(out, "{}", name(&verify(protocol, &root, &binary, &raw)?)?)?;
        }
        ("verify", []) => {
            let (scene, _) = verify_selection(&root, &binary, |_| Ok(protocol))?;
            writeln!(out, "{}", name(&scene)?)?;
        }
        _ => {
            return Err(error(protocol.usage()));
        }
    }
    Ok(true)
}

/// Snapshot inventory independent of desktop config/selection. The existing
/// authoring CLI chooses the format using the anchor path and accepts the
/// same saved document or draft bytes.
pub fn run_scene_dependencies(args: &[String], mut out: impl Write) -> io::Result<bool> {
    let [scene_flag, path, root_flag, root, tail @ ..] = args else {
        return Err(error(
            "expected --scene-dependencies-v1 --scene PATH --project-root ROOT [--stdin]",
        ));
    };
    if scene_flag != "--scene"
        || root_flag != "--project-root"
        || !(tail.is_empty() || tail == ["--stdin"])
    {
        return Err(error(
            "expected --scene-dependencies-v1 --scene PATH --project-root ROOT [--stdin]",
        ));
    }
    let root = Path::new(root).canonicalize()?;
    let path = Path::new(path);
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml") || ext.eq_ignore_ascii_case("json"))
    {
        return Err(error(
            "dependency inventory needs a TOML or JSON scene anchor",
        ));
    }
    let (path, source, bytes) = if tail.is_empty() {
        let path = path.canonicalize()?;
        if !path.starts_with(&root) {
            return Err(error("scene dependency anchor must be inside its project"));
        }
        let (source, bytes) = capture(&path, SOURCE_LIMIT, true)?;
        (path, Some(source), bytes)
    } else {
        let mut bytes = Vec::new();
        io::stdin()
            .lock()
            .take(SOURCE_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > SOURCE_LIMIT {
            return Err(error("scene dependency draft exceeds 1 MiB"));
        }
        (std::path::absolute(path)?, None, bytes)
    };
    let document = xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &path, &root)?;
    let report = document.dependency_inventory()?;
    let mut diagnostics = Vec::new();
    if !document.validate(&mut diagnostics)? {
        return Err(error(format!(
            "Renderer rejected scene: {}",
            String::from_utf8_lossy(&diagnostics)
        )));
    }
    let again = xplanet_renderer::SceneDocument::read_in_project(&bytes[..], &path, &root)?
        .dependency_inventory()?;
    if report != again
        || source.is_some_and(|stamp| {
            !capture(&path, SOURCE_LIMIT, false).is_ok_and(|(new, _)| new == stamp)
        })
    {
        return Err(error("Native dependencies changed during inventory."));
    }
    serde_json::to_writer(&mut out, &report)?;
    writeln!(out)?;
    Ok(true)
}

#[cfg(test)]
#[path = "toml_handoff_tests.rs"]
mod tests;
