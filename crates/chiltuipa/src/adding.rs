//! The folders of `--add`: Chilpa reads one at a time, so each waits for the
//! one before it. A folder the library has under another name is read under that name.

use chilpa_api::Chilpa;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

/// How long the folders of the library may take to say where they really are: a share that does not answer holds up no key.
const ANSWER: Duration = Duration::from_secs(1);

/// The folder at `real` (from [`crate::platform::real_path`]) as the library has it already, or `real` itself. Chilpa
/// keeps a folder as it was given, which may be a link or a short name of Windows; read under its real path too, it
/// would be a second folder with every song a second time.
pub fn as_in_library(api: &mut Chilpa, real: PathBuf) -> PathBuf {
    let known: Vec<PathBuf> = api.library_folders().into_iter().map(|folder| folder.path.into()).collect();
    if known.contains(&real) {
        return real;
    }
    let (tell, told) = std::sync::mpsc::channel();
    for folder in known {
        let (tell, real) = (tell.clone(), real.clone());
        std::thread::spawn(move || {
            if crate::platform::real_path(&folder).is_ok_and(|path| path == real) {
                let _ = tell.send(folder);
            }
        });
    }
    // Without this one the wait ends as soon as every folder has answered.
    drop(tell);
    told.recv_timeout(ANSWER).unwrap_or(real)
}

/// Starts the next folder once no scan is running. True when it did.
pub fn next(api: &mut Chilpa, adding: &mut VecDeque<PathBuf>) -> bool {
    if adding.is_empty() || api.scan_status().running {
        return false;
    }
    let Some(folder) = adding.pop_front() else { return false };
    let folder = match crate::platform::real_path(&folder) {
        Ok(real) => as_in_library(api, real),
        Err(_) => folder,
    };
    if !api.start_scan(&folder) {
        eprintln!("chiltuipa: {} was not added: {}", folder.display(), api.now_playing().error);
    }
    true
}
