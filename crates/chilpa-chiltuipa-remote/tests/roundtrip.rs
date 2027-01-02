//! Every message encodes and decodes to itself, frames come out of any cutting of the bytes,
//! and no input makes the decoder panic.

mod common;

use chilpa_chiltuipa_remote::*;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn message_round_trips(msg in common::message()) {
        let bytes = encode_message(&msg).unwrap();
        prop_assert!(bytes.len() <= MAX_FRAME);
        prop_assert_eq!(decode_message(&bytes).unwrap(), msg);
    }

    #[test]
    fn frame_round_trips_through_a_reader(msgs in proptest::collection::vec(common::message(), 1..6)) {
        let mut wire = Vec::new();
        for m in &msgs { write_frame(&mut wire, m).unwrap(); }
        let mut r = &wire[..];
        for m in &msgs { prop_assert_eq!(&read_frame(&mut r).unwrap().unwrap(), m); }
        prop_assert!(read_frame(&mut r).unwrap().is_none());
    }

    #[test]
    fn decoder_is_independent_of_the_cutting(
        msgs in proptest::collection::vec(common::message(), 1..5),
        cuts in proptest::collection::vec(1usize..64, 1..40),
    ) {
        let mut wire = Vec::new();
        for m in &msgs { wire.extend(encode_frame(m).unwrap()); }
        let mut d = FrameDecoder::new();
        let mut got = Vec::new();
        let (mut at, mut i) = (0, 0);
        while at < wire.len() {
            let n = cuts[i % cuts.len()].min(wire.len() - at);
            d.push(&wire[at..at + n]);
            at += n; i += 1;
            while let Some(m) = d.next_message().unwrap() { got.push(m); }
        }
        prop_assert_eq!(got, msgs);
        prop_assert_eq!(d.pending(), 0);
    }

    #[test]
    fn any_bytes_are_a_message_or_an_error(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = decode_message(&bytes);
        let mut d = FrameDecoder::new();
        d.push(&bytes);
        while let Ok(Some(_)) = d.next_message() {}
    }

    #[test]
    fn a_cut_frame_is_incomplete_never_a_message(msg in common::message(), cut in 0usize..1000) {
        let wire = encode_frame(&msg).unwrap();
        let cut = cut % wire.len();
        let mut d = FrameDecoder::new();
        d.push(&wire[..cut]);
        prop_assert_eq!(d.next_message().unwrap(), None);
        let mut r = &wire[..cut];
        match read_frame(&mut r) {
            Ok(None) => prop_assert_eq!(cut, 0),
            Err(Error::Truncated) => {}
            other => prop_assert!(false, "{:?}", other),
        }
    }

    #[test]
    fn same_major_negotiates_the_lower_minor(major in any::<u16>(), a in any::<u16>(), b in any::<u16>(), other in any::<u16>()) {
        let (x, y) = (Version { major, minor: a }, Version { major, minor: b });
        let v = x.negotiate(y).unwrap();
        prop_assert_eq!(v, y.negotiate(x).unwrap());
        prop_assert_eq!(v, Version { major, minor: a.min(b) });
        if other != major {
            let far = Version { major: other, minor: b };
            prop_assert!(x.negotiate(far).is_err());
        }
    }
}

#[test]
fn a_welcome_of_a_player_that_says_no_library_version_reads_as_none_and_says_nothing_when_written() {
    let old = br#"{"type":"welcome","protocol":[1,0],"build":"0.2.0","player_run":7}"#;
    let Message::Welcome { library, .. } = decode_message(old).unwrap() else { panic!("not a welcome") };
    assert_eq!(library, None);
    let none = Message::Welcome { protocol: CURRENT, build: "x".into(), player_run: 1, library: None };
    assert!(!String::from_utf8(encode_message(&none).unwrap()).unwrap().contains("library"), "an unsaid version is not written");
    let said = Message::Welcome { protocol: CURRENT, build: "x".into(), player_run: 1, library: Some(72) };
    assert_eq!(decode_message(&encode_message(&said).unwrap()).unwrap(), said);
}

#[test]
fn found_goes_over_the_wire_and_a_tag_of_a_newer_player_is_unknown() {
    let cmd = Cmd::Found { act: "play".into(), rows: vec![FoundCard { source: "p".into(), id: "i".into(), title: "t".into(), ..Default::default() }] };
    let json = serde_json::to_string(&cmd).unwrap();
    assert_eq!(serde_json::from_str::<Cmd>(&json).unwrap(), cmd);
    // Fields a newer window adds are ignored; a command of a newer minor is Unknown.
    let newer = r#"{"cmd":"found","act":"play","rows":[{"source":"p","id":"i","title":"t","more":1}]}"#;
    assert!(matches!(serde_json::from_str::<Cmd>(newer), Ok(Cmd::Found { .. })));
    assert_eq!(serde_json::from_str::<Cmd>(r#"{"cmd":"found_later_thing"}"#).unwrap(), Cmd::Unknown);
}

#[test]
fn server_and_rating_commands_round_trip_and_redact_secret_debug() {
    let cmds = [
        Cmd::SyncServer { id: 3 },
        Cmd::SetServerEnabled { id: 3, on: false },
        Cmd::RemoveServer { id: 3 },
        Cmd::Rate { kind: "track".into(), id: 9, stars: 4 },
        Cmd::SetFavorite { kind: "track".into(), key: "9".into(), on: true },
        Cmd::AddToPlaylist { playlist: 4, tracks: vec![10, 11] },
        Cmd::DeletePlaylist { playlist: 4 },
        Cmd::SimilarArtists { artist: "First Band".into() },
        Cmd::ServerSetup { action: ServerSetupCmd::SignIn { user: "alice".into(), secret: SecretText::new("hunter2"), as_key: false } },
        Cmd::ServerSetup { action: ServerSetupCmd::SendPassword { user: "alice".into(), secret: SecretText::new("hunter2"), only_here: true } },
    ];
    for cmd in cmds {
        let msg = Message::Command { req: 1, cmd };
        let bytes = encode_message(&msg).unwrap();
        assert_eq!(decode_message(&bytes).unwrap(), msg);
        assert!(!format!("{msg:?}").contains("hunter2"), "secret must not appear in Debug");
    }
    let state_msg = Message::Change {
        seq: 1,
        change: Change::Servers { servers: vec![ServerState { id: 2, syncing: true, reachable: true, state: "Syncing 1".into() }] },
    };
    let bytes = encode_message(&state_msg).unwrap();
    assert_eq!(decode_message(&bytes).unwrap(), state_msg);
}
