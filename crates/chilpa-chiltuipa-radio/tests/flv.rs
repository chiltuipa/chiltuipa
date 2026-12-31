//! Integration and property tests for FLV audio extraction (MP3, AAC-LC,
//! HE-AAC), ignoring muxed video and script tags, rejecting unsupported or
//! unbounded tags, restoring FLV in directory search, and fuzz safety.

use chilpa_chiltuipa_radio::{
    classify_content_type, fuzz_relay_flv_stream, parse_directory_results_with_skipped,
    ContentKind, PlayRelay, RadioError, DIRECTORY_URL,
};
use proptest::prelude::*;
use rusty_aac::{is_adts, parse_adts};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy)]
enum TagType {
    Audio = 8,
    Video = 9,
    ScriptData = 18,
}

struct Tag {
    tag_type: TagType,
    timestamp_ms: u32,
    data: Vec<u8>,
}

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn serve_once(content_type: &'static str, body: Vec<u8>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let _ = s.set_nonblocking(false);
            let mut req = [0u8; 2048];
            let _ = s.read(&mut req);
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(&body);
            let _ = s.flush();
        }
    });
    (format!("http://127.0.0.1:{port}/live.flv"), handle)
}

fn read_relay(local_url: &str) -> (String, Vec<u8>) {
    let rest = local_url.strip_prefix("http://").unwrap();
    let (addr, path) = rest.split_once('/').unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    write!(s, "GET /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = s.read(&mut buf) {
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&raw[..sep]).into_owned(), raw[sep + 4..].to_vec())
}

fn build_flv(has_video: bool, tags: Vec<Tag>) -> Vec<u8> {
    let mut out = Vec::new();
    let flags = 0x04 | if has_video { 0x01 } else { 0x00 };
    out.extend_from_slice(b"FLV\x01");
    out.push(flags);
    out.extend_from_slice(&9u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    for t in tags {
        let len = t.data.len() as u32;
        out.push(t.tag_type as u8);
        out.extend_from_slice(&len.to_be_bytes()[1..4]);
        out.extend_from_slice(&t.timestamp_ms.to_be_bytes()[1..4]);
        out.push((t.timestamp_ms >> 24) as u8);
        out.extend_from_slice(&[0u8; 3]);
        out.extend_from_slice(&t.data);
        out.extend_from_slice(&(11 + len).to_be_bytes());
    }
    out
}

fn split_adts_units(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 7 <= data.len() {
        let hdr = parse_adts(&data[pos..]).unwrap();
        let end = pos + hdr.frame_length;
        out.push(data[pos + hdr.header_len..end].to_vec());
        pos = end;
    }
    out
}

#[test]
fn flv_extracts_mp3_and_ignores_video_and_script_tags() {
    let mp3_frame = [0xFFu8, 0xFB, 0x90, 0x64, 1, 2, 3, 4, 5, 6, 7, 8];
    let mut audio_tag1 = vec![0x2Fu8]; // sound_format=2 (MP3), 44kHz stereo 16-bit
    audio_tag1.extend_from_slice(&mp3_frame);
    let mut audio_tag2 = vec![0x2Fu8];
    audio_tag2.extend_from_slice(&mp3_frame);

    let flv = build_flv(
        true,
        vec![
            Tag { tag_type: TagType::ScriptData, timestamp_ms: 0, data: vec![0x02, 0x00, 0x02, b'h', b'i'] },
            Tag { tag_type: TagType::Video, timestamp_ms: 0, data: vec![0x17, 0x00, 0x00, 0x00, 0x00] },
            Tag { tag_type: TagType::Audio, timestamp_ms: 0, data: audio_tag1 },
            Tag { tag_type: TagType::Video, timestamp_ms: 26, data: vec![0x27; 64] },
            Tag { tag_type: TagType::Audio, timestamp_ms: 26, data: audio_tag2 },
        ],
    );

    let (url, srv) = serve_once("video/x-flv", flv);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/mpeg"), "{head}");
    assert_eq!(body, [mp3_frame, mp3_frame].concat());
}

#[test]
fn flv_extracts_aac_lc_to_adts_and_he_aac_to_flac() {
    // 1. Plain AAC-LC in FLV -> audio/aac
    let raw_lc = fixture("lc_44k.aac");
    let aus_lc = split_adts_units(&raw_lc);
    // Sequence header: AOT=2, 44.1kHz (4), ch=2 -> 0x12 0x10
    let mut tags_lc = vec![Tag { tag_type: TagType::Audio, timestamp_ms: 0, data: vec![0xAF, 0x00, 0x12, 0x10] }];
    for (i, au) in aus_lc.iter().take(12).enumerate() {
        let mut data = vec![0xAF, 0x01];
        data.extend_from_slice(au);
        tags_lc.push(Tag { tag_type: TagType::Audio, timestamp_ms: (i as u32) * 23, data });
    }
    let flv_lc = build_flv(false, tags_lc);
    let (url_lc, srv_lc) = serve_once("video/x-flv", flv_lc);
    let relay_lc = PlayRelay::start(&url_lc, &url_lc, true).unwrap();
    let (head_lc, body_lc) = read_relay(relay_lc.local_url());
    let err_lc = relay_lc.last_error();
    drop(relay_lc);
    srv_lc.join().unwrap();

    assert_eq!(err_lc, None);
    assert!(head_lc.to_ascii_lowercase().contains("content-type: audio/aac"), "{head_lc}");
    assert!(is_adts(&body_lc));
    assert_eq!(split_adts_units(&body_lc), aus_lc[..12].to_vec());

    // 2. Explicit HE-AAC v1 in FLV -> audio/flac at 48kHz
    let raw_he = fixture("tones_hev1.aac");
    let aus_he = split_adts_units(&raw_he);
    // AOT=5 (00101), core 24kHz (idx=6 -> 0110), ch=2 (0010), ext 48kHz (idx=3 -> 0011), core AOT=2 (00010)
    let bits: u32 = (5u32 << 27) | (6u32 << 23) | (2u32 << 19) | (3u32 << 15) | (2u32 << 10);
    let asc_he = bits.to_be_bytes();
    let mut seq_data = vec![0xAF, 0x00];
    seq_data.extend_from_slice(&asc_he);
    let mut tags_he = vec![Tag { tag_type: TagType::Audio, timestamp_ms: 0, data: seq_data }];
    for (i, au) in aus_he.iter().enumerate() {
        let mut data = vec![0xAF, 0x01];
        data.extend_from_slice(au);
        tags_he.push(Tag { tag_type: TagType::Audio, timestamp_ms: (i as u32) * 42, data });
    }
    let flv_he = build_flv(false, tags_he);
    let (url_he, srv_he) = serve_once("flv-application/octet-stream", flv_he);
    let relay_he = PlayRelay::start(&url_he, &url_he, true).unwrap();
    let (head_he, body_he) = read_relay(relay_he.local_url());
    let err_he = relay_he.last_error();
    drop(relay_he);
    srv_he.join().unwrap();

    assert_eq!(err_he, None);
    assert!(head_he.to_ascii_lowercase().contains("content-type: audio/flac"), "{head_he}");
    let (info, planar) = rusty_flac::decode(&body_he).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (48_000, 2, 16));
    assert!(planar[0].len() > 40_000);
}

