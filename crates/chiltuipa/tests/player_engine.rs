//! The player's engine on a real facade: a temporary profile, a few generated WAV files, the
//! file output (no sound device). Keys stay with their entries, the commands do what the host
//! asks, the queue survives a new engine, and a file outside the library plays and has text.

mod common;

use chilpa_api::Chilpa;
use chilpa_chiltuipa_remote::observe::Observed;
use chilpa_chiltuipa_remote::state::{Mode, INTERNED_FROM};
use chilpa_chiltuipa_tui_player::{Engine, EngineError, EnqueueAt, PlayerCmd, QueueCmd};
use chiltuipa::player::FacadeEngine;
use std::time::{Duration, Instant};

/// A facade on the profile of this test, with the output the profile already has chosen.
fn engine() -> FacadeEngine {
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    FacadeEngine::new(api)
}

/// The library ids of the six generated tracks, album by album.
fn ids(e: &mut FacadeEngine) -> Vec<u64> {
    let albums = e.api().albums(100, 0);
    let mut ids: Vec<u64> = albums.iter().flat_map(|a| e.api().album_tracks(a.id)).map(|t| t.id as u64).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 6, "the library of the test has six tracks");
    ids
}

fn keys(o: &Observed) -> Vec<u64> {
    o.queue.iter().map(|i| i.key.unwrap()).collect()
}

fn tracks(o: &Observed) -> Vec<u64> {
    o.queue.iter().map(|i| i.track).collect()
}

/// Runs the engine as the host does until the condition holds.
fn until(e: &mut FacadeEngine, what: &str, mut done: impl FnMut(&Observed) -> bool) -> Observed {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        e.tick();
        let o = e.observe();
        if done(&o) {
            return o;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn playing(e: &mut FacadeEngine) -> Observed {
    until(e, "playing", |o| o.mode == Mode::Playing)
}

#[test]
fn play_tracks_starts_where_it_was_told_and_keys_stay_with_their_entries() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids.clone(), start: 2 }).unwrap();
    let o = playing(&mut e);
    assert_eq!(tracks(&o), ids);
    assert_eq!(o.current, Some(2));
    assert_eq!(o.now_playing.as_ref().map(|t| t.title.is_empty()), Some(false));
    let first = keys(&o);
    assert_eq!(first.iter().collect::<std::collections::HashSet<_>>().len(), 6, "every entry has its own key");

    // The same song twice: enqueue the first again at the end, then remove the first one. The key of
    // the one that stays is the key it was given.
    e.queue(QueueCmd::Enqueue { tracks: vec![ids[0]], at: EnqueueAt::Later }).unwrap();
    let o = e.observe();
    assert_eq!(tracks(&o)[6], ids[0]);
    let twice = keys(&o);
    assert_eq!(twice[..6], first[..]);
    e.queue(QueueCmd::Remove(vec![0])).unwrap();
    let o = e.observe();
    assert_eq!(keys(&o), [&first[1..], &twice[6..]].concat(), "the other one stays, with its key");
    assert_eq!(tracks(&o)[5], ids[0]);

    // Move: the last entry to after the current one, and back to the front.
    let before = keys(&e.observe());
    e.queue(QueueCmd::Move { from: 5, after: Some(1) }).unwrap();
    let o = e.observe();
    let moved = keys(&o);
    assert_eq!(moved, [&before[..2], &before[5..], &before[2..5]].concat());
    e.queue(QueueCmd::Move { from: 2, after: None }).unwrap();
    assert_eq!(keys(&e.observe())[0], before[5]);

    // Shuffle: the same entries with the same keys, and the same one plays.
    let at = e.observe();
    let current = keys(&at)[at.current.unwrap()];
    e.player(PlayerCmd::Shuffle(true)).unwrap();
    let o = e.observe();
    assert!(o.shuffle);
    let (mut a, mut b) = (keys(&at), keys(&o));
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a, b);
    assert_eq!(keys(&o)[o.current.unwrap()], current);
}

#[test]
fn next_and_later_with_the_music_playing_land_where_they_say_and_keep_the_keys() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids[..3].to_vec(), start: 0 }).unwrap();
    let before = keys(&playing(&mut e));
    e.queue(QueueCmd::Enqueue { tracks: vec![ids[5]], at: EnqueueAt::Next }).unwrap();
    e.queue(QueueCmd::Enqueue { tracks: vec![ids[4]], at: EnqueueAt::Later }).unwrap();
    let o = until(&mut e, "two more", |o| o.queue.len() == 5);
    assert_eq!(tracks(&o), [ids[0], ids[5], ids[1], ids[2], ids[4]]);
    let k = keys(&o);
    assert_eq!([k[0], k[2], k[3]], [before[0], before[1], before[2]]);
    assert_eq!(o.current, Some(0));
    assert_eq!(e.queue(QueueCmd::Enqueue { tracks: vec![ids[0]], at: EnqueueAt::After(0) }), Err(EngineError::Unsupported));
}

