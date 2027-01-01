//! End-to-end tests through Chilpa's player (`FacadeEngine` with virtual
//! capture output): chained Ogg Vorbis, Opus, and FLAC playback across
//! multiple song transitions on a single connection with title updates.

mod common;

use chilpa_chiltuipa_remote::state::Mode;
use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
use common::turn;
use ogg_pager::{
    paginate, CONTAINS_FIRST_PAGE_OF_BITSTREAM, CONTAINS_LAST_PAGE_OF_BITSTREAM,
};
use oxideav_opus::{Application as OpusApp, OpusEncoder};
use rusty_flac::Encoder as FlacEncoder;
use rusty_vorbis::VorbisEncoder;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

fn encode_vorbis_comment_body(vendor: &str, comments: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(vendor.as_bytes());
    out.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for (k, v) in comments {
        let entry = format!("{k}={v}");
        out.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        out.extend_from_slice(entry.as_bytes());
    }
    out
}

fn paginate_stream(serial: u32, header_pkts: &[Vec<u8>], audio_pkts: &[(Vec<u8>, u64)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut seq = 0u32;

    for mut p in paginate([header_pkts[0].as_slice()], serial, 0, CONTAINS_FIRST_PAGE_OF_BITSTREAM).unwrap() {
        p.header_mut().sequence_number = seq;
        seq += 1;
        p.gen_crc();
        out.extend_from_slice(&p.as_bytes());
    }
    if header_pkts.len() > 1 {
        let hdr_refs: Vec<&[u8]> = header_pkts[1..].iter().map(Vec::as_slice).collect();
        for mut p in paginate(hdr_refs, serial, 0, 0).unwrap() {
            p.header_mut().sequence_number = seq;
            seq += 1;
            p.gen_crc();
            out.extend_from_slice(&p.as_bytes());
        }
    }
    for (idx, (pkt, abgp)) in audio_pkts.iter().enumerate() {
        let flags = if idx + 1 == audio_pkts.len() { CONTAINS_LAST_PAGE_OF_BITSTREAM } else { 0 };
        for mut p in paginate([pkt.as_slice()], serial, *abgp, flags).unwrap() {
            p.header_mut().sequence_number = seq;
            seq += 1;
            p.gen_crc();
            out.extend_from_slice(&p.as_bytes());
        }
    }
    out
}

fn build_vorbis_song(serial: u32, freq: f64, artist: &str, title: &str) -> Vec<u8> {
    let rate = 44_100u32;
    let total = rate as usize;
    let mut pcm = Vec::with_capacity(total * 2);
    for i in 0..total {
        let s = (2.0 * std::f64::consts::PI * freq * (i as f64) / f64::from(rate)).sin() as f32 * 0.35;
        pcm.push(s);
        pcm.push(s);
    }
    let mut enc = VorbisEncoder::default();
    enc.push_pcm_f32(&pcm, 2, rate).unwrap();
    enc.finish();
    let mut pkts = Vec::new();
    while let Ok(p) = enc.next_packet() {
        pkts.push(p);
    }
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend_from_slice(&encode_vorbis_comment_body("test", &[("ARTIST", artist), ("TITLE", title)]));
    comment.push(0x01);
    let mut abgp = 0u64;
    let audio: Vec<(Vec<u8>, u64)> = pkts[3..]
        .iter()
        .map(|p| {
            abgp += p.duration as u64;
            (p.data.clone(), abgp)
        })
        .collect();
    paginate_stream(serial, &[pkts[0].data.clone(), comment, pkts[2].data.clone()], &audio)
}

fn build_opus_song(serial: u32, freq: f64, artist: &str, title: &str) -> Vec<u8> {
    let mut enc = OpusEncoder::new(2, OpusApp::Audio, 64_000).unwrap();
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1);
    head.push(2);
    head.extend_from_slice(&312u16.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(0);
    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&encode_vorbis_comment_body("test", &[("ARTIST", artist), ("TITLE", title)]));

    let mut audio = Vec::new();
    let mut abgp = 312u64;
    let mut pcm = vec![0i16; 960 * 2];
    for f in 0..50usize {
        for i in 0..960usize {
            let t = ((f * 960 + i) as f64) / 48_000.0;
            let s = ((2.0 * std::f64::consts::PI * freq * t).sin() * 10_000.0) as i16;
            pcm[i * 2] = s;
            pcm[i * 2 + 1] = s;
        }
        abgp += 960;
        audio.push((enc.encode_frame(&pcm).unwrap(), abgp));
    }
    paginate_stream(serial, &[head, tags], &audio)
}

fn build_flac_song(serial: u32, freq: f64, artist: &str, title: &str) -> Vec<u8> {
    let rate = 44_100u32;
    let mut pcm = Vec::with_capacity(rate as usize * 2);
    for i in 0..rate as usize {
        let s = ((2.0 * std::f64::consts::PI * freq * (i as f64) / f64::from(rate)).sin() * 12_000.0) as i32;
        pcm.push(s);
        pcm.push(s);
    }
    let mut enc = FlacEncoder::new(rate, 2, 16).unwrap();
    enc.push_interleaved(&pcm).unwrap();
    let (frames, info) = enc.finish_frames();

    let mut bos = Vec::with_capacity(51);
    bos.extend_from_slice(b"\x7fFLAC");
    bos.push(1);
    bos.push(0);
    bos.extend_from_slice(&1u16.to_be_bytes());
    bos.extend_from_slice(b"fLaC");
    bos.push(0x00);
    bos.extend_from_slice(&34u32.to_be_bytes()[1..4]);
    bos.extend_from_slice(&info.to_bytes());

    let vc_body = encode_vorbis_comment_body("test", &[("ARTIST", artist), ("TITLE", title)]);
    let mut vc_pkt = Vec::with_capacity(4 + vc_body.len());
    vc_pkt.push(0x84);
    vc_pkt.extend_from_slice(&(vc_body.len() as u32).to_be_bytes()[1..4]);
    vc_pkt.extend_from_slice(&vc_body);

    let mut abgp = 0u64;
    let audio: Vec<(Vec<u8>, u64)> = frames
        .into_iter()
        .map(|f| {
            abgp += f.samples as u64;
            (f.data, abgp)
        })
        .collect();
    paginate_stream(serial, &[bos, vc_pkt], &audio)
}

