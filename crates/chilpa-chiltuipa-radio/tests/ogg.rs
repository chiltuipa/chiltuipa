//! Integration and property tests for chained Ogg (Vorbis, Opus, FLAC)
//! playback, VorbisComment song title delivery, lossless sample fidelity,
//! and untrusted Ogg input resilience.

use chilpa_chiltuipa_radio::{fuzz_relay_ogg_stream, PlayRelay, RadioError};
use ogg_pager::{
    paginate, CONTAINS_FIRST_PAGE_OF_BITSTREAM, CONTAINS_LAST_PAGE_OF_BITSTREAM,
};
use oxideav_opus::{Application as OpusApp, OpusEncoder};
use proptest::prelude::*;
use rusty_flac::Encoder as FlacEncoder;
use rusty_vorbis::VorbisEncoder;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn serve_http_counting_connections(
    content_type: &'static str,
    body: Vec<u8>,
    chunk_size: usize,
) -> (String, Arc<AtomicUsize>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let conns = Arc::new(AtomicUsize::new(0));
    let conns_bg = conns.clone();
    let handle = thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let _ = s.set_nonblocking(false);
            conns_bg.fetch_add(1, Ordering::SeqCst);
            let mut req = [0u8; 2048];
            let _ = s.read(&mut req);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nicy-name: Ogg Chain FM\r\nConnection: close\r\n\r\n"
            );
            if s.write_all(head.as_bytes()).is_ok() {
                for chunk in body.chunks(chunk_size) {
                    if s.write_all(chunk).is_err() {
                        break;
                    }
                    let _ = s.flush();
                }
            }
        }
    });
    (format!("http://127.0.0.1:{port}/stream.ogg"), conns, handle)
}

fn read_relay_http(relay_url: &str) -> (String, Vec<u8>) {
    let parsed = url::Url::parse(relay_url).unwrap();
    let mut client = TcpStream::connect(("127.0.0.1", parsed.port().unwrap())).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    client
        .write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", parsed.path()).as_bytes())
        .unwrap();
    let mut raw = Vec::new();
    client.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("HTTP headers missing");
    (String::from_utf8(raw[..split].to_vec()).unwrap(), raw[split + 4..].to_vec())
}

fn strip_icy_blocks(wire: &[u8], metaint: usize) -> (Vec<u8>, Vec<String>) {
    let mut audio = Vec::new();
    let mut metas = Vec::new();
    let mut pos = 0usize;
    while pos < wire.len() {
        let take = (wire.len() - pos).min(metaint);
        audio.extend_from_slice(&wire[pos..pos + take]);
        pos += take;
        if take == metaint && pos < wire.len() {
            let len = usize::from(wire[pos]) * 16;
            pos += 1;
            if len > 0 && pos + len <= wire.len() {
                let txt = String::from_utf8_lossy(&wire[pos..pos + len])
                    .trim_end_matches('\0')
                    .to_string();
                metas.push(txt);
            }
            pos = (pos + len).min(wire.len());
        }
    }
    (audio, metas)
}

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

    let bos_pages = paginate([header_pkts[0].as_slice()], serial, 0, CONTAINS_FIRST_PAGE_OF_BITSTREAM).unwrap();
    for mut p in bos_pages {
        p.header_mut().sequence_number = seq;
        seq += 1;
        p.gen_crc();
        out.extend_from_slice(&p.as_bytes());
    }

    if header_pkts.len() > 1 {
        let hdr_refs: Vec<&[u8]> = header_pkts[1..].iter().map(Vec::as_slice).collect();
        let hdr_pages = paginate(hdr_refs, serial, 0, 0).unwrap();
        for mut p in hdr_pages {
            p.header_mut().sequence_number = seq;
            seq += 1;
            p.gen_crc();
            out.extend_from_slice(&p.as_bytes());
        }
    }

    for (idx, (pkt, abgp)) in audio_pkts.iter().enumerate() {
        let flags = if idx + 1 == audio_pkts.len() {
            CONTAINS_LAST_PAGE_OF_BITSTREAM
        } else {
            0
        };
        let pages = paginate([pkt.as_slice()], serial, *abgp, flags).unwrap();
        for mut p in pages {
            p.header_mut().sequence_number = seq;
            seq += 1;
            p.gen_crc();
            out.extend_from_slice(&p.as_bytes());
        }
    }
    out
}

