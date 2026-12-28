//! Integration and property tests for HLS fragmented MP4 (`mp4a` AAC / HE-AAC
//! and `fLaC` / `dfLa` 16/24-bit lossless) playback, `#EXT-X-MAP` initialization
//! & `BYTERANGE` slicing, encryption rejection (`pssh`/`enca`/`senc`), SSRF
//! checks on init URIs, and untrusted input fuzz safety.

use chilpa_chiltuipa_radio::{fuzz_relay_fmp4_segment, PlayRelay, RadioError};
use mp4_atom::esds::{DecoderConfig, DecoderSpecific, EsDescriptor, SLConfig};
use mp4_atom::{
    Audio, Codec, Dfla, Encode, Esds, FixedPoint, Flac, FlacMetadataBlock, FourCC, Ftyp, Mdat,
    Mfhd, Moof, Moov, Mp4a, Mvex, Stsd, Tfhd, Tkhd, Traf, Trak, Trex, Trun, TrunEntry,
    TrunSamples,
};
use proptest::prelude::*;
use rusty_aac::is_adts;
use rusty_flac::Encoder as FlacEncoder;
use std::collections::BTreeMap;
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

fn split_adts_access_units(data: &[u8]) -> Vec<(u8, u32, u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 7 <= data.len() {
        let hdr = rusty_aac::parse_adts(&data[pos..]).expect("fixture must be valid ADTS");
        let end = pos + hdr.frame_length;
        let au = data[pos + hdr.header_len..end].to_vec();
        out.push((hdr.object_type, hdr.sample_rate as u32, hdr.channels as u8, au));
        pos = end;
    }
    out
}

fn make_asc(object_type: u8, sr_idx: u8, ch_cfg: u8, ext_sr_idx: Option<(u8, u8)>) -> Vec<u8> {
    // Pack 5-bit AOT + 4-bit sr_idx + 4-bit ch_cfg (+ optional explicit SBR extension).
    if let Some((ext_aot, ext_idx)) = ext_sr_idx {
        // Core AAC-LC -> sync extension? Simplest hierarchical explicit SBR ASC (AOT=5):
        // 5 bits aot=5 | 4 bits core_sr_idx | 4 bits ch | 4 bits ext_sr_idx | 5 bits core_aot=2 | 1 bit 0 | 2 bits pad
        let bits: u32 = (u32::from(ext_aot & 0x1F) << 27)
            | (u32::from(sr_idx & 0x0F) << 23)
            | (u32::from(ch_cfg & 0x0F) << 19)
            | (u32::from(ext_idx & 0x0F) << 15)
            | (u32::from(object_type & 0x1F) << 10);
        bits.to_be_bytes().to_vec()
    } else {
        let val: u16 = (u16::from(object_type & 0x1F) << 11)
            | (u16::from(sr_idx & 0x0F) << 7)
            | (u16::from(ch_cfg & 0x0F) << 3);
        val.to_be_bytes().to_vec()
    }
}

fn build_moov_init(track_id: u32, codec: Codec, timescale: u32) -> Vec<u8> {
    let ftyp = Ftyp {
        major_brand: FourCC::new(b"iso5"),
        minor_version: 0x0200,
        compatible_brands: vec![FourCC::new(b"iso6"), FourCC::new(b"mp41")],
    };
    let tkhd = Tkhd {
        track_id,
        ..Default::default()
    };

    let mut trak = Trak {
        tkhd,
        ..Default::default()
    };
    trak.mdia.mdhd.timescale = timescale;
    trak.mdia.minf.stbl.stsd = Stsd { codecs: vec![codec] };

    let mut moov = Moov {
        mvex: Some(Mvex {
            mehd: None,
            trex: vec![Trex {
                track_id,
                default_sample_description_index: 1,
                default_sample_duration: 1024,
                default_sample_size: 0,
                default_sample_flags: 0,
            }],
        }),
        ..Default::default()
    };
    moov.mvhd.timescale = timescale;
    moov.trak.push(trak);

    let mut buf = Vec::new();
    ftyp.encode(&mut buf).unwrap();
    moov.encode(&mut buf).unwrap();
    buf
}

