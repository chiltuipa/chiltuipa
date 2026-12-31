//! `:play WORDS` and `--play WORDS`: words to music without end, on the real facade and a small library.

mod common;

use chiltuipa::app::play_words::{understand, Outcome};
use chiltuipa::app::App;
use common::{app, settle, playable_wav, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

/// Hip-Hop and Hip Hop/Rap with Christmas in a title or an album, 25 jazz songs, a song and an artist named
/// Mountain, an album and a song that both hold "queen", three songs of a Christmas choir, and a song with no genre.
fn music(root: &Path) {
    let song = |artist: &str, album: &str, title: &str, genre: &str| {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        let mut tags = vec![("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TRCK", "1")];
        if !genre.is_empty() {
            tags.push(("TCON", genre));
        }
        playable_wav(&folder.join(format!("{title}.wav")), &tags);
    };
    for (title, genre) in [("Frost Christmas Beat", "Hip-Hop"), ("Snow Day", "Hip-Hop"), ("Christmas Rap", "Hip Hop/Rap"), ("Sleigh Ride", "Hip Hop/Rap")] {
        song("Rhyme Co", "Beats", title, genre);
    }
    song("Beat Crew", "Christmas Remix", "Jingle", "Hip-Hop");
    for n in 1..=25 {
        song("Jazz Quintet", "Blue Room", &format!("Blue {n:02}"), "Jazz");
    }
    // Long, so that it still plays when the next list of its Song Swarm comes, also on a slow machine.
    let climbing = root.join("Mountain").join("Climbing");
    std::fs::create_dir_all(&climbing).unwrap();
    common::long_wav(&climbing.join("Mississippi Queen.wav"), &[("TIT2", "Mississippi Queen"), ("TPE1", "Mountain"), ("TPE2", "Mountain"), ("TALB", "Climbing"), ("TRCK", "1"), ("TCON", "Rock")]);
    for n in 1..=15 {
        song("Frost Band", "Frosts", &format!("Frost Fifteen {n:02}"), "Blues");
    }
    // Five songs with "ember" in the title and eight long ones of their genre: a Song Swarm from one of them has songs to take.
    for n in 1..=5 {
        song("Ember Band", "Embers", &format!("Ember {n}"), "Soul");
    }
    for n in 1..=8 {
        let folder = root.join(format!("Glow Artist {n}")).join("Glows");
        std::fs::create_dir_all(&folder).unwrap();
        common::long_wav(&folder.join(format!("Glow {n:02}.wav")), &[("TIT2", &format!("Glow {n:02}")), ("TPE1", &format!("Glow Artist {n}")), ("TPE2", &format!("Glow Artist {n}")), ("TALB", "Glows"), ("TRCK", "1"), ("TCON", "Soul")]);
    }
    // The one song of a Song Swarm test whose guest is blocked: the list holds nothing else that is left.
    song("Solo Seed", "Alone", "Lone Cut (feat. Gate Guest)", "Polka");
    song("Gate Guest", "Guests", "Guest Own", "Polka");
    song("Anne Lace", "Queen Anne", "Tea", "Folk");
    for title in ["Christmas Eve", "Christmas Star", "Christmas Bells"] {
        song("Carol Choir", "Winter", title, "");
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

fn theme_line(app: &mut App, words: &str) -> String {
    match understand(&mut app.api, words) {
        Outcome::Theme(theme) => theme.line().to_string(),
        Outcome::Seed { name, .. } => format!("seed {name}"),
        Outcome::Ask(options) => format!("ask {}", options.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(" | ")),
        Outcome::Nothing(why) => format!("nothing {why}"),
    }
}

fn smart_names(app: &mut App) -> Vec<String> {
    let lists: Vec<serde_json::Value> = serde_json::from_str(&app.api.smart_lists_json()).unwrap();
    lists.iter().map(|l| l["name"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_words_become_one_line_one_smart_playlist_and_music_that_plays() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":play hip hop christmas\n");
    // "Loading…" stands before the line and cuts its end off, so the screen is read when the song plays.
    wait(&mut app, "it plays", |app| app.now.playing && !app.now.loading);
    let screen = settle(&mut app, 80, 24);
    assert!(app.notice.starts_with("Hip-Hop + \"christmas\": 3 songs, then a Song Swarm from \""), "{}", app.notice);
    assert!(screen.contains("Hip-Hop + \"christmas\": 3 songs, then a Song Swarm"), "{screen}");
    println!("{screen}");
    // The same words again use the same smart playlist.
    press(&mut app, ":play hip hop christmas\n");
    assert_eq!(smart_names(&mut app).iter().filter(|n| *n == "Play: hip hop christmas").count(), 1);
    let lists: Vec<serde_json::Value> = serde_json::from_str(&app.api.smart_lists_json()).unwrap();
    assert_eq!(lists[0]["description"], "Made by chiltuipa --play");
}

#[test]
fn the_initial_theme_line_stays_while_the_first_song_starts_even_if_swarm_refills_empty() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":play hip hop christmas\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    wait(&mut app, "the swarm refills", |app| app.swarm_draws() >= 2);
    assert!(app.notice.starts_with("Hip-Hop + \"christmas\": 3 songs, then a Song Swarm from \""), "{}", app.notice);
}

#[test]
fn cancelling_a_question_keeps_the_reply_when_swarm_refills_empty() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":play hip hop christmas\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    press(&mut app, ":play queen\n");
    assert!(app.notice.starts_with("Which one?"), "{}", app.notice);
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(app.notice, "Nothing was started");
    let draws = app.swarm_draws();
    wait(&mut app, "the swarm refills again", |app| app.swarm_draws() >= draws + 3);
    assert_eq!(app.notice, "Nothing was started");
}

#[test]
fn every_spelling_of_a_genre_is_the_same_music() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    for words in ["Hip-Hop", "hip hop", "HipHop", "HIP  HOP"] {
        let line = theme_line(&mut app, words);
        assert!(line.starts_with("Hip-Hop: 5 songs, then a Song Swarm from \""), "{words}: {line}");
    }
    let line = theme_line(&mut app, "Hip Hop/Rap");
    assert!(line.starts_with("Hip Hop/Rap: 2 songs, then a Song Swarm from \""), "{line}");
}

#[test]
fn a_broad_genre_says_without_end_and_christmas_words_find_christmas_music() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    assert_eq!(theme_line(&mut app, "jazz"), "Jazz: 25 songs, 1 min, without end");
    // No genre of that name: the words are in the titles and albums, at any time of the year.
    assert!(theme_line(&mut app, "christmas").starts_with("\"christmas\": 6 songs, then a Song Swarm from \""));
}