fn build_vorbis_logical(serial: u32, rate: u32, channels: u16, freq: f64, secs: f64, artist: &str, title: &str) -> Vec<u8> {
    let total = (f64::from(rate) * secs) as usize;
    let mut pcm = Vec::with_capacity(total * usize::from(channels));
    for i in 0..total {
        let s = (2.0 * std::f64::consts::PI * freq * (i as f64) / f64::from(rate)).sin() as f32 * 0.4;
        for _ in 0..channels {
            pcm.push(s);
        }
    }
    let mut enc = VorbisEncoder::default();
    enc.push_pcm_f32(&pcm, channels, rate).unwrap();
    enc.finish();
    let mut packets = Vec::new();
    while let Ok(p) = enc.next_packet() {
        packets.push(p);
    }
    let ident = packets[0].data.clone();
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend_from_slice(&encode_vorbis_comment_body("test", &[("ARTIST", artist), ("TITLE", title)]));
    comment.push(0x01); // framing bit
    let setup = packets[2].data.clone();

    let mut abgp = 0u64;
    let audio: Vec<(Vec<u8>, u64)> = packets[3..]
        .iter()
        .map(|p| {
            abgp += p.duration as u64;
            (p.data.clone(), abgp)
        })
        .collect();
    paginate_stream(serial, &[ident, comment, setup], &audio)
}

fn build_opus_logical(serial: u32, channels: u8, freq: f64, secs: f64, artist: &str, title: &str) -> Vec<u8> {
    let rate = 48_000usize;
    let frame_samples = 960usize; // 20 ms
    let n_frames = ((secs * 50.0) as usize).max(1);
    let mut enc = OpusEncoder::new(usize::from(channels), OpusApp::Audio, 64_000).unwrap();

    let pre_skip = 312u16;
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1);
    head.push(channels);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(0);

    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&encode_vorbis_comment_body("test", &[("ARTIST", artist), ("TITLE", title)]));

    let mut audio = Vec::with_capacity(n_frames);
    let mut abgp = u64::from(pre_skip);
    let mut pcm = vec![0i16; frame_samples * usize::from(channels)];
    for f in 0..n_frames {
        for i in 0..frame_samples {
            let t = ((f * frame_samples + i) as f64) / (rate as f64);
            let s = ((2.0 * std::f64::consts::PI * freq * t).sin() * 12_000.0) as i16;
            for c in 0..usize::from(channels) {
                pcm[i * usize::from(channels) + c] = s;
            }
        }
        let pkt = enc.encode_frame(&pcm).unwrap();
        abgp += frame_samples as u64;
        audio.push((pkt, abgp));
    }
    paginate_stream(serial, &[head, tags], &audio)
}

