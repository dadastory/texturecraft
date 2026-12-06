use cap_std::fs::Dir;
use std::io;
use std::path::Path;

/// Run a single-entry operation under the authorized parent, retaining its Windows no-delete-share handle.
/// cap-std 4.0.3 strips the verbatim prefix from the parent's final path, turning a UNC share into a relative path.
pub(super) fn with_child<T>(root: &Dir, relative: &Path, operation: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let name = relative.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "expected an export filename"))?;
    let parent = match relative.parent().filter(|path| !path.as_os_str().is_empty()) {
        Some(path) => root.open_dir(path)?,
        None => root.try_clone()?,
    };
    let handle = parent.into_std_file();
    let path = winx::file::get_file_path(&handle)?;
    operation(&path.join(name))
}