fn build_mp4a_codec(sample_rate: u32, ch: u16, asc: Vec<u8>) -> Codec {
    Codec::Mp4a(Mp4a {
        audio: Audio {
            data_reference_index: 1,
            channel_count: ch,
            sample_size: 16,
            sample_rate: FixedPoint::from(u16::try_from(sample_rate.min(u16::MAX as u32)).unwrap()),
        },
        esds: Esds {
            es_desc: EsDescriptor {
                es_id: 1,
                depends_on_es_id: None,
                url: None,
                ocr_es_id: None,
                stream_priority: 0,
                dec_config: DecoderConfig {
                    object_type_indication: 0x40,
                    stream_type: 5,
                    up_stream: 0,
                    buffer_size_db: Default::default(),
                    max_bitrate: 128_000,
                    avg_bitrate: 128_000,
                    dec_specific: Some(DecoderSpecific {
                        raw: asc,
                        profile: 0,
                        freq_index: 0,
                        chan_conf: 0,
                    }),
                },
                sl_config: SLConfig::default(),
            },
        },
        btrt: None,
        taic: None,
    })
}

fn build_flac_codec(info: &rusty_flac::StreamInfo) -> Codec {
    Codec::Flac(Flac {
        audio: Audio {
            data_reference_index: 1,
            channel_count: info.channels as u16,
            sample_size: info.bits_per_sample as u16,
            sample_rate: FixedPoint::from(u16::try_from(info.sample_rate.min(u16::MAX as u32)).unwrap()),
        },
        dfla: Dfla {
            blocks: vec![FlacMetadataBlock::StreamInfo {
                minimum_block_size: info.min_block_size as u16,
                maximum_block_size: info.max_block_size as u16,
                minimum_frame_size: Default::default(),
                maximum_frame_size: Default::default(),
                sample_rate: info.sample_rate,
                num_channels_minus_one: (info.channels - 1) as u8,
                bits_per_sample_minus_one: (info.bits_per_sample - 1) as u8,
                number_of_interchannel_samples: 0,
                md5_checksum: vec![0u8; 16],
            }],
        },
    })
}

fn build_fmp4_segment(seq: u32, track_id: u32, samples: &[Vec<u8>]) -> Vec<u8> {
    let entries: Vec<TrunEntry> = samples
        .iter()
        .map(|s| TrunEntry {
            duration: Some(1024),
            size: Some(s.len() as u32),
            flags: None,
            cts: None,
        })
        .collect();
    let mdat_payload: Vec<u8> = samples.iter().flat_map(|s| s.iter().copied()).collect();

    // First pass with dummy data_offset to learn exact moof box byte size.
    let make_moof = |data_offset: i32| Moof {
        mfhd: Mfhd { sequence_number: seq },
        traf: vec![Traf {
            tfhd: Tfhd {
                track_id,
                default_base_is_moof: true,
                ..Default::default()
            },
            tfdt: None,
            trun: vec![Trun {
                data_offset: Some(data_offset),
                samples: TrunSamples::Explicit(entries.clone()),
            }],
            ..Default::default()
        }],
    };
    let mut probe_moof = Vec::new();
    make_moof(0).encode(&mut probe_moof).unwrap();
    let moof_len = probe_moof.len();

    let mut moof_bytes = Vec::new();
    make_moof((moof_len + 8) as i32).encode(&mut moof_bytes).unwrap();
    assert_eq!(moof_bytes.len(), moof_len);

    let mut out = moof_bytes;
    Mdat { data: mdat_payload }.encode(&mut out).unwrap();
    out
}

fn spawn_hls_server(routes: BTreeMap<String, (&'static str, Vec<u8>)>) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let handle = thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(20);
        while !stop_bg.load(Ordering::Acquire) && Instant::now() < end {
            let Ok((mut s, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let mut req = [0u8; 4096];
            let n = s.read(&mut req).unwrap_or(0);
            let first_line = String::from_utf8_lossy(&req[..n]).lines().next().unwrap_or("").to_string();
            let path = first_line.split_whitespace().nth(1).unwrap_or("/");
            if let Some((ct, body)) = routes.get(path) {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(hdr.as_bytes());
                let _ = s.write_all(body);
            } else {
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
            let _ = s.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), stop, handle)
}

fn read_relay_bytes(local_url: &str) -> (String, Vec<u8>) {
    let rest = local_url.strip_prefix("http://").unwrap();
    let (addr, path) = rest.split_once('/').unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    write!(
        s,
        "GET /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nIcy-MetaData: 1\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => break,
            Err(_) => break,
        }
    }
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&raw[..sep]).into_owned(), raw[sep + 4..].to_vec())
}

