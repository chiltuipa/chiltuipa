//! Property-style tests of the framing, with a fixed-seed generator so a failure repeats. No
//! test here opens a socket; the frames are bytes.
use chilpa_roon::message::{encode_with, parse_with};
use chilpa_roon::{encode, parse, Body, Error, Limits, Message, Verb};
use serde_json::json;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    fn bytes(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.next() as u8).collect() }
}

fn word(r: &mut Rng, max: usize) -> String {
    const SET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.:_-";
    (0..1 + r.below(max)).map(|_| SET[r.below(SET.len())] as char).collect()
}

#[test]
fn the_first_example_in_the_docs_parses() {
    let m = parse(b"MOO/1 REQUEST com.roonlabs.registry:1/info\nRequest-Id: 0\n\n").unwrap();
    assert_eq!((m.verb, m.service.as_deref(), m.name.as_str(), m.request_id), (Verb::Request, Some("com.roonlabs.registry:1"), "info", 0));
    assert_eq!(m.body, Body::None);
}

#[test]
fn response_with_json_body() {
    let body = br#"{"zones":[]}"#;
    let mut f = format!("MOO/1 COMPLETE Success\nRequest-Id: 7\nContent-Length: {}\nContent-Type: application/json\n\n", body.len()).into_bytes();
    f.extend_from_slice(body);
    let m = parse(&f).unwrap();
    assert_eq!((m.verb, m.name.as_str(), m.request_id), (Verb::Complete, "Success", 7));
    assert_eq!(m.body, Body::Json(json!({"zones": []})));
}

#[test]
fn binary_body_is_kept_as_bytes() {
    let f = b"MOO/1 COMPLETE Success\nRequest-Id: 1\nContent-Length: 3\nContent-Type: image/jpeg\n\n\xff\xd8\xff".to_vec();
    assert_eq!(parse(&f).unwrap().body, Body::Bytes { content_type: "image/jpeg".into(), data: vec![0xff, 0xd8, 0xff] });
}

#[test]
fn round_trip_of_generated_messages() {
    let mut r = Rng(0x9e3779b97f4a7c15);
    for _ in 0..3000 {
        let verb = [Verb::Request, Verb::Continue, Verb::Complete][r.below(3)];
        let body = match r.below(3) {
            0 => Body::None,
            1 => Body::Json(json!({"k": word(&mut r, 20), "n": r.next() % 1000, "l": [1, 2, {"x": null}]})),
            _ => Body::Bytes { content_type: "image/png".into(), data: { let n = 1 + r.below(300); r.bytes(n) } },
        };
        let mut m = if verb == Verb::Request { Message::request(&word(&mut r, 30), &word(&mut r, 30), r.next() >> 1, body) } else { Message::response(verb, &word(&mut r, 30), r.next() >> 1, body) };
        for i in 0..r.below(4) { m.headers.push((format!("X-{i}-{}", word(&mut r, 8).replace(':', "_")), word(&mut r, 20))); }
        let frame = encode(&m).unwrap();
        assert_eq!(parse(&frame).unwrap(), m);
    }
}

#[test]
fn every_prefix_of_a_valid_frame_is_refused_or_complete() {
    let m = Message::response(Verb::Complete, "Success", 4, Body::Json(json!({"a": [1, 2, 3]})));
    let f = encode(&m).unwrap();
    for n in 0..f.len() { assert!(parse(&f[..n]).is_err(), "prefix {n} was accepted"); }
    assert!(parse(&f).is_ok());
}

