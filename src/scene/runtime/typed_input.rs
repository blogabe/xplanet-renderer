//! Contained input selection for strict typed readers. Runtime readers open
//! only the selected canonical regular file, never the authored symlink.
use super::{invalid, document::bundle_path};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(super) struct TypedInput {
    pub(super) role: &'static str,
    pub(super) logical: PathBuf,
    pub(super) selection: xplanet_receipt_fs::ContainedSelection,
    pub(super) optional: bool,
    root: PathBuf,
    /// Prepared records (sky arcs) must match the bytes actually parsed.
    pub(super) prepared: Option<(u64, String)>,
}

impl TypedInput {
    pub(super) fn select(root: &Path, value: &str, role: &'static str) -> io::Result<Self> {
        Self::select_kind(root, value, role, false)
    }

    pub(super) fn select_optional(
        root: &Path,
        value: &str,
        role: &'static str,
    ) -> io::Result<Self> {
        Self::select_kind(root, value, role, true)
    }

    fn select_kind(
        root: &Path,
        value: &str,
        role: &'static str,
        optional: bool,
    ) -> io::Result<Self> {
        let root = root.canonicalize()?;
        bundle_path(&root, value, role)?;
        // A Windows canonical root can have a verbatim prefix. Append portable
        // components natively, as the original authored sky-arc reader did.
        let mut logical = root.clone();
        logical.extend(value.split('/'));
        let selection = xplanet_receipt_fs::select_contained(&root, &logical, optional, true)
            .map_err(|error| invalid(format!("{role} {value}: {error}")))?;
        Ok(Self {
            role,
            logical,
            selection,
            optional,
            root,
            prepared: None,
        })
    }

    pub(super) fn resolved(&self) -> &Path {
        &self.selection.resolved
    }

    pub(super) fn recheck_selection(&self) -> io::Result<()> {
        let current =
            xplanet_receipt_fs::select_contained(&self.root, &self.logical, self.optional, true)
                .map_err(|error| invalid(format!("{}: {error}", self.role)))?;
        if current != self.selection {
            return Err(invalid(format!(
                "{}: selected path changed since preparation",
                self.role
            )));
        }
        Ok(())
    }

    pub(super) fn read_bytes(&self, limit: u64) -> io::Result<Vec<u8>> {
        self.recheck_selection()?;
        let mut file = xplanet_receipt_fs::open(self.resolved())?;
        let size = file.metadata()?.len();
        let identity = xplanet_receipt_fs::identity(&file)?;
        if size > limit {
            return Err(invalid(format!(
                "{}: file exceeds byte limit {limit}",
                self.role
            )));
        }
        let mut bytes = Vec::new();
        (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
        self.recheck_selection()?;
        if bytes.len() as u64 != size
            || identity != xplanet_receipt_fs::identity(&file)?
            || identity
                != xplanet_receipt_fs::identity(&xplanet_receipt_fs::open(self.resolved())?)?
        {
            return Err(invalid(format!(
                "{}: file changed while reading",
                self.role
            )));
        }
        Ok(bytes)
    }

    pub(super) fn remember_prepared(&mut self, bytes: &[u8]) {
        self.prepared = Some((bytes.len() as u64, format!("{:x}", Sha256::digest(bytes))));
    }

    pub(super) fn frame_stamp(&self) -> io::Result<Option<[u64; 8]>> {
        self.recheck_selection()?;
        if let Some((size, digest)) = &self.prepared {
            let bytes = self.read_bytes(*size)?;
            if bytes.len() as u64 != *size || format!("{:x}", Sha256::digest(&bytes)) != *digest {
                return Err(invalid(format!(
                    "{}: prepared file content changed",
                    self.role
                )));
            }
        }
        if !self.selection.present {
            return Ok(None);
        }
        let file = xplanet_receipt_fs::open(self.resolved())?;
        let identity = xplanet_receipt_fs::identity(&file)?;
        self.recheck_selection()?;
        Ok(Some(identity))
    }
}