fn build_ogg_flac_logical(
    serial: u32,
    rate: u32,
    channels: u32,
    bps: u32,
    samples_interleaved: &[i32],
    artist: &str,
    title: &str,
) -> Vec<u8> {
    let mut enc = FlacEncoder::new(rate, channels, bps).unwrap();
    enc.push_interleaved(samples_interleaved).unwrap();
    let (frames, info) = enc.finish_frames();

    let mut bos = Vec::with_capacity(51);
    bos.extend_from_slice(b"\x7fFLAC");
    bos.push(1); // major
    bos.push(0); // minor
    bos.extend_from_slice(&1u16.to_be_bytes()); // 1 metadata header packet follows
    bos.extend_from_slice(b"fLaC");
    bos.push(0x00); // not last, STREAMINFO (0)
    bos.extend_from_slice(&34u32.to_be_bytes()[1..4]);
    bos.extend_from_slice(&info.to_bytes());

    let vc_body = encode_vorbis_comment_body("test", &[("ARTIST", artist), ("TITLE", title)]);
    let mut vc_pkt = Vec::with_capacity(4 + vc_body.len());
    vc_pkt.push(0x84); // last metadata block, type 4 (VORBIS_COMMENT)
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

fn goertzel_db(x: &[i32], sr: u32, freq: f64, bps: u8) -> f64 {
    let scale = f64::from(1i32 << (bps - 1));
    let coeff = 2.0 * (2.0 * std::f64::consts::PI * freq / f64::from(sr)).cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &raw in x {
        let v = f64::from(raw) / scale;
        let s0 = v + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
    let mag = power.sqrt() / (x.len().max(1) as f64 * 0.5);
    if mag <= 1e-12 {
        -120.0
    } else {
        20.0 * mag.log10()
    }
}

#[test]
fn chained_ogg_vorbis_plays_across_three_songs_and_emits_each_title() {
    let mut chain = Vec::new();
    chain.extend_from_slice(&build_vorbis_logical(101, 44_100, 2, 440.0, 0.4, "Alpha", "First Song"));
    chain.extend_from_slice(&build_vorbis_logical(102, 44_100, 1, 880.0, 0.4, "Beta", "Second Song"));
    chain.extend_from_slice(&build_vorbis_logical(103, 44_100, 2, 1320.0, 0.4, "Gamma", "Third Song"));

    let (url, conns, srv) = serve_http_counting_connections("application/ogg", chain, 4096);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(conns.load(Ordering::SeqCst), 1, "must stay on one upstream connection");
    assert_eq!(err, None);
    let low = head.to_ascii_lowercase();
    assert!(low.contains("content-type: audio/flac"), "{head}");
    assert!(low.contains("icy-metaint: 16384"), "{head}");

    let (flac, metas) = strip_icy_blocks(&body, 16_384);
    assert!(metas.iter().any(|m| m.contains("Alpha - First Song")), "{metas:?}");
    assert!(metas.iter().any(|m| m.contains("Beta - Second Song")), "{metas:?}");
    assert!(metas.iter().any(|m| m.contains("Gamma - Third Song")), "{metas:?}");

    let (info, planar) = rusty_flac::decode(&flac).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (44_100, 2, 16));
    assert!(planar[0].len() >= 45_000, "got {} samples", planar[0].len());
    let n = planar[0].len();
    assert!(goertzel_db(&planar[0][1000..n / 3 - 1000], 44_100, 440.0, 16) > -15.0);
    assert!(goertzel_db(&planar[0][n / 3 + 1000..2 * n / 3 - 1000], 44_100, 880.0, 16) > -15.0);
    assert!(goertzel_db(&planar[0][2 * n / 3 + 1000..n - 1000], 44_100, 1320.0, 16) > -15.0);
}

#[test]
fn chained_ogg_opus_plays_across_three_songs_with_channel_switch_and_titles() {
    let mut chain = Vec::new();
    chain.extend_from_slice(&build_opus_logical(201, 2, 440.0, 0.4, "Opus One", "Track A"));
    chain.extend_from_slice(&build_opus_logical(202, 1, 880.0, 0.4, "Opus Two", "Track B"));
    chain.extend_from_slice(&build_opus_logical(203, 2, 1320.0, 0.4, "Opus Three", "Track C"));

    let (url, conns, srv) = serve_http_counting_connections("audio/ogg", chain, 1448);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(conns.load(Ordering::SeqCst), 1);
    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    assert!(head.to_ascii_lowercase().contains("icy-metaint: 16384"), "{head}");

    let (flac, metas) = strip_icy_blocks(&body, 16_384);
    assert!(metas.iter().any(|m| m.contains("Opus One - Track A")), "{metas:?}");
    assert!(metas.iter().any(|m| m.contains("Opus Two - Track B")), "{metas:?}");
    assert!(metas.iter().any(|m| m.contains("Opus Three - Track C")), "{metas:?}");

    let (info, planar) = rusty_flac::decode(&flac).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (48_000, 2, 16));
    assert!(planar[0].len() >= 50_000, "got {} samples", planar[0].len());
    let n = planar[0].len();
    assert!(goertzel_db(&planar[0][2000..n / 3 - 2000], 48_000, 440.0, 16) > -18.0);
    assert!(goertzel_db(&planar[0][n / 3 + 2000..2 * n / 3 - 2000], 48_000, 880.0, 16) > -18.0);
    assert!(goertzel_db(&planar[0][2 * n / 3 + 2000..n - 2000], 48_000, 1320.0, 16) > -18.0);
}