#[test]
fn next_and_later_with_nothing_playing_do_not_start_it_or_lose_the_queue() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids[..3].to_vec(), start: 1 }).unwrap();
    playing(&mut e);
    e.player(PlayerCmd::Stop).unwrap();
    let o = until(&mut e, "stopped", |o| o.mode == Mode::Stopped);
    let before = keys(&o);
    e.queue(QueueCmd::Enqueue { tracks: vec![ids[4], ids[5]], at: EnqueueAt::Next }).unwrap();
    e.queue(QueueCmd::Enqueue { tracks: vec![ids[3]], at: EnqueueAt::Later }).unwrap();
    let o = e.observe();
    assert_ne!(o.mode, Mode::Playing, "adding does not start it");
    let c = o.current.expect("the entry it stopped on is still current");
    assert_eq!(tracks(&o)[c], ids[1]);
    assert_eq!(tracks(&o), [ids[0], ids[1], ids[4], ids[5], ids[2], ids[3]]);
    assert_eq!([keys(&o)[0], keys(&o)[1], keys(&o)[4]], [before[0], before[1], before[2]]);
}

#[test]
fn the_entry_that_plays_cannot_be_moved_or_removed_and_the_answer_says_so() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids[..4].to_vec(), start: 1 }).unwrap();
    let o = playing(&mut e);
    let c = o.current.unwrap();
    assert_eq!(e.queue(QueueCmd::Remove(vec![c])), Err(EngineError::Failed));
    assert_eq!(e.queue(QueueCmd::Move { from: c, after: None }), Err(EngineError::Failed));
    assert_eq!(e.queue(QueueCmd::Remove(vec![99])), Err(EngineError::Failed));
    assert_eq!(keys(&e.observe()), keys(&o), "nothing changed");
    // The others in the same call still go.
    assert_eq!(e.queue(QueueCmd::Remove(vec![c, 3])), Err(EngineError::Failed));
    assert_eq!(e.observe().queue.len(), 3);
}

#[test]
fn the_queue_and_the_place_in_it_survive_a_save_and_a_new_engine() {
    let _turn = common::turn();
    let (ids, saved) = {
        let mut e = engine();
        let ids = ids(&mut e);
        e.queue(QueueCmd::PlayTracks { tracks: ids.clone(), start: 3 }).unwrap();
        playing(&mut e);
        e.queue(QueueCmd::Remove(vec![5])).unwrap();
        e.player(PlayerCmd::Pause).unwrap();
        e.save().unwrap();
        let o = e.observe();
        (ids, (tracks(&o), o.current))
    };
    // The first facade is gone (its Drop wrote the session once more); a new one reads it.
    let mut e = engine();
    let o = until(&mut e, "the queue is back", |o| !o.queue.is_empty());
    assert_eq!((tracks(&o), o.current), saved);
    assert_eq!(tracks(&o), ids[..5]);
    assert_ne!(o.mode, Mode::Playing, "a restored queue does not start by itself");
}

#[test]
fn a_file_outside_the_library_plays_through_a_path_reference_and_has_text() {
    let root = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    let outside = root.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let source = root.join("music").join("Anna Bell").join("Morning Field").join("1 Dew.wav");
    let loose = outside.join("loose song.wav");
    std::fs::copy(source, &loose).unwrap();
    let path = loose.to_str().unwrap();

    let n = e.intern(path).expect("a path is a number");
    assert!(n >= INTERNED_FROM);
    assert_eq!(e.intern(path), Some(n), "the same path is the same number");
    assert_eq!(e.intern(""), None);
    assert_eq!(e.intern("a\0b"), None);
    assert_eq!(e.intern(&"x".repeat(4097)), None);

    e.queue(QueueCmd::PlayTracks { tracks: vec![n, ids[0]], start: 0 }).unwrap();
    let o = until(&mut e, "the loose file plays", |o| o.mode == Mode::Playing && o.now_playing.is_some());
    assert_eq!(tracks(&o), [n, ids[0]], "the loose file keeps its number, the library track its id");
    let text = e.text(n).expect("the entry has text");
    // The copy has the tags of the track it was copied from: the text is what the file says.
    assert_eq!(text.title, "Dew");
    assert_eq!(e.text(ids[0]), None, "a library track has none: a window looks it up");
    // The loose file lasts a few milliseconds, so the next song may already be the one that plays when this looks.
    assert!(["Dew", "Lark"].contains(&o.now_playing.unwrap().title.as_str()));
}