#[test]
fn flv_is_classified_as_audio_and_restored_in_directory_search() {
    assert_eq!(classify_content_type("video/x-flv"), ContentKind::Audio);
    assert_eq!(classify_content_type("application/x-flv"), ContentKind::Audio);
    assert_eq!(classify_content_type("flv-application/octet-stream"), ContentKind::Audio);

    let json = br#"[
        {"name":"FLV Station","url_resolved":"https://a.example/live.flv","hls":0,"codec":"FLV"}
    ]"#;
    let res = parse_directory_results_with_skipped(DIRECTORY_URL, json).unwrap();
    assert_eq!(res.skipped, 0);
    assert_eq!(res.stations.len(), 1);
    assert_eq!(res.stations[0].name, "FLV Station");
}

#[test]
fn oversized_or_video_only_flv_fails_without_panicking() {
    // FLV header claiming 2 GiB data_offset must fail cleanly as UnsupportedFormat.
    let bad_hdr = b"FLV\x01\x04\x7F\xFF\xFF\xFF\x00\x00\x00\x00".to_vec();
    let (url, srv) = serve_once("video/x-flv", bad_hdr);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, _body) = read_relay(relay.local_url());
    assert!(!head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(relay.last_error(), Some(RadioError::UnsupportedFormat));
    drop(relay);
    srv.join().unwrap();
}

