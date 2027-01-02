//! DJ mode without sound, in `file:capture`: switching it on does not disturb the song that plays, the songs follow
//! without a gap, and off leaves the sound bit for bit what it was. The music is made here and played in real time,
//! because the next song is written while the one before it plays. There are no models here: the changes are plain.
mod common;
mod flac;

use chilpa_api::Chilpa;
use chilpa_chiltuipa_dj_stream::set::{Entry, Made, Models, Playing, SetMaker, Sound, Wish};
use chilpa_chiltuipa_dj_stream::SampleOut;
use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd, QueueCmd};
use chiltuipa::dj::{Dj, Next};
use common::Room;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: u32 = 44_100;

fn room(name: &str) -> Room { common::room("chiltuipa-dj-mode", name) }

/// A rising tone, so that no piece of it is like another; loud to its last sample.
fn song(dir: &Path, name: &str, seconds: f64, hz: f64, loud: f64) -> String {
    let tone = |gain: f64| -> Vec<i32> {
        (0..(seconds * f64::from(RATE)) as usize)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                ((t * (hz + t * 3.0) * std::f64::consts::TAU).sin() * gain * 32_767.0).round() as i32
            })
            .collect()
    };
    let path = dir.join(name);
    std::fs::write(&path, flac::encode(&[tone(loud), tone(loud * 0.7)], RATE, 16)).unwrap();
    path.display().to_string()
}

/// A drum on every beat and a low one on the first of the bar, over a soft tone: a tempo that can be found without a model.
fn beats(dir: &Path, name: &str, seconds: f64, bpm: f64) -> String {
    let side: Vec<i32> = (0..(seconds * f64::from(RATE)) as usize)
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            let (beat, since) = ((t * bpm / 60.0) as u32, (t * bpm / 60.0).fract() * 60.0 / bpm);
            let (hz, loud) = if beat % 4 == 0 { (60.0, 0.5) } else { (190.0, 0.3) };
            let drum = (since * hz * std::f64::consts::TAU).sin() * (-since * 18.0).exp() * loud;
            let tone = (t * 440.0 * std::f64::consts::TAU).sin() * 0.03;
            ((drum + tone) * 32_767.0).round() as i32
        })
        .collect();
    let path = dir.join(name);
    std::fs::write(&path, flac::encode(&[side.clone(), side], RATE, 16)).unwrap();
    file(&path)
}

/// Plays until the fifth song was moved up before the fourth, whose tempo is far from that of the third, and its turn has
/// not come yet.
fn with_a_song_moved_up(room: &Room) -> (Chilpa, Dj, Vec<String>) {
    let songs = [("a", 120.0), ("b", 120.0), ("c", 120.0), ("d", 92.0), ("e", 120.0)].map(|(name, bpm)| beats(&room.dir, &format!("{name}.flac"), 16.0, bpm)).to_vec();
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the fifth song before the fourth", |api| {
        dj.tick(api);
        let now = queue(api);
        now.iter().position(|path| *path == songs[4]) < now.iter().position(|path| *path == songs[3])
    });
    (api, dj, songs)
}

/// Three songs, each long enough that the next one is written while it plays. Each is softer than the one before it:
/// a louder one is turned down, a softer one is left as it is, and then the samples can be compared.
fn songs(room: &Room) -> [String; 3] {
    [("a.flac", 220.0, 0.5), ("b.flac", 330.0, 0.4), ("c.flac", 440.0, 0.3)].map(|(name, hz, loud)| song(&room.dir, name, 14.0, hz, loud))
}

/// The left side of what was heard.
fn heard(room: &Room) -> Vec<i32> {
    let bytes = std::fs::read(room.dir.join("chilpa-capture.raw")).unwrap_or_default();
    bytes.as_chunks::<8>().0.iter().map(|f| i32::from_le_bytes([f[0], f[1], f[2], f[3]]) >> 16).collect()
}

fn same_sound(got: &[i32], want: &[i32]) {
    let first = got.iter().zip(want).position(|(a, b)| a != b);
    assert!(first.is_none() && got.len() == want.len(), "{} frames, wanted {}; the first other one is {first:?}", got.len(), want.len());
}

fn play(api: &mut Chilpa, paths: &[String]) {
    assert_eq!(api.play_tracks(paths, "file:capture", false).len(), paths.len());
}

/// What these files sound like one behind the other, without DJ mode.
fn plain(room: &Room, paths: &[String]) -> Vec<i32> {
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    let mut api = chiltuipa::services::new_facade();
    play(&mut api, paths);
    until(&mut api, "the end", |api| !api.now_playing().playing);
    api.stop();
    drop(api);
    heard(room)
}