#[test]
fn one_song_album_or_artist_is_a_seed_several_meanings_are_asked() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    assert_eq!(theme_line(&mut app, "mississippi"), "seed Mississippi Queen");
    assert_eq!(theme_line(&mut app, "mountain"), "seed Mountain");
    assert_eq!(theme_line(&mut app, "queen"), "ask album Queen Anne | song Mississippi Queen");
    press(&mut app, ":play mountain\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Song Swarm from the artist Mountain");
    wait(&mut app, "the swarm plays", |app| app.now.playing && app.now.path.contains("Mississippi Queen"));
    // The question: one line, keys; a number chooses, any other key leaves it.
    press(&mut app, ":play queen\n");
    let asked = settle(&mut app, 80, 24);
    assert!(asked.contains("Which one? 1 album Queen Anne · 2 song Mississippi Queen · Esc cancels"), "{asked}");
    press(&mut app, "x");
    assert_eq!(app.notice, "Nothing was started");
    press(&mut app, ":play queen\n2");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Song Swarm from the song \"Mississippi Queen\" by Mountain");
}

#[test]
fn nothing_that_fits_starts_nothing_and_names_the_nearest_genres() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    assert_eq!(theme_line(&mut app, "jazzz"), "nothing Nothing fits \"jazzz\". Nearest genres: Jazz");
    assert_eq!(theme_line(&mut app, "hip hop zebra"), "nothing Nothing fits Hip-Hop + \"zebra\": no song has all of it");
    assert!(theme_line(&mut app, "   ").starts_with("nothing Say what to play"));
    press(&mut app, ":play qqqqqqqq\n");
    assert!(!app.now.playing && app.command.as_ref().is_some_and(|c| c.error.starts_with("Nothing fits")), "{:?}", app.command.as_ref().map(|c| c.error.clone()));
    assert!(!smart_names(&mut app).iter().any(|n| n.contains("qqqq")), "nothing was kept");
}

