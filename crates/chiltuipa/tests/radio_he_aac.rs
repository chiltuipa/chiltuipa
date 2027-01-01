//! End-to-end tests through Chilpa's player (`FacadeEngine` with virtual
//! capture output): HE-AAC v1 and v2 playback through the relay, live ICY song
//! title delivery, station switching, stop cleanup, and mid-stream rate change.

mod common;

use chilpa_chiltuipa_remote::state::Mode;
use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
use common::turn;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn radio_fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../chilpa-chiltuipa-radio/tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn wrap_icy(audio: &[u8], metaint: usize, title: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(audio.len() + 256);
    let mut pos = 0usize;
    let mut sent = false;
    while pos < audio.len() {
        let take = (audio.len() - pos).min(metaint);
        out.extend_from_slice(&audio[pos..pos + take]);
        pos += take;
        if take == metaint {
            if !sent {
                sent = true;
                let meta = format!("StreamTitle='{title}';");
                let units = meta.len().div_ceil(16);
                out.push(units as u8);
                out.extend_from_slice(meta.as_bytes());
                out.resize(out.len() + (units * 16 - meta.len()), 0);
            } else {
                out.push(0);
            }
        }
    }
    out
}

fn spawn_station(
    content_type: &'static str,
    icy_metaint: Option<usize>,
    chunks: Vec<(Vec<u8>, &'static str)>,
) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = stop.clone();
    let handle = thread::spawn(move || {
        let mut conns = Vec::new();
        let until = Instant::now() + Duration::from_secs(30);
        while !stop_srv.load(Ordering::Acquire) && Instant::now() < until {
            let Ok((mut s, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let stop_conn = stop_srv.clone();
            let chunks = chunks.clone();
            conns.push(thread::spawn(move || {
                let mut req = [0u8; 2048];
                let _ = s.read(&mut req);
                let icy_hdr = match icy_metaint {
                    Some(m) => format!("icy-metaint: {m}\r\n"),
                    None => String::new(),
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nicy-name: Lab HE Station\r\n{icy_hdr}Connection: close\r\n\r\n"
                );
                if s.write_all(head.as_bytes()).is_err() {
                    return;
                }
                let mut idx = 0usize;
                while !stop_conn.load(Ordering::Acquire) && Instant::now() < until {
                    let (ref bytes, title) = chunks[idx % chunks.len()];
                    let wire = match icy_metaint {
                        Some(m) => wrap_icy(bytes, m, title),
                        None => bytes.clone(),
                    };
                    if s.write_all(&wire).is_err() {
                        break;
                    }
                    idx += 1;
                    thread::sleep(Duration::from_millis(20));
                }
            }));
        }
        for c in conns {
            let _ = c.join();
        }
    });
    (format!("http://127.0.0.1:{port}/live"), stop, handle)
}

fn until(
    engine: &mut chiltuipa::player::FacadeEngine,
    what: &str,
    done: impl Fn(&chilpa_chiltuipa_remote::observe::Observed) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        engine.tick();
        let seen = engine.observe();
        if done(&seen) {
            return;
        }
        assert!(Instant::now() < end, "{what}: {:?}", seen.sound);
        thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn chilpa_plays_he_aac_v1_with_icy_titles_switches_to_v2_and_stops_cleanly() {
    let _turn = turn();
    let hev1 = radio_fixture("tones_hev1.aac");
    let hev2 = radio_fixture("lr_hev2.aac");

    let (url1, stop1, srv1) = spawn_station(
        "audio/aacp",
        Some(1024),
        vec![(hev1.clone(), "First HE Track"), (hev1, "Second HE Track")],
    );
    let (url2, stop2, srv2) = spawn_station("audio/aac", Some(1024), vec![(hev2, "Stereo PS Track")]);

    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);

    let baseline_threads = std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(1);

    engine
        .player(PlayerCmd::Station { url: url1, name: "HE v1 FM".into(), public: false })
        .unwrap();
    until(&mut engine, "HE-AAC v1 plays and announces first ICY title", |seen| {
        seen.mode == Mode::Playing
            && seen.sound.live
            && seen.now_playing.as_ref().is_some_and(|n| n.title.contains("First HE Track"))
    });
    until(&mut engine, "second ICY title arrives during playback", |seen| {
        seen.now_playing.as_ref().is_some_and(|n| n.title.contains("Second HE Track"))
    });

    engine
        .player(PlayerCmd::Station { url: url2, name: "HE v2 FM".into(), public: false })
        .unwrap();
    until(&mut engine, "switching to HE-AAC v2 plays and announces PS title", |seen| {
        seen.mode == Mode::Playing
            && seen.sound.live
            && seen.now_playing.as_ref().is_some_and(|n| n.title.contains("Stereo PS Track"))
    });

    engine.player(PlayerCmd::Stop).unwrap();
    stop1.store(true, Ordering::Release);
    stop2.store(true, Ordering::Release);
    srv1.join().unwrap();
    srv2.join().unwrap();

    drop(engine);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let count = std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(1);
        if count <= baseline_threads {
            break;
        }
        assert!(Instant::now() < deadline, "thread leak: base={baseline_threads}, now={count}");
        thread::sleep(Duration::from_millis(20));
    }
}