#[test]
fn flv_implicit_he_aac_handles_mono_to_stereo_sequence_header_switch() {
    let raw_v2 = fixture("tones_hev2.aac");
    let raw_v1 = fixture("tones_hev1.aac");
    let aus_v2 = split_adts_units(&raw_v2);
    let aus_v1 = split_adts_units(&raw_v1);

    // Implicit AAC-LC sequence headers (24 kHz core: idx=6): mono (ch=1) -> stereo (ch=2).
    let asc_mono = [0x13u8, 0x08];
    let asc_stereo = [0x13u8, 0x10];

    let mut tags = vec![Tag {
        tag_type: TagType::Audio,
        timestamp_ms: 0,
        data: vec![0xAF, 0x00, asc_mono[0], asc_mono[1]],
    }];
    for (i, au) in aus_v2.iter().enumerate() {
        let mut data = vec![0xAF, 0x01];
        data.extend_from_slice(au);
        tags.push(Tag {
            tag_type: TagType::Audio,
            timestamp_ms: (i as u32) * 42,
            data,
        });
    }
    tags.push(Tag {
        tag_type: TagType::Audio,
        timestamp_ms: 4000,
        data: vec![0xAF, 0x00, asc_stereo[0], asc_stereo[1]],
    });
    for (i, au) in aus_v1.iter().enumerate() {
        let mut data = vec![0xAF, 0x01];
        data.extend_from_slice(au);
        tags.push(Tag {
            tag_type: TagType::Audio,
            timestamp_ms: 4000 + (i as u32) * 42,
            data,
        });
    }

    let flv = build_flv(false, tags);
    let (url, srv) = serve_once("video/x-flv", flv);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    let (info, planar) = rusty_flac::decode(&body).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (48_000, 2, 16));
    assert!(
        planar[0].len() > 360_000,
        "expected both mono PS and stereo SBR segments, got {} samples",
        planar[0].len()
    );
}

#[test]
fn flv_implicit_he_aac_stereo_to_mono_ps_preserves_stereo_separation_and_icy() {
    let raw_v1 = fixture("tones_hev1.aac");
    let raw_lr = fixture("lr_hev2.aac");
    let aus_v1 = split_adts_units(&raw_v1);
    let aus_lr = split_adts_units(&raw_lr);

    let asc_stereo = [0x13u8, 0x10];
    let asc_mono = [0x13u8, 0x08];

    let mut tags = vec![Tag {
        tag_type: TagType::Audio,
        timestamp_ms: 0,
        data: vec![0xAF, 0x00, asc_stereo[0], asc_stereo[1]],
    }];
    for (i, au) in aus_v1.iter().enumerate() {
        let mut data = vec![0xAF, 0x01];
        data.extend_from_slice(au);
        tags.push(Tag {
            tag_type: TagType::Audio,
            timestamp_ms: (i as u32) * 42,
            data,
        });
    }
    tags.push(Tag {
        tag_type: TagType::Audio,
        timestamp_ms: 4000,
        data: vec![0xAF, 0x00, asc_mono[0], asc_mono[1]],
    });
    for (i, au) in aus_lr.iter().enumerate() {
        let mut data = vec![0xAF, 0x01];
        data.extend_from_slice(au);
        tags.push(Tag {
            tag_type: TagType::Audio,
            timestamp_ms: 4000 + (i as u32) * 42,
            data,
        });
    }

    let flv = build_flv(false, tags);
    let (url, srv) = serve_once("video/x-flv", flv);
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, body) = read_relay(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    srv.join().unwrap();

    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    let (info, planar) = rusty_flac::decode(&body).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (48_000, 2, 16));
    assert!(planar[0].len() > 360_000, "got {} samples", planar[0].len());
    // In the second half (lr_hev2.aac), left has 440 Hz and right has 1320 Hz.
    let tail_l = &planar[0][planar[0].len() - 48_000..];
    let tail_r = &planar[1][planar[1].len() - 48_000..];
    let energy = |samples: &[i32], freq: f64| -> f64 {
        let coeff = 2.0 * (2.0 * std::f64::consts::PI * freq / 48_000.0).cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for &s in samples {
            let v = f64::from(s) / 32768.0;
            let s0 = v + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0).sqrt()
    };
    assert!(energy(tail_l, 440.0) > energy(tail_r, 440.0) * 2.0);
    assert!(energy(tail_r, 1320.0) > energy(tail_l, 1320.0) * 2.0);
}

/// The fuzz target `radio_flv` starts from these files. One that the demuxer refuses would leave the fuzzer at the header.
#[test]
fn every_start_file_of_the_fuzz_target_gives_sound() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus/radio_flv");
    for (name, start) in [("mp3-with-video-and-script", &b"\xFF\xFB"[..]), ("aac-lc", b"\xFF\xF1"), ("he-aac", b"fLaC")] {
        let out = fuzz_relay_flv_stream(&std::fs::read(folder.join(name)).unwrap());
        assert!(out.starts_with(start), "{name}: {} bytes, {:02x?}", out.len(), &out[..out.len().min(4)]);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_or_corrupted_flv_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..16_384)) {
        let out = fuzz_relay_flv_stream(&data);
        prop_assert!(out.len() <= 8 * 1024 * 1024 + 4096);
    }
}