#[test]
fn it_plays_without_end_on_the_theme_and_no_song_comes_before_all_were_played() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":play jazz\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    let mut heard: Vec<String> = Vec::new();
    for _ in 0..60 {
        heard.push(app.now.path.clone());
        app.api.next_track();
        wait(&mut app, "the next song", |app| !app.now.path.is_empty() && app.now.path != *heard.last().unwrap());
    }
    assert!(heard.iter().all(|p| p.contains("Jazz Quintet")), "off the theme: {heard:?}");
    for round in heard.chunks(25).take(2) {
        let mut once: Vec<&String> = round.iter().collect();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), 25, "a song came twice before all were played");
    }
    // Another song than ours ends the endless play: nothing more is queued by it.
    press(&mut app, ":play hip hop\n");
    wait(&mut app, "it takes over", |app| app.now.path.contains("Rhyme Co") || app.now.path.contains("Beat Crew"));
}

#[test]
fn files_named_like_options_stay_files_and_wrong_use_is_refused_before_anything_starts() {
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_chiltuipa")).args(args).stdin(std::process::Stdio::null()).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    // After "--" a name that looks like an option is a file (here one that is not there), never the option.
    assert_eq!(run(&["--", "--play"]), (Some(2), "That file or folder is not there: --play\n".to_string()));
    assert_eq!(run(&["--play"]).0, Some(2));
    let (code, said) = run(&["--play", "jazz", "song.flac"]);
    assert_eq!((code, said.starts_with("--play takes words, not files")), (Some(2), true), "{said}");
    assert_eq!(run(&["--wider"]).0, Some(2));
    let (code, said) = run(&["--play", "jazz", "--swarm", "jazz"]);
    assert_eq!((code, said.starts_with("--play and --swarm do not go together")), (Some(2), true), "{said}");
    let (code, said) = run(&["--swarm", ""]);
    assert_eq!((code, said.starts_with("--swarm needs words to start from")), (Some(2), true), "{said}");
    assert_eq!(run(&["--swarm"]).0, Some(2));
}