/// Polls until `done`. The facade says "playing" from the start on.
fn until(api: &mut Chilpa, what: &str, mut done: impl FnMut(&mut Chilpa) -> bool) {
    let limit = Instant::now() + Duration::from_secs(90);
    loop {
        let now = api.poll();
        assert!(now.error.is_empty(), "{}", now.error);
        if done(api) { return; }
        assert!(Instant::now() < limit, "never: {what}; {:?}", api.now_playing());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The library of the tests, and a record of two songs. The first goes on softly for its last nine seconds: the change into
/// a song of somebody else begins with them, the one into the second song of the record at the very end.
fn library() -> std::sync::MutexGuard<'static, PathBuf> {
    common::turn_with(|music| {
        let folder = music.join("Cora Dunn").join("Long Way");
        std::fs::create_dir_all(&folder).unwrap();
        for (number, title, hz, pieces) in [("1", "Ember", 220.0, [(16, 0.4), (9, 0.1)]), ("2", "Harbour", 330.0, [(8, 0.3), (6, 0.3)])] {
            let tags = [("TIT2", title), ("TPE1", "Cora Dunn"), ("TPE2", "Cora Dunn"), ("TALB", "Long Way"), ("TYER", "2021"), ("TRCK", number)];
            common::pieces(&folder.join(format!("{number} {title}.wav")), hz, &pieces, &tags);
        }
    })
}

fn in_real_time() { std::env::set_var("CHILPA_CAPTURE_REALTIME", "1"); }

/// The songs of the queue that are not taken out, in their order.
fn queue(api: &mut Chilpa) -> Vec<String> {
    let lists: serde_json::Value = serde_json::from_str(&api.listen_json()).unwrap();
    api.listen_paths(lists["active"].as_str().unwrap().parse().unwrap())
}

/// The files DJ mode should make: the same songs, given to the same maker.
fn set(room: &Room, songs: &[String]) -> Vec<Made> {
    let dir = room.dir.join("wanted");
    std::fs::create_dir_all(&dir).unwrap();
    let mut set = SetMaker::new(dir, Sound { rate: RATE, sample: SampleOut::I16 }, Models::default(), Arc::default());
    let entry = |n: usize| Entry { id: n as u64, file: PathBuf::from(&songs[n]), ..Entry::default() };
    set.as_loud_as(Path::new(&songs[0]));
    set.begin(entry(1)).unwrap();
    (1..songs.len()).map(|n| set.make((n + 1 < songs.len()).then(|| entry(n + 1))).unwrap()).collect()
}

fn file(path: &Path) -> String { path.display().to_string() }

/// The thread has the folder until it is done with what it does.
fn no_files_left() {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        let left: Vec<_> = std::fs::read_dir(chilpa_dirs::cache().join("chiltuipa/dj")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        if left.is_empty() { return; }
        assert!(Instant::now() < limit, "{left:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_song_cut_in_two_files_follows_without_a_gap() {
    let room = room("files");
    let songs = songs(&room);
    let made = set(&room, &songs).remove(0);
    let with = plain(&room, &[songs[0].clone(), file(&made.song.file), file(&made.tail.unwrap().file)]);
    same_sound(&with, &plain(&room, &songs[..2]));
}

#[test]
fn the_window_mixes_the_songs_and_shows_them_as_they_are_heard() {
    let room = room("window");
    let songs = songs(&room);
    let wanted = set(&room, &songs);
    let wanted = plain(&room, &[songs[0].clone(), file(&wanted[0].song.file), file(&wanted[1].song.file)]);
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    in_real_time();
    let mut app = common::app(false, false);
    play(&mut app.api, &songs);
    common::wait(&mut app, "the first song", |app| app.now.playing && app.now.total > 0.0);
    for c in ":dj on\n".chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
    assert!(app.notice.contains("DJ mode is on"), "{}", app.notice);
    let (mut shown, mut words, mut last) = (Vec::<String>::new(), Vec::<String>::new(), 0.0);
    let limit = Instant::now() + Duration::from_secs(90);
    while app.now.playing {
        app.tick();
        assert!(app.now.error.is_empty() && Instant::now() < limit, "{:?}", app.now);
        if !app.now.playing { break; }
        if shown.last() != Some(&app.now.path) {
            shown.push(app.now.path.clone());
            last = 0.0;
        }
        // The place is the one in the song, and only goes on.
        assert!(app.now.seconds >= last && app.now.seconds <= 14.0 && app.now.total == 14.0, "{:?} after {last}", app.now);
        last = app.now.seconds;
        assert_eq!(app.queue_place(), (shown.len(), 3));
        for word in app.timers_text() {
            if !words.contains(&word) { words.push(word); }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(shown, songs, "each song is shown once and under its own name");
    assert!(words.iter().any(|w| w.starts_with("DJ mode, next: ")), "{words:?}");
    app.leave_dj();
    assert_eq!(queue(&mut app.api), songs);
    drop(app);
    same_sound(&heard(&room), &wanted);
    no_files_left();
}

#[test]
fn the_player_mixes_too_and_off_gives_the_queue_back_as_it_was() {
    let room = room("player");
    let songs = songs(&room);
    let without = plain(&room, &songs);
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    in_real_time();
    let mut api = chiltuipa::services::new_facade();
    play(&mut api, &songs);
    let mut player = chiltuipa::player::FacadeEngine::new(api);
    let set = |to: &str| PlayerCmd::Set { key: "dj".into(), value: to.into() };
    player.player(set("on")).unwrap();
    let limit = Instant::now() + Duration::from_secs(90);
    let (mut shown, mut off) = (Vec::new(), false);
    loop {
        player.tick();
        let seen = player.observe();
        assert!(seen.sound.trouble.is_empty() && Instant::now() < limit, "{}", seen.sound.trouble);
        assert_eq!(seen.queue.len(), 3, "a song stands once in the queue");
        if player.api().now_playing().path.is_empty() || !player.api().now_playing().playing { break; }
        let (at, title) = (seen.current.unwrap(), seen.now_playing.map(|t| t.title).unwrap_or_default());
        if shown.last() != Some(&(at, title.clone())) && seen.position_ms > 300 { shown.push((at, title)); }
        // The second song is one of ours by now. Off: it goes on to its end, and then the third as it is.
        if at == 1 && seen.position_ms > 3_000 && !off {
            assert_ne!(player.api().now_playing().path, songs[1]);
            assert!(seen.sound.processing.contains("DJ mode"), "{:?}", seen.sound.processing);
            // A window of the player can say what comes.
            assert!(seen.sound.dj.on && (seen.sound.dj.title.is_empty() || seen.sound.dj.title == "c.flac"), "{:?}", seen.sound.dj);
            player.player(set("toggle")).unwrap();
            off = true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(off);
    assert_eq!(shown.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [0, 1, 2], "{shown:?}");
    assert_eq!(queue(player.api()), songs);
    drop(player);
    // The changes were planned but none was heard: the sound is bit for bit the one without DJ mode.
    same_sound(&heard(&room), &without);
    no_files_left();
}

/// The file that plays is one of the thread that was switched off, and the new one counts its files anew.
#[test]
fn off_and_on_again_in_a_mixed_song_leaves_that_song_alone() {
    let room = room("again");
    let songs = songs(&room);
    let without = plain(&room, &songs);
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the mixed song plays", |api| { dj.tick(api); api.now_playing().path.ends_with("song.wav") && api.now_playing().seconds > 0.5 });
    let playing = api.now_playing().path.clone();
    dj.switch_off(&mut api);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the next song is ready", |api| { dj.tick(api); queue(api).last().is_some_and(|last| last.ends_with("song.wav") && *last != playing) });
    assert_eq!(api.now_playing().path, playing, "it was ready while the first mixed song played");
    until(&mut api, "the end", |api| { dj.tick(api); !api.now_playing().playing });
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), songs);
    api.stop();
    drop(api);
    // The mixed song to its end, and the one behind it as loud as the set was: softer than the first, so not turned down.
    same_sound(&heard(&room), &without);
    no_files_left();
}

/// Marks the second song as the last one while its file plays: when the third is in the queue, or while it is made. Either
/// way the second is heard to its last sample, and then nothing.
fn stops_behind_the_mixed_song(name: &str, third_is_ready: bool) {
    let room = room(name);
    let songs = songs(&room);
    let without = plain(&room, &songs[..2]);
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the moment for the mark", |api| {
        dj.tick(api);
        let now = api.now_playing();
        let (at, mixed) = (now.index, now.path.ends_with("song.wav"));
        let words = dj.words(at, now.seconds);
        mixed && if third_is_ready { words.starts_with("DJ mode, next: ") } else { words == "DJ mode, preparing the next song" }
    });
    let rows = queue(&mut api);
    assert_eq!(rows.last() == Some(&songs[2]), !third_is_ready, "{rows:?}");
    assert_eq!(rows.iter().any(|path| path.ends_with("tail.wav")), !third_is_ready, "{rows:?}");
    let marked = api.now_playing().index;
    assert!(api.set_stop_after(Some(marked)));
    until(&mut api, "the music stops", |api| {
        dj.tick(api);
        let now = api.now_playing();
        let (playing, path) = (now.playing, now.path.clone());
        assert!(path != songs[2], "the music goes on behind the mark");
        assert!(!playing || dj.is_last(api), "the mark is gone at {path}");
        !playing
    });
    let stopped = Instant::now();
    until(&mut api, "a second of silence", |api| {
        dj.tick(api);
        assert!(!api.now_playing().playing, "the music goes on behind the mark");
        stopped.elapsed() > Duration::from_secs(1)
    });
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), songs);
    api.stop();
    drop(api);
    same_sound(&heard(&room), &without);
    no_files_left();
}

#[test]
fn stop_after_this_song_plays_it_to_its_end_when_the_next_one_is_ready() { stops_behind_the_mixed_song("stop-ready", true); }

#[test]
fn stop_after_this_song_plays_it_to_its_end_while_the_next_one_is_made() { stops_behind_the_mixed_song("stop-made", false); }

#[test]
fn a_change_of_the_queue_and_a_step_back_leave_no_song_behind() {
    let room = room("edits");
    let songs = songs(&room);
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "a mixed song", |api| { dj.tick(api); dj.is_in_queue() });
    assert_ne!(queue(&mut api), songs);

    // The listener puts a song in front: what was mixed for that place is not wanted there any more.
    api.play_next_here(&songs[2..]);
    until(&mut api, "the queue as the listener has it", |api| { dj.tick(api); !dj.is_in_queue() });
    assert_eq!(queue(&mut api), [&songs[0], &songs[2], &songs[1], &songs[2]].map(String::clone));

    // Mixed anew, and on to it. Then back to the first one.
    until(&mut api, "a mixed song", |api| { dj.tick(api); dj.is_in_queue() });
    dj.before_next(&mut api);
    api.next_track();
    until(&mut api, "the mixed song plays", |api| { dj.tick(api); api.now_playing().path.ends_with("song.wav") && api.now_playing().seconds > 0.2 });
    assert_eq!(dj.heard(api.now_playing().index, 1.0).unwrap().row.path, songs[2]);
    let first = api.listen_rows(serde_json::from_str::<serde_json::Value>(&api.listen_json()).unwrap()["active"].as_str().unwrap().parse().unwrap(), "", true).1;
    let first = first.into_iter().find(|key| !key.is_empty()).unwrap();
    assert!(api.listen_row_action(&first, "play", ""));
    until(&mut api, "the first song again", |api| { dj.tick(api); api.now_playing().path == songs[0] && api.now_playing().seconds > 0.2 });
    // What is ready still is what comes next, so it stays.
    assert!(dj.is_in_queue());
    assert_eq!(queue(&mut api).iter().filter(|path| path.ends_with("song.wav")).count(), 1);

    // Off: the queue is the listener's again, with each song in its place.
    dj.switch_off(&mut api);
    assert!(!dj.is_in_queue() && !dj.is_on());
    dj.tick(&mut api);
    assert_eq!(queue(&mut api), [&songs[0], &songs[2], &songs[1], &songs[2]].map(String::clone));
    api.stop();
    no_files_left();
}