struct StreamGate {
    inner: Mutex<(usize, bool)>,
    cv: Condvar,
}

impl StreamGate {
    fn new() -> Self {
        Self {
            inner: Mutex::new((0, false)),
            cv: Condvar::new(),
        }
    }

    fn advance_to(&self, stage: usize) {
        let mut g = self.inner.lock().unwrap();
        if g.0 < stage {
            g.0 = stage;
            self.cv.notify_all();
        }
    }

    fn wait_for(&self, need: usize, stop: &AtomicBool) -> bool {
        let mut g = self.inner.lock().unwrap();
        while g.0 < need && !g.1 && !stop.load(Ordering::Acquire) {
            let (next, _) = self.cv.wait_timeout(g, Duration::from_millis(50)).unwrap();
            g = next;
        }
        !g.1 && !stop.load(Ordering::Acquire)
    }

    fn close(&self) {
        let mut g = self.inner.lock().unwrap();
        g.1 = true;
        self.cv.notify_all();
    }
}

fn spawn_chained_station(
    segments: Vec<Vec<u8>>,
) -> (String, Arc<AtomicUsize>, Arc<StreamGate>, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = stop.clone();
    let conns = Arc::new(AtomicUsize::new(0));
    let conns_srv = conns.clone();
    let gate = Arc::new(StreamGate::new());
    let gate_srv = gate.clone();
    let handle = thread::spawn(move || {
        let mut handlers = Vec::new();
        let until = Instant::now() + Duration::from_secs(30);
        while !stop_srv.load(Ordering::Acquire) && Instant::now() < until {
            let Ok((mut s, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let stop_conn = stop_srv.clone();
            let segments = segments.clone();
            let conns_c = conns_srv.clone();
            let gate_c = gate_srv.clone();
            handlers.push(thread::spawn(move || {
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let head_req = String::from_utf8_lossy(&req[..n]);
                let reply = "HTTP/1.1 200 OK\r\nContent-Type: application/ogg\r\nicy-name: Ogg Radio\r\nConnection: close\r\n\r\n";
                if s.write_all(reply.as_bytes()).is_err() {
                    return;
                }
                if head_req.starts_with("HEAD ") {
                    return;
                }
                conns_c.fetch_add(1, Ordering::SeqCst);
                for (idx, seg) in segments.iter().enumerate() {
                    if idx > 0 && !gate_c.wait_for(idx, &stop_conn) {
                        return;
                    }
                    if s.write_all(seg).is_err() || s.flush().is_err() {
                        return;
                    }
                }
                gate_c.wait_for(segments.len(), &stop_conn);
            }));
        }
        for h in handlers {
            let _ = h.join();
        }
    });
    (format!("http://127.0.0.1:{port}/radio.ogg"), conns, gate, stop, handle)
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
        assert!(Instant::now() < end, "{what}: {:?}, np={:?}", seen.sound, seen.now_playing);
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn chilpa_plays_chained_ogg_vorbis_opus_and_flac_across_song_changes_without_reconnecting() {
    let _turn = turn();

    let vorbis_segs = vec![
        build_vorbis_song(1, 440.0, "Vorbis One", "Dawn"),
        build_vorbis_song(2, 660.0, "Vorbis Two", "Noon"),
        build_vorbis_song(3, 880.0, "Vorbis Three", "Dusk"),
    ];
    let opus_segs = vec![
        build_opus_song(11, 440.0, "Opus One", "Red"),
        build_opus_song(12, 660.0, "Opus Two", "Green"),
        build_opus_song(13, 880.0, "Opus Three", "Blue"),
    ];
    let flac_segs = vec![
        build_flac_song(21, 440.0, "Flac One", "North"),
        build_flac_song(22, 660.0, "Flac Two", "East"),
        build_flac_song(23, 880.0, "Flac Three", "West"),
    ];

    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);

    for (label, segs, titles) in [
        ("vorbis", vorbis_segs, ["Dawn", "Noon", "Dusk"]),
        ("opus", opus_segs, ["Red", "Green", "Blue"]),
        ("flac", flac_segs, ["North", "East", "West"]),
    ] {
        let (url, conns, gate, stop, srv) = spawn_chained_station(segs);
        engine.player(PlayerCmd::Station { url, name: format!("{label} FM"), public: false }).unwrap();
        for (idx, title) in titles.iter().enumerate() {
            until(&mut engine, &format!("{label} title {title}"), |seen| {
                seen.mode == Mode::Playing
                    && seen.sound.live
                    && seen.now_playing.as_ref().is_some_and(|n| n.title.contains(title))
            });
            gate.advance_to(idx + 1);
        }
        // At most one GET from resolve_address plus one single relay GET across all 3 songs.
        assert!(conns.load(Ordering::SeqCst) <= 2, "{label} reconnected: conns={}", conns.load(Ordering::SeqCst));
        stop.store(true, Ordering::Release);
        gate.close();
        srv.join().unwrap();
    }

    engine.player(PlayerCmd::Stop).unwrap();
}
