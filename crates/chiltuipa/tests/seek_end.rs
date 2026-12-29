//! Issue #231: a player that stopped answering after a seek near the end of a 24 bit / 192 kHz track.
//! Seeks near the end of such a file over and over, with the file output, and asks after each whether the
//! player still answers; at the end a new play request must start a song. Needs a folder with the files:
//! `CHILTUIPA_SEEK_MUSIC=/folder cargo test --test seek_end -- --ignored`; `CHILTUIPA_SEEKS` sets how many (100).

use chilpa_api::Chilpa;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn pump(api: &mut Chilpa, until: impl Fn(&mut Chilpa) -> bool, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        api.poll();
        if until(api) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(path: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "needs CHILTUIPA_SEEK_MUSIC with a 24/192 FLAC file"]
fn many_seeks_near_the_end_of_a_24_192_track_leave_the_player_answering() {
    let music = PathBuf::from(std::env::var("CHILTUIPA_SEEK_MUSIC").expect("CHILTUIPA_SEEK_MUSIC"));
    let seeks: usize = std::env::var("CHILTUIPA_SEEKS").ok().and_then(|n| n.parse().ok()).unwrap_or(100);
    let root = TempDir::new(std::env::temp_dir().join(format!("chiltuipa-seek-{}", std::process::id())));
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let mut api = chiltuipa::services::new_facade();
    assert!(api.start_scan(&music), "{}", api.now_playing().error);
    assert!(pump(&mut api, |a| !a.scan_status().running, Duration::from_secs(60)));
    let album = api.albums(10, 0).into_iter().next().expect("an album");
    let paths: Vec<String> = api.album_tracks(album.id).into_iter().map(|t| t.path).collect();
    let long = paths.iter().find(|p| p.ends_with("long.flac")).cloned().expect("the long file");
    api.use_output("file:capture", false);
    let mut slowest = Duration::ZERO;
    for n in 0..seeks {
        api.play_from(std::slice::from_ref(&long), 0);
        assert!(pump(&mut api, |a| a.now_playing().playing, Duration::from_secs(10)), "seek {n}: the song did not start\n{}", api.now_playing().error);
        let length = api.now_playing().total_seconds.max(1.0);
        // Near the end, from 10 s to 0.2 s before it, a different place each time.
        let at = length - 0.2 - (n as f64 * 9.8 / seeks as f64);
        let asked = Instant::now();
        api.seek(at);
        let heard = pump(&mut api, |a| a.now_playing().seconds >= at - 1.0 || !a.now_playing().playing, Duration::from_secs(10));
        slowest = slowest.max(asked.elapsed());
        assert!(heard, "seek {n} to {at:.1} s of {length:.1} s: the player did not answer within 10 s");
    }
    // The last proof: after all seeks a new request starts a song.
    api.play_from(&paths, 0);
    assert!(pump(&mut api, |a| a.now_playing().playing, Duration::from_secs(10)), "no song started after {seeks} seeks");
    eprintln!("{seeks} seeks near the end, the slowest answer took {slowest:?}");
}
