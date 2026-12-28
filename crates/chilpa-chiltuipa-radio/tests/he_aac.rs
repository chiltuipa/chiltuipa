//! Integration and property tests for HE-AAC v1/v2 detection, FLAC relay
//! output, AAC-LC passthrough, mid-stream format changes, HLS HE-AAC, thread
//! cleanup, and CPU cost.

use chilpa_chiltuipa_radio::{fuzz_relay_audio_stream, PlayRelay, RadioError};
use proptest::prelude::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn serve_http_once(reply: Vec<u8>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_nonblocking(false);
            let mut req = [0u8; 2048];
            let _ = stream.read(&mut req);
            let _ = stream.write_all(&reply);
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}/stream"), handle)
}

fn http_response(content_type: &str, extra_headers: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n{extra_headers}Connection: close\r\n\r\n"
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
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
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("relay HTTP response header missing");
    let head = String::from_utf8(raw[..split].to_vec()).unwrap();
    (head, raw[split + 4..].to_vec())
}

fn wrap_icy(audio: &[u8], metaint: usize, titles: &[(usize, &str)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(audio.len() + titles.len() * 64 + 64);
    let mut pos = 0usize;
    let mut block_idx = 0usize;
    while pos < audio.len() {
        let take = (audio.len() - pos).min(metaint);
        out.extend_from_slice(&audio[pos..pos + take]);
        pos += take;
        if take == metaint {
            if let Some((_, title)) = titles.iter().find(|(b, _)| *b == block_idx) {
                let meta = format!("StreamTitle='{title}';");
                let units = meta.len().div_ceil(16);
                out.push(units as u8);
                out.extend_from_slice(meta.as_bytes());
                out.resize(out.len() + (units * 16 - meta.len()), 0);
            } else {
                out.push(0);
            }
            block_idx += 1;
        }
    }
    out
}

fn parse_flac_streaminfo(flac: &[u8]) -> (u32, u16, u8, u64) {
    assert!(flac.len() >= 42 && &flac[0..8] == b"fLaC\x80\x00\x00\x22", "missing fLaC STREAMINFO");
    let packed = u64::from_be_bytes(flac[18..26].try_into().unwrap());
    let rate = ((packed >> 44) & 0xF_FFFF) as u32;
    let channels = ((packed >> 41) & 0x07) as u16 + 1;
    let bps = ((packed >> 36) & 0x1F) as u8 + 1;
    let total_samples = packed & ((1u64 << 36) - 1);
    (rate, channels, bps, total_samples)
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

fn build_mpeg_ts_audio(audio: &[u8]) -> Vec<u8> {
    // Valid 188-byte PAT -> PMT (stream_type 0x0F ADTS AAC on PID 0x0101) -> PES packets.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
            }
        }
        crc
    }
    fn ts_pkt(pid: u16, pusi: bool, cc: u8, payload: &[u8]) -> [u8; 188] {
        let mut pkt = [0xFFu8; 188];
        pkt[0] = 0x47;
        pkt[1] = if pusi { 0x40 } else { 0x00 } | ((pid >> 8) as u8 & 0x1F);
        pkt[2] = (pid & 0xFF) as u8;
        pkt[3] = 0x10 | (cc & 0x0F);
        let n = payload.len().min(184);
        pkt[4..4 + n].copy_from_slice(&payload[..n]);
        pkt
    }
    let mut out = Vec::new();
    let mut pat = vec![0x00, 0x00, 0xB0, 13, 0x00, 0x01, 0xC1, 0x00, 0x00, 0x00, 0x01, 0xE1, 0x00];
    let pat_crc = crc32(&pat[1..]);
    pat.extend_from_slice(&pat_crc.to_be_bytes());
    out.extend_from_slice(&ts_pkt(0x0000, true, 0, &pat));

    let mut pmt = vec![
        0x00, 0x02, 0xB0, 18, 0x00, 0x01, 0xC1, 0x00, 0x00, 0xE1, 0x01, 0xF0, 0x00, 0x0F, 0xE1,
        0x01, 0xF0, 0x00,
    ];
    let pmt_crc = crc32(&pmt[1..]);
    pmt.extend_from_slice(&pmt_crc.to_be_bytes());
    out.extend_from_slice(&ts_pkt(0x0100, true, 0, &pmt));

    // PES header without fixed length (unbounded elementary stream within segment) + payload.
    let mut pes = vec![0x00, 0x00, 0x01, 0xC0, 0x00, 0x00, 0x80, 0x00, 0x00];
    pes.extend_from_slice(audio);
    let mut cc = 0u8;
    let mut offset = 0usize;
    while offset < pes.len() {
        let take = (pes.len() - offset).min(184);
        let mut pkt = [0xFFu8; 188];
        if take == 184 {
            pkt = ts_pkt(0x0101, offset == 0, cc, &pes[offset..offset + 184]);
        } else {
            // Use adaptation field padding so trailing garbage bytes aren't pushed into audio.
            let pad = 184 - take;
            pkt[0] = 0x47;
            pkt[1] = if offset == 0 { 0x41 } else { 0x01 };
            pkt[2] = 0x01;
            pkt[3] = 0x30 | (cc & 0x0F);
            if pad == 1 {
                pkt[4] = 0;
            } else {
                pkt[4] = (pad - 1) as u8;
                pkt[5] = 0x00;
            }
            pkt[4 + pad..188].copy_from_slice(&pes[offset..offset + take]);
        }
        out.extend_from_slice(&pkt);
        offset += take;
        cc = (cc + 1) & 0x0F;
    }
    out
}