#[test]
fn refusals() {
    let cases: &[(&[u8], Error)] = &[
        (b"", Error::Empty),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\n", Error::Unterminated),
        (b"HTTP/1.1 200 OK\nRequest-Id: 1\n\n", Error::FirstLine),
        (b"MOO/1 DELETE a/b\nRequest-Id: 1\n\n", Error::Verb),
        (b"MOO/1 REQUEST nosep\nRequest-Id: 1\n\n", Error::Name),
        (b"MOO/1 REQUEST a/\nRequest-Id: 1\n\n", Error::Name),
        (b"MOO/1 REQUEST a/b\n\n", Error::RequestId),
        (b"MOO/1 REQUEST a/b\nRequest-Id: -1\n\n", Error::RequestId),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 99999999999999999999\n\n", Error::RequestId),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nRequest-Id: 2\n\n", Error::DuplicateHeader),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nnocolon\n\n", Error::Header),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nX: a\x07b\n\n", Error::Header),
        (b"MOO/1 REQUEST a/b\r\nRequest-Id: 1\n\n", Error::Name),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nContent-Type: application/json\n\n", Error::ContentType),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nContent-Length: 2\n\n{}", Error::ContentType),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nContent-Length: 3\nContent-Type: application/json\n\n{}", Error::BodyLength),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nContent-Length: 1\nContent-Type: application/json\n\n{}", Error::BodyLength),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\n\ntrailing", Error::BodyLength),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nContent-Length: 1\nContent-Type: application/json\n\n{", Error::Json),
        (b"MOO/1 REQUEST a/b\nRequest-Id: 1\nContent-Length: x\nContent-Type: application/json\n\n{", Error::ContentLength),
        (b"MOO/1 REQUEST \xff/b\nRequest-Id: 1\n\n", Error::NotUtf8),
    ];
    for (f, e) in cases { assert_eq!(parse(f).unwrap_err(), *e, "{:?}", String::from_utf8_lossy(f)); }
}

#[test]
fn names_with_escape_codes_are_refused_everywhere() {
    for bad in ["a\x1b[31mb", "a b", "a\u{202e}b", "a\0b", "a\tb", "\u{1b}]0;title\x07"] {
        let f = format!("MOO/1 COMPLETE {bad}\nRequest-Id: 1\n\n");
        assert_eq!(parse(f.as_bytes()).unwrap_err(), Error::Name, "{bad:?}");
        assert!(encode(&Message::response(Verb::Complete, bad, 1, Body::None)).is_err());
    }
    // A header value may be any text a core sends, but not one that steers a terminal.
    assert_eq!(parse(b"MOO/1 COMPLETE A\nRequest-Id: 1\nX: \x1b[2J\n\n").unwrap_err(), Error::Header);
    assert!(encode(&{ let mut m = Message::response(Verb::Complete, "A", 1, Body::None); m.headers.push(("X".into(), "\x1b[2J".into())); m }).is_err());
}

#[test]
fn hostile_sizes_are_bounded() {
    let small = Limits { frame: 64, headers: 2, line: 40, ..Limits::default() };
    let mut big = b"MOO/1 COMPLETE A\nRequest-Id: 1\n".to_vec();
    big.extend(std::iter::repeat_n(b'x', 100));
    assert_eq!(parse_with(&big, &small).unwrap_err(), Error::TooLarge);
    assert_eq!(parse_with(b"MOO/1 COMPLETE A\nRequest-Id: 1\nA: 1\nB: 2\n\n", &small).unwrap_err(), Error::TooManyHeaders);
    assert_eq!(parse_with(format!("MOO/1 COMPLETE A\nRequest-Id: 1\nA: {}\n\n", "y".repeat(60)).as_bytes(), &Limits { frame: 4096, ..small }).unwrap_err(), Error::TooLarge);
    // A header count over the limit is refused before any is stored; 100000 headers cost no more than the frame limit.
    let mut many = b"MOO/1 COMPLETE A\nRequest-Id: 1\n".to_vec();
    for i in 0..100_000 { many.extend_from_slice(format!("H{i}: v\n").as_bytes()); }
    many.push(b'\n');
    assert!(parse(&many).is_err());
    // Claimed length of 2^63 is a mismatch, not an allocation.
    assert_eq!(parse(b"MOO/1 COMPLETE A\nRequest-Id: 1\nContent-Length: 9223372036854775807\nContent-Type: image/png\n\n").unwrap_err(), Error::BodyLength);
    // Deep JSON is refused by the parser's own depth limit and does not overflow the stack.
    let deep = "[".repeat(100_000);
    let f = format!("MOO/1 COMPLETE A\nRequest-Id: 1\nContent-Length: {}\nContent-Type: application/json\n\n{deep}", deep.len());
    assert_eq!(parse(f.as_bytes()).unwrap_err(), Error::Json);
    assert!(encode_with(&Message::response(Verb::Complete, "A", 1, Body::Bytes { content_type: "image/png".into(), data: vec![0; 200] }), &small).is_err());
}

