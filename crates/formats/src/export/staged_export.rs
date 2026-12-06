use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use super::{ExportedFile, check_export_file_name, claim_path, create_export_folders};
use crate::content_print::ContentPrint;
use crate::{BATCH_LOCK, BatchRoot, FormatError, Result, StagedFile, create_temp_with_mode, publish_staged};

/// An export written a file at a time. [`stage`](Self::stage) writes each file under a temporary
/// name as it is encoded, so the caller can drop its bytes; [`publish`](Self::publish) renames all
/// of them into place together, like [`crate::write_batch_atomic`]: a failure before that leaves
/// nothing behind, and a failed rename rolls the earlier ones back.
pub struct StagedExport {
    root: cap_std::fs::Dir,
    dir: PathBuf,
    /// The claimed names of the staged files and of their folders (`claim_path`)
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
    /// Every name a temporary file or a backup must avoid
    reserved: HashSet<PathBuf>,
    /// Per staged file: its temporary path, its path inside `dir` and what it holds
    staged: Vec<(PathBuf, PathBuf, ContentPrint)>,
}

impl StagedExport {
    /// Stage into `dir`, which is created if missing
    pub fn new(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let root = cap_std::fs::Dir::open_ambient_dir(dir, cap_std::ambient_authority())?;

        Ok(Self::in_dir(root, dir))
    }

    /// Stage beneath an already authorized directory handle. `dir` labels the returned paths.
    pub fn in_dir(root: cap_std::fs::Dir, dir: &Path) -> Self {
        Self { root, dir: dir.to_path_buf(), files: BTreeSet::new(), folders: BTreeSet::new(), reserved: HashSet::new(), staged: Vec::new() }
    }

    /// Write `file` under a temporary name; its name must be a file name or a relative path that
    /// no other staged file uses as a folder (or the other way round)
    pub fn stage(&mut self, file: &ExportedFile) -> Result<()> {
        check_export_file_name(&file.name)?;
        claim_path(&mut self.files, &mut self.folders, &file.name)?;

        let target = PathBuf::from(&file.name);
        let root = BatchRoot::Dir(&self.root);
        if root.is_dir(&target) {
            return Err(FormatError::Io(std::io::Error::other(format!("{} is a directory", target.display()))));
        }

        self.reserved.insert(target.clone());
        let (temporary_path, mut handle) = create_temp_with_mode(root, &target, &self.reserved, None)?;
        self.reserved.insert(temporary_path.clone());
        let write_result = handle.write_and_sync(&file.bytes);
        drop(handle);
        if let Err(error) = write_result {
            let _ = root.remove_file(&temporary_path);
            return Err(error.into());
        }

        self.staged.push((temporary_path, target, ContentPrint::of(&file.bytes)));

        Ok(())
    }

    /// Move every staged file to its name, creating the folders; returns the paths in staging order
    pub fn publish(mut self) -> Result<Vec<PathBuf>> {
        // An error here drops `self`, which removes the staged files
        for (_, target, _) in &self.staged {
            create_export_folders(&self.root, target)?;
        }

        let staged = std::mem::take(&mut self.staged);
        let targets: Vec<StagedFile<'_>> = staged.iter().map(|(temporary_path, target, print)| (temporary_path.clone(), target.as_path(), *print)).collect();
        let reserved = std::mem::take(&mut self.reserved);

        let _guard = BATCH_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        publish_staged(BatchRoot::Dir(&self.root), targets, reserved, |_, _| Ok(()))?;

        Ok(staged.iter().map(|(_, target, _)| self.dir.join(target)).collect())
    }
}

impl Drop for StagedExport {
    fn drop(&mut self) {
        let root = BatchRoot::Dir(&self.root);
        for (temporary_path, _, _) in &self.staged {
            let _ = root.remove_file(temporary_path);
        }
    }
}