#[test]
fn chained_ogg_flac_16bit_and_24bit_stay_bit_exact_lossless_across_songs() {
    for (bps, rate) in [(16u32, 44_100u32), (24u32, 48_000u32)] {
        let mut expected_l = Vec::new();
        let mut expected_r = Vec::new();
        let mut chain = Vec::new();

        for (idx, (artist, title, freq)) in [
            ("FLAC A", "Crystal", 440.0),
            ("FLAC B", "River", 880.0),
            ("FLAC C", "Summit", 1320.0),
        ]
        .iter()
        .enumerate()
        {
            let frames = (rate as usize) / 3;
            let amp = if bps == 16 { 18_000.0 } else { 4_500_000.0 };
            let mut interleaved = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                let l = ((2.0 * std::f64::consts::PI * freq * (i as f64) / f64::from(rate)).sin() * amp) as i32;
                let r = ((2.0 * std::f64::consts::PI * (freq * 0.5) * (i as f64) / f64::from(rate)).cos() * amp) as i32;
                expected_l.push(l);
                expected_r.push(r);
                interleaved.push(l);
                interleaved.push(r);
            }
            chain.extend_from_slice(&build_ogg_flac_logical(
                300 + idx as u32,
                rate,
                2,
                bps,
                &interleaved,
                artist,
                title,
            ));
        }

        let (url, conns, srv) = serve_http_counting_connections("audio/ogg", chain, 4096);
        let relay = PlayRelay::start(&url, &url, true).unwrap();
        let (head, body) = read_relay_http(relay.local_url());
        let err = relay.last_error();
        drop(relay);
        srv.join().unwrap();

        assert_eq!(conns.load(Ordering::SeqCst), 1, "{bps}-bit");
        assert_eq!(err, None, "{bps}-bit");
        assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{bps}-bit: {head}");

        let (flac, metas) = strip_icy_blocks(&body, 16_384);
        assert!(metas.iter().any(|m| m.contains("FLAC A - Crystal")), "{bps}-bit: {metas:?}");
        assert!(metas.iter().any(|m| m.contains("FLAC B - River")), "{bps}-bit: {metas:?}");
        assert!(metas.iter().any(|m| m.contains("FLAC C - Summit")), "{bps}-bit: {metas:?}");

        let (info, planar) = rusty_flac::decode(&flac).unwrap();
        assert_eq!(
            (info.sample_rate, info.channels, info.bits_per_sample),
            (rate, 2, bps)
        );
        assert_eq!(planar[0], expected_l, "{bps}-bit left samples differ");
        assert_eq!(planar[1], expected_r, "{bps}-bit right samples differ");
    }
}

