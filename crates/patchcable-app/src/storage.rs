//! Where the app keeps its files.

use std::env;
use std::path::PathBuf;

/// The user's data folder for PatchCable. It may not exist yet.
pub fn data_folder() -> Option<PathBuf> {
    let folder = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|home| home.join("Library/Application Support"))
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
    };
    folder.map(|folder| folder.join("PatchCable"))
}