/// The program in a pseudo-terminal, as the listener meets it (screens print with `--nocapture`).
#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn in_the_program_the_words_play_the_question_waits_and_nothing_that_fits_ends_with_an_error_code() {
    use std::process::Command;
    use std::time::{Duration, Instant};
    let turn = turn_with(music);
    let root = turn.clone();
    let socket = root.join("tmux-words");
    let tmux = |args: &[&str]| Command::new("tmux").arg("-S").arg(&socket).args(args).output().expect("tmux is needed for this test");
    let wait = |session: &str, word: &str| {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            let screen = String::from_utf8_lossy(&tmux(&["capture-pane", "-p", "-t", session]).stdout).into_owned();
            if screen.contains(word) {
                println!("--- {word:?}\n{screen}");
                return;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{screen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let program = |args: &str| format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache {1} {args}",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "words", "-x", "80", "-y", "24", &program("--play 'hip hop christmas'")]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    wait("words", "Hip-Hop + \"christmas\": 3 songs, then a Song Swarm from");
    wait("words", "▶");
    assert!(tmux(&["send-keys", "-t", "words", ":", "play queen", "Enter"]).status.success());
    wait("words", "Which one? 1 album Queen Anne · 2 song Mississippi Queen · Esc cancels");
    assert!(tmux(&["send-keys", "-t", "words", "Escape"]).status.success());
    wait("words", "Nothing was started");
    // Nothing fits (the first program is closed first: one program to a profile): the shell gets the words and an error code, no window opens.
    assert!(tmux(&["kill-session", "-t", "words"]).status.success());
    std::thread::sleep(Duration::from_millis(1500));
    let ended = tmux(&["new-session", "-d", "-s", "none", "-x", "80", "-y", "24", &format!("{}; echo exit=$?; sleep 20", program("--play 'jazzz'"))]);
    assert!(ended.status.success());
    wait("none", "Nearest genres: Jazz");
    wait("none", "exit=3");
    let ended = tmux(&["new-session", "-d", "-s", "swarm", "-x", "80", "-y", "24", &format!("{}; echo exit=$?; sleep 20", program("--swarm 'zzzz qqqq'"))]);
    assert!(ended.status.success());
    wait("swarm", "Nothing fits \"zzzz qqqq\"");
    wait("swarm", "exit=3");
    let _ = tmux(&["kill-server"]);
}

/// Numbers on a big real library, run by hand: `CHILTUIPA_REAL_WORDS="a|b|c"` and the profile of a copy in the
/// environment (see docs/test-plan.md). It prints kinds, counts and times only, never a name.
#[test]
#[ignore = "needs a big library of its own"]
fn real_library_numbers() {
    use std::time::Instant;
    let Ok(words) = std::env::var("CHILTUIPA_REAL_WORDS") else { return };
    // CHILTUIPA_REAL_LIST="a name|a search": a playlist of that name is made in the profile (a copy) from the songs
    // the search finds, before the words are read.
    if let Some(spec) = std::env::var("CHILTUIPA_REAL_LIST").ok().filter(|s| !s.is_empty()) {
        let (name, search) = spec.split_once('|').expect("name|search");
        let mut api = chiltuipa::services::new_facade();
        let _ = api.stats();
        let paths: Vec<String> = api.reader().unwrap().find(search, 100).tracks.iter().map(|t| t.path.clone()).collect();
        let id = api.create_playlist(name).expect("a playlist");
        println!("REAL list made with {} songs", api.add_to_playlist(id, &paths));
        chilpa_api::settle_preferences(std::time::Duration::from_secs(10));
    }
    for typed in words.split('|') {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        let _ = api.stats();
        let started = Instant::now();
        let outcome = understand(&mut api, typed);
        let first = started.elapsed();
        let (kind, count) = match &outcome {
            Outcome::Theme(theme) => ("theme", theme.line().split(':').nth(1).unwrap_or("").split(' ').nth(1).unwrap_or("?").to_string()),
            Outcome::Seed { .. } => ("seed", String::new()),
            Outcome::Ask(options) => ("ask", options.len().to_string()),
            Outcome::Nothing(why) => ("nothing", why.chars().filter(|c| c.is_ascii_digit() || *c == ' ').collect::<String>().split_whitespace().collect::<Vec<_>>().join(",")),
        };
        println!("REAL words={} kind={kind} n={count} first_line_ms={}", typed.split_whitespace().count(), first.as_millis());
        if let Outcome::Theme(_) = outcome {
            let mut app = App::new(api, common::terminal(true, false), true);
            let begun = Instant::now();
            app.play_begin(outcome);
            let begin = begun.elapsed();
            while !app.now.playing {
                app.tick();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            println!("REAL   until playing_ms={}", started.elapsed().as_millis());
            let (mut heard, mut slowest) = (std::collections::HashSet::new(), 0u128);
            for _ in 0..40 {
                let before = app.now.path.clone();
                app.api.next_track();
                // Only the program's own tick counts (the refill is in it), not the wait for the player.
                while app.now.path.is_empty() || app.now.path == before {
                    app.tick();
                    let started = Instant::now();
                    app.play_tick();
                    slowest = slowest.max(started.elapsed().as_micros());
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                heard.insert(app.now.path.clone());
            }
            println!("REAL   start_ms={} 40 skips, {} different songs, slowest play_tick_us={slowest}", begin.as_millis(), heard.len());
        }
    }
}

#[test]
fn a_swarm_from_words_starts_from_what_they_name_else_from_the_best_song() {
    use chiltuipa::app::play_words::understand_swarm;
    let _turn = turn_with(music);
    let mut app = app(true, false);
    let seed = |app: &mut App, words: &str| match understand_swarm(&mut app.api, words) {
        Outcome::Seed { name, by, .. } => format!("{name} / {by}"),
        Outcome::Nothing(why) => format!("nothing {why}"),
        _ => "other".to_string(),
    };
    // The artist, the song alone, and the title and the artist typed together in either order.
    assert_eq!(seed(&mut app, "mountain"), "Mountain / ");
    assert_eq!(seed(&mut app, "mississippi queen"), "Mississippi Queen / Mountain");
    assert_eq!(seed(&mut app, "mountain mississippi queen"), "Mississippi Queen / Mountain");
    assert_eq!(seed(&mut app, "queen mississippi"), "Mississippi Queen / Mountain");
    assert_eq!(seed(&mut app, "zzzz qqqq"), "nothing Nothing fits \"zzzz qqqq\"");
    assert!(seed(&mut app, "  ").starts_with("nothing Say what to start from"));
    press(&mut app, ":swarm mountain\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Song Swarm from the artist Mountain");
    wait(&mut app, "it plays", |app| app.now.playing);
    press(&mut app, ":swarm zzzz qqqq\n");
    assert!(app.command.as_ref().is_some_and(|c| c.error.starts_with("Nothing fits")));
}

#[test]
fn few_songs_play_once_and_a_song_swarm_goes_on_without_end() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":play ember\n");
    assert!(app.notice.starts_with("\"ember\": 5 songs, then a Song Swarm from \"Ember "), "{}", app.notice);
    wait(&mut app, "it plays", |app| app.now.playing);
    let mut heard: Vec<String> = Vec::new();
    for _ in 0..12 {
        heard.push(app.now.path.clone());
        app.api.next_track();
        wait(&mut app, "the next song", |app| !app.now.path.is_empty() && app.now.path != *heard.last().unwrap());
    }
    // The five songs with the word come first, each once; then songs that fit the last of them, none of the five again.
    let first: std::collections::HashSet<&String> = heard[..5].iter().collect();
    assert_eq!(first.len(), 5, "{heard:?}");
    assert!(heard[..5].iter().all(|p| p.contains("Ember Band")), "{heard:?}");
    assert!(heard[5..].iter().all(|p| !first.contains(p)), "a song of the few came again: {heard:?}");
}

/// The song that plays, with its place in the queue (the same song can be there twice), and the one that is next.
fn next_up(app: &mut App) -> (Option<(usize, String)>, Option<String>) {
    let place = app.api.now_playing().index;
    let mut rows = app.api.queue_rows().into_iter().map(|row| row.path);
    (rows.next().map(|path| (place, path)), rows.next())
}

#[test]
fn the_next_song_of_an_endless_swarm_stays_next_when_songs_are_drawn_and_when_the_library_changes() {
    let turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":swarm mountain\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    let new = turn.join("music").join("Late Band").join("Late");
    std::fs::create_dir_all(&new).unwrap();
    common::long_wav(&new.join("Late Song.wav"), &[("TIT2", "Late Song"), ("TPE1", "Late Band"), ("TPE2", "Late Band"), ("TALB", "Late"), ("TRCK", "1"), ("TCON", "Rock")]);
    let (mut compared, mut last) = (0, (None, None));
    // A list is made on other threads and comes when it is ready: a slow machine needs more than eight rounds.
    let (mut round, end) = (0, std::time::Instant::now() + std::time::Duration::from_secs(60));
    while round < 8 || compared <= 100 || app.swarm_draws() <= 2 {
        let draws = app.swarm_draws();
        if round == 3 {
            assert!(app.api.start_scan(&turn.join("music")), "{}", app.api.now_playing().error);
        }
        // Without a next song there is nothing to compare.
        while next_up(&mut app).1.is_none() {
            assert!(std::time::Instant::now() < end, "no next song: {compared} looks, {} lists", app.swarm_draws());
            app.tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(std::time::Instant::now() < end, "{compared} looks, {} lists in {round} rounds", app.swarm_draws());
        for _ in 0..40 {
            app.tick();
            let now = next_up(&mut app);
            // The same song still plays: what was next is next.
            if now.0.is_some() && now.0 == last.0 && last.1.is_some() {
                assert_eq!(now.1, last.1, "round {round}, {} lists drawn", app.swarm_draws() - draws);
                compared += 1;
            }
            last = now;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.api.next_track();
        round += 1;
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.api.scan_status().running {
        app.tick();
        assert!(std::time::Instant::now() < end, "the scan never ended");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn a_genre_and_words_with_no_song_in_both_play_the_words_alone_and_say_so_in_one_line() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    // Folk has one song, "frost" is in sixteen titles, none is both: the sixteen play, never the whole genre.
    assert_eq!(theme_line(&mut app, "folk frost"), "Nothing is both Folk and \"frost\". Playing \"frost\": 16 songs");
    press(&mut app, ":play folk frost\n");
    assert_eq!(app.notice, "Nothing is both Folk and \"frost\". Playing \"frost\": 16 songs");
    wait(&mut app, "it plays", |app| app.now.playing);
    assert!(!app.now.path.contains("Tea"), "{}", app.now.path);
}

#[test]
fn an_endless_swarm_whose_lists_are_all_blocked_stops_after_a_few_empty_lists() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":swarm lone cut\n");
    // Every other artist is blocked, and the seed names a blocked guest: the only song a list can hold is left out.
    for artist in ["Gate Guest", "Rhyme Co", "Beat Crew", "Jazz Quintet", "Mountain", "Frost Band", "Ember Band", "Anne Lace", "Carol Choir", "Glow Artist 1", "Glow Artist 2", "Glow Artist 3", "Glow Artist 4", "Glow Artist 5", "Glow Artist 6", "Glow Artist 7", "Glow Artist 8"] {
        app.api.blacklist_toggle_artist(artist, "");
    }
    // Each list is made on other threads and takes its time. Once it has stopped, more ticks draw no more of them.
    wait(&mut app, "it stops", |app| app.notice == "The Song Swarm has no more songs that fit");
    for _ in 0..400 {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let draws = app.swarm_draws();
    assert!(draws <= 6, "a swarm with nothing to play draws without end: {draws} lists");
    assert_eq!(app.notice, "The Song Swarm has no more songs that fit", "the listener is told in one sentence");
}