#[test]
fn what_a_killed_run_left_in_the_queue_is_put_back() {
    let room = room("killed");
    let songs = songs(&room);
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "a mixed song", |api| { dj.tick(api); dj.is_in_queue() });
    // Of a run that goes on nothing is touched.
    Dj::mend(&mut api);
    assert_ne!(queue(&mut api), songs);
    until(&mut api, "the mixed song plays", |api| { dj.tick(api); api.now_playing().path.ends_with("song.wav") });
    drop(dj);
    api.stop();
    // The thread has the folder until it is done.
    let limit = Instant::now() + Duration::from_secs(60);
    while queue(&mut api) != songs {
        assert!(Instant::now() < limit, "{:?}", queue(&mut api));
        Dj::mend(&mut api);
        std::thread::sleep(Duration::from_millis(50));
    }
    // And Play goes on with the song whose file was heard.
    api.set_paused(false);
    until(&mut api, "the song itself", |api| api.now_playing().path == songs[1] && api.now_playing().seconds > 0.2);
    api.stop();
    no_files_left();
}

#[test]
fn off_gives_the_order_back_too() {
    let room = room("order");
    let (mut api, mut dj, songs) = with_a_song_moved_up(&room);
    dj.switch_off(&mut api);
    // The song that plays may still be a file of ours; those behind it are the listener's, in the listener's order.
    let now = queue(&mut api);
    assert_eq!(now[now.len() - 3..], songs[2..], "{now:?}");
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), songs);
    api.stop();
    no_files_left();
}

#[test]
fn a_killed_run_gives_the_order_back_too() {
    let room = room("killed-order");
    let (mut api, dj, songs) = with_a_song_moved_up(&room);
    drop(dj);
    api.stop();
    // The thread has the folder until it is done.
    let limit = Instant::now() + Duration::from_secs(60);
    while queue(&mut api) != songs {
        assert!(Instant::now() < limit, "{:?}", queue(&mut api));
        Dj::mend(&mut api);
        std::thread::sleep(Duration::from_millis(50));
    }
    no_files_left();
}