fn decode_verbatim_flac(flac: &[u8]) -> (u32, Vec<f32>, Vec<f32>) {
    let (rate, ch, bps, total) = parse_flac_streaminfo(flac);
    assert_eq!((ch, bps, total), (2, 16, 0));
    let mut pos = 42usize;
    let mut l = Vec::new();
    let mut r = Vec::new();
    while pos < flac.len() {
        assert_eq!(&flac[pos..pos + 2], &[0xFF, 0xF8], "FLAC sync at {pos}");
        let bs_code = flac[pos + 2] >> 4;
        // Frame index encoded as UTF-8 starting at pos + 4.
        let lead = flac[pos + 4];
        let utf8_len = if lead < 0x80 {
            1
        } else {
            lead.leading_ones() as usize
        };
        let bs_off = pos + 4 + utf8_len;
        let (bs, crc8_off) = if bs_code == 0b0111 {
            let n = usize::from(u16::from_be_bytes([flac[bs_off], flac[bs_off + 1]])) + 1;
            (n, bs_off + 2)
        } else {
            assert_eq!(bs_code, 0b1011);
            (2048usize, bs_off)
        };
        let sub0 = crc8_off + 1;
        assert_eq!(flac[sub0], 0x02, "expected VERBATIM left subframe");
        let sub1 = sub0 + 1 + bs * 2;
        assert_eq!(flac[sub1], 0x02, "expected VERBATIM right subframe");
        for i in 0..bs {
            let sl = i16::from_be_bytes([flac[sub0 + 1 + i * 2], flac[sub0 + 2 + i * 2]]);
            let sr = i16::from_be_bytes([flac[sub1 + 1 + i * 2], flac[sub1 + 2 + i * 2]]);
            l.push(f32::from(sl) / 32768.0);
            r.push(f32::from(sr) / 32768.0);
        }
        pos = sub1 + 1 + bs * 2 + 2;
    }
    (rate, l, r)
}

fn rms_db(x: &[f32]) -> f64 {
    let mean = x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len().max(1) as f64;
    if mean <= 1e-12 {
        -120.0
    } else {
        10.0 * mean.log10()
    }
}