#[test]
fn a_queue_of_ten_thousand_is_read_once_and_an_observation_does_not_read_it_again() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    let many: Vec<u64> = (0..10_000).map(|i| ids[i % ids.len()]).collect();
    e.queue(QueueCmd::PlayTracks { tracks: many, start: 0 }).unwrap();
    playing(&mut e);
    let o = e.observe();
    assert_eq!(o.queue.len(), 10_000);
    let reads = e.row_reads();
    let t = Instant::now();
    const TIMES: u32 = 100;
    for _ in 0..TIMES {
        e.tick();
        assert_eq!(e.observe().queue.len(), 10_000);
    }
    let each = t.elapsed() / TIMES;
    eprintln!("observe() on a queue of 10000: {each:?} each over {TIMES} calls");
    assert_eq!(e.row_reads(), reads, "the rows were not read again while nothing changed");
    assert!(each < Duration::from_millis(5), "{each:?}");
    // A change does read them again, once.
    e.player(PlayerCmd::Shuffle(true)).unwrap();
    e.observe();
    assert_eq!(e.row_reads(), reads + 1);
}


#[test]
fn saving_leaves_the_setting_to_keep_the_queue_as_the_user_made_it() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.api().set_keep_queue(false);
    e.queue(QueueCmd::PlayTracks { tracks: ids, start: 1 }).unwrap();
    playing(&mut e);
    e.save().unwrap();
    assert!(!e.api().keep_queue(), "a save does not turn the setting back on");
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    for name in ["listenlist.json", "queue.json"] {
        assert!(!data.join(name).exists(), "and writes no {name}");
    }
}

#[test]
fn play_on_a_restored_queue_starts_it_from_the_saved_place() {
    let _turn = common::turn();
    let (ids, place) = {
        let mut e = engine();
        let ids = ids(&mut e);
        e.queue(QueueCmd::PlayTracks { tracks: ids.clone(), start: 3 }).unwrap();
        playing(&mut e);
        e.player(PlayerCmd::Pause).unwrap();
        e.save().unwrap();
        let place = e.observe().current;
        (ids, place)
    };
    let mut e = engine();
    until(&mut e, "the queue is back", |o| !o.queue.is_empty());
    for cmd in [PlayerCmd::Play, PlayerCmd::Toggle] {
        let said = format!("{cmd:?}");
        e.player(cmd).unwrap();
        let o = playing(&mut e);
        assert_eq!((tracks(&o), o.current), (ids.clone(), place), "{said} starts the saved queue where it was");
        e.player(PlayerCmd::Stop).unwrap();
        until(&mut e, "stopped", |o| o.mode == Mode::Stopped);
    }
}

#[test]
fn the_sound_is_filled_in_from_the_facade_and_read_at_most_every_250_ms() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids, start: 0 }).unwrap();
    let o = until(&mut e, "a source and an output", |o| o.mode == Mode::Playing && !o.sound.source.is_empty());
    assert!(!o.sound.output.is_empty() || !o.sound.route.is_empty(), "{:?}", o.sound);
    assert!(!o.sound.status.is_empty(), "{:?}", o.sound);
    assert!(!o.sound.muted);
    // Fifty looks at once cost one or two reads of the facade.
    let before = e.sound_reads();
    for _ in 0..50 {
        e.observe();
    }
    assert!(e.sound_reads() - before <= 2, "{} reads", e.sound_reads() - before);
}

#[test]
fn mute_sleep_set_and_save_as_do_what_a_window_of_its_own_does() {
    let _turn = common::turn();
    let mut e = engine();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids, start: 0 }).unwrap();
    playing(&mut e);
    e.player(PlayerCmd::Mute(true)).unwrap();
    until(&mut e, "muted", |o| o.sound.muted);
    e.player(PlayerCmd::Mute(false)).unwrap();
    until(&mut e, "unmuted", |o| !o.sound.muted);
    e.player(PlayerCmd::Sleep(5)).unwrap();
    e.player(PlayerCmd::Sleep(0)).unwrap();
    // The engine's own key, the facade's `adjust`, and a key nobody knows.
    e.player(PlayerCmd::Set { key: "playback.gapless".into(), value: "true".into() }).unwrap();
    assert_eq!(e.player(PlayerCmd::Set { key: "no.such.key".into(), value: "x".into() }), Err(EngineError::NotFound));
    // An output nobody lists is an error, not "done".
    assert_eq!(e.player(PlayerCmd::SetOutput("no-such-output".into())), Err(EngineError::NotFound));
    e.queue(QueueCmd::SaveAs("Evening".into())).unwrap();
    // Back goes through the setting like the key of a window: it answers and the track goes on.
    e.player(PlayerCmd::Previous).unwrap();
    playing(&mut e);
}