/// The third song begins with the end of the second in its file. Whoever goes straight to it, as the ban does when the
/// second is not to sound any more, hears nothing of the second.
#[test]
fn a_banned_song_does_not_go_on_in_the_file_of_the_next_one() {
    let room = room("ban");
    let [a, b, c] = songs(&room);
    let named = file(&room.dir.join("b feat. Nebelkrähe, Otto Quill.flac"));
    std::fs::rename(&b, &named).unwrap();
    let songs = [a, named, c];
    in_real_time();
    let mut app = common::app(false, false);
    play(&mut app.api, &songs);
    common::wait(&mut app, "the first song", |app| app.now.playing && app.now.total > 0.0);
    for c in ":dj on\n".chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
    let limit = Instant::now() + Duration::from_secs(90);
    let ready = |app: &mut chiltuipa::app::App| queue(&mut app.api).last().is_some_and(|last| *last != songs[2] && !last.ends_with("tail.wav"));
    while !(app.now.path == songs[1] && ready(&mut app)) {
        app.tick();
        assert!(Instant::now() < limit, "{:?}", queue(&mut app.api));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.api.blacklist_toggle_artist("Nebelkrähe", ""), Some(true));
    while app.now.path == songs[1] {
        app.tick();
        assert!(Instant::now() < limit, "the banned song goes on: {:?}", app.now);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Not the file that begins with the banned song: the song itself, from its start.
    let now = app.api.now_playing();
    assert!(now.path == songs[2] && now.seconds < 2.0, "{now:?}");
    assert!(!queue(&mut app.api).contains(&songs[1]));
    app.leave_dj();
    app.api.stop();
    drop(app);
    no_files_left();
}

#[test]
fn a_window_of_the_player_that_goes_to_a_song_hears_only_that_song() {
    let room = room("row");
    let songs = songs(&room);
    in_real_time();
    let mut api = chiltuipa::services::new_facade();
    play(&mut api, &songs);
    let mut player = chiltuipa::player::FacadeEngine::new(api);
    player.player(PlayerCmd::Set { key: "dj".into(), value: "on".into() }).unwrap();
    let limit = Instant::now() + Duration::from_secs(90);
    loop {
        player.tick();
        let seen = player.observe();
        // The second plays as a file, and the third is one that begins with its end.
        if seen.current == Some(1) && queue(player.api()).last().is_some_and(|last| *last != songs[2] && !last.ends_with("tail.wav")) { break; }
        assert!(Instant::now() < limit, "{:?}", queue(player.api()));
        std::thread::sleep(Duration::from_millis(5));
    }
    player.queue(QueueCmd::PlayIndex(2)).unwrap();
    while player.api().now_playing().path != songs[2] {
        player.tick();
        assert!(Instant::now() < limit, "{:?}", player.api().now_playing());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(player.api().now_playing().seconds < 2.0);
    drop(player);
    no_files_left();
}

/// The player in the background, which Windows does not have yet, and the desktop it talks to.
#[cfg(unix)]
mod desktop {
    use super::*;
    use chilpa_api::TrackEntry;
    use chilpa_chiltuipa_media::{Command, Status, Track};
    use chiltuipa::app::Playing;
    use chiltuipa::media::{Desk, Media};
    use chiltuipa::player::process::ProcessEngine;
    use std::sync::{mpsc, Mutex};

    /// The tracks and the places, in seconds, a pretend desktop is told.
    #[derive(Clone, Default)]
    struct Told(Arc<Mutex<(Vec<Track>, Vec<u64>)>>);

    impl Told {
        fn take(&self) -> (Vec<Track>, Vec<u64>) { std::mem::take(&mut self.0.lock().unwrap()) }
    }

    impl Desk for Told {
        fn set_track(&self, track: &Track) { self.0.lock().unwrap().0.push(track.clone()); }
        fn set_status(&self, _: Status, place: Option<Duration>) { self.0.lock().unwrap().1.extend(place.map(|p| p.as_secs())); }
        fn set_volume(&self, _: f64) {}
        fn seeked(&self, place: Duration) { self.0.lock().unwrap().1.push(place.as_secs()); }
    }

    /// A player whose desktop is a pretend one.
    type OnDesk = ProcessEngine<Told>;

    fn player_until(player: &mut OnDesk, what: &str, mut done: impl FnMut(&mut OnDesk) -> bool) {
        let limit = Instant::now() + Duration::from_secs(90);
        while !done(player) {
            assert!(Instant::now() < limit, "never: {what}; {:?}", player.api().now_playing());
            player.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The place in the song, in seconds.
    fn place(player: &mut OnDesk) -> f64 { player.observe().position_ms as f64 / 1000.0 }

    fn plays(player: &mut OnDesk, kind: &str) -> bool {
        let now = player.api().now_playing();
        now.path.ends_with(kind) && now.seconds > 0.1
    }

    /// The desktop sends back the places it was told, so they have to be those of the song and not of the file. The third song
    /// has both files that differ: one that begins with a change, and the rest of the song behind it.
    #[test]
    fn the_desktops_media_controls_show_the_song_and_jump_in_it() {
        let turn = library();
        let (one, other) = (turn.join("music").join("Anna Bell").join("Morning Field"), turn.join("music").join("夜の庭園").join("Stones"));
        let songs = [one.join("1 Dew.wav"), other.join("1 Moss.wav"), one.join("3 Lark.wav"), other.join("2 Lantern.wav")].map(|path| file(&path));
        in_real_time();
        let mut api = chiltuipa::services::new_facade();
        play(&mut api, &songs);
        let active = serde_json::from_str::<serde_json::Value>(&api.listen_json()).unwrap()["active"].as_str().unwrap().parse().unwrap();
        let wanted: Vec<Track> = api.listen_rows(active, "", true).0.into_iter().filter_map(|row| match row {
            TrackEntry::Track(row) => Some(chiltuipa::media::track(&Playing { title: row.title, artist: row.artist, album: row.album, artwork: row.artwork_path, total: 30.0, ..Playing::default() })),
            TrackEntry::Header(_) => None,
        }).collect();
        assert!(wanted.len() == 4 && wanted.iter().all(|track| track.art_url.is_some()) && wanted[1].art_url != wanted[2].art_url, "{wanted:?}");

        let (ask, asked) = mpsc::channel();
        let told = Told::default();
        let mut player = ProcessEngine::with(chiltuipa::player::FacadeEngine::new(api), Some(Media::with(told.clone(), asked)));
        let switch = |to: &str| PlayerCmd::Set { key: "dj".into(), value: to.into() };
        let jump = |seconds: f64| ask.send(Command::SetPosition((seconds * 1e6) as i64)).unwrap();
        let files = |player: &mut OnDesk| queue(player.api()).iter().filter(|path| path.ends_with("song.wav")).count();
        player.player(switch("on")).unwrap();
        player_until(&mut player, "the second song is ready", |player| files(player) == 1 && place(player) > 1.0);
        told.take();
        player.player(PlayerCmd::Next).unwrap();
        player_until(&mut player, "the third song is ready", |player| plays(player, "song.wav") && files(player) == 2);
        let second = player.api().now_playing().path.clone();

        // To just before the change, and then into the file that begins with it.
        jump(29.0);
        player_until(&mut player, "the third song", |player| plays(player, "song.wav") && player.api().now_playing().path != second);
        player_until(&mut player, "the desktop knows it", |_| told.0.lock().unwrap().0.len() > 1);
        assert_eq!(told.take().0, wanted[1..3]);
        jump(12.0);
        let mut places = Vec::new();
        player_until(&mut player, "the desktop is told the jump", |_| {
            places = told.0.lock().unwrap().1.clone();
            places.iter().any(|place| *place > 3)
        });
        let heard = place(&mut player);
        assert!(places.last().is_some_and(|place| (12..=15).contains(place)) && (12.0..16.0).contains(&heard), "{places:?}, {heard}");

        // The back key starts the song again, and not its file, which begins with the end of the song before.
        let before_it = player.api().now_playing().seconds - heard;
        assert!(before_it > 0.5, "{before_it}");
        ask.send(Command::Previous).unwrap();
        player_until(&mut player, "the song from its start", |player| place(player) < 5.0);
        assert!(player.api().now_playing().path.ends_with("song.wav") && player.api().now_playing().seconds > before_it - 0.1, "{before_it}, {:?}", player.api().now_playing());

        // Off: the rest of the song follows, in a file of its own.
        player.player(switch("off")).unwrap();
        jump(29.0);
        player_until(&mut player, "the rest of the song", |player| plays(player, "tail.wav"));
        let from = place(&mut player);
        assert!((20.0..29.0).contains(&from), "{from}");
        told.take();
        player_until(&mut player, "more of the rest", |player| place(player) > from + 2.0);
        jump(from + 0.1);
        player_until(&mut player, "the jump back in the rest", |player| place(player) < from + 1.0);
        assert!(player.api().now_playing().path.ends_with("tail.wav"));
        let (tracks, places) = told.take();
        assert!(tracks.is_empty() && places.iter().all(|place| *place as f64 > from - 1.5), "{tracks:?} {places:?}");

        // The back key there starts the song again too: its first file, behind the end of the song before.
        ask.send(Command::Previous).unwrap();
        player_until(&mut player, "the song again from its start", |player| plays(player, "song.wav") && player.api().now_playing().seconds > before_it - 0.1);
        let heard = place(&mut player);
        assert!(heard < 5.0, "{heard}");
        drop(player);
        no_files_left();
    }
}

#[test]
fn another_queue_is_mixed_too_and_the_first_one_is_the_listeners_again() {
    let room = room("queues");
    let songs = songs(&room);
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "a mixed song", |api| { dj.tick(api); dj.is_in_queue() });
    let first: u64 = serde_json::from_str::<serde_json::Value>(&api.listen_json()).unwrap()["active"].as_str().unwrap().parse().unwrap();
    let other = [songs[2].clone(), songs[0].clone()];
    api.listen_create("Other", &other);
    let id = serde_json::from_str::<serde_json::Value>(&api.listen_json()).unwrap()["tabs"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string();
    api.listen_command("play", &id, "");
    until(&mut api, "the other queue", |api| { dj.tick(api); api.now_playing().path == other[0] && !dj.is_in_queue() });
    assert_eq!(api.listen_paths(first), songs);
    until(&mut api, "a mixed song there", |api| { dj.tick(api); dj.is_in_queue() });
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), other);
    api.stop();
    no_files_left();
}

#[test]
fn a_song_that_cannot_be_mixed_is_played_as_it_is() {
    let room = room("unreadable");
    let [a, b, c] = songs(&room);
    let broken = room.dir.join("broken.flac");
    std::fs::write(&broken, b"fLaC and no more").unwrap();
    let all = [a, file(&broken), b, c];
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &all);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "two seconds", |api| { dj.tick(api); api.now_playing().seconds > 4.0 });
    assert!(!dj.is_in_queue() && dj.is_on());
    assert_eq!(queue(&mut api), all);
    assert!(dj.holds_order().is_some());
    dj.leave(&mut api);
    api.stop();
    no_files_left();
}

