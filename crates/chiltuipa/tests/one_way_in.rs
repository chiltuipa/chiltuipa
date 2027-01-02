//! There is one way in: only `src/app/start.rs` may call a function of Chilpa's facade that plays a
//! song, queues one or goes on playing. Any other file that does is named here with its line and the
//! call, because a rule about what may play (a ban) would not hold for it.

use std::path::{Path, PathBuf};

/// The one file that may.
const GATE: &str = "chiltuipa/src/app/start.rs";
/// Where the way in hands on: `app/playback.rs` asks who makes the sound (this window or a background player) and
/// the engine of the player (`player/engine.rs`) is the facade of the process that plays. DJ mode (`dj.rs`) works on the
/// queue of either: it puts a mixed file in the place of a song that stands there already, and the song back. None of them
/// decides what may play: a song reaches them only through the gate or from a window that came through it.
const BEHIND: &[&str] = &["chiltuipa/src/app/playback.rs", "chiltuipa/src/player/engine.rs", "chiltuipa/src/dj.rs"];

/// One call that only has the name of a forbidden one: the softmax of the beat finder picks the kernel for the processor with
/// `dispatch()`. That crate does not depend on Chilpa's facade, so it reaches no player. A second one there, or any other
/// forbidden call in that file, is named like everywhere else.
const NAMESAKE: (&str, &str) = ("chilpa-chiltuipa-beats/src/net.rs", "dispatch");

/// Calls of the facade that can make a song sound or put one into a queue, whatever the thing they are called on is named.
const FORBIDDEN: &[&str] = &[
    "act_on_found", "act_on_found_songs", "album_action", "album_later", "album_listen_action", "answer_resume", "back_pressed",
    "cast_act", "dispatch", "enqueue", "enqueue_album", "enqueue_here", "listen_add", "listen_command", "listen_create", "listen_merge",
    "listen_paths_action", "listen_play", "listen_replace", "listen_row_action", "listen_split", "listen_undo", "list_play", "move_queued", "next_track", "open_media", "open_source_playlist",
    "play_album", "play_cd", "play_file", "play_folder", "play_from", "play_genre", "play_hit", "play_later", "play_later_here", "play_list",
    "play_list_or_offer", "play_next", "play_next_here", "play_playlist_file", "play_saved_playlist", "play_smart_list", "play_tracks", "play_url",
    "previous_track", "remove_from_queue", "set_automix", "set_infinite", "set_paused", "slop_lists_command", "slop_lists_play", "sources_command", "tags_play",
];
/// On the facade itself also what a later Chilpa may add under these beginnings.
const BEGINNINGS: &[&str] = &["play_", "enqueue", "queue_and_", "resume_play"];
/// Questions of the facade that begin like that and play nothing.
const HARMLESS: &[&str] = &["play_indicator_animated"];

/// The source without comments and without what stands in quotes, line for line.
fn code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') { chars.next(); }
            }
            '"' => {
                out.push('"');
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => { if chars.next() == Some('\n') { out.push('\n'); } }
                        '"' => break,
                        '\n' => out.push('\n'),
                        _ => {}
                    }
                }
                out.push('"');
            }
            // A quote as a character is not the start of a text.
            '\'' if chars.peek() == Some(&'"') => { chars.next(); }
            c => out.push(c),
        }
    }
    out
}

/// The line and the name of every call in `text` that only the gate may make.
fn calls(text: &str) -> Vec<(usize, String)> {
    let code = code(text);
    let bytes = code.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if !word(bytes[at]) { at += 1; continue; }
        let from = at;
        while at < bytes.len() && word(bytes[at]) { at += 1; }
        let name = &code[from..at];
        let before = code[..from].trim_end();
        // A method or a path; a function of the program's own that is defined or called by its bare name is not the facade's.
        if !(before.ends_with('.') || before.ends_with("::")) { continue; }
        let owner = before.trim_end_matches(['.', ':']).trim_end();
        let facade = owner.ends_with("api") || owner.ends_with("api()") || owner.ends_with("Chilpa");
        // The program's own `self.play_…` is not the facade's; a module of that name is none either.
        let own = owner.ends_with("self") || owner.ends_with("chilpa_api");
        if (FORBIDDEN.contains(&name) && !own) || (facade && !HARMLESS.contains(&name) && BEGINNINGS.iter().any(|b| name.starts_with(b))) {
            found.push((code[..from].matches('\n').count() + 1, name.to_string()));
        }
    }
    found
}