#[test]
fn encode_refuses_what_would_not_read_back() {
    assert!(encode(&Message::request("a", "b", 1, Body::None)).is_ok());
    assert!(encode(&Message::request("a/b", "c", 1, Body::None)).is_err());
    let mut m = Message::request("a", "b", 1, Body::None);
    m.headers.push(("k:x".into(), "v".into()));
    assert!(encode(&m).is_err());
    m.headers = vec![("k".into(), " leading".into())];
    assert!(encode(&m).is_err());
    m.headers = vec![("Content-Length".into(), "1".into())];
    assert!(encode(&m).is_err());
    m.verb = Verb::Request; m.service = None;
    assert!(encode(&m).is_err());
}

#[test]
fn debug_and_errors_do_not_show_a_token() {
    let m = Message::request("com.roonlabs.registry:1", "register", 1, Body::Json(json!({"token": "TOPSECRET-123"})));
    assert!(!format!("{m:?}").contains("TOPSECRET"));
    let mut f = encode(&m).unwrap();
    f.push(b'x');
    let e = parse(&f).unwrap_err();
    assert!(!format!("{e} {e:?}").contains("TOPSECRET"));
}

/// What `parse` accepts must survive writing and reading again unchanged.
fn assert_stable(f: &[u8]) -> bool {
    match parse(f) {
        Ok(m) => { assert_eq!(parse(&encode(&m).expect("a read message can be written")).unwrap(), m); true }
        Err(_) => false,
    }
}

fn valid(r: &mut Rng) -> (Message, Vec<u8>) {
    let body = match r.below(3) {
        0 => Body::None,
        1 => Body::Json(json!({"zone": word(r, 12), "n": r.below(100), "list": [1, 2, 3]})),
        _ => Body::Bytes { content_type: "image/jpeg".into(), data: { let n = 1 + r.below(100); r.bytes(n) } },
    };
    let m = Message::request("com.roonlabs.transport:2", &word(r, 12), r.below(1000) as u64, body);
    let f = encode(&m).unwrap();
    (m, f)
}

fn head_end(f: &[u8]) -> usize { f.windows(2).position(|w| w == b"\n\n").unwrap() + 2 }

#[test]
fn a_wrong_content_length_is_always_a_length_error() {
    let mut r = Rng(11);
    let mut seen = 0;
    while seen < 500 {
        let (m, f) = valid(&mut r);
        if m.body == Body::None { continue }
        seen += 1;
        let text = String::from_utf8_lossy(&f[..head_end(&f)]).into_owned();
        let n = f.len() - head_end(&f);
        let wrong = if r.below(2) == 0 { n + 1 + r.below(50) } else { n - 1 - r.below(n) };
        let edited = text.replace(&format!("Content-Length: {n}\n"), &format!("Content-Length: {wrong}\n"));
        let mut g = edited.into_bytes();
        g.extend_from_slice(&f[head_end(&f)..]);
        assert_eq!(parse(&g).unwrap_err(), Error::BodyLength, "{n} claimed as {wrong}");
    }
}

#[test]
fn cutting_the_body_short_or_the_blank_line_off_is_refused_with_the_right_reason() {
    let mut r = Rng(12);
    for _ in 0..500 {
        let (m, f) = valid(&mut r);
        let h = head_end(&f);
        if m.body != Body::None {
            let cut = h + r.below(f.len() - h);
            assert_eq!(parse(&f[..cut]).unwrap_err(), Error::BodyLength);
        }
        // Without the blank line a frame has no end of headers; a JSON body has no blank line inside it.
        if !matches!(m.body, Body::Bytes { .. }) {
            let mut g = f[..h - 1].to_vec();
            g.extend_from_slice(&f[h..]);
            assert_eq!(parse(&g).unwrap_err(), Error::Unterminated);
        }
    }
}

#[test]
fn a_changed_header_is_refused_or_reads_back_the_same_way() {
    let mut r = Rng(13);
    let (mut ok, mut bad) = (0, 0);
    for _ in 0..20000 {
        let (_, mut f) = valid(&mut r);
        let h = head_end(&f);
        let i = r.below(h);
        match r.below(3) { 0 => f[i] = r.next() as u8, 1 => { f.remove(i); } _ => f.insert(i, r.next() as u8) }
        if assert_stable(&f) { ok += 1 } else { bad += 1 }
    }
    // Most changes damage the frame; some (a letter in a name, a digit in an id) give another valid frame.
    assert!(bad > 5000 && ok > 100, "{ok} read, {bad} refused");
}