#[test]
fn ogg_vorbis_rate_change_mid_chain_stops_cleanly_as_unsupported_format() {
    let mut chain = Vec::new();
    chain.extend_from_slice(&build_vorbis_logical(401, 44_100, 2, 440.0, 0.3, "A", "44k"));
    chain.extend_from_slice(&build_vorbis_logical(402, 48_000, 2, 880.0, 0.3, "B", "48k"));

    let (url, _, srv) = serve_http_counting_connections("application/ogg", chain, 4096);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (_head, _body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(err, Some(RadioError::UnsupportedFormat));
}

#[test]
fn ogg_flac_mono_then_stereo_plays_on_one_connection() {
    let rate = 44_100u32;
    let frames = rate as usize / 4;
    let mono_samples: Vec<i32> = (0..frames)
        .map(|i| ((2.0 * std::f64::consts::PI * 440.0 * (i as f64) / f64::from(rate)).sin() * 14_000.0) as i32)
        .collect();
    let mut stereo_samples = Vec::with_capacity(frames * 2);
    let mut exp_l = mono_samples.clone();
    let mut exp_r = mono_samples.clone();
    for i in 0..frames {
        let l = ((2.0 * std::f64::consts::PI * 880.0 * (i as f64) / f64::from(rate)).sin() * 14_000.0) as i32;
        let r = ((2.0 * std::f64::consts::PI * 660.0 * (i as f64) / f64::from(rate)).cos() * 14_000.0) as i32;
        exp_l.push(l);
        exp_r.push(r);
        stereo_samples.push(l);
        stereo_samples.push(r);
    }

    let mut chain = Vec::new();
    chain.extend_from_slice(&build_ogg_flac_logical(411, rate, 1, 16, &mono_samples, "Mono", "First"));
    chain.extend_from_slice(&build_ogg_flac_logical(412, rate, 2, 16, &stereo_samples, "Stereo", "Second"));

    let (url, conns, srv) = serve_http_counting_connections("application/ogg", chain, 4096);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(conns.load(Ordering::SeqCst), 1);
    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    let (flac, metas) = strip_icy_blocks(&body, 16_384);
    assert!(metas.iter().any(|m| m.contains("Mono - First")), "{metas:?}");
    assert!(metas.iter().any(|m| m.contains("Stereo - Second")), "{metas:?}");
    let (info, planar) = rusty_flac::decode(&flac).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (rate, 2, 16));
    assert_eq!(planar[0], exp_l);
    assert_eq!(planar[1], exp_r);
}

#[test]
fn ogg_flac_16bit_then_24bit_ends_with_retryable_error() {
    let rate = 44_100u32;
    let frames = rate as usize / 4;
    let pcm16: Vec<i32> = (0..frames * 2)
        .map(|i| ((2.0 * std::f64::consts::PI * 440.0 * (i as f64) / f64::from(rate)).sin() * 14_000.0) as i32)
        .collect();
    let pcm24: Vec<i32> = (0..frames * 2)
        .map(|i| ((2.0 * std::f64::consts::PI * 880.0 * (i as f64) / f64::from(rate)).sin() * 3_500_000.0) as i32)
        .collect();

    let mut chain = Vec::new();
    chain.extend_from_slice(&build_ogg_flac_logical(421, rate, 2, 16, &pcm16, "Bit16", "One"));
    chain.extend_from_slice(&build_ogg_flac_logical(422, rate, 2, 24, &pcm24, "Bit24", "Two"));

    let (url, _, srv) = serve_http_counting_connections("application/ogg", chain, 4096);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (_head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    let (flac, _) = strip_icy_blocks(&body, 16_384);
    let (info, planar) = rusty_flac::decode(&flac).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (rate, 2, 16));
    assert_eq!(planar[0].len(), frames);
    assert!(err.is_some_and(RadioError::is_retryable), "expected retryable error, got {err:?}");
}