#[test]
fn hls_fmp4_aac_lc_and_explicit_he_aac_play_through_relay() {
    // 1. Plain AAC-LC in fMP4 -> relayed as ADTS audio/aac
    let asc_lc = make_asc(2, 4, 2, None); // AOT 2, 44.1kHz, stereo
    let init_lc = build_moov_init(1, build_mp4a_codec(44_100, 2, asc_lc), 44_100);
    let lc_samples = vec![vec![0x21u8, 0x10, 0x04, 0x60, 0x8C, 0x1C]; 8];
    let seg0_lc = build_fmp4_segment(1, 1, &lc_samples[..4]);
    let seg1_lc = build_fmp4_segment(2, 1, &lc_samples[4..]);
    let m3u8_lc = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2,\nseg0.m4s\n#EXTINF:2,\nseg1.m4s\n".to_vec();

    let mut routes = BTreeMap::new();
    routes.insert("/lc.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8_lc));
    routes.insert("/init.mp4".into(), ("video/mp4", init_lc));
    routes.insert("/seg0.m4s".into(), ("video/iso.segment", seg0_lc));
    routes.insert("/seg1.m4s".into(), ("video/iso.segment", seg1_lc));

    let (base, stop, srv) = spawn_hls_server(routes);
    let relay = PlayRelay::start(&format!("{base}/lc.m3u8"), &format!("{base}/lc.m3u8"), true).unwrap();
    let (head, body) = read_relay_bytes(relay.local_url());
    drop(relay);
    stop.store(true, Ordering::Release);
    srv.join().unwrap();

    assert!(head.to_ascii_lowercase().contains("content-type: audio/aac"), "{head}");
    assert!(is_adts(&body));
    let units = split_adts_access_units(&body);
    assert_eq!(units.len(), 8);
    assert!(units.iter().all(|(_, sr, ch, au)| *sr == 44_100 && *ch == 2 && au == &[0x21, 0x10, 0x04, 0x60, 0x8C, 0x1C]));

    // 2. Explicit HE-AAC v1 (tones_hev1.aac core units wrapped in fMP4 with AOT=5 explicit SBR -> FLAC 48kHz)
    let raw_hev1 = fixture("tones_hev1.aac");
    let hev1_aus: Vec<Vec<u8>> = split_adts_access_units(&raw_hev1).into_iter().map(|u| u.3).collect();
    // 24kHz core (idx=6) -> 48kHz ext (idx=3), stereo (ch=2), explicit AOT=5 -> core AOT=2
    let asc_he = make_asc(2, 6, 2, Some((5, 3)));
    let init_he = build_moov_init(1, build_mp4a_codec(24_000, 2, asc_he), 24_000);
    let mid = hev1_aus.len() / 2;
    let seg0_he = build_fmp4_segment(1, 1, &hev1_aus[..mid]);
    let seg1_he = build_fmp4_segment(2, 1, &hev1_aus[mid..]);
    let m3u8_he = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init_he.mp4\"\n#EXTINF:2,\ns0.m4s\n#EXTINF:2,\ns1.m4s\n".to_vec();

    let mut routes_he = BTreeMap::new();
    routes_he.insert("/he.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8_he));
    routes_he.insert("/init_he.mp4".into(), ("video/mp4", init_he));
    routes_he.insert("/s0.m4s".into(), ("video/iso.segment", seg0_he));
    routes_he.insert("/s1.m4s".into(), ("video/iso.segment", seg1_he));

    let (base2, stop2, srv2) = spawn_hls_server(routes_he);
    let relay2 = PlayRelay::start(&format!("{base2}/he.m3u8"), &format!("{base2}/he.m3u8"), true).unwrap();
    let (head2, flac_bytes) = read_relay_bytes(relay2.local_url());
    drop(relay2);
    stop2.store(true, Ordering::Release);
    srv2.join().unwrap();

    assert!(head2.to_ascii_lowercase().contains("content-type: audio/flac"), "{head2}");
    let (info, planar) = rusty_flac::decode(&flac_bytes).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (48_000, 2, 16));
    assert!(planar[0].len() > 20_000);
}

#[test]
fn hls_fmp4_flac_16bit_and_24bit_stay_bit_exact_lossless_across_segments_and_byterange() {
    for (bps, rate) in [(16u32, 44_100u32), (24u32, 48_000u32)] {
        let total = (rate as usize) / 2;
        let amp = if bps == 16 { 18_000.0 } else { 4_500_000.0 };
        let mut interleaved = Vec::with_capacity(total * 2);
        let mut exp_l = Vec::with_capacity(total);
        let mut exp_r = Vec::with_capacity(total);
        for i in 0..total {
            let l = ((2.0 * std::f64::consts::PI * 440.0 * (i as f64) / f64::from(rate)).sin() * amp) as i32;
            let r = ((2.0 * std::f64::consts::PI * 880.0 * (i as f64) / f64::from(rate)).cos() * amp) as i32;
            exp_l.push(l);
            exp_r.push(r);
            interleaved.push(l);
            interleaved.push(r);
        }

        let mut enc = FlacEncoder::new(rate, 2, bps).unwrap();
        enc.push_interleaved(&interleaved).unwrap();
        let (frames, info) = enc.finish_frames();
        let raw_frames: Vec<Vec<u8>> = frames.into_iter().map(|f| f.data).collect();
        let mid = (raw_frames.len() / 2).max(1);

        let mut init_buf = build_moov_init(1, build_flac_codec(&info), rate);
        let init_len = init_buf.len();
        // Append trailing bytes to test #EXT-X-MAP:BYTERANGE slicing.
        init_buf.extend_from_slice(b"PADDING_BYTES_BEYOND_MAP_RANGE");

        let seg0 = build_fmp4_segment(1, 1, &raw_frames[..mid]);
        let seg1 = build_fmp4_segment(2, 1, &raw_frames[mid..]);
        let m3u8 = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"{init_len}@0\"\n#EXTINF:1,\ns0.m4s\n#EXTINF:1,\ns1.m4s\n"
        );

        let mut routes = BTreeMap::new();
        routes.insert("/flac.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8.into_bytes()));
        routes.insert("/init.mp4".into(), ("audio/mp4", init_buf));
        routes.insert("/s0.m4s".into(), ("video/iso.segment", seg0));
        routes.insert("/s1.m4s".into(), ("video/iso.segment", seg1));

        let (base, stop, srv) = spawn_hls_server(routes);
        let relay = PlayRelay::start(&format!("{base}/flac.m3u8"), &format!("{base}/flac.m3u8"), true).unwrap();
        let (head, body) = read_relay_bytes(relay.local_url());
        let err = relay.last_error();
        drop(relay);
        stop.store(true, Ordering::Release);
        srv.join().unwrap();

        assert_eq!(err, None, "{bps}-bit");
        assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{bps}-bit: {head}");

        let (dec_info, planar) = rusty_flac::decode(&body).unwrap();
        assert_eq!((dec_info.sample_rate, dec_info.channels, dec_info.bits_per_sample), (rate, 2, bps));
        assert_eq!(planar[0], exp_l, "{bps}-bit left differs");
        assert_eq!(planar[1], exp_r, "{bps}-bit right differs");
    }
}

#[test]
fn hls_fmp4_encrypted_pssh_and_senc_are_refused() {
    let asc_lc = make_asc(2, 4, 2, None);
    let mut enc_init = build_moov_init(1, build_mp4a_codec(44_100, 2, asc_lc.clone()), 44_100);
    // Append a minimal pssh box: 12-byte size + "pssh" + 4-byte version/flags.
    enc_init.extend_from_slice(&12u32.to_be_bytes());
    enc_init.extend_from_slice(b"pssh\0\0\0\0");

    // Also build an init where `mp4a` fourcc was replaced with `enca` (no pssh).
    let mut enca_init = build_moov_init(1, build_mp4a_codec(44_100, 2, asc_lc), 44_100);
    let pos = enca_init.windows(4).position(|w| w == b"mp4a").unwrap();
    enca_init[pos..pos + 4].copy_from_slice(b"enca");

    let seg0 = build_fmp4_segment(1, 1, &[vec![1, 2, 3, 4]]);
    let m3u8_pssh = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init_pssh.mp4\"\n#EXTINF:2,\nseg0.m4s\n".to_vec();
    let m3u8_enca = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init_enca.mp4\"\n#EXTINF:2,\nseg0.m4s\n".to_vec();

    let mut routes = BTreeMap::new();
    routes.insert("/pssh.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8_pssh));
    routes.insert("/enca.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8_enca));
    routes.insert("/init_pssh.mp4".into(), ("video/mp4", enc_init));
    routes.insert("/init_enca.mp4".into(), ("video/mp4", enca_init));
    routes.insert("/seg0.m4s".into(), ("video/iso.segment", seg0));

    let (base, stop, srv) = spawn_hls_server(routes);
    for path in ["/pssh.m3u8", "/enca.m3u8"] {
        let relay = PlayRelay::start(&format!("{base}{path}"), &format!("{base}{path}"), true).unwrap();
        let (_head, body) = read_relay_bytes(relay.local_url());
        assert!(body.is_empty() || relay.last_error() == Some(RadioError::HlsEncrypted), "{path}");
        assert_eq!(relay.last_error(), Some(RadioError::HlsEncrypted), "{path}");
    }
    stop.store(true, Ordering::Release);
    srv.join().unwrap();
}

#[test]
fn hls_fmp4_skips_damaged_middle_segment_and_reports_broken_first_segment() {
    let total = 44_100usize / 4;
    let mut interleaved = Vec::with_capacity(total * 2);
    for i in 0..total {
        let s = ((2.0 * std::f64::consts::PI * 440.0 * (i as f64) / 44_100.0).sin() * 16_000.0) as i32;
        interleaved.push(s);
        interleaved.push(s);
    }
    let mut enc = FlacEncoder::new(44_100, 2, 16).unwrap();
    enc.push_interleaved(&interleaved).unwrap();
    let (frames, info) = enc.finish_frames();
    let raw_frames: Vec<Vec<u8>> = frames.into_iter().map(|f| f.data).collect();
    let mid = (raw_frames.len() / 2).max(1);

    let init_buf = build_moov_init(1, build_flac_codec(&info), 44_100);
    let seg0 = build_fmp4_segment(1, 1, &raw_frames[..mid]);
    let seg_broken = b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom\x00\x00\x00\x10moof".to_vec();
    let seg2 = build_fmp4_segment(2, 1, &raw_frames[mid..]);
    let m3u8_good_bad_good = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\ns0.m4s\n#EXTINF:1,\nbad.m4s\n#EXTINF:1,\ns2.m4s\n".to_vec();
    let m3u8_bad_first = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\nbad.m4s\n#EXTINF:1,\ns0.m4s\n".to_vec();

    let mut routes = BTreeMap::new();
    routes.insert("/skip.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8_good_bad_good));
    routes.insert("/badfirst.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8_bad_first));
    routes.insert("/init.mp4".into(), ("audio/mp4", init_buf));
    routes.insert("/s0.m4s".into(), ("video/iso.segment", seg0));
    routes.insert("/bad.m4s".into(), ("video/iso.segment", seg_broken));
    routes.insert("/s2.m4s".into(), ("video/iso.segment", seg2));

    let (base, stop, srv) = spawn_hls_server(routes);

    let relay_ok = PlayRelay::start(&format!("{base}/skip.m3u8"), &format!("{base}/skip.m3u8"), true).unwrap();
    let (head_ok, body_ok) = read_relay_bytes(relay_ok.local_url());
    let err_ok = relay_ok.last_error();
    drop(relay_ok);
    assert_eq!(err_ok, None);
    assert!(head_ok.to_ascii_lowercase().contains("content-type: audio/flac"), "{head_ok}");
    let (dec_info, planar) = rusty_flac::decode(&body_ok).unwrap();
    assert_eq!((dec_info.sample_rate, dec_info.channels, dec_info.bits_per_sample), (44_100, 2, 16));
    assert_eq!(planar[0].len(), total, "must play first and third segments across damaged middle segment");

    let relay_bad = PlayRelay::start(&format!("{base}/badfirst.m3u8"), &format!("{base}/badfirst.m3u8"), true).unwrap();
    let (head_bad, body_bad) = read_relay_bytes(relay_bad.local_url());
    let err_bad = relay_bad.last_error();
    drop(relay_bad);
    stop.store(true, Ordering::Release);
    srv.join().unwrap();

    assert!(!head_bad.starts_with("HTTP/1.1 200"), "{head_bad}");
    assert_eq!(err_bad, Some(RadioError::HlsFmp4));
    let msg = String::from_utf8_lossy(&body_bad);
    assert_eq!(msg, RadioError::UnsupportedFormat.to_string());
    assert!(!msg.contains("fragmented MP4"), "{msg}");
}

#[test]
fn hls_fmp4_skips_short_byterange_init_and_plays_before_and_after() {
    let total = 44_100usize / 4;
    let mut interleaved = Vec::with_capacity(total * 2);
    for i in 0..total {
        let s = ((2.0 * std::f64::consts::PI * 440.0 * (i as f64) / 44_100.0).sin() * 16_000.0) as i32;
        interleaved.push(s);
        interleaved.push(s);
    }
    let mut enc = FlacEncoder::new(44_100, 2, 16).unwrap();
    enc.push_interleaved(&interleaved).unwrap();
    let (frames, info) = enc.finish_frames();
    let raw_frames: Vec<Vec<u8>> = frames.into_iter().map(|f| f.data).collect();
    let mid = (raw_frames.len() / 2).max(1);

    let init_buf = build_moov_init(1, build_flac_codec(&info), 44_100);
    let init_len = init_buf.len();
    let short_init = init_buf[..init_len - 10].to_vec();
    let seg0 = build_fmp4_segment(1, 1, &raw_frames[..mid]);
    let seg1 = build_fmp4_segment(2, 1, &raw_frames[mid..]);
    let seg2 = build_fmp4_segment(3, 1, &raw_frames[mid..]);
    let m3u8 = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\ns0.m4s\n#EXT-X-MAP:URI=\"short_init.mp4\",BYTERANGE=\"{init_len}@0\"\n#EXTINF:1,\ns1.m4s\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\ns2.m4s\n"
    )
    .into_bytes();

    let mut routes = BTreeMap::new();
    routes.insert("/short_init.m3u8".into(), ("application/vnd.apple.mpegurl", m3u8));
    routes.insert("/init.mp4".into(), ("audio/mp4", init_buf));
    routes.insert("/short_init.mp4".into(), ("audio/mp4", short_init));
    routes.insert("/s0.m4s".into(), ("video/iso.segment", seg0));
    routes.insert("/s1.m4s".into(), ("video/iso.segment", seg1));
    routes.insert("/s2.m4s".into(), ("video/iso.segment", seg2));

    let (base, stop, srv) = spawn_hls_server(routes);
    let relay = PlayRelay::start(&format!("{base}/short_init.m3u8"), &format!("{base}/short_init.m3u8"), true).unwrap();
    let (head, body) = read_relay_bytes(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    stop.store(true, Ordering::Release);
    srv.join().unwrap();

    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    let (dec_info, planar) = rusty_flac::decode(&body).unwrap();
    assert_eq!((dec_info.sample_rate, dec_info.channels, dec_info.bits_per_sample), (44_100, 2, 16));
    assert_eq!(planar[0].len(), total, "must play segments before and after short BYTERANGE init");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_or_corrupted_fmp4_segments_never_panic(data in proptest::collection::vec(any::<u8>(), 0..16_384)) {
        let out = fuzz_relay_fmp4_segment(&data);
        prop_assert!(out.len() <= 16 * 1024 * 1024);
    }
}