/// Asks for it until the set is so far: the first song of a set can still be read then.
fn wish(api: &mut Chilpa, dj: &mut Dj, word: &str) -> String {
    let mut said = String::new();
    until(api, "the wish is taken", |api| {
        dj.tick(api);
        dj.switch(api, word).map(|words| said = words).is_ok()
    });
    said
}

#[test]
fn a_change_that_is_wanted_now_comes_long_before_the_end_of_the_song() {
    let room = room("now");
    let songs = songs(&room);
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the second song is ready", |api| { dj.tick(api); dj.is_in_queue() });
    assert_eq!(wish(&mut api, &mut dj, "now"), "The change comes in a few seconds.");
    let mut last = 0.0;
    until(&mut api, "the second song", |api| {
        let turn = dj.tick(api);
        assert_eq!(turn.said.filter(|said| !said.contains("models")), None);
        let now = api.now_playing();
        if now.path == songs[0] { last = now.seconds; }
        dj.heard(now.index, now.seconds).is_some_and(|heard| heard.row.path == songs[1] && heard.seconds > 0.5)
    });
    assert!(last < 12.0, "the first song was heard to {last}");
    // And the set goes on from there: the third song now too, out of a file of ours.
    until(&mut api, "the third song is ready", |api| { dj.tick(api); let now = api.now_playing(); dj.words(now.index, now.seconds).starts_with("DJ mode, next: ") });
    assert_eq!(wish(&mut api, &mut dj, "now"), "The change comes in a few seconds.");
    until(&mut api, "the third song", |api| {
        dj.tick(api);
        let now = api.now_playing();
        let Some(heard) = dj.heard(now.index, now.seconds) else { return false };
        if heard.row.path == songs[1] { last = heard.seconds; }
        heard.row.path == songs[2] && heard.seconds > 0.5
    });
    assert!(last < 10.5, "the second song was heard to {last}");
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), songs);
    api.stop();
    no_files_left();
}

#[test]
fn a_song_that_is_left_out_makes_room_for_the_one_behind_it_without_a_gap() {
    let room = room("skip");
    let [a, b, c] = songs(&room);
    let d = song(&room.dir, "d.flac", 14.0, 500.0, 0.3);
    let all = [a.clone(), b.clone(), c.clone(), d.clone()];
    // The same by hand: the second song, and then the fourth, which begins where the file of the second ends.
    let dir = room.dir.join("wanted");
    std::fs::create_dir_all(&dir).unwrap();
    let mut set = SetMaker::new(dir, Sound { rate: RATE, sample: SampleOut::I16 }, Models::default(), Arc::default());
    let entry = |n: usize| Entry { id: n as u64, file: PathBuf::from(&all[n]), ..Entry::default() };
    set.as_loud_as(Path::new(&a));
    set.begin(entry(1)).unwrap();
    let second = set.make(Some(entry(2))).unwrap();
    let heard_now = Playing { entry: entry(1), gain: second.gain, from: second.cut.unwrap() };
    assert!(set.begin_again(&heard_now, entry(3), &Wish::Other(Vec::new())).unwrap());
    let fourth = set.make(None).unwrap();
    let wanted = plain(&room, &[a.clone(), file(&second.song.file), file(&fourth.song.file)]);
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));

    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &all);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the third song is ready while the second plays", |api| {
        dj.tick(api);
        let now = api.now_playing();
        now.index != 0 && now.path.ends_with("song.wav") && dj.words(now.index, now.seconds) == "DJ mode, next: c.flac"
    });
    assert_eq!(wish(&mut api, &mut dj, "skip"), "Left out of the queue: c.flac");
    let coming = dj.coming(&api);
    assert!(coming.preparing && coming.title == "d.flac" && !queue(&mut api).contains(&c), "{coming:?}");
    let mut heard_songs = Vec::new();
    until(&mut api, "the end", |api| {
        dj.tick(api);
        let now = api.now_playing();
        if let Some(heard) = dj.heard(now.index, now.seconds).filter(|_| now.playing) {
            if heard_songs.last() != Some(&heard.row.path) { heard_songs.push(heard.row.path); }
        }
        !now.playing
    });
    assert_eq!(heard_songs, [b.clone(), d.clone()]);
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), [a, b, d]);
    api.stop();
    drop(api);
    same_sound(&heard(&room), &wanted);
    no_files_left();
}