#[test]
fn apply_setting_knows_the_players_keys_and_no_others() {
    let _turn = common::turn();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    assert!(chiltuipa::player::engine::apply_setting(&mut api, "playback.normalize", "false"));
    assert!(!chiltuipa::player::engine::apply_setting(&mut api, "appearance.theme", "dark"));
    assert!(!chiltuipa::player::engine::apply_setting(&mut api, "", ""));
}

/// A window sends audio and playback keys only: the player takes those and nothing else (S1 of the safety review).
#[test]
fn the_player_takes_only_the_setting_keys_a_window_sends() {
    let _turn = common::turn();
    let mut e = engine();
    let set = |e: &mut FacadeEngine, key: &str, value: &str| e.player(PlayerCmd::Set { key: key.into(), value: value.into() });
    for (key, value) in [
        ("audio.backend", "file"), ("audio.device", "file:capture"), ("audio.alsaPlugin", "hw"), ("audio.dsdMode", "pcm"),
        ("audio.exclusive", "false"), ("audio.reserve", "false"), ("audio.forceRate", "false"), ("audio.hwVolume", "false"),
        ("audio.channelMode", "stereo"), ("audio.lockDevice", "false"), ("playback.gapless", "true"), ("playback.normalize", "false"),
        ("playback.keepQueue", "true"),
    ] {
        assert_eq!(set(&mut e, key, value), Ok(()), "{key}");
    }
    // Keys that reach `adjust` otherwise: networks, services, folders, the beets program, other audio keys.
    for (key, value) in [("integrations.offline", "true"), ("storage.remoteLimitMb", "10"), ("audio.hifiWizard", "true"), ("integrations.proxy.enabled", "true")] {
        assert_eq!(set(&mut e, key, value), Err(EngineError::NotFound), "{key}");
    }
    assert_ne!(e.api().preference("integrations.offline").as_deref(), Some("true"), "a refused key was kept");
}

/// The numbers the engine gives to paths do not pile up: what is not in the queue is let go (S2, rest.md 8).
#[test]
fn paths_that_never_reach_the_queue_are_let_go() {
    let _turn = common::turn();
    let mut e = engine();
    for n in 0..2000 {
        assert!(e.intern(&format!("/nowhere/{n}.flac")).is_some());
    }
    assert!(e.interned_len() >= 2000);
    for _ in 0..4 {
        e.queue(QueueCmd::Clear).unwrap();
    }
    assert!(e.interned_len() < 10, "{} paths are still held", e.interned_len());
}

/// An engine whose list of outputs is empty from the start (a list that has nothing in it yet or at all).
fn engine_with_empty_list() -> FacadeEngine {
    let mut api = Chilpa::with_listed(Vec::new(), Vec::new());
    api.use_output("file:capture", false);
    FacadeEngine::new(api)
}

#[test]
fn a_pause_the_player_did_not_ask_for_says_nothing_about_an_output_when_the_list_has_none() {
    let _turn = common::turn();
    let mut e = engine_with_empty_list();
    let ids = ids(&mut e);
    e.queue(QueueCmd::PlayTracks { tracks: ids, start: 0 }).unwrap();
    playing(&mut e);
    // Paused behind the engine's back, as a desk key or an output going away does it.
    e.api().set_paused(true);
    let o = until(&mut e, "paused", |o| o.mode == Mode::Paused);
    std::thread::sleep(Duration::from_millis(1500));
    let o2 = e.observe();
    assert_eq!((o.sound.trouble.as_str(), o2.sound.trouble.as_str()), ("", ""), "an empty list proves nothing: no sentence");
}

#[test]
fn the_processing_words_are_found_by_stage_name_and_kept_apart_as_in_a_window_of_its_own() {
    let _turn = common::turn();
    let mut e = engine();
    let api = e.api();
    let processing = api.t("Processing");
    let path = serde_json::json!({"stages": [
        {"label": api.t("Source"), "value": "FLAC"},
        {"label": "Player volume at 85%", "value": ""},
        {"label": processing, "value": "At 100%, Chilpa leaves the volume alone"},
        {"label": api.t("Output"), "value": "file"},
    ]});
    assert_eq!(chiltuipa::app::processing_words_of(api, &path), "Player volume at 85%, At 100%, Chilpa leaves the volume alone");
}
