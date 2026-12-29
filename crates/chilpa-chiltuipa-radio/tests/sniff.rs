//! Integration tests proving the loopback relay trusts probed stream bytes
//! over misleading or missing HTTP `Content-Type` headers.

use chilpa_chiltuipa_radio::PlayRelay;
use rusty_flac::Encoder as FlacEncoder;
use rusty_vorbis::VorbisEncoder;
use ogg_pager::{paginate, CONTAINS_FIRST_PAGE_OF_BITSTREAM, CONTAINS_LAST_PAGE_OF_BITSTREAM};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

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
    (format!("http://127.0.0.1:{port}/stream"), handle)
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

fn make_mp3_bytes() -> Vec<u8> {
    // 10 valid MPEG-1 Layer III 128 kbps 44.1 kHz frames (417 bytes each).
    let mut out = Vec::with_capacity(417 * 10);
    for i in 0..10u8 {
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        out.extend_from_slice(&vec![i; 413]);
    }
    out
}

fn make_flac_bytes() -> Vec<u8> {
    let pcm = vec![1000i32; 4096 * 2];
    let mut enc = FlacEncoder::new(44_100, 2, 16).unwrap();
    enc.push_interleaved(&pcm).unwrap();
    let (frames, info) = enc.finish_frames();
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC\x80\x00\x00\x22");
    out.extend_from_slice(&info.to_bytes());
    for f in frames {
        out.extend_from_slice(&f.data);
    }
    out
}

fn make_wav_bytes() -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&56u32.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&44_100u32.to_le_bytes());
    out.extend_from_slice(&176_400u32.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&20u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 20]);
    out
}

fn make_ogg_vorbis_bytes() -> Vec<u8> {
    let pcm = vec![0.1f32; 44_100];
    let mut enc = VorbisEncoder::default();
    enc.push_pcm_f32(&pcm, 2, 22_050).unwrap();
    enc.finish();
    let mut pkts = Vec::new();
    while let Ok(p) = enc.next_packet() {
        pkts.push(p);
    }
    let mut out = Vec::new();
    let mut seq = 0u32;
    for mut p in paginate([pkts[0].data.as_slice()], 1, 0, CONTAINS_FIRST_PAGE_OF_BITSTREAM).unwrap() {
        p.header_mut().sequence_number = seq;
        seq += 1;
        p.gen_crc();
        out.extend_from_slice(&p.as_bytes());
    }
    for mut p in paginate([pkts[1].data.as_slice(), pkts[2].data.as_slice()], 1, 0, 0).unwrap() {
        p.header_mut().sequence_number = seq;
        seq += 1;
        p.gen_crc();
        out.extend_from_slice(&p.as_bytes());
    }
    let mut abgp = 0u64;
    for (i, pkt) in pkts[3..].iter().enumerate() {
        abgp += pkt.duration as u64;
        let flags = if i + 1 == pkts.len() - 3 { CONTAINS_LAST_PAGE_OF_BITSTREAM } else { 0 };
        for mut p in paginate([pkt.data.as_slice()], 1, abgp, flags).unwrap() {
            p.header_mut().sequence_number = seq;
            seq += 1;
            p.gen_crc();
            out.extend_from_slice(&p.as_bytes());
        }
    }
    out
}

#[test]
fn relay_corrects_mislabelled_content_type_from_stream_bytes() {
    let aac_lc = fixture("lc_44k.aac");
    let he_aac = fixture("tones_hev1.aac");
    let mp3 = make_mp3_bytes();
    let flac = make_flac_bytes();
    let wav = make_wav_bytes();
    let ogg = make_ogg_vorbis_bytes();

    // Even with ID3v2 prepended before MP3 labeled as audio/aac.
    let mut id3_mp3 = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 4, b'T', b'A', b'G', b'S'];
    id3_mp3.extend_from_slice(&mp3);

    for (label, fake_mime, bytes, expected_ct, check_exact) in [
        ("aac-as-mp3", "audio/mpeg", aac_lc.clone(), "content-type: audio/aac", true),
        ("he-as-mp3", "audio/mpeg", he_aac, "content-type: audio/flac", false),
        ("mp3-as-aac", "audio/aac", mp3.clone(), "content-type: audio/mpeg", true),
        ("id3-mp3-as-aac", "audio/aacp", id3_mp3.clone(), "content-type: audio/mpeg", true),
        ("flac-as-mp3", "audio/mpeg", flac.clone(), "content-type: audio/flac", true),
        ("wav-as-octet", "application/octet-stream", wav.clone(), "content-type: audio/wav", true),
        ("ogg-as-mp3", "audio/mpeg", ogg, "content-type: audio/flac", false),
    ] {
        let (url, srv) = serve_once(fake_mime, bytes.clone());
        let relay = PlayRelay::start(&url, &url, true).unwrap();
        let (head, body) = read_relay(relay.local_url());
        let err = relay.last_error();
        drop(relay);
        srv.join().unwrap();

        assert_eq!(err, None, "{label}");
        assert!(head.to_ascii_lowercase().contains(expected_ct), "{label}: {head}");
        if check_exact {
            assert_eq!(body, bytes, "{label} passthrough bytes altered");
        }
    }
}
