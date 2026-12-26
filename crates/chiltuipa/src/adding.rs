//! The folders of `--add`: Chilpa reads one at a time, so each waits for the
//! one before it.

use chilpa_api::Chilpa;
use std::collections::VecDeque;
use std::path::PathBuf;

/// Starts the next folder once no scan is running. True when it did.
pub fn next(api: &mut Chilpa, adding: &mut VecDeque<PathBuf>) -> bool {
    if adding.is_empty() || api.scan_status().running {
        return false;
    }
    let Some(folder) = adding.pop_front() else { return false };
    let folder = crate::platform::real_path(&folder).unwrap_or(folder);
    if !api.start_scan(&folder) {
        eprintln!("chiltuipa: {} was not added: {}", folder.display(), api.now_playing().error);
    }
    true
}