/// What is wrong among the calls `found` in the file `name`: all but the one namesake.
fn wrong_in(name: &str, mut found: Vec<(usize, String)>) -> Vec<(usize, String)> {
    if name == NAMESAKE.0 {
        if let Some(at) = found.iter().position(|(_, call)| call == NAMESAKE.1) { found.remove(at); }
    }
    found
}

fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() { sources(&path, into); } else if path.extension().is_some_and(|e| e == "rs") { into.push(path); }
    }
}

#[test]
fn only_the_gate_starts_or_queues_songs() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.parent().unwrap();
    let mut files = Vec::new();
    // Every crate of this repository; inside Chilpa's tree the folder also holds Chilpa's own crates, and only this program is looked at.
    if root.join("chilpa-api").exists() {
        sources(&here.join("src"), &mut files);
    } else {
        for entry in std::fs::read_dir(root).unwrap().flatten().filter(|e| e.path().join("Cargo.toml").exists() && e.path().join("src").exists()) {
            sources(&entry.path().join("src"), &mut files);
        }
    }
    assert!(files.len() > 40, "the sources were not found: {}", files.len());
    let mut wrong = Vec::new();
    let (mut gate, mut behind) = (0, 0);
    for file in files {
        let name = file.strip_prefix(root).unwrap().display().to_string().replace('\\', "/");
        let found = calls(&std::fs::read_to_string(&file).unwrap());
        if name == GATE {
            gate = found.len();
            continue;
        }
        if BEHIND.contains(&name.as_str()) {
            behind += found.len();
            continue;
        }
        wrong.extend(wrong_in(&name, found).into_iter().map(|(line, call)| format!("{name}:{line} calls {call}()")));
    }
    assert!(gate + behind >= 10, "the gate and what it hands on make {} such calls; this test no longer sees them", gate + behind);
    assert!(wrong.is_empty(), "songs may be started and queued only through {GATE}, or a ban does not hold:\n  {}", wrong.join("\n  "));
}

#[test]
fn a_call_is_seen_however_it_is_written() {
    for (text, call) in [
        ("fn a() { self.api.play_from(&paths, 0); }", "play_from"),
        ("self.api\n    .play_next_here(&p)", "play_next_here"),
        ("let c = &mut self.api; c.enqueue_here(&p)", "enqueue_here"),
        ("Chilpa::play_url(&mut self.api, u)", "play_url"),
        ("let f = Chilpa::play_from;", "play_from"),
        ("api.play_something_new()", "play_something_new"),
        ("self.api.set_paused(false)", "set_paused"),
        ("let q = '\"'; self.api.next_track();", "next_track"),
    ] {
        assert_eq!(calls(text).into_iter().map(|(_, name)| name).collect::<Vec<_>>(), [call], "{text}");
    }
    for text in ["// self.api.play_from(x)", "\"self.api.play_from(x)\"", "fn play_from() {}", "self.play_playlist()", "self.api.player_volume()", "self.api.playlist(1)", "self.api.play_indicator_animated()"] {
        assert_eq!(calls(text), [], "{text}");
    }
    assert_eq!(calls("a\nb\n  self.api.play_hit(1)"), [(3, "play_hit".to_string())]);
}

#[test]
fn the_namesake_is_let_through_once_and_in_its_file_only() {
    let wrong = |name: &str, text: &str| wrong_in(name, calls(text)).into_iter().map(|(line, _)| line).collect::<Vec<_>>();
    let (file, one) = (NAMESAKE.0, "Softmax::new_mut(scores).dispatch();\n");
    assert_eq!(wrong(file, one), []);
    assert_eq!(wrong(file, &one.repeat(2)), [2], "a second one is named");
    assert_eq!(wrong(file, "a.dispatch();\nself.api.play_from(x);"), [2], "another call is named");
    assert_eq!(wrong("chilpa-chiltuipa-voices/src/net.rs", one), [1], "another file is named");
}
