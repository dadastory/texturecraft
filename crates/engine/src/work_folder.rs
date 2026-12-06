//! Where large temporary files go (cooked material maps, packages handed to MaterialCraft): the
//! app's cache folder once the app names it, the system's temporary folder until then

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Put large temporary files in `folder` (made when first needed)
pub fn set_work_folder(folder: PathBuf) {
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = Some(folder);
}

/// The folder for large temporary files: the one set if it exists or can be made, else the system's temporary folder
pub fn work_folder() -> PathBuf {
    let chosen = FOLDER.lock().unwrap_or_else(PoisonError::into_inner).clone();
    chosen.filter(|folder| std::fs::create_dir_all(folder).is_ok()).unwrap_or_else(std::env::temp_dir)
}