/// Plays the second of four songs until the third is ready, and leaves that one out. The file of the fourth is not there yet.
fn with_a_song_left_out(room: &Room) -> (Chilpa, Dj, [String; 4]) {
    let [a, b, c] = songs(room);
    let all = [a, b, c, song(&room.dir, "d.flac", 14.0, 500.0, 0.3)];
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &all);
    dj.switch_on(&mut api).unwrap();
    until(&mut api, "the third song is ready while the second plays", |api| {
        dj.tick(api);
        let now = api.now_playing();
        now.index != 0 && now.path.ends_with("song.wav") && dj.words(now.index, now.seconds) == "DJ mode, next: c.flac"
    });
    assert_eq!(dj.switch(&mut api, "skip").unwrap(), "Left out of the queue: c.flac");
    (api, dj, all)
}

/// The songs that are heard from here to the end.
fn heard_to_the_end(api: &mut Chilpa, dj: &mut Dj) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    until(api, "the end", |api| {
        dj.tick(api);
        let now = api.now_playing();
        if !now.playing { return true; }
        let path = dj.heard(now.index, now.seconds).map_or(now.path.clone(), |heard| heard.row.path);
        if all.last() != Some(&path) { all.push(path); }
        false
    });
    all
}

#[test]
fn a_song_that_is_left_out_does_not_come_when_the_listener_goes_on_at_once() {
    let room = room("skip-next");
    let (mut api, mut dj, [a, b, c, d]) = with_a_song_left_out(&room);
    if !dj.before_next(&mut api) { api.next_track(); }
    let heard = heard_to_the_end(&mut api, &mut dj);
    assert!(!heard.contains(&c) && heard.last() == Some(&d), "{heard:?}");
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), [a, b, d]);
    api.stop();
    no_files_left();
}

#[test]
fn a_song_that_is_left_out_does_not_come_back_when_dj_mode_goes_off_at_once() {
    let room = room("skip-off");
    let (mut api, mut dj, [a, b, c, d]) = with_a_song_left_out(&room);
    dj.switch_off(&mut api);
    let now = queue(&mut api);
    assert!(!now.contains(&c) && now.last() == Some(&d), "{now:?}");
    assert_eq!(heard_to_the_end(&mut api, &mut dj), [b.clone(), d.clone()]);
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), [a, b, d]);
    api.stop();
    no_files_left();
}

