//! The limits, on the way in and on the way out, and the tolerance for what a newer peer sends.

mod common;

use chilpa_chiltuipa_remote::*;

#[test]
fn oversize_prefix_is_refused_before_any_allocation() {
    let mut d = FrameDecoder::new();
    d.push(&(MAX_FRAME as u32 + 1).to_le_bytes());
    assert_eq!(d.next_message(), Err(Error::FrameTooLarge(MAX_FRAME as u64 + 1)));
    let mut r: &[u8] = &u32::MAX.to_le_bytes();
    assert_eq!(read_frame(&mut r), Err(Error::FrameTooLarge(u32::MAX as u64)));
    // After a refusal the decoder holds nothing and stays failed.
    d.push(&[1, 2, 3]);
    assert_eq!(d.pending(), 0);
    assert!(d.next_message().is_err());
}

#[test]
fn empty_frame_is_refused() {
    let mut r: &[u8] = &[0, 0, 0, 0];
    assert_eq!(read_frame(&mut r), Err(Error::EmptyFrame));
}

#[test]
fn long_string_is_refused_both_ways() {
    let long = "x".repeat(MAX_STRING + 1);
    let msg = Message::Hello { protocol: CURRENT, build: long.clone(), client: ClientKind::Window };
    assert_eq!(encode_message(&msg), Err(Error::StringTooLong));
    let json = format!(r#"{{"type":"hello","protocol":[1,0],"build":"{long}","client":"window"}}"#);
    assert_eq!(decode_message(json.as_bytes()), Err(Error::StringTooLong));
    // Exactly at the limit is fine.
    let ok = Message::Hello { protocol: CURRENT, build: "x".repeat(MAX_STRING), client: ClientKind::Window };
    assert_eq!(decode_message(&encode_message(&ok).unwrap()).unwrap(), ok);
}

#[test]
fn long_list_is_refused_both_ways() {
    let msg = Message::Change { seq: 1, change: Change::QueueRemove { ids: vec![1; MAX_LIST + 1] } };
    assert_eq!(encode_message(&msg), Err(Error::ListTooLong));
    let ids = vec!["1"; MAX_LIST + 1].join(",");
    let json = format!(r#"{{"type":"change","seq":1,"change":{{"kind":"queue_remove","ids":[{ids}]}}}}"#);
    assert_eq!(decode_message(json.as_bytes()), Err(Error::ListTooLong));
    let ok = Message::Change { seq: 1, change: Change::QueueRemove { ids: vec![1; MAX_LIST] } };
    assert_eq!(decode_message(&encode_message(&ok).unwrap()).unwrap(), ok);
}

#[test]
fn queue_chunk_is_capped_at_the_chunk_size() {
    let items: Vec<_> = (0..message::QUEUE_CHUNK as u64 + 1).map(common::item).collect();
    assert_eq!(encode_message(&Message::QueueChunk { items }), Err(Error::ListTooLong));
}

#[test]
fn deep_nesting_is_refused_without_recursion() {
    let json = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(decode_message(json.as_bytes()), Err(Error::TooDeep));
    // Brackets inside strings do not count.
    let json = r#"{"type":"shutdown","save":true,"note":"[[[[[[[[[[[[[[[[[[[["}"#;
    assert_eq!(decode_message(json.as_bytes()), Ok(Message::Shutdown { save: true }));
}

#[test]
fn frame_above_the_cap_is_refused_on_encode() {
    // Under every list and string limit, over the frame limit: 1000 items of 1 KiB.
    let items: Vec<_> = (0..1000u64)
        .map(|id| QueueItem { title: "t".repeat(MAX_STRING), ..common::item(id) })
        .collect();
    assert!(matches!(encode_message(&Message::QueueChunk { items }), Err(Error::FrameTooLarge(_))));
}

#[test]
fn ranges_are_checked() {
    for json in [
        r#"{"type":"command","req":1,"cmd":{"cmd":"set_volume","volume":1001}}"#,
        r#"{"type":"command","req":1,"cmd":{"cmd":"query","what":{"what":"albums"},"order":"name","offset":0,"limit":501}}"#,
        r#"{"type":"command","req":1,"cmd":{"cmd":"query","what":{"what":"albums"},"order":"name","offset":0,"limit":0}}"#,
        r#"{"type":"cover_chunk","req":1,"part":1,"of":1,"mime":"image/png","data_b64":""}"#,
        r#"{"type":"cover_chunk","req":1,"part":0,"of":33,"mime":"image/png","data_b64":""}"#,
        r#"{"type":"cover_chunk","req":1,"part":0,"of":1,"mime":"image/png","data_b64":"not base64!"}"#,
    ] {
        assert!(matches!(decode_message(json.as_bytes()), Err(Error::Invalid(_))), "{json}");
    }
}

#[test]
fn cover_piece_of_256_kib_fits() {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(vec![7u8; message::COVER_PIECE]);
    let msg = Message::CoverChunk { req: 1, part: 0, of: 1, mime: "image/jpeg".into(), data_b64: data };
    assert_eq!(decode_message(&encode_message(&msg).unwrap()).unwrap(), msg);
    // One more piece worth of text is not.
    let big = Message::CoverChunk { req: 1, part: 0, of: 1, mime: "image/jpeg".into(), data_b64: "A".repeat(MAX_COVER_B64 + 1) };
    assert!(encode_message(&big).is_err());
}

#[test]
fn unknown_fields_commands_changes_and_messages_are_tolerated() {
    let m = decode_message(br#"{"type":"shutdown","save":false,"future":{"a":[1,2]}}"#).unwrap();
    assert_eq!(m, Message::Shutdown { save: false });
    let m = decode_message(br#"{"type":"command","req":9,"cmd":{"cmd":"teleport","where_to":"mars"}}"#).unwrap();
    assert_eq!(m, Message::Command { req: 9, cmd: Cmd::Unknown });
    let m = decode_message(br#"{"type":"change","seq":4,"change":{"kind":"lyrics","line":"x"}}"#).unwrap();
    assert_eq!(m, Message::Change { seq: 4, change: Change::Unknown });
    assert_eq!(decode_message(br#"{"type":"from_the_future","x":1}"#).unwrap(), Message::Unknown);
    let m = decode_message(br#"{"type":"done","req":2,"result":{"status":"later"}}"#).unwrap();
    assert_eq!(m, Message::Done { req: 2, result: CmdResult::Unknown });
    // A reason this build does not know is still a refusal.
    let m = decode_message(br#"{"type":"refused","reason":"tea-time","player_protocol":[2,0],"player_build":"9"}"#).unwrap();
    assert!(matches!(m, Message::Refused { reason: RefuseReason::Other, .. }));
}

#[test]
fn not_json_or_wrong_shape_is_malformed() {
    for bad in [&b"not json"[..], b"[]", b"{}", b"{\"type\":\"hello\"}", b"\xff\xfe", b"{\"type\":\"shutdown\",\"save\":1}"] {
        assert_eq!(decode_message(bad), Err(Error::Malformed), "{:?}", bad);
    }
}

#[test]
fn version_rule() {
    let a = Version { major: 1, minor: 3 };
    assert_eq!(a.negotiate(CURRENT), Ok(CURRENT));
    assert_eq!(a.negotiate(Version { major: 2, minor: 0 }), Err(Mismatch { ours: a, theirs: Version { major: 2, minor: 0 } }));
}

#[test]
fn error_texts_hold_no_data_of_the_input() {
    let e = decode_message(b"{\"type\":\"secret-path /home/x\"").unwrap_err();
    assert!(!e.to_string().contains("home"));
}

// ---- boundaries: each limit is accepted at the cap and refused one past it ----

#[test]
fn depth_boundary_is_exactly_max_depth() {
    assert_eq!(MAX_DEPTH, 8);
    // The object is depth 1; n arrays inside it make depth 1 + n.
    let nested = |n: usize| format!(r#"{{"type":"shutdown","save":true,"x":{}1{}}}"#, "[".repeat(n), "]".repeat(n));
    assert_eq!(decode_message(nested(MAX_DEPTH - 1).as_bytes()), Ok(Message::Shutdown { save: true }));
    assert_eq!(decode_message(nested(MAX_DEPTH).as_bytes()), Err(Error::TooDeep));
    assert_eq!(decode_message(nested(MAX_DEPTH + 1).as_bytes()), Err(Error::TooDeep));
}

/// A shutdown message padded with an unknown field to exactly `total` bytes.
fn padded(total: usize) -> Vec<u8> {
    let head = r#"{"type":"shutdown","save":true,"pad":["#;
    let tail = "]}";
    let mut rest = total - head.len() - tail.len();
    let mut parts = Vec::new();
    while rest > 0 {
        // Each part is a quoted string of at most 4000 bytes plus a comma.
        let cost = rest.min(4000 + 3);
        let cost = if rest - cost == 1 { cost - 1 } else { cost }; // never leave a lone comma
        let body = cost - 2 - usize::from(rest > cost); // quotes, and the comma between parts
        parts.push("x".repeat(body));
        rest -= cost;
    }
    let json = format!("{head}{}{tail}", parts.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(","));
    assert_eq!(json.len(), total);
    json.into_bytes()
}

#[test]
fn frame_of_exactly_max_frame_is_accepted_and_one_more_is_not() {
    let at = padded(MAX_FRAME);
    assert_eq!(at.len(), MAX_FRAME);
    assert_eq!(decode_message(&at), Ok(Message::Shutdown { save: true }));
    let mut wire = (at.len() as u32).to_le_bytes().to_vec();
    wire.extend_from_slice(&at);
    let mut r = &wire[..];
    assert_eq!(read_frame(&mut r), Ok(Some(Message::Shutdown { save: true })));
    let mut d = FrameDecoder::new();
    d.push(&wire);
    assert_eq!(d.next_message(), Ok(Some(Message::Shutdown { save: true })));
    let over = padded(MAX_FRAME + 1);
    assert_eq!(decode_message(&over), Err(Error::FrameTooLarge(MAX_FRAME as u64 + 1)));
}

#[test]
fn subscribe_over_sixteen_topics_is_refused() {
    let ok = Message::Subscribe { topics: vec![Topic::Queue; 16] };
    assert_eq!(decode_message(&encode_message(&ok).unwrap()), Ok(ok));
    assert_eq!(encode_message(&Message::Subscribe { topics: vec![Topic::Queue; 17] }), Err(Error::ListTooLong));
    let json = format!(r#"{{"type":"subscribe","topics":[{}]}}"#, vec![r#""queue""#; 17].join(","));
    assert_eq!(decode_message(json.as_bytes()), Err(Error::ListTooLong));
}

#[test]
fn arguments_are_capped_at_max_args_in_notices_and_errors() {
    let args = |n: usize| vec!["a".to_string(); n];
    let notice = |n| Message::Change { seq: 1, change: Change::Notice { code: "c".into(), args: args(n) } };
    let err = |n| Message::Done { req: 1, result: CmdResult::Err { code: Code::Busy, args: args(n) } };
    for make in [&notice as &dyn Fn(usize) -> Message, &err] {
        let ok = make(message::MAX_ARGS);
        assert_eq!(decode_message(&encode_message(&ok).unwrap()), Ok(ok));
        assert_eq!(encode_message(&make(message::MAX_ARGS + 1)), Err(Error::ListTooLong));
        // And on the way in, built by hand so the encoder is not the one refusing.
        let json = serde_json::to_string(&make(message::MAX_ARGS + 1)).unwrap();
        assert_eq!(decode_message(json.as_bytes()), Err(Error::ListTooLong));
    }
}

#[test]
fn page_over_five_hundred_rows_is_refused() {
    let row = |i: usize| Row { id: i.to_string(), label: "l".into(), detail: String::new() };
    let page = |n: usize| Message::Page { req: 1, offset: 0, total: n as u64, rows: (0..n).map(row).collect() };
    let ok = page(message::MAX_PAGE as usize);
    assert_eq!(decode_message(&encode_message(&ok).unwrap()), Ok(ok));
    assert_eq!(encode_message(&page(message::MAX_PAGE as usize + 1)), Err(Error::ListTooLong));
    let json = serde_json::to_string(&page(message::MAX_PAGE as usize + 1)).unwrap();
    assert_eq!(decode_message(json.as_bytes()), Err(Error::ListTooLong));
}

#[test]
fn rate_is_between_one_and_four_thousand_thousandths() {
    let t = |rate_milli| Transport { playing: true, paused: false, position_ms: 0, rate_milli };
    let change = |rate| Message::Change { seq: 1, change: Change::Transport(t(rate)) };
    let snap = |rate| Message::SnapshotBegin {
        seq: 1,
        now_playing: None,
        transport: t(rate),
        volume: 0,
        outputs: vec![],
        library_rev: 0,
        queue_len: 0,
        current: None,
        shuffle: false,
        stop_after: false,
        sound: Default::default(),
        server_setup: Default::default(),
        servers: Default::default(),
        repeat: RepeatMode::Off,
    };
    for make in [&change as &dyn Fn(u32) -> Message, &snap] {
        for ok in [1, 1000, 4000] {
            let m = make(ok);
            assert_eq!(decode_message(&encode_message(&m).unwrap()), Ok(m));
        }
        for bad in [0, 4001, u32::MAX] {
            assert_eq!(encode_message(&make(bad)), Err(Error::Invalid("rate")));
            let json = serde_json::to_string(&make(bad)).unwrap();
            assert_eq!(decode_message(json.as_bytes()), Err(Error::Invalid("rate")));
        }
    }
}

#[test]
fn key_length_and_entry_count_are_capped_inside_unknown_fields() {
    let key = |n: usize| format!(r#"{{"type":"shutdown","save":true,"{}":1}}"#, "k".repeat(n));
    assert_eq!(decode_message(key(MAX_STRING).as_bytes()), Ok(Message::Shutdown { save: true }));
    assert_eq!(decode_message(key(MAX_STRING + 1).as_bytes()), Err(Error::StringTooLong));
    // An object with many entries: the two known fields plus unknown ones.
    let obj = |extra: usize| {
        let fields: Vec<String> = (0..extra).map(|i| format!(r#""f{i}":0"#)).collect();
        format!(r#"{{"type":"shutdown","save":true,"o":{{{}}}}}"#, fields.join(","))
    };
    assert_eq!(decode_message(obj(MAX_LIST).as_bytes()), Ok(Message::Shutdown { save: true }));
    assert_eq!(decode_message(obj(MAX_LIST + 1).as_bytes()), Err(Error::ListTooLong));
}

#[test]
fn the_long_string_allowance_is_by_key_name() {
    // Any key named data_b64, at any depth, may hold the longer text; the same text under another
    // key may not. The message-level check on a cover piece is what bounds it to a real piece.
    let long = "A".repeat(MAX_STRING + 1);
    let under = |k: &str| format!(r#"{{"type":"shutdown","save":true,"x":{{"{k}":"{long}"}}}}"#);
    assert_eq!(decode_message(under("data_b64").as_bytes()), Ok(Message::Shutdown { save: true }));
    assert_eq!(decode_message(under("other").as_bytes()), Err(Error::StringTooLong));
}

#[test]
fn server_setup_weight_and_server_states_limits_are_enforced() {
    use chilpa_chiltuipa_remote::convert::{server_setup_from_wire, servers_from_wire};
    use chilpa_chiltuipa_remote::state::{json_escaped_len, MAX_SERVER_STATES, MAX_SERVER_STATE_TEXT, MAX_SETUP_CHOICES, MAX_TEXT};

    // Verify json_escaped_len matches serde_json across all ASCII bytes and multi-byte UTF-8.
    let all_ascii: String = (0u8..=127).map(|b| b as char).collect();
    let sample = format!("{all_ascii}é中🎵");
    let serialized = serde_json::to_string(&sample).unwrap();
    assert_eq!(json_escaped_len(&sample), serialized.len() - 2);

    // Choices exceeding MAX_SETUP_CHOICES_WEIGHT are refused even if count <= 500 and each string <= MAX_TEXT.
    let heavy = "\x00".repeat(MAX_TEXT);
    let over_weight = ServerSetup {
        step: "libraries".into(),
        choices: (0..25).map(|i| (format!("id-{i}"), heavy.clone(), heavy.clone())).collect(),
        ..Default::default()
    };
    assert!(over_weight.choices.len() < MAX_SETUP_CHOICES);
    assert!(server_setup_from_wire(&over_weight).is_err());

    // Server states over MAX_SERVER_STATES or MAX_SERVER_STATE_TEXT are refused.
    let too_many: Vec<ServerState> = (0..=MAX_SERVER_STATES as i64).map(|id| ServerState { id, syncing: false, reachable: true, state: "ok".into() }).collect();
    assert!(servers_from_wire(&too_many).is_err());
    let too_long = vec![ServerState { id: 1, syncing: true, reachable: true, state: "x".repeat(MAX_SERVER_STATE_TEXT + 1) }];
    assert!(servers_from_wire(&too_long).is_err());
}
