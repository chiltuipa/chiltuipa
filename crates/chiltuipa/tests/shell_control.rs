//! Shell control (`headless`, `--headless`, `headless --stop`, `toggle`, `next`, `previous`, `seek`,
//! `volume`, `queue add`, `swarm`, `status`, `playlist new`), `--import-playlist` and decades / `:playlist new` smart rules.
#![cfg(target_os = "linux")]

mod common;

use chiltuipa::app::play_words::{understand, Outcome};
use chiltuipa::app::App;
use chiltuipa::shell::{clean_line, format_status_line, parse_seek, parse_volume, status_json, SeekSpec};
use chilpa_chiltuipa_remote::state::{ItemId, Mode, Model, NowPlaying, Repeat, Sound, Transport};
use common::{app, long_wav, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Home {
    dir: PathBuf,
}

fn add_nineties_alt_rock(root: &Path) {
    for (artist, album, title, genre, year) in [
        ("Velvet Static", "Split Sky", "Copper Wire", "Alternative Rock", "1994"),
        ("Velvet Static", "Split Sky", "Static Glow", "Alternative Rock", "1994"),
        ("Cedar Lane", "Rainy Tape", "Old Radio", "Alternative Rock", "1994"),
        ("Lone Artist", "Quiet Room", "Solo Cut (feat. Blocked Guest)", "Ambient", "2005"),
    ] {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        long_wav(
            &folder.join(format!("{title}.wav")),
            &[
                ("TIT2", title),
                ("TPE1", artist),
                ("TPE2", artist),
                ("TALB", album),
                ("TCON", genre),
                ("TYER", year),
                ("TRCK", "1"),
            ],
        );
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let root = turn_with(add_nineties_alt_rock);
    let scanned = root.join("scanned");
    let dir = common::base_temp().join(format!("ct-shell-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["config", "data", "cache"] {
        copy(&scanned.join(folder), &dir.join(folder));
    }
    std::fs::create_dir_all(dir.join("runtime")).unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::create_dir_all(dir.join("extra")).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    Home { dir }
}

impl Home {
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        c.args(args)
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| matches!(k.as_str(), "PATH" | "LD_LIBRARY_PATH" | "LANG" | "LC_ALL")))
            .env("HOME", &self.dir)
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("XDG_DATA_HOME", self.dir.join("data"))
            .env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("XDG_STATE_HOME", self.dir.join("state"))
            .env("XDG_RUNTIME_DIR", self.dir.join("runtime"))
            .env("CHILPA_DEV", "1")
            .env("CHILPA_CAPTURE_REALTIME", "1")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd(args).output().expect("run chiltuipa")
    }

    fn spawn(&self, args: &[&str]) -> Child {
        self.cmd(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("spawn chiltuipa")
    }

    fn socket_present(&self) -> bool {
        chilpa_chiltuipa_remote::unix::SocketPaths::new(Some(&self.dir.join("runtime")), chiltuipa::player::process::PROFILE)
            .unwrap()
            .socket()
            .exists()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.cmd(&["headless", "--stop"]).output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn seek_volume_and_status_format_parse_cleanly() {
    assert_eq!(parse_seek("+30").unwrap(), SeekSpec::RelativeMs(30_000));
    assert_eq!(parse_seek("-1:15").unwrap(), SeekSpec::RelativeMs(-75_000));
    assert_eq!(parse_seek("90").unwrap(), SeekSpec::AbsoluteMs(90_000));
    assert_eq!(parse_seek("1:30").unwrap(), SeekSpec::AbsoluteMs(90_000));
    assert!(parse_seek("").is_err());
    assert!(parse_seek("1:99").is_err());

    assert_eq!(parse_volume("40", 80).unwrap(), 40);
    assert_eq!(parse_volume("+15", 90).unwrap(), 100);
    assert_eq!(parse_volume("-25", 10).unwrap(), 0);
    assert_eq!(parse_volume("+2147483647", 80).unwrap(), 100);
    assert_eq!(parse_volume("-2147483648", 20).unwrap(), 0);
    assert!(parse_volume("120", 50).is_err());
    assert!(parse_volume("loud", 50).is_err());

    let model = Model {
        run: 1,
        seq: 1,
        now_playing: Some(NowPlaying {
            item: ItemId(1),
            title: "Copper Wire".into(),
            artist: "Velvet Static".into(),
            album: "Split Sky".into(),
            duration_ms: 185_000,
        }),
        transport: Transport { mode: Mode::Playing, position_ms: 42_000, rate_milli: 1000 },
        volume: 65,
        shuffle: false,
        stop_after: false,
        repeat: Repeat::All,
        library_rev: 0,
        queue: Default::default(),
        current: Some(ItemId(1)),
        sound: Sound { output: "Sonos Move".into(), ..Default::default() },
        server_setup: Default::default(),
        servers: Default::default(),
    };
    let line = format_status_line("{artist} - {title} ({volume} on {output})", &model, 42_000);
    assert_eq!(line, "Velvet Static - Copper Wire (65% on Sonos Move)");

    let mut literal_model = model.clone();
    literal_model.now_playing.as_mut().unwrap().title = "{artist}".into();
    assert_eq!(format_status_line("{title} by {artist}", &literal_model, 42_000), "{artist} by Velvet Static");
    let parsed: serde_json::Value = serde_json::from_str(&status_json(&model, 42_000)).unwrap();
    assert_eq!(parsed["state"], "playing");
    assert_eq!(parsed["artist"], "Velvet Static");
    assert_eq!(parsed["title"], "Copper Wire");
    assert_eq!(parsed["output"], "Sonos Move");
    assert_eq!(parsed["position_ms"], 42_000);
}

#[test]
fn decades_work_in_play_words_and_tui_smart_playlist_creation() {
    let _root = turn_with(add_nineties_alt_rock);
    let mut app = app(false, false);

    match understand(&mut app.api, "90s alt rock") {
        Outcome::Theme(theme) => {
            assert!(theme.line().contains("Alternative Rock"), "line={}", theme.line());
            assert!(theme.line().contains("1990s"), "line={}", theme.line());
        }
        other => panic!("expected Theme for 90s alt rock, got {}", match other {
            Outcome::Nothing(s) => s,
            _ => "non-theme".into(),
        }),
    }

    match understand(&mut app.api, "90s") {
        Outcome::Theme(theme) => assert!(theme.line().contains("1990s"), "line={}", theme.line()),
        _ => panic!("expected Theme for bare decade 90s"),
    }

    // `:playlist new NAME RULES` creates a smart playlist, while `:playlist new PLAIN` creates an empty plain playlist.
    press(&mut app, ":playlist new \"Nineties Alt\" year:1990..1999\n");
    let smart: Vec<serde_json::Value> = serde_json::from_str(&app.api.smart_lists_json()).unwrap();
    let eighties = smart.iter().find(|l| l["name"] == "Nineties Alt").expect("expected smart playlist Nineties Alt");
    let eighties_id = eighties["id"].as_i64().unwrap();
    assert!(!app.api.reader().unwrap().smart_list_page(eighties_id).1.is_empty(), "smart playlist should match 1994 tracks");

    press(&mut app, ":playlist new EmptyBox\n");
    let plain_lists = app.api.cached_playlists();
    assert!(plain_lists.iter().any(|p| p.name == "EmptyBox"), "expected plain playlist EmptyBox in {plain_lists:?}");
}

#[test]
fn shell_commands_fail_cleanly_when_no_player_is_running() {
    let home = home();
    for args in [
        &["status"][..],
        &["toggle"][..],
        &["next"][..],
        &["previous"][..],
        &["seek", "+10"][..],
        &["volume", "50"][..],
    ] {
        let out = home.run(args);
        assert!(!out.status.success(), "{args:?} must fail when player is absent");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(err.trim().lines().count(), 1, "{args:?} stderr should be one plain sentence: {err:?}");
    }
    // `-- <name>` keeps a subcommand name as a file argument (reaching terminal check here instead of shell dispatch).
    let out = home.run(&["--", "status"]);
    assert_eq!(out.status.code(), Some(2), "headless stdin should reach terminal check, not status command: stderr={:?}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn bad_output_lists_available_outputs_and_starts_nothing() {
    let home = home();
    let out = home.run(&["headless", "--play", "90s alt rock", "--output", "Nonexistent Speaker"]);
    assert!(!out.status.success(), "missing output must fail");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("Nonexistent Speaker"), "{err}");
    assert!(!home.socket_present(), "no background player must remain running when --output fails");
}

#[test]
fn speaker_names_with_control_characters_are_cleaned_in_shell_sentences() {
    let raw = serde_json::json!({
        "entries": [
            {"separator": true},
            {"text": "DLNA / UPnP", "note": true},
            {"act": "connect", "protocol": "upnp", "id": "uuid:evil", "text": "Living\x1b]0;evil\x07\u{202e} Room", "detail": "", "checked": false}
        ],
        "searching": false,
        "active": false
    })
    .to_string();
    let cast = chilpa_chiltuipa_outputs::read_cast_json(&raw, false);
    let (groups, _, _) = chilpa_chiltuipa_outputs::resolve_all(Vec::new(), &cast, String::new(), Default::default());
    let matched = chilpa_chiltuipa_outputs::match_name(&groups, "Missing Speaker");
    let sentence = chilpa_chiltuipa_outputs::name_error_sentence("Missing Speaker", &matched);
    let cleaned = clean_line(&sentence);
    assert!(!cleaned.chars().any(char::is_control), "{cleaned:?}");
    assert!(!cleaned.contains('\u{202e}'), "{cleaned:?}");
    assert!(cleaned.contains("Living]0;evil Room"), "{cleaned:?}");
    assert_eq!(clean_line("bad\x1b[31m\nline\u{202e}"), "bad[31mline");
}

#[test]
fn headless_refuses_links_before_starting_player() {
    let home = home();
    let out = home.run(&["headless", "https://open.spotify.com/album/123"]);
    assert_eq!(out.status.code(), Some(2), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.trim().is_empty(), "expected clear refusal sentence on stderr");
    assert!(!home.socket_present(), "no player should start when headless refuses a link");
}

#[test]
fn headless_file_open_and_swarm_that_start_nothing_fail_and_leave_no_player() {
    let home = home();
    let bad_file = home.dir.join("extra/not-audio.txt");
    std::fs::write(&bad_file, "hello").unwrap();
    let out = home.run(&["headless", bad_file.to_str().unwrap()]);
    assert!(!out.status.success(), "non-audio file must fail: stdout={}", String::from_utf8_lossy(&out.stdout));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.trim().is_empty(), "expected failure notice on stderr for non-audio file");
    assert!(!home.socket_present(), "no player must remain after failed file open");

    let empty_dir = home.dir.join("extra/empty");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let out = home.run(&["headless", empty_dir.to_str().unwrap()]);
    assert!(!out.status.success(), "empty folder must fail: stdout={}", String::from_utf8_lossy(&out.stdout));
    assert!(!String::from_utf8_lossy(&out.stderr).trim().is_empty());
    assert!(!home.socket_present(), "no player must remain after failed folder open");

    // Block all artists so `Solo Cut (feat. Blocked Guest)` matches as seed, then `swarm_refill` finds nothing playable.
    {
        let _guard = common::turn();
        common::set_profile(&home.dir);
        let mut api = chiltuipa::services::new_facade();
        for artist in ["Velvet Static", "Cedar Lane", "Blocked Guest"] {
            api.blacklist_toggle_artist(artist, "");
        }
        chilpa_api::settle_preferences(Duration::from_secs(5));
        drop(api);
        common::set_profile(&_guard);
    }
    let out = home.run(&["headless", "--swarm", "Solo Cut"]);
    assert!(!out.status.success(), "blocked swarm must fail: stdout={}", String::from_utf8_lossy(&out.stdout));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.trim().is_empty(), "expected swarm failure notice on stderr");
    assert!(!home.socket_present(), "no player must remain after failed swarm");
}

#[test]
fn playlist_new_play_with_bad_output_leaves_no_playlist() {
    let home = home();
    let out = home.run(&[
        "playlist",
        "new",
        "Aborted List",
        "--rules",
        "year:1990..1999",
        "--play",
        "--output",
        "Nonexistent Speaker",
    ]);
    assert!(!out.status.success(), "bad --output must fail");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Nonexistent Speaker"));
    assert!(!home.socket_present(), "no player must remain when playlist --play --output fails");

    let _guard = common::turn();
    common::set_profile(&home.dir);
    let mut api = chiltuipa::services::new_facade();
    let smart: Vec<serde_json::Value> = serde_json::from_str(&api.smart_lists_json()).unwrap();
    drop(api);
    common::set_profile(&_guard);
    assert!(!smart.iter().any(|l| l["name"] == "Aborted List"), "playlist should not be saved on bad --output: {smart:?}");
}

#[test]
fn headless_playback_controls_status_watch_and_playlist_cli_work_end_to_end() {
    let home = home();
    let extra = home.dir.join("extra/Guest Track.wav");
    long_wav(&extra, &[("TIT2", "Guest Track"), ("TPE1", "Guest"), ("TALB", "Single"), ("TYER", "1995"), ("TRCK", "1")]);

    // 1. Start headless playback with decades + genre alias + `--output` by name.
    let out = home.run(&["--headless", "--play", "90s alt rock", "--output", "Write to a file"]);
    assert!(out.status.success(), "headless failed: stderr={}", String::from_utf8_lossy(&out.stderr));
    let line = String::from_utf8_lossy(&out.stdout);
    assert!(line.contains("Write to a file"), "one line should name what plays and where: {line:?}");

    // 2. Check status (plain, JSON, format).
    let st = home.run(&["status", "--json"]);
    assert!(st.status.success(), "status --json failed: {}", String::from_utf8_lossy(&st.stderr));
    let json: serde_json::Value = serde_json::from_slice(&st.stdout).expect("valid status JSON");
    assert_eq!(json["state"], "playing", "expected playing in {json}");

    let fmt = home.run(&["status", "--format", "{state}:{artist} - {title}"]);
    assert!(fmt.status.success());
    let fmt_str = String::from_utf8_lossy(&fmt.stdout);
    assert!(fmt_str.contains(':'), "{fmt_str:?}");

    // 3. Start `status --watch` before sending volume change, verify it receives initial + changed line.
    let mut watcher = home.spawn(&["status", "--format", "v={volume}", "--watch"]);
    let (tx, rx) = std::sync::mpsc::channel();
    let stdout = watcher.stdout.take().unwrap();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let _ = tx.send(std::mem::take(&mut line));
        }
    });
    let first_watch = rx.recv_timeout(Duration::from_secs(5)).expect("initial status --watch line");
    assert!(first_watch.starts_with("v="), "{first_watch:?}");

    // 4. Volume, seek, queue add, toggle, next, previous, swarm.
    let vol = home.run(&["volume", "42"]);
    assert!(vol.status.success(), "volume 42 failed: {}", String::from_utf8_lossy(&vol.stderr));
    let mut saw_42 = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(500)) {
            if line.trim() == "v=42%" {
                saw_42 = true;
                break;
            }
        }
    }
    let _ = watcher.kill();
    let _ = watcher.wait();
    assert!(saw_42, "status --watch should see volume change to 42%");

    assert!(home.run(&["seek", "+5"]).status.success());
    assert!(home.run(&["next"]).status.success());
    assert!(home.run(&["previous"]).status.success());
    assert!(home.run(&["queue", "add", extra.to_str().unwrap()]).status.success());
    let after_add: serde_json::Value = serde_json::from_slice(&home.run(&["status", "--json"]).stdout).unwrap();
    assert!(after_add["queue_len"].as_u64().unwrap_or(0) >= 2, "{after_add}");

    assert!(home.run(&["toggle"]).status.success());
    let paused: serde_json::Value = serde_json::from_slice(&home.run(&["status", "--json"]).stdout).unwrap();
    assert_eq!(paused["state"], "paused", "{paused}");

    // 5. `chiltuipa swarm` on running player (failure leaves existing playback alone, success switches) and `playlist new`.
    let bad_sw = home.run(&["swarm", "zzzz qqqq"]);
    assert!(!bad_sw.status.success(), "unknown swarm must fail even when already playing");
    assert!(!String::from_utf8_lossy(&bad_sw.stderr).trim().is_empty());

    let sw = home.run(&["swarm", "Velvet Static"]);
    assert!(sw.status.success(), "swarm failed: {}", String::from_utf8_lossy(&sw.stderr));

    // `status --watch` exits 0 cleanly when the reader closes the pipe.
    let mut pipe_watch = home.spawn(&["status", "--watch"]);
    let pipe_out = pipe_watch.stdout.take().unwrap();
    let mut pipe_reader = BufReader::new(pipe_out);
    let mut first_line = String::new();
    assert!(pipe_reader.read_line(&mut first_line).unwrap() > 0);
    drop(pipe_reader);
    let _ = home.run(&["volume", "45"]);
    assert!(pipe_watch.wait().unwrap().success(), "status --watch must exit 0 on broken pipe");

    let pl = home.run(&["playlist", "new", "Nineties List", "--rules", "year:1990..1999", "--play"]);
    assert!(pl.status.success(), "playlist new --play failed: {}", String::from_utf8_lossy(&pl.stderr));
    let pl_out = String::from_utf8_lossy(&pl.stdout);
    assert!(pl_out.contains("Nineties List"), "{pl_out}");

    // 6. Stop headless player.
    let stop = home.run(&["headless", "--stop"]);
    assert!(stop.status.success(), "headless --stop failed: {}", String::from_utf8_lossy(&stop.stderr));
    assert!(!home.run(&["status"]).status.success(), "status after stop must fail");
}