/// The file of the song behind the one that was left out begins where the file that played ends, so the song before is
/// heard out of it for a while. The back key begins that song again, and does not jump on to the next one.
#[test]
fn the_back_key_begins_the_song_again_that_is_heard_out_of_the_next_ones_file() {
    let turn = library();
    let record = turn.join("music").join("Cora Dunn").join("Long Way");
    let songs = [
        turn.join("music").join("Anna Bell").join("Morning Field").join("1 Dew.wav"),
        record.join("1 Ember.wav"),
        turn.join("music").join("夜の庭園").join("Stones").join("1 Moss.wav"),
        record.join("2 Harbour.wav"),
    ].map(|path| file(&path));
    in_real_time();
    let mut api = chiltuipa::services::new_facade();
    play(&mut api, &songs);
    let mut player = chiltuipa::player::FacadeEngine::new(api);
    let set = |to: &str| PlayerCmd::Set { key: "dj".into(), value: to.into() };
    // The song that sounds and its place, and the song whose file is ready. Between two songs nothing sounds for a moment.
    let wait = |player: &mut chiltuipa::player::FacadeEngine, what: &str, done: &mut dyn FnMut(&str, f64, &str) -> bool| {
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            player.tick();
            let seen = player.observe();
            let sounds = player.api().now_playing().playing;
            let (title, place) = (seen.now_playing.filter(|_| sounds).map(|track| track.title).unwrap_or_default(), seen.position_ms as f64 / 1000.0);
            let ready = if seen.sound.dj.preparing { String::new() } else { seen.sound.dj.title };
            if done(&title, place, &ready) { return; }
            assert!(Instant::now() < limit, "never: {what}; {title} at {place}, then {ready}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    player.player(set("on")).unwrap();
    wait(&mut player, "the second song is ready", &mut |_, place, next| next == "Ember" && place > 0.5);
    player.player(PlayerCmd::Next).unwrap();
    wait(&mut player, "the third song is ready", &mut |title, place, next| title == "Ember" && place > 0.5 && next == "Moss");
    player.player(set("skip")).unwrap();
    let first = player.api().now_playing().path.clone();
    wait(&mut player, "the fourth song is ready", &mut |title, _, next| title == "Ember" && next == "Harbour");
    player.player(PlayerCmd::Seek { to_ms: 14_000 }).unwrap();
    wait(&mut player, "the second song out of the file of the fourth", &mut |title, place, _| {
        assert_eq!(title, "Ember");
        place > 19.5
    });
    let now = player.api().now_playing();
    assert!(now.path != first && now.path.ends_with("song.wav") && now.seconds > 3.0, "{now:?}");
    player.player(PlayerCmd::Previous).unwrap();
    wait(&mut player, "the second song from its start", &mut |title, place, _| {
        assert!(title != "Harbour", "the back key went on to the next song");
        title == "Ember" && (0.2..3.0).contains(&place)
    });
    assert_eq!(player.api().now_playing().path, songs[1]);
    drop(player);
    no_files_left();
}

/// What the key for the next song did, in a player with DJ mode.
struct Pressed {
    said: String,
    /// The seconds from the key to the first sound of the next song.
    waited: f64,
}

/// A player with these songs and DJ mode on.
fn mixing_player(songs: &[String]) -> chiltuipa::player::FacadeEngine {
    in_real_time();
    let mut api = chiltuipa::services::new_facade();
    // A song that is started again goes to the chosen output.
    api.use_output("file:capture", false);
    play(&mut api, songs);
    let mut player = chiltuipa::player::FacadeEngine::new(api);
    player.player(PlayerCmd::Set { key: "dj".into(), value: "on".into() }).unwrap();
    player
}

/// The song that is heard, by the name of its file, and the place in it. Nothing between two songs. Without tags the title is
/// that name, which a list shows with its ending and the song that plays without.
fn now_heard(player: &mut chiltuipa::player::FacadeEngine) -> Option<(String, f64)> {
    let seen = player.observe();
    let sounds = player.api().now_playing().playing && !player.api().now_playing().loading;
    seen.now_playing.filter(|_| sounds).map(|track| (track.title.trim_end_matches(".flac").to_string(), seen.position_ms as f64 / 1000.0))
}

fn player_until(player: &mut chiltuipa::player::FacadeEngine, what: &str, mut done: impl FnMut(&mut chiltuipa::player::FacadeEngine) -> bool) {
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        player.tick();
        if done(player) { return; }
        assert!(Instant::now() < limit, "never: {what}; {:?}", player.api().now_playing());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Presses the key so many times and waits for the song called `next`. The song before it must not begin again, and no other
/// song may sound.
fn press(player: &mut chiltuipa::player::FacadeEngine, times: usize, next: &str) -> Pressed {
    let (title, mut last) = now_heard(player).unwrap();
    let pressed = Instant::now();
    let mut said = String::new();
    for n in 0..times {
        player.player(PlayerCmd::Next).unwrap();
        if n == 0 { said = player.observe().sound.station_said.to_string(); }
    }
    player_until(player, next, |player| match now_heard(player) {
        Some((now, _)) if now == next => true,
        Some((now, place)) => {
            assert!(now == title && place >= last - 0.2, "{now} at {place} after {title} at {last}");
            last = place;
            false
        }
        None => false,
    });
    let waited = pressed.elapsed().as_secs_f64();
    println!("from the key to {next}: {waited:.2} s");
    Pressed { said, waited }
}

fn into(title: &str) -> String { format!("The change into {title} comes in a few seconds.") }

#[test]
fn the_key_for_the_next_song_changes_into_it_and_again_during_that_change() {
    let room = room("press");
    let songs = songs(&room);
    let mut player = mixing_player(&songs);
    player_until(&mut player, "the second song is ready", |player| player.observe().sound.dj.title == "b.flac" && now_heard(player).is_some_and(|(_, place)| place > 1.0));
    let first = press(&mut player, 1, "b");
    assert_eq!(first.said, into("b.flac"));
    assert!(first.waited < 8.0, "{}", first.waited);
    // A file that begins with the change, and not the song from its start.
    assert!(player.api().now_playing().path.ends_with("song.wav"));
    // The change is still under way.
    let second = press(&mut player, 1, "c");
    assert_eq!(second.said, into("c.flac"));
    assert!((0.5..9.0).contains(&second.waited), "{}", second.waited);
    drop(player);
    no_files_left();
}

#[test]
fn the_key_pressed_twice_goes_over_at_once() {
    let room = room("press-twice");
    let songs = songs(&room);
    let mut player = mixing_player(&songs);
    player_until(&mut player, "the second song is ready", |player| player.observe().sound.dj.title == "b.flac" && now_heard(player).is_some_and(|(_, place)| place > 1.0));
    let went = press(&mut player, 2, "b");
    assert!(went.waited < 1.5, "{}", went.waited);
    // And later again: what the first press began is given up.
    player_until(&mut player, "some of the second song", |player| now_heard(player).is_some_and(|(_, place)| place > 1.0));
    player.player(PlayerCmd::Next).unwrap();
    player.tick();
    let went = press(&mut player, 1, "c");
    assert!(went.waited < 1.5, "{}", went.waited);
    drop(player);
    no_files_left();
}

/// Near its end a song is not left sooner: the change that is ready comes by itself, and every sample is the same as
/// without the key.
#[test]
fn the_key_near_the_end_of_a_song_leaves_the_change_that_is_ready() {
    let room = room("press-end");
    let songs = songs(&room);
    let wanted = set(&room, &songs);
    let wanted = plain(&room, &[songs[0].clone(), file(&wanted[0].song.file), file(&wanted[1].song.file)]);
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    let mut player = mixing_player(&songs);
    for (song, next) in [("a", "b"), ("b", "c")] {
        player_until(&mut player, "the end comes near", |player| now_heard(player).is_some_and(|(title, place)| title == song && place > 9.5) && player.observe().sound.dj.title == format!("{next}.flac"));
        let went = press(&mut player, 1, next);
        assert!(went.said == into(&format!("{next}.flac")) && went.waited < 6.0, "{} {}", went.said, went.waited);
    }
    player_until(&mut player, "the end", |player| !player.api().now_playing().playing);
    drop(player);
    same_sound(&heard(&room), &wanted);
    no_files_left();
}

/// The next song cannot be read: what plays gets softer to silence, and then the player goes on as it does without DJ mode, to
/// the song behind it.
#[test]
fn the_key_before_a_song_that_cannot_be_mixed_fades_over() {
    let room = room("press-fade");
    let [a, b, c] = songs(&room);
    let all = [a, b.replace("b.flac", "broken.flac"), c];
    std::fs::write(&all[1], b"fLaC and no more").unwrap();
    let mut player = mixing_player(&all);
    player_until(&mut player, "three seconds", |player| now_heard(player).is_some_and(|(_, place)| place > 3.0));
    let pressed = Instant::now();
    player.player(PlayerCmd::Next).unwrap();
    assert_eq!(player.observe().sound.station_said.to_string(), into("broken.flac"));
    let (mut fades, mut rows) = (false, 0);
    player_until(&mut player, "the song behind it", |player| {
        if player.api().now_playing().path.ends_with("fade.wav") {
            fades = true;
            let seen = player.observe();
            (rows, _) = (rows.max(seen.queue.len()), assert_eq!(seen.now_playing.unwrap().title, "a.flac"));
        }
        now_heard(player).is_some_and(|(title, place)| title == "c" && place > 1.0)
    });
    println!("from the key over the song that cannot be read to a second of the one behind it: {:.2} s", pressed.elapsed().as_secs_f64());
    assert!(fades && rows == 3 && pressed.elapsed() < Duration::from_secs(8), "{fades} {rows} {:?}", pressed.elapsed());
    assert_eq!(queue(player.api())[..2], all[..2]);
    player.api().stop();
    drop(player);
    let sound = heard(&room);
    let last = plain(&room, &all[2..]);
    // Where the last song begins: its first samples, one behind the other.
    let begins = sound.windows(2_000).position(|piece| *piece == last[..2_000]).unwrap_or_else(|| {
        let first = sound.iter().position(|s| *s == last[1_000]);
        panic!("the last song is not there from its first sample: {} frames, {first:?}, {:?}", sound.len(), &last[..20])
    });
    // Right before it the whole fade, without a gap: as loud as the song at first, and silent at its end. What was written before a
    // jump is not in the capture any more.
    let loud = |piece: &[i32]| piece.iter().map(|s| s.abs()).max().unwrap_or(0);
    let fade = &sound[begins.checked_sub(RATE as usize * 3 / 2).expect("the whole fade")..begins];
    assert!(loud(&fade[..2_000]) > 10_000 && loud(&fade[fade.len() - 400..]) < 300, "{} {}", loud(&fade[..2_000]), loud(&fade[fade.len() - 400..]));
    let louder = fade.chunks(6_615).map(loud).collect::<Vec<_>>();
    assert!(louder.is_sorted_by(|a, b| a >= b), "it only gets softer: {louder:?}");
    no_files_left();
}

/// How the listener takes the key for the next song back.
#[derive(Debug, Clone, Copy)]
enum TakenBack { ByKey, InTheQueue }

fn in_queue(player: &mut chiltuipa::player::FacadeEngine, name: &str) -> Vec<String> {
    queue(player.api()).into_iter().filter(|path| path.ends_with(name)).collect()
}

/// Presses the key while the first song plays, waits for the moment and takes the key back. The song begins again and is still
/// heard when the key would long have brought the next one (after ten seconds), and nothing the key began is in the queue.
fn press_and_take_back(player: &mut chiltuipa::player::FacadeEngine, how: TakenBack, moment: &str, mut is_there: impl FnMut(&mut chiltuipa::player::FacadeEngine) -> bool) {
    player_until(player, "two seconds of the song", |player| now_heard(player).is_some_and(|(title, place)| title == "a" && place > 2.0));
    let pressed = Instant::now();
    player.player(PlayerCmd::Next).unwrap();
    player_until(player, moment, |player| {
        assert!(now_heard(player).is_none_or(|(title, _)| title == "a"), "the next song came before: {moment}");
        is_there(player)
    });
    match how {
        TakenBack::ByKey => player.player(PlayerCmd::Previous).unwrap(),
        TakenBack::InTheQueue => {
            let at = player.observe().current.unwrap();
            player.queue(QueueCmd::PlayIndex(at)).unwrap();
        }
    }
    player_until(player, "the song from its start", |player| now_heard(player).is_some_and(|(title, place)| title == "a" && place < 1.5));
    let mut last = 0.0;
    player_until(player, "the song long after the key", |player| {
        if let Some((title, place)) = now_heard(player) {
            assert!(title == "a" && place >= last - 0.2, "{moment}, {how:?}: {title} at {place} after {last}, {:?} after the key", pressed.elapsed());
            last = place;
        }
        pressed.elapsed() > Duration::from_secs(13)
    });
    assert!(last > 8.0, "{moment}, {how:?}: only at {last}");
    assert_eq!(in_queue(player, "fade.wav"), [""; 0], "{moment}, {how:?}");
    assert_eq!(player.observe().queue.len(), 3, "{moment}, {how:?}");
}

/// Back undoes the key for the next song: while the change is written, and when it is in the queue and waits for its moment.
#[test]
fn the_back_key_takes_the_change_back_that_the_key_for_the_next_song_asked_for() {
    let room = room("press-back");
    let [_, b, c] = songs(&room);
    let all = [song(&room.dir, "a.flac", 40.0, 220.0, 0.5), b, c];
    let mut player = mixing_player(&all);
    let ready = |player: &mut chiltuipa::player::FacadeEngine| player.observe().sound.dj.title == "b.flac" && in_queue(player, "song.wav").len() == 1;
    player_until(&mut player, "the second song is ready", ready);
    let pressed = Instant::now();
    press_and_take_back(&mut player, TakenBack::ByKey, "the change is written", |_| pressed.elapsed() > Duration::from_millis(50));
    player_until(&mut player, "the second song is ready again", ready);
    let before = in_queue(&mut player, "song.wav");
    press_and_take_back(&mut player, TakenBack::ByKey, "the change waits in the queue", |player| in_queue(player, "song.wav").iter().any(|file| !before.contains(file)));
    player.api().stop();
    drop(player);
    no_files_left();
}

/// The same with the short fade: when it waits in the queue, and while it sounds.
#[test]
fn the_back_key_takes_the_fade_back_that_the_key_for_the_next_song_began() {
    let room = room("press-fade-back");
    let [_, b, c] = songs(&room);
    let all = [song(&room.dir, "a.flac", 40.0, 220.0, 0.5), b.replace("b.flac", "broken.flac"), c];
    std::fs::write(&all[1], b"fLaC and no more").unwrap();
    let mut player = mixing_player(&all);
    press_and_take_back(&mut player, TakenBack::ByKey, "the fade waits in the queue", |player| !in_queue(player, "fade.wav").is_empty());
    for how in [TakenBack::ByKey, TakenBack::InTheQueue] {
        press_and_take_back(&mut player, how, "the fade sounds", |player| player.api().now_playing().path.ends_with("fade.wav") && now_heard(player).is_some());
    }
    assert_eq!(queue(player.api()), all);
    player.api().stop();
    drop(player);
    no_files_left();
}

#[test]
fn the_key_for_the_next_song_is_what_it_was_without_dj_mode() {
    let room = room("press-off");
    let songs = songs(&room);
    in_real_time();
    let (mut api, mut dj) = (chiltuipa::services::new_facade(), Dj::default());
    api.use_output("file:capture", false);
    play(&mut api, &songs);
    until(&mut api, "half a second", |api| api.now_playing().seconds > 0.5);
    assert_eq!(dj.press_next(&mut api), Next::Over);
    dj.switch_on(&mut api).unwrap();
    // Paused, no change would ever come.
    until(&mut api, "the second song is ready", |api| { dj.tick(api); dj.is_in_queue() });
    api.set_paused(true);
    until(&mut api, "the pause", |api| api.now_playing().paused);
    assert_eq!(dj.press_next(&mut api), Next::Over);
    dj.leave(&mut api);
    assert_eq!(queue(&mut api), songs);
    api.stop();
    no_files_left();
}

#[test]
fn the_page_says_what_comes_and_its_keys_switch() {
    let room = room("page");
    let songs = songs(&room);
    in_real_time();
    let mut app = common::app(false, false);
    let key = |app: &mut chiltuipa::app::App, c: char| app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    for c in ":go dj\n".chars() { key(&mut app, c); }
    let page = common::settle(&mut app, 100, 24);
    assert!(page.contains("DJ mode is off. :dj switches it on.") && page.contains("o on or off"), "{page}");
    key(&mut app, 'c');
    assert_eq!(app.notice, "DJ mode is off. :dj switches it on.");

    play(&mut app.api, &songs);
    common::wait(&mut app, "the first song", |app| app.now.playing && app.now.total > 0.0);
    for c in ":dj\n".chars() { key(&mut app, c); }
    common::wait(&mut app, "the next song on the page", |app| app.dj_page.as_ref().is_some_and(|page| page.coming.at.is_some()));
    let page = common::settle(&mut app, 100, 24);
    for words in ["> Playing: a", "  Next: b", "  Change at 0:14, in 0:", "the next song follows at the end of this one"] { assert!(page.contains(words), "no {words:?} in\n{page}"); }
    app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert!(common::settle(&mut app, 100, 24).contains("> Next: b"));
    // For a screen reader nothing counts down.
    app.reader.on = true;
    let read = common::settle(&mut app, 100, 24);
    assert!(read.contains("Change at 0:14: ") && !read.contains(", in 0:"), "{read}");
    app.reader.on = false;
    // Narrow: nothing is cut off.
    assert!(common::settle(&mut app, 40, 24).contains("end of this one"));
    key(&mut app, 'w');
    assert!(app.notice.starts_with("The next song follows at the end of this one."), "{}", app.notice);
    // `:dj` does not switch it off any more; `o` and `:dj off` do.
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    for c in ":dj\n".chars() { key(&mut app, c); }
    assert!(app.dj_page.as_ref().is_some_and(|page| page.coming.on));
    // The key for the next song says at once what comes, and is given up with DJ mode.
    for c in ":next\n".chars() { key(&mut app, c); }
    assert_eq!(app.notice, into("b.flac"));
    key(&mut app, 'o');
    assert!(app.dj_page.as_ref().is_some_and(|page| !page.coming.on) && app.notice.starts_with("DJ mode is off"), "{}", app.notice);
    app.leave_dj();
    assert_eq!(queue(&mut app.api), songs);
    app.api.stop();
    drop(app);
    no_files_left();
}
