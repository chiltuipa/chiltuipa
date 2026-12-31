//! A music server that goes away under the queue (#294), on a real facade: what Chilpa leaves behind when the last
//! songs all fail, in a language other than English, and that nothing of it is taken for a failure while music plays.
//! No server is asked: the songs belong to one that is not set up, so Chilpa cannot open them.

mod common;

use chilpa_api::Chilpa;
use chiltuipa::server_watch::{look_at_end, name_skipped_server, parse_skipped_unavailable, stands_still, Failed};
use std::time::{Duration, Instant};

const B: &str = "remote:subsonic/none/b";
const C: &str = "remote:subsonic/none/c";

fn until(api: &mut Chilpa, what: &str, done: impl Fn(&Chilpa) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        api.poll();
        if done(api) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}; {:?} {:?}", api.now_playing().path, api.now_playing().error);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_end_of_a_queue_that_failed_is_told_from_music_that_plays_in_german_too() {
    let _turn = common::turn_with(|root| {
        for folder in ["Zed/Short", "Zed/Long"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        common::playable_wav(&root.join("Zed/Short/1 A.wav"), &[("TIT2", "A"), ("TPE1", "Zed"), ("TALB", "Short"), ("TRCK", "1")]);
        common::long_wav(&root.join("Zed/Long/1 D.wav"), &[("TIT2", "D"), ("TPE1", "Zed"), ("TALB", "Long"), ("TRCK", "1")]);
    });
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    chilpa_i18n::set_language("de");
    let music = std::path::PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap()).parent().unwrap().join("music");
    let song = |name: &str| music.join(name).to_string_lossy().into_owned();
    let (a, d) = (song("Zed/Short/1 A.wav"), song("Zed/Long/1 D.wav"));

    // A plays, B and C cannot be opened: the queue is at its end and the first of them was next.
    api.play_from(&[a.clone(), B.into(), C.into()], 0);
    until(&mut api, "the end of the queue", |api| stands_still(api) && !api.now_playing().error.is_empty());
    let error = api.now_playing().error.clone();
    assert!(!error.starts_with("Skipped"), "the notice is not in German: {error}");
    assert_eq!(parse_skipped_unavailable(&error), Some(2), "{error}");
    assert_eq!(look_at_end(&mut api).0, Some(Failed { path: B.into(), count: 2 }));

    // The server is named in the other language as well.
    let server = chilpa_api::ServerRow {
        id: 1,
        provider: "subsonic".into(),
        name: "Keller".into(),
        product: "Navidrome".into(),
        address: "http://127.0.0.1:9".into(),
        icon: String::new(),
        reachable: true,
        enabled: true,
        syncing: false,
        tracks: 2,
        albums: 1,
        orphans: 0,
        state: String::new(),
        unencrypted: false,
    };
    assert!(name_skipped_server(&error, B, &[server]).contains("Keller"));

    // A song after them plays, and is paused: the notice still stands, and this is no end of the queue.
    api.play_from(&[a, B.into(), C.into(), d.clone()], 0);
    until(&mut api, "the song after the failed ones", |api| api.now_playing().path == d);
    assert_eq!(parse_skipped_unavailable(&api.now_playing().error), Some(2), "{}", api.now_playing().error);
    assert!(!stands_still(&api));
    api.set_paused(true);
    until(&mut api, "the pause", |api| api.now_playing().paused);
    assert!(!stands_still(&api));
    assert_eq!(look_at_end(&mut api).0, None);
    api.stop();
    api.poll();
    assert!(!stands_still(&api), "a stop by the listener is not the end of the queue");
}