#[test]
fn bytes_after_a_valid_first_line_hit_the_header_and_body_paths() {
    let mut r = Rng(14);
    let (mut ok, mut bad) = (0, 0);
    for _ in 0..20000 {
        let mut f = b"MOO/1 COMPLETE Success\nRequest-Id: 3\n".to_vec();
        let n = r.below(80);
        // Half of them draw from the characters headers are made of, so more reach the later checks.
        const HEADERISH: &[u8] = b"Content-LengthTypeRequest-Id:0123456789 \n/json";
        for _ in 0..n { f.push(if r.below(2) == 0 { HEADERISH[r.below(HEADERISH.len())] } else { r.next() as u8 }); }
        if assert_stable(&f) { ok += 1 } else { bad += 1 }
    }
    assert!(bad > 10000, "{ok} read, {bad} refused");
}

#[test]
fn a_binary_body_that_would_read_back_as_something_else_is_not_written() {
    let bytes = |ct: &str, n: usize| Body::Bytes { content_type: ct.into(), data: vec![b'{'; n] };
    // Typed as JSON it would come back as JSON or as an error; empty it would come back as no body.
    assert_eq!(encode(&Message::response(Verb::Complete, "A", 1, bytes("application/json", 2))).unwrap_err(), Error::ContentType);
    assert_eq!(encode(&Message::response(Verb::Complete, "A", 1, bytes("Application/JSON; charset=utf-8", 2))).unwrap_err(), Error::ContentType);
    assert_eq!(encode(&Message::response(Verb::Complete, "A", 1, bytes("image/png", 0))).unwrap_err(), Error::BodyLength);
    assert_eq!(encode(&Message::response(Verb::Complete, "A", 1, bytes(" image/png", 1))).unwrap_err(), Error::ContentType);
    assert_eq!(encode(&Message::response(Verb::Complete, "A", 1, bytes("", 1))).unwrap_err(), Error::ContentType);
    let m = Message::response(Verb::Complete, "A", 1, bytes("image/png", 1));
    assert_eq!(parse(&encode(&m).unwrap()).unwrap(), m);
    // A zero length with a type on the wire reads as no body, which is what a core sends.
    assert_eq!(parse(b"MOO/1 COMPLETE A\nRequest-Id: 1\nContent-Length: 0\nContent-Type: image/png\n\n").unwrap().body, Body::None);
}

#[test]
fn json_has_its_own_smaller_cap_and_encode_bounds_depth() {
    let body = format!("{{\"a\":\"{}\"}}", "x".repeat(5 << 20));
    let f = format!("MOO/1 COMPLETE A\nRequest-Id: 1\nContent-Length: {}\nContent-Type: application/json\n\n{body}", body.len());
    assert_eq!(parse(f.as_bytes()).unwrap_err(), Error::TooLarge);
    // The same size as bytes is a binary body and is allowed up to the frame limit.
    let g = format!("MOO/1 COMPLETE A\nRequest-Id: 1\nContent-Length: {}\nContent-Type: image/png\n\n{body}", body.len());
    assert!(parse(g.as_bytes()).is_ok());
    let mut v = json!(1);
    for _ in 0..100_000 { v = serde_json::Value::Array(vec![v]); }
    let m = Message::response(Verb::Complete, "A", 1, Body::Json(v));
    assert_eq!(encode(&m).unwrap_err(), Error::Json);
    std::mem::forget(m); // dropping 100000 nested arrays would itself recurse
    let mut ok = json!(1);
    for _ in 0..60 { ok = json!([ok]); }
    assert!(encode(&Message::response(Verb::Complete, "A", 1, Body::Json(ok))).is_ok());
}

#[test]
fn debug_of_a_json_body_does_not_copy_it() {
    let b = Body::Json(json!({"token": "TOPSECRET", "n": [1, 2]}));
    assert_eq!(format!("{b:?}"), "json object, 2 keys");
}