#[test]
fn ogg_flac_6ch_then_stereo_ends_with_retryable_error() {
    let rate = 44_100u32;
    let frames = rate as usize / 4;
    let mut pcm6 = Vec::with_capacity(frames * 6);
    for i in 0..frames {
        let s = ((2.0 * std::f64::consts::PI * 440.0 * (i as f64) / f64::from(rate)).sin() * 14_000.0) as i32;
        for _ in 0..6 {
            pcm6.push(s);
        }
    }
    let pcm2: Vec<i32> = (0..frames * 2)
        .map(|i| ((2.0 * std::f64::consts::PI * 880.0 * (i as f64) / f64::from(rate)).sin() * 14_000.0) as i32)
        .collect();

    let mut chain = Vec::new();
    chain.extend_from_slice(&build_ogg_flac_logical(425, rate, 6, 16, &pcm6, "Surround", "One"));
    chain.extend_from_slice(&build_ogg_flac_logical(426, rate, 2, 16, &pcm2, "Stereo", "Two"));

    let (url, _, srv) = serve_http_counting_connections("application/ogg", chain, 4096);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (_head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    let (flac, _) = strip_icy_blocks(&body, 16_384);
    let (info, planar) = rusty_flac::decode(&flac).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (rate, 6, 16));
    assert_eq!(planar[0].len(), frames);
    assert!(err.is_some_and(RadioError::is_retryable), "expected retryable error, got {err:?}");
}

#[test]
fn ogg_chained_stream_fed_one_byte_at_a_time_matches_whole_stream() {
    let mut chain = Vec::new();
    chain.extend_from_slice(&build_opus_logical(431, 2, 440.0, 0.25, "Byte", "One"));
    chain.extend_from_slice(&build_opus_logical(432, 1, 880.0, 0.25, "Byte", "Two"));

    let (url_whole, _, srv_whole) = serve_http_counting_connections("application/ogg", chain.clone(), 64 * 1024);
    let relay_whole = PlayRelay::start(&url_whole, &url_whole, true).unwrap();
    let (_h_w, body_whole) = read_relay_http(relay_whole.local_url());
    let err_whole = relay_whole.last_error();
    drop(relay_whole);
    srv_whole.join().unwrap();
    assert_eq!(err_whole, None);

    let (url_byte, _, srv_byte) = serve_http_counting_connections("application/ogg", chain, 1);
    let relay_byte = PlayRelay::start(&url_byte, &url_byte, true).unwrap();
    let (head_byte, body_byte) = read_relay_http(relay_byte.local_url());
    let err_byte = relay_byte.last_error();
    drop(relay_byte);
    srv_byte.join().unwrap();

    assert_eq!(err_byte, None);
    assert!(head_byte.to_ascii_lowercase().contains("content-type: audio/flac"), "{head_byte}");
    let (flac_whole, _) = strip_icy_blocks(&body_whole, 16_384);
    let (flac_byte, metas_byte) = strip_icy_blocks(&body_byte, 16_384);
    assert!(metas_byte.iter().any(|m| m.contains("Byte - One")), "{metas_byte:?}");
    assert!(metas_byte.iter().any(|m| m.contains("Byte - Two")), "{metas_byte:?}");
    let (info_w, planar_w) = rusty_flac::decode(&flac_whole).unwrap();
    let (info_b, planar_b) = rusty_flac::decode(&flac_byte).unwrap();
    assert_eq!((info_b.sample_rate, info_b.channels, info_b.bits_per_sample), (info_w.sample_rate, info_w.channels, info_w.bits_per_sample));
    assert_eq!(planar_b, planar_w);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_or_corrupted_ogg_streams_never_panic(
        mut raw in proptest::collection::vec(any::<u8>(), 0..4096),
        flip_pos in 0usize..4096,
        flip_mask in any::<u8>(),
        use_real_prefix in any::<bool>(),
    ) {
        let mut data = if use_real_prefix {
            let mut base = build_opus_logical(501, 1, 440.0, 0.1, "Test", "Fuzz");
            if !base.is_empty() {
                let idx = flip_pos % base.len();
                base[idx] ^= flip_mask;
            }
            base.extend_from_slice(&raw);
            base
        } else {
            if raw.len() >= 4 && &raw[..4] == b"OggS" {
                raw[0] = b'X';
            }
            raw
        };
        let out = fuzz_relay_ogg_stream(&data);
        data.clear();
        prop_assert!(out.len() <= 8 * 1024 * 1024);
    }
}
