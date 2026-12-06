use super::MeshReference;
use crate::{FormatError, Result};

/// A mesh's folder, held open: references are opened beneath this handle, so a link swapped in
/// while the import runs cannot lead the read outside it.
pub(super) struct MeshFolder {
    handle: cap_std::fs::Dir,
    /// The folder with links resolved, to tell whether a reference stays inside it
    canonical: std::path::PathBuf,
}

impl MeshFolder {
    pub(super) fn open(dir: &std::path::Path) -> Option<MeshFolder> {
        let dir = if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir };
        let handle = cap_std::fs::Dir::open_ambient_dir(dir, cap_std::ambient_authority()).ok()?;
        Some(MeshFolder { handle, canonical: std::fs::canonicalize(dir).ok()? })
    }

    /// `rel` (already checked by [`super::below`]), or Outside when, once symbolic links and junctions
    /// are followed, it is not inside the folder: `below` only looks at the text of the path, so a
    /// link in the folder could otherwise lead to any file.
    ///
    /// Limit: a HARD link is an ordinary directory entry, so a hard link in the folder to a file
    /// outside it looks like a file inside it and is read. Telling them apart needs the link count,
    /// which std offers only on Unix (and a count above one is also what legitimate files can have);
    /// we don't use `unsafe`, so it is not checked. Making a hard link needs write access to the
    /// folder and read access to the target.
    pub(super) fn read(&self, rel: &str, limit: u64) -> Result<MeshReference> {
        let Ok(file) = std::fs::canonicalize(self.canonical.join(rel)) else { return Ok(MeshReference::Missing) };
        let Ok(inside) = file.strip_prefix(&self.canonical) else { return Ok(MeshReference::Outside) };
        if !std::fs::metadata(&file).is_ok_and(|meta| meta.is_file()) {
            return Ok(MeshReference::Missing);
        }

        // Opened beneath the held folder: a link swapped in since the check cannot lead out of it
        let opened = match self.handle.open(inside) {
            Ok(opened) => opened.into_std(),
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return Ok(MeshReference::Outside),
            Err(_) => return Ok(MeshReference::Missing),
        };
        let Ok(meta) = opened.metadata() else { return Ok(MeshReference::Missing) };
        if !meta.is_file() {
            return Ok(MeshReference::Missing);
        }

        if meta.len() > limit {
            return Err(FormatError::TooLarge(format!("{rel} exceeds the remaining Max RAM for file work allowance")));
        }

        Ok(crate::read_whole(opened, meta.len(), &file).map_or_else(|error| MeshReference::Failed(error.to_string()), MeshReference::Read))
    }
}