/// An address on this machine where nothing listens.
fn dead_station() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://127.0.0.1:{}/dead.mp3", listener.local_addr().unwrap().port())
}

/// A station on this machine: a minute of silence, as a stream.
fn live_station() -> String {
    use std::io::{Read, Write};
    let data: u32 = 60 * 16_000;
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for part in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 8_000u32.to_le_bytes().to_vec(), 16_000u32.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        wav.extend(part);
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", wav.len()).into_bytes();
    reply.extend_from_slice(&wav);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let reply = reply.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(&reply);
            });
        }
    });
    format!("http://127.0.0.1:{port}/live.wav")
}

#[test]
fn headless_radio_that_never_plays_fails_with_a_reason_and_leaves_no_player() {
    let home = home();
    let out = home.run(&["headless", "--radio", &dead_station()]);
    assert_eq!(out.status.code(), Some(1), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty(), "a station that never played prints no 'playing' line: {}", String::from_utf8_lossy(&out.stdout));
    assert!(!String::from_utf8_lossy(&out.stderr).trim().is_empty(), "the reason goes to stderr");
    assert!(!home.socket_present(), "the player started here must be ended");
}

#[test]
fn headless_radio_that_never_plays_leaves_the_music_that_was_on() {
    let home = home();
    let first = home.run(&["--headless", "--play", "90s alt rock", "--output", "Write to a file"]);
    assert!(first.status.success(), "stderr={}", String::from_utf8_lossy(&first.stderr));
    let out = home.run(&["headless", "--radio", &dead_station()]);
    assert_eq!(out.status.code(), Some(1), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(!String::from_utf8_lossy(&out.stderr).trim().is_empty());
    assert!(home.socket_present(), "a player that was already there stays");
    let status: serde_json::Value = serde_json::from_slice(&home.run(&["status", "--json"]).stdout).unwrap();
    assert_eq!(status["state"], "playing", "{status}");
}

#[test]
fn headless_radio_that_plays_says_so() {
    let home = home();
    let out = home.run(&["headless", "--radio", &live_station(), "--output", "Write to a file"]);
    assert!(out.status.success(), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().lines().count(), 1, "{}", String::from_utf8_lossy(&out.stdout));
    let status: serde_json::Value = serde_json::from_slice(&home.run(&["status", "--json"]).stdout).unwrap();
    assert_eq!(status["state"], "playing", "{status}");
}

#[test]
fn the_headless_flag_is_dropped_only_before_the_separator() {
    use std::ffi::OsString;
    let args: Vec<OsString> = ["--headless", "--play", "x", "--", "--headless", "a.flac"].iter().map(OsString::from).collect();
    let kept: Vec<String> = chiltuipa::shell::without_headless(&args).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(kept, ["--play", "x", "--", "--headless", "a.flac"]);
}

#[test]
fn playlist_new_play_that_starts_nothing_says_the_playlist_was_made() {
    let home = home();
    let out = home.run(&["playlist", "new", "Empty Years", "--rules", "year:1900..1901", "--play"]);
    assert_eq!(out.status.code(), Some(1), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("Empty Years") && err.contains("Created smart playlist"), "the failure also says that the playlist was made: {err}");
    assert!(!home.socket_present(), "no player must remain");
}

#[test]
fn playlist_new_play_skips_missing_first_track_and_keeps_playing() {
    let home = home();
    let music = home.dir.join("extra/missing_first");
    std::fs::create_dir_all(&music).unwrap();
    let first = music.join("01-gone.wav");
    let second = music.join("02-here.wav");
    long_wav(
        &first,
        &[("TIT2", "Gone First"), ("TPE1", "Skip Test"), ("TPE2", "Skip Test"), ("TALB", "Missing Album"), ("TCON", "Ambient"), ("TYER", "1998"), ("TRCK", "1")],
    );
    long_wav(
        &second,
        &[("TIT2", "Here Second"), ("TPE1", "Skip Test"), ("TPE2", "Skip Test"), ("TALB", "Missing Album"), ("TCON", "Ambient"), ("TYER", "1998"), ("TRCK", "2")],
    );
    {
        let _guard = common::turn();
        common::set_profile(&home.dir);
        let mut api = chiltuipa::services::new_facade();
        assert!(api.start_scan(&music), "{}", api.now_playing().error);
        while api.scan_status().running {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(api);
        common::set_profile(&_guard);
    }
    std::fs::remove_file(&first).unwrap();

    let out = home.run(&["playlist", "new", "Skip First", "--rules", "artist:\"Skip Test\"", "--play", "--output", "Write to a file"]);
    assert!(out.status.success(), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("(2 songs)"), "both tracks should be in the playlist before play: {stdout}");
    assert!(home.socket_present(), "player must stay running after skipping an unavailable first track");
    let status: serde_json::Value = serde_json::from_slice(&home.run(&["status", "--json"]).stdout).unwrap();
    assert_eq!(status["state"], "playing", "{status}");
    assert_eq!(status["title"], "Here Second", "{status}");
}

#[test]
fn import_playlist_makes_a_playlist_names_what_is_missing_and_leaves() {
    let home = home();
    let file = home.dir.join("road trip.m3u8");
    std::fs::write(&file, "#EXTM3U\n#EXTINF:45,Velvet Static - Copper Wire\n/elsewhere/a.flac\n#EXTINF:45,Nobody - Nothing\n/elsewhere/b.flac\n").unwrap();
    let empty = home.dir.join("empty.m3u8");
    std::fs::write(&empty, "#EXTM3U\n").unwrap();
    let out = home.run(&["--import-playlist", file.to_str().unwrap()]);
    let (said, err) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    assert_eq!(out.status.code(), Some(0), "{said}{err}");
    assert_eq!(said, "Imported road trip: 1 of 2 songs found\n1 song was not found:\n  2  Nobody - Nothing\n", "{err}");

    // More files, as a shell makes them of *.m3u8: each is done, and one that gives nothing is an error.
    let out = home.run(&["--import-playlist", empty.to_str().unwrap(), file.to_str().unwrap()]);
    let (said, err) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    assert_eq!(out.status.code(), Some(1), "{said}{err}");
    assert!(said.starts_with("Imported road trip (2): 1 of 2 songs found\n"), "the first one is still there: {said}");
    assert!(err.contains("empty.m3u8: That playlist file names no songs"), "{err}");

    // A folder stands for the playlist files in it.
    let folder = home.dir.join("lists");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(&file, folder.join("one.m3u8")).unwrap();
    std::fs::copy(&file, folder.join("two.m3u")).unwrap();
    let out = home.run(&["--import-playlist", folder.to_str().unwrap()]);
    let (said, err) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    assert_eq!(out.status.code(), Some(0), "{said}{err}");
    assert!(said.contains("Imported one: 1 of 2 songs found") && said.contains("Imported two: 1 of 2 songs found"), "{said}{err}");

    let out = home.run(&["--import-playlist", file.to_str().unwrap(), "--play", "jazz"]);
    assert_eq!(out.status.code(), Some(2));
}