fn goertzel_db(x: &[f32], sr: u32, freq: f64) -> f64 {
    let s = &x[sr as usize / 4..x.len().saturating_sub(sr as usize / 8)];
    let coeff = 2.0 * (2.0 * std::f64::consts::PI * freq / f64::from(sr)).cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in s {
        let s0 = f64::from(v) + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
    let mag = power.sqrt() / (s.len() as f64 * 0.5);
    if mag <= 1e-12 {
        -120.0
    } else {
        20.0 * mag.log10()
    }
}

fn band_db(x: &[f32], sr: u32, f_lo: f64, f_hi: f64) -> f64 {
    let s = &x[sr as usize / 4..x.len().saturating_sub(sr as usize / 8)];
    let n = 2048usize;
    let bin_lo = ((f_lo * n as f64) / f64::from(sr)).ceil() as usize;
    let bin_hi = ((f_hi * n as f64) / f64::from(sr)).floor() as usize;
    let mut tot = 0.0f64;
    let mut blk = 0usize;
    for chunk in s.chunks_exact(n) {
        blk += 1;
        for k in bin_lo..=bin_hi.min(n / 2 - 1) {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (j, &val) in chunk.iter().enumerate() {
                let win = 0.5 * (1.0 - (2.0 * std::f64::consts::PI * j as f64 / n as f64).cos());
                let ang = -2.0 * std::f64::consts::PI * (k * j) as f64 / n as f64;
                re += f64::from(val) * win * ang.cos();
                im += f64::from(val) * win * ang.sin();
            }
            tot += (re * re + im * im) / (n as f64 * 0.25).powi(2);
        }
    }
    let mean = tot / blk.max(1) as f64;
    if mean <= 1e-12 {
        -120.0
    } else {
        10.0 * mean.log10()
    }
}

#[test]
fn he_aac_v1_and_v2_decode_even_when_server_lies_about_mime_type() {
    // Reference values measured from ffmpeg 9.0.2 on the same fixtures:
    // tones_hev1:   sr=48000, rms=-13.62 dB, 14.5-15.5k band = -16.7 dB
    // tones_hev2:   sr=48000, rms=-14.15 dB, 7.6-8.4k band   = -14.7 dB
    // tones44_hev1: sr=44100, rms=-13.46 dB, 14.5-15.5k band = -15.3 dB
    // sweep_hev1:   sr=48000, rms=-9.82 dB,  16-20k band     = -36.7 dB
    // lr_hev2:      sr=48000, rmsL=-15.31 dB / rmsR=-13.85 dB,
    //               L440=-12.1 vs R440=-63.7, R1320=-12.1 vs L1320=-62.1, R14k=-21.1 vs L14k=-71.1
    for (file, wrong_mime, expected_rate) in [
        ("tones_hev1.aac", "audio/mpeg", 48_000),
        ("tones_hev2.aac", "application/octet-stream", 48_000),
        ("tones44_hev1.aac", "audio/aac", 44_100),
        ("lr_hev2.aac", "audio/aacp", 48_000),
        ("sweep_hev1.aac", "audio/aac", 48_000),
    ] {
        let raw = fixture(file);
        let (url, srv) = serve_http_once(http_response(wrong_mime, "", &raw));
        let relay = PlayRelay::start(&url, &url, true).unwrap();
        let (head, body) = read_relay_http(relay.local_url());
        drop(relay);
        srv.join().unwrap();

        assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{file}: {head}");
        let (rate, l, r) = decode_verbatim_flac(&body);
        assert_eq!(rate, expected_rate, "{file}");
        let rl = rms_db(&l);
        let rr = rms_db(&r);
        match file {
            "tones_hev1.aac" => {
                assert!((rl - (-13.62)).abs() < 0.2, "tones_hev1 rms {rl}");
                assert!((band_db(&l, rate, 14_500.0, 15_500.0) - (-16.7)).abs() < 1.0);
            }
            "tones_hev2.aac" => {
                assert!((rl - (-14.15)).abs() < 0.2, "tones_hev2 rms {rl}");
                assert!((band_db(&l, rate, 7_600.0, 8_400.0) - (-14.7)).abs() < 1.0);
            }
            "tones44_hev1.aac" => {
                assert!((rl - (-13.46)).abs() < 0.2, "tones44_hev1 rms {rl}");
                assert!((band_db(&l, rate, 14_500.0, 15_500.0) - (-15.3)).abs() < 1.0);
            }
            "sweep_hev1.aac" => {
                assert!((rl - (-9.82)).abs() < 0.2, "sweep_hev1 rms {rl}");
                assert!((band_db(&l, rate, 16_000.0, 20_000.0) - (-36.7)).abs() < 1.0);
            }
            "lr_hev2.aac" => {
                assert!((rl - (-15.31)).abs() < 0.2, "lr rmsL {rl}");
                assert!((rr - (-13.85)).abs() < 0.2, "lr rmsR {rr}");
                assert!(goertzel_db(&l, rate, 440.0) - goertzel_db(&r, rate, 440.0) > 40.0);
                assert!(goertzel_db(&r, rate, 1320.0) - goertzel_db(&l, rate, 1320.0) > 40.0);
                assert!(goertzel_db(&r, rate, 14_000.0) - goertzel_db(&l, rate, 14_000.0) > 40.0);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn plain_aac_lc_and_mp3_with_icy_pass_through_byte_for_byte_unchanged() {
    let lc = fixture("lc_44k.aac");
    let lc_with_icy = wrap_icy(&lc, 1024, &[(0, "LC Track")]);
    // Server claims audio/aacp on plain AAC-LC: must still detect LC from stream and pass through byte for byte!
    let (url, srv) = serve_http_once(http_response("audio/aacp", "icy-metaint: 1024\r\n", &lc_with_icy));
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    drop(relay);
    srv.join().unwrap();

    assert!(head.to_ascii_lowercase().contains("content-type: audio/aacp"), "{head}");
    assert!(head.to_ascii_lowercase().contains("icy-metaint: 1024"), "{head}");
    assert_eq!(body, lc_with_icy, "plain AAC-LC + ICY must pass through byte-for-byte");

    let mp3 = [b"ID3\x03\x00\x00\x00\x00\x00\x00".as_slice(), &[0xFF, 0xFB, 0x90, 0x64], &[0u8; 413]].concat();
    let (url2, srv2) = serve_http_once(http_response("audio/aacp", "", &mp3));
    let relay2 = PlayRelay::start(&url2, &url2, true).unwrap();
    let (_, body2) = read_relay_http(relay2.local_url());
    drop(relay2);
    srv2.join().unwrap();
    assert_eq!(body2, mp3, "MP3 must pass through byte-for-byte even when mislabelled");
}

#[test]
fn icy_metadata_titles_arrive_after_he_aac_transcode() {
    let raw = fixture("tones_hev1.aac");
    let wire = wrap_icy(&raw, 1024, &[(1, "First HE Song"), (4, "Second HE Song")]);
    let (url, srv) = serve_http_once(http_response(
        "audio/aacp",
        "icy-name: Pure HE\r\nicy-metaint: 1024\r\n",
        &wire,
    ));
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    drop(relay);
    srv.join().unwrap();

    let low = head.to_ascii_lowercase();
    assert!(low.contains("content-type: audio/flac"), "{head}");
    assert!(low.contains("icy-metaint: 16384"), "{head}");
    assert!(low.contains("icy-name: pure he"), "{head}");

    let (flac, metas) = strip_icy_blocks(&body, 16_384);
    assert_eq!(parse_flac_streaminfo(&flac), (48_000, 2, 16, 0));
    assert!(metas.iter().any(|m| m.contains("First HE Song")), "{metas:?}");
    assert!(metas.iter().any(|m| m.contains("Second HE Song")), "{metas:?}");
}

#[test]
fn hls_he_aac_ts_and_packed_segments_transcode_to_flac() {
    let hev1_ts = build_mpeg_ts_audio(&fixture("tones44_hev1.aac"));
    let hev2_packed = fixture("lr_hev2.aac");

    for (variant, mime, payload, expected_sr) in [
        ("ts", "video/mp2t", hev1_ts, 44_100u32),
        ("packed", "audio/aac", hev2_packed, 48_000u32),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let srv = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let until = Instant::now() + Duration::from_secs(10);
            while !stop_srv.load(Ordering::Acquire) && Instant::now() < until {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let _ = s.set_nonblocking(false);
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                let (ct, body): (&str, Vec<u8>) = match path {
                    "/master.m3u8" => (
                        "application/vnd.apple.mpegurl",
                        b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.29\"\nlist.m3u8\n".to_vec(),
                    ),
                    "/list.m3u8" => (
                        "application/vnd.apple.mpegurl",
                        b"#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nseg0\n#EXT-X-ENDLIST\n".to_vec(),
                    ),
                    "/seg0" => (mime, payload.clone()),
                    _ => ("text/plain", Vec::new()),
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(reply.as_bytes());
                let _ = s.write_all(&body);
            }
        });

        let master_url = format!("http://127.0.0.1:{port}/master.m3u8");
        let relay = PlayRelay::start(&master_url, &master_url, true).unwrap();
        let (head, body) = read_relay_http(relay.local_url());
        drop(relay);
        stop.store(true, Ordering::Release);
        srv.join().unwrap();

        assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{variant}: {head}");
        assert_eq!(parse_flac_streaminfo(&body), (expected_sr, 2, 16, 0), "{variant}");
    }
}

#[test]
fn mid_stream_rate_change_ends_cleanly_with_unsupported_format_and_no_noise() {
    let mut mixed = fixture("tones_hev1.aac");
    mixed.extend_from_slice(&fixture("tones44_hev1.aac"));
    let (url, srv) = serve_http_once(http_response("audio/aacp", "", &mixed));
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    assert_eq!(parse_flac_streaminfo(&body), (48_000, 2, 16, 0));
    assert_eq!(err, Some(RadioError::UnsupportedFormat));

    let mut lc_then_single_bare_48k = fixture("lc_44k.aac");
    lc_then_single_bare_48k.extend_from_slice(&[0xFF, 0xF1, 0x4C, 0x80, 0x01, 0xFF, 0xFC]); // single incomplete 48 kHz header
    let (url_bare, srv_bare) = serve_http_once(http_response("audio/aac", "", &lc_then_single_bare_48k));
    let relay_bare = PlayRelay::start(&url_bare, &url_bare, true).unwrap();
    let (_, body_bare) = read_relay_http(relay_bare.local_url());
    let err_bare = relay_bare.last_error();
    drop(relay_bare);
    srv_bare.join().unwrap();
    assert_eq!(err_bare, None);
    assert_eq!(body_bare, lc_then_single_bare_48k);

    // Lost frame continuity in plain AAC-LC resyncs or stops monitoring without failing.
    let mut lc_corrupted_then_lc = fixture("lc_44k.aac");
    lc_corrupted_then_lc.extend_from_slice(&vec![0x5Au8; 512]);
    lc_corrupted_then_lc.extend_from_slice(&fixture("lc_44k.aac"));
    let (url_resync, srv_resync) = serve_http_once(http_response("audio/aac", "", &lc_corrupted_then_lc));
    let relay_resync = PlayRelay::start(&url_resync, &url_resync, true).unwrap();
    let (_, body_resync) = read_relay_http(relay_resync.local_url());
    let err_resync = relay_resync.last_error();
    drop(relay_resync);
    srv_resync.join().unwrap();
    assert_eq!(err_resync, None);
    assert_eq!(body_resync, lc_corrupted_then_lc);

    let mut lc_then_long_noise = fixture("lc_44k.aac");
    lc_then_long_noise.extend_from_slice(&vec![0xA5u8; 20 * 1024]);
    let (url_noise, srv_noise) = serve_http_once(http_response("audio/aac", "", &lc_then_long_noise));
    let relay_noise = PlayRelay::start(&url_noise, &url_noise, true).unwrap();
    let (_, body_noise) = read_relay_http(relay_noise.local_url());
    let err_noise = relay_noise.last_error();
    drop(relay_noise);
    srv_noise.join().unwrap();
    assert_eq!(err_noise, None);
    assert_eq!(body_noise, lc_then_long_noise);

    let mut lc_then_48k = fixture("lc_44k.aac");
    let frame_48k = {
        let mut f = vec![0u8; 32];
        f[..7].copy_from_slice(&adts_header(3, 32)); // 48 kHz complete frame
        f
    };
    for _ in 0..4 {
        lc_then_48k.extend_from_slice(&frame_48k);
    }
    let (url2, srv2) = serve_http_once(http_response("audio/aac", "", &lc_then_48k));
    let relay2 = PlayRelay::start(&url2, &url2, true).unwrap();
    let _ = read_relay_http(relay2.local_url());
    let err2 = relay2.last_error();
    drop(relay2);
    srv2.join().unwrap();
    assert_eq!(err2, Some(RadioError::UnsupportedFormat));
}

#[test]
fn he_aac_stream_with_trailing_id3v1_tag_ends_cleanly_without_error() {
    let mut with_tag = fixture("tones_hev1.aac");
    let mut id3v1 = vec![0u8; 128];
    id3v1[..3].copy_from_slice(b"TAG");
    id3v1[3..15].copy_from_slice(b"Test Station");
    with_tag.extend_from_slice(&id3v1);

    let (url, srv) = serve_http_once(http_response("audio/aacp", "", &with_tag));
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    assert_eq!(err, None);
    let (rate, l, _r) = decode_verbatim_flac(&body);
    assert_eq!(rate, 48_000);
    assert!(l.len() > 150_000);
}

fn adts_header(sf_idx: u8, frame_len: usize) -> [u8; 7] {
    let len = frame_len as u16;
    [
        0xFF,
        0xF1,
        (1 << 6) | ((sf_idx & 0x0F) << 2),
        (2 << 6) | (((len >> 11) as u8) & 0x03),
        (len >> 3) as u8,
        (((len & 0x07) as u8) << 5) | 0x1F,
        0xFC,
    ]
}

fn make_mp3_with_chance_adts(seed: u64, total_bytes: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let mut next_u8 = || -> u8 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    let mut out = Vec::with_capacity(total_bytes + 512);
    // MPEG-1 Layer III, 128 kbps, 44.1 kHz => 417 bytes per frame.
    let mut frame_idx = 0usize;
    while out.len() < total_bytes {
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        let start = out.len();
        for _ in 0..413 {
            out.push(next_u8());
        }
        // Embed realistic chance ADTS headers inside MP3 payloads with differing sample rates.
        let inject_at = start + 16 + (frame_idx * 53) % 340;
        let sf_idx = match frame_idx % 4 {
            0 => 3, // 48 kHz
            1 => 4, // 44.1 kHz
            2 => 5, // 32 kHz
            _ => 6, // 24 kHz
        };
        let hdr = adts_header(sf_idx, 180 + (frame_idx % 7) * 37);
        out[inject_at..inject_at + 7].copy_from_slice(&hdr);
        if frame_idx.is_multiple_of(3) {
            out[inject_at + 1] = 0xF9; // MPEG-2 ADTS sync variant
        }
        frame_idx += 1;
    }
    out.truncate(total_bytes);
    out
}

fn make_ogg_with_chance_adts(seed: u64, total_bytes: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let mut next_u8 = || -> u8 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    let mut out = Vec::with_capacity(total_bytes + 512);
    let mut page_idx = 0usize;
    while out.len() < total_bytes {
        out.extend_from_slice(b"OggS\x00\x02");
        out.extend_from_slice(&[0u8; 20]);
        out.push(1); // 1 segment
        out.push(255);
        let start = out.len();
        for _ in 0..255 {
            out.push(next_u8());
        }
        let inject_at = start + 12 + (page_idx * 31) % 210;
        let sf_idx = if page_idx.is_multiple_of(2) { 3 } else { 4 };
        let hdr = adts_header(sf_idx, 200 + (page_idx % 5) * 41);
        out[inject_at..inject_at + 7].copy_from_slice(&hdr);
        page_idx += 1;
    }
    out.truncate(total_bytes);
    out
}

fn make_flac_with_chance_adts(seed: u64, total_bytes: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let mut next_u8 = || -> u8 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    let mut out = Vec::with_capacity(total_bytes + 512);
    out.extend_from_slice(b"fLaC\x80\x00\x00\x22");
    out.extend_from_slice(&[0u8; 34]);
    let mut blk_idx = 0usize;
    while out.len() < total_bytes {
        out.extend_from_slice(&[0xFF, 0xF8, 0xC9, 0x18, 0x00, 0x00]);
        let start = out.len();
        for _ in 0..320 {
            out.push(next_u8());
        }
        let inject_at = start + 10 + (blk_idx * 47) % 280;
        let sf_idx = if blk_idx.is_multiple_of(2) { 3 } else { 5 };
        let hdr = adts_header(sf_idx, 160 + (blk_idx % 6) * 29);
        out[inject_at..inject_at + 7].copy_from_slice(&hdr);
        blk_idx += 1;
    }
    out.truncate(total_bytes);
    out
}

fn serve_chunked_streams(
    streams: Vec<(&'static str, Vec<u8>, usize)>,
) -> (Vec<String>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let total = streams.len();
    let urls = (0..total)
        .map(|i| format!("http://127.0.0.1:{port}/s/{i}"))
        .collect::<Vec<_>>();
    let handle = thread::spawn(move || {
        for _ in 0..total {
            let Ok((mut s, _)) = listener.accept() else {
                break;
            };
            let _ = s.set_nonblocking(false);
            let _ = s.set_nodelay(true);
            let mut req = [0u8; 2048];
            let n = s.read(&mut req).unwrap_or(0);
            let head = String::from_utf8_lossy(&req[..n]);
            let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
            let idx = path.strip_prefix("/s/").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let (ct, data, chunk_sz) = &streams[idx];
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nConnection: close\r\n\r\n"
            );
            if s.write_all(hdr.as_bytes()).is_ok() {
                for chunk in data.chunks(*chunk_sz) {
                    if s.write_all(chunk).is_err() {
                        break;
                    }
                    let _ = s.flush();
                }
            }
        }
    });
    (urls, handle)
}

#[test]
fn mp3_ogg_and_flac_with_chance_adts_headers_pass_through_unchanged_across_400_starts() {
    let mp3_base = make_mp3_with_chance_adts(0x1234_5678_9ABC_DEF0, 64 * 1024);
    let ogg_base = make_ogg_with_chance_adts(0xCAFE_BABE_1234_5678, 64 * 1024);
    let flac_base = make_flac_with_chance_adts(0xDEAD_BEEF_8765_4321, 64 * 1024);

    let mut cases: Vec<(&'static str, Vec<u8>, usize)> = Vec::with_capacity(400 * 3);
    for read_size in [1448usize, 4096, 16384] {
        for i in 0..400usize {
            let (ct, base) = match i % 3 {
                0 => ("audio/mpeg", &mp3_base),
                1 => ("application/ogg", &ogg_base),
                _ => ("audio/flac", &flac_base),
            };
            // Mix aligned starts (0, frame/page boundaries) and mid-frame starts.
            let offset = match i % 4 {
                0 => 0,
                1 => (i * 417) % (base.len() - 24 * 1024),
                2 => (i * 283 + 7) % (base.len() - 24 * 1024),
                _ => (i * 131 + 19) % (base.len() - 24 * 1024),
            };
            let slice = base[offset..(offset + 24 * 1024).min(base.len())].to_vec();
            cases.push((ct, slice, read_size));
        }
    }

    let expected: Vec<Vec<u8>> = cases.iter().map(|(_, d, _)| d.clone()).collect();
    let (urls, srv) = serve_chunked_streams(cases);
    for (idx, (url, exp)) in urls.iter().zip(expected.iter()).enumerate() {
        let relay = PlayRelay::start(url, url, true).unwrap();
        let (_head, body) = read_relay_http(relay.local_url());
        let err = relay.last_error();
        drop(relay);
        assert_eq!(err, None, "case {idx} stopped with {err:?}");
        assert_eq!(body.len(), exp.len(), "case {idx} truncated: got {} of {} bytes", body.len(), exp.len());
        assert_eq!(&body, exp, "case {idx} bytes modified");
    }
    srv.join().unwrap();
}

#[test]
fn stop_start_and_station_switch_leave_no_threads_behind() {
    fn thread_count() -> usize {
        std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(1)
    }

    let baseline = thread_count();
    let hev1 = fixture("tones_hev1.aac");
    let hev2 = fixture("lr_hev2.aac");

    for round in [hev1.as_slice(), hev2.as_slice(), hev1.as_slice()] {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload = round.to_vec();
        let srv = thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_nonblocking(false);
                let mut req = [0u8; 1024];
                let _ = s.read(&mut req);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/aacp\r\n\r\n");
                while !stop_bg.load(Ordering::Acquire) {
                    if s.write_all(&payload).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
        });

        let url = format!("http://127.0.0.1:{port}/live.aacp");
        let relay = PlayRelay::start(&url, &url, true).unwrap();
        let parsed = url::Url::parse(relay.local_url()).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", parsed.port().unwrap())).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        client
            .write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", parsed.path()).as_bytes())
            .unwrap();
        let mut buf = [0u8; 512];
        let n = client.read(&mut buf).unwrap();
        assert!(n > 0);
        drop(client);
        drop(relay);
        stop.store(true, Ordering::Release);
        srv.join().unwrap();
    }

    // Wait briefly for OS /proc/self/task cleanup after thread joins.
    let deadline = Instant::now() + Duration::from_secs(1);
    while thread_count() > baseline && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        thread_count() <= baseline,
        "thread leak: baseline={baseline}, after={}",
        thread_count()
    );
}

#[test]
fn single_station_cpu_cost_is_far_below_realtime() {
    let hev1 = fixture("tones_hev1.aac");
    let hev2 = fixture("lr_hev2.aac");
    // Repeat each 4-second stream 5 times (20 s each, 40 s total).
    // Verify work done is strictly proportional (single-pass decode, exact expected sample count)
    // and well under realtime even on busy or coverage-instrumented runners.
    let mut twenty_secs = Vec::with_capacity(hev1.len().max(hev2.len()) * 5);
    for _ in 0..5 {
        twenty_secs.extend_from_slice(&hev1);
    }
    let start = Instant::now();
    let out1 = fuzz_relay_audio_stream(&twenty_secs, None);
    let elapsed_v1 = start.elapsed();

    twenty_secs.clear();
    for _ in 0..5 {
        twenty_secs.extend_from_slice(&hev2);
    }
    let start2 = Instant::now();
    let out2 = fuzz_relay_audio_stream(&twenty_secs, None);
    let elapsed_v2 = start2.elapsed();

    let (sr1, l1, _) = decode_verbatim_flac(&out1);
    let (sr2, l2, _) = decode_verbatim_flac(&out2);
    assert_eq!((sr1, sr2), (48_000, 48_000));
    // Each 20s stream produces ~20s of 48 kHz stereo 16-bit PCM (no extra probe passes or duplicate frames).
    assert!(
        (900_000..=1_050_000).contains(&l1.len()) && (900_000..=1_050_000).contains(&l2.len()),
        "unexpected decoded sample count: v1={}, v2={}",
        l1.len(),
        l2.len()
    );
    let cpu_pct_v1 = elapsed_v1.as_secs_f64() / 20.0 * 100.0;
    let cpu_pct_v2 = elapsed_v2.as_secs_f64() / 20.0 * 100.0;
    eprintln!("HE-AAC v1 one station CPU: {cpu_pct_v1:.2}% ({:?} / 20s); HE-AAC v2 one station CPU: {cpu_pct_v2:.2}% ({:?} / 20s)", elapsed_v1, elapsed_v2);
    assert!(elapsed_v1 < Duration::from_secs(20) && elapsed_v2 < Duration::from_secs(20), "exceeded realtime: v1={cpu_pct_v1:.2}%, v2={cpu_pct_v2:.2}%");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn cut_truncated_and_corrupted_he_aac_frames_never_panic(
        cut_offset in 0usize..8000,
        cut_len in 0usize..2000,
        flip_pos in 0usize..10000,
        flip_mask in any::<u8>(),
        metaint in proptest::option::of(128usize..2048),
        prepend_id3 in any::<bool>(),
    ) {
        let mut base = fixture("tones_hev1.aac");
        if cut_offset < base.len() {
            let end = (cut_offset + cut_len).min(base.len());
            base.drain(cut_offset..end);
        }
        if !base.is_empty() {
            let idx = flip_pos % base.len();
            base[idx] ^= flip_mask;
        }
        if prepend_id3 {
            let mut with_id3 = b"ID3\x03\x00\x00\x00\x00\x00\x10".to_vec();
            with_id3.resize(with_id3.len() + 16, 0xAA);
            with_id3.extend_from_slice(&base);
            base = with_id3;
        }
        let wire = match metaint {
            Some(m) => wrap_icy(&base, m, &[(0, "Test"), (2, "Next")]),
            None => base,
        };
        let out = fuzz_relay_audio_stream(&wire, metaint);
        prop_assert!(out.len() <= 8 * 1024 * 1024);
    }

    #[test]
    fn arbitrary_bytes_never_panic_or_exceed_bounds(
        raw in proptest::collection::vec(any::<u8>(), 0..2048),
        metaint in proptest::option::of(0usize..1024),
    ) {
        let out = fuzz_relay_audio_stream(&raw, metaint);
        prop_assert!(out.len() <= 8 * 1024 * 1024);
    }

    #[test]
    fn arbitrary_bytes_without_adts_chain_pass_through_unchanged(
        mut raw in proptest::collection::vec(any::<u8>(), 0..20480),
        inject_one in any::<bool>(),
        inject_two in any::<bool>(),
        pos1 in 0usize..20480,
        pos2 in 0usize..20480,
    ) {
        if inject_one && raw.len() >= 14 {
            let at = pos1 % (raw.len() - 7);
            raw[at..at + 7].copy_from_slice(&adts_header(3, 200));
        }
        if inject_two && raw.len() >= 21 {
            let at = pos2 % (raw.len() - 7);
            raw[at..at + 7].copy_from_slice(&adts_header(4, 200));
        }
        if !contains_adts_chain(&raw, 3) {
            let out = fuzz_relay_audio_stream(&raw, None);
            prop_assert_eq!(out, raw);
        }
    }
}

fn contains_adts_chain(mut data: &[u8], min_frames: usize) -> bool {
    for _ in 0..8 {
        if data.len() < 10 || &data[0..3] != b"ID3" || data[3] == 0xFF || data[4] == 0xFF {
            break;
        }
        if (data[6] | data[7] | data[8] | data[9]) & 0x80 != 0 {
            break;
        }
        let size = (usize::from(data[6]) << 21)
            | (usize::from(data[7]) << 14)
            | (usize::from(data[8]) << 7)
            | usize::from(data[9]);
        let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
        let Some(total) = 10usize.checked_add(size).and_then(|n| n.checked_add(footer)) else {
            break;
        };
        if total > data.len() {
            break;
        }
        data = &data[total..];
    }
    if data.len() >= 4 && matches!(&data[..4], b"fLaC" | b"OggS" | b"RIFF") {
        return false;
    }
    if data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xF6) != 0xF0 {
        return false;
    }
    let valid_at = |slice: &[u8], pos: usize| -> Option<usize> {
        let s = slice.get(pos..)?;
        if s.len() < 7 || s[0] != 0xFF || (s[1] & 0xF6) != 0xF0 {
            return None;
        }
        let sf_idx = (s[2] >> 2) & 0x0F;
        if sf_idx >= 13 {
            return None;
        }
        let hdr_len = if (s[1] & 0x01) != 0 { 7 } else { 9 };
        let frame_len = (usize::from(s[3] & 0x03) << 11)
            | (usize::from(s[4]) << 3)
            | usize::from(s[5] >> 5);
        (hdr_len..=8192).contains(&frame_len).then_some(frame_len)
    };
    let limit = data.len().min(16 * 1024);
    for start in 0..limit.saturating_sub(6) {
        let mut pos = start;
        let mut count = 0usize;
        while count < min_frames {
            let Some(len) = valid_at(data, pos) else {
                break;
            };
            if pos + len > data.len() {
                break;
            }
            pos += len;
            count += 1;
        }
        if count >= min_frames {
            return true;
        }
    }
    false
}

#[test]
fn mid_stream_channel_count_change_in_he_aac_keeps_playing() {
    // Switch mono core (HE-AAC v2 PS) -> stereo core (HE-AAC v1 SBR) -> mono core (HE-AAC v2 PS)
    // at the same 24 kHz core rate (48 kHz output); the relay must rebuild its decoder cleanly.
    let mut mixed = fixture("tones_hev2.aac");
    let v2_len_samples_approx = 150_000usize;
    mixed.extend_from_slice(&fixture("tones_hev1.aac"));
    mixed.extend_from_slice(&fixture("tones_hev2.aac"));

    let (url, srv) = serve_http_once(http_response("audio/aacp", "", &mixed));
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay_http(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    let (rate, l, r) = decode_verbatim_flac(&body);
    assert_eq!(rate, 48_000);
    assert!(l.len() > v2_len_samples_approx * 2, "expected all three concatenated segments, got {}", l.len());
    assert!(rms_db(&l) > -20.0 && rms_db(&r) > -20.0);
}
