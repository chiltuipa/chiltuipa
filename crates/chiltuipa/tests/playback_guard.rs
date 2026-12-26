//! The seam: nothing in `app/` or `ui.rs` but `app/playback.rs` may call a facade method that
//! plays, queues or steers the transport, or the window in Remote mode would make sound itself.

use std::path::Path;

/// Facade methods that play, queue, steer, or change what the music is played to.
const GUARDED: &[&str] = &[
    "play_from", "play_hit", "play_next_here", "play_later_here", "enqueue_here", "enqueue", "add_to_queue",
    "listen_command", "listen_row_action", "listen_menu", "listen_rows", "listen_add", "play_saved_playlist", "open_media", "listen_playing_key",
    "set_paused", "seek", "next_track", "back_pressed", "set_shuffle", "set_repeat", "set_player_volume",
    "set_player_muted", "sleep_in_minutes", "act_on_found", "queue_rows", "clear_queue", "set_keep_queue",
    "use_output_as_chosen", "use_output", "set_alsa_plugin", "set_dsd_mode", "set_exclusive", "set_reserving",
    "set_forcing_rate", "set_gapless", "set_normalize", "like_playing_and_play", "like_playing", "set_infinite", "infinite", "stop", "set_sleep_timer", "ab_mark", "ab_clear",
];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_playback_rs_calls_a_playing_or_queueing_facade_method() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("ui.rs")];
    sources(&src.join("app"), &mut files);
    let mut found = Vec::new();
    for file in files.into_iter().filter(|f| !f.ends_with("app/playback.rs")) {
        for (n, line) in std::fs::read_to_string(&file).unwrap().lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            for name in GUARDED {
                if code.contains(&format!("api.{name}(")) {
                    found.push(format!("{}:{}: api.{name}", file.display(), n + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "outside app/playback.rs: {found:#?}");
}
