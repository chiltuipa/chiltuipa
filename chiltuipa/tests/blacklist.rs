//! Chilpa's blacklist (since 0.1.6) holds back what it hides at every place chiltuipa starts or queues
//! songs: none of the blocked artist's songs reaches the queue, whichever call asked for them.

mod common;

use chilpa_api::Chilpa;
use common::turn;
use std::time::{Duration, Instant};

const BLOCKED: &str = "Anna Bell";

fn blocked_paths(api: &mut Chilpa) -> (Vec<String>, Vec<String>) {
    let (mut blocked, mut open) = (Vec::new(), Vec::new());
    for album in api.albums(50, 0) {
        let tracks = api.album_tracks(album.id);
        let into = if album.artist == BLOCKED { &mut blocked } else { &mut open };
        into.extend(tracks.into_iter().map(|t| t.path));
    }
    (blocked, open)
}

fn pump(api: &mut Chilpa, for_ms: u64) {
    let until = Instant::now() + Duration::from_millis(for_ms);
    while Instant::now() < until {
        api.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The blacklist hides in the background; waits until a call that queues drops the blocked songs.
fn blocked_artist_is_hidden(api: &mut Chilpa, blocked: &[String]) {
    assert_eq!(api.blacklist_toggle_artist(BLOCKED, ""), Some(true), "{}", api.now_playing().error);
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        pump(api, 100);
        api.play_from(&blocked[..1], 0);
        if api.queue_paths().is_empty() {
            return;
        }
        assert!(Instant::now() < until, "the blacklist never took hold: {:?}", api.queue_paths());
    }
}

fn none_of(api: &Chilpa, blocked: &[String], call: &str) {
    let queued: Vec<&String> = api.queue_paths().iter().filter(|p| blocked.contains(p)).collect();
    assert!(queued.is_empty(), "{call} queued songs the blacklist hides: {queued:?}");
}

#[test]
fn nothing_the_blacklist_hides_is_started_or_queued_by_any_call_we_use() {
    let _turn = turn();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let (blocked, open) = blocked_paths(&mut api);
    assert!(!blocked.is_empty() && !open.is_empty());
    let all: Vec<String> = blocked.iter().chain(open.iter()).cloned().collect();
    // A playlist that holds both artists' songs.
    let ids: Vec<i64> = api.albums(50, 0).into_iter().flat_map(|a| api.album_tracks(a.id)).map(|t| t.id).collect();
    let playlist = api.create_playlist("Both").expect("a playlist");
    api.add_track_ids_to_playlist(playlist, &ids);
    blocked_artist_is_hidden(&mut api, &blocked);
    let album_blocked = api.albums(50, 0).into_iter().find(|a| a.artist == BLOCKED).map(|a| a.id);

    api.play_from(&all, 0);
    none_of(&api, &blocked, "play_from");
    assert!(!api.queue_paths().is_empty(), "the open songs still play");
    api.enqueue_here(&all);
    none_of(&api, &blocked, "enqueue_here");
    api.play_next_here(&all);
    none_of(&api, &blocked, "play_next_here");
    api.play_later_here(&all, "");
    none_of(&api, &blocked, "play_later_here");
    api.play_tracks(&all, "file:capture", false);
    none_of(&api, &blocked, "play_tracks");
    api.enqueue(&all, "file:capture", false);
    none_of(&api, &blocked, "enqueue");
    api.play_saved_playlist(playlist, "file:capture", false);
    none_of(&api, &blocked, "play_saved_playlist");
    if let Some(id) = album_blocked {
        api.play_album(id, "file:capture", false);
        none_of(&api, &blocked, "play_album");
        api.enqueue_album(id, "file:capture", false);
        none_of(&api, &blocked, "enqueue_album");
    }
    api.set_infinite(true);
    pump(&mut api, 500);
    none_of(&api, &blocked, "infinite play");
}

/// The control: with nothing blocked the same call does queue those songs, so the test above can fail.
#[test]
fn without_the_blacklist_the_same_call_queues_the_songs() {
    let _turn = turn();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let (blocked, _) = blocked_paths(&mut api);
    api.play_from(&blocked, 0);
    assert!(blocked.iter().all(|p| api.queue_paths().contains(p)), "{:?}", api.queue_paths());
}
