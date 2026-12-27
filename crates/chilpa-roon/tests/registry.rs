//! The registration machine against a scripted core, in memory: the core is a function from the
//! frames the machine sent to the frames it answers with. No socket, no clock.
use chilpa_roon::registry::*;
use chilpa_roon::{encode, parse, Body, Message, Verb};
use serde_json::json;

fn id() -> Identity {
    Identity { extension_id: "org.example.chiltuipa".into(), display_name: "Chiltuipa".into(), display_version: "0.1".into(), publisher: "x".into(), email: "x@example.org".into(), required: vec!["com.roonlabs.transport:2".into()], optional: vec![], provided: vec![] }
}
fn reply(verb: Verb, name: &str, rid: u64, body: serde_json::Value) -> Vec<u8> { encode(&Message::response(verb, name, rid, Body::Json(body))).unwrap() }
fn sent(a: &[Action]) -> Vec<Message> { a.iter().filter_map(|x| if let Action::Send(f) = x { Some(parse(f).unwrap()) } else { None }).collect() }

fn to_registered(s: &mut Session, token: &str) -> Vec<Action> {
    assert_eq!(s.step(Event::Start, 0), vec![Action::Open]);
    let a = s.step(Event::Opened, 1);
    assert_eq!(sent(&a)[0].name, "info");
    let a = s.step(Event::Frame(&reply(Verb::Complete, "Success", 0, json!({"core_id": "c1", "display_name": "Core"}))), 2);
    let m = &sent(&a)[0];
    assert_eq!((m.service.as_deref(), m.name.as_str(), m.request_id), (Some(REGISTRY), "register", 1));
    s.step(Event::Frame(&reply(Verb::Complete, "Registered", 1, json!({"core_id": "c1", "display_name": "Co\u{1b}[2Jre", "display_version": "2.0", "token": token, "http_port": 9330}))), 3)
}

#[test]
fn first_pairing_saves_a_token_and_cleans_names() {
    let mut s = Session::new(id(), None, Timing::default(), 7);
    let a = to_registered(&mut s, "tok-1");
    assert_eq!(s.state(), State::Registered);
    assert!(a.contains(&Action::SaveToken(Token::new("tok-1").unwrap())));
    let core = a.iter().find_map(|x| if let Action::Registered(c) = x { Some(c.clone()) } else { None }).unwrap();
    assert_eq!((core.name.as_str(), core.http_port), ("Core", Some(9330)));
}

#[test]
fn register_body_carries_the_stored_token_and_ping_is_provided() {
    let mut s = Session::new(id(), Token::new("old"), Timing::default(), 7);
    s.step(Event::Start, 0); s.step(Event::Opened, 0);
    let a = s.step(Event::Frame(&reply(Verb::Complete, "Success", 0, json!({"core_id": "c1"}))), 0);
    let Body::Json(b) = &sent(&a)[0].body else { panic!() };
    assert_eq!(b["token"], "old");
    assert!(b["provided_services"].as_array().unwrap().iter().any(|v| v == PING));
    // The same token coming back is not saved again.
    let a = s.step(Event::Frame(&reply(Verb::Complete, "Registered", 1, json!({"core_id": "c1", "token": "old"}))), 0);
    assert!(!a.iter().any(|x| matches!(x, Action::SaveToken(_))));
}

#[test]
fn ping_is_answered_and_other_requests_go_up() {
    let mut s = Session::new(id(), None, Timing::default(), 7);
    to_registered(&mut s, "t");
    let ping = encode(&Message::request(PING, "ping", 41, Body::None)).unwrap();
    let r = sent(&s.step(Event::Frame(&ping), 4));
    assert_eq!((r[0].verb, r[0].name.as_str(), r[0].request_id), (Verb::Complete, "Success", 41));
    let other = encode(&Message::request("com.roonlabs.pairing:1", "get_pairing", 5, Body::None)).unwrap();
    assert!(matches!(&s.step(Event::Frame(&other), 5)[..], [Action::Deliver(m)] if m.request_id == 5));
}

#[test]
fn waiting_for_the_owner_to_allow_then_timeout_backs_off() {
    let t = Timing::default();
    let mut s = Session::new(id(), None, t, 7);
    s.step(Event::Start, 0); s.step(Event::Opened, 0);
    s.step(Event::Frame(&reply(Verb::Complete, "Success", 0, json!({"core_id": "c1"}))), 0);
    // A CONTINUE keeps waiting; the deadline is the approval time.
    assert!(s.step(Event::Frame(&reply(Verb::Continue, "Waiting", 1, json!({}))), 10).is_empty());
    assert_eq!(s.deadline(), Some(t.approval_ms));
    assert!(s.step(Event::Tick, t.approval_ms - 1).is_empty());
    let a = s.step(Event::Tick, t.approval_ms);
    assert_eq!(a[..2], [Action::Close, Action::Lost(Reason::Timeout)]);
    assert_eq!(s.state(), State::Backoff);
    let d = s.deadline().unwrap() - t.approval_ms;
    assert!((1000..=1250).contains(&d), "{d}");
    assert_eq!(s.step(Event::Tick, s.deadline().unwrap()), vec![Action::Open]);
}

#[test]
fn backoff_grows_to_a_cap_and_resets_after_a_registration() {
    let t = Timing::default();
    let mut s = Session::new(id(), None, t, 99);
    let mut last = 0;
    for _ in 0..12 {
        s.step(Event::Start, 0); // ignored unless idle
        if s.state() == State::Idle { s.step(Event::Start, 0); }
        s.step(Event::Closed, 0);
        last = s.deadline().unwrap();
        assert!(last <= t.backoff_cap_ms + t.backoff_cap_ms / 4);
        s.step(Event::Tick, last);
    }
    assert!(last >= t.backoff_cap_ms, "{last}");
    // Reconnect and register: the next failure is short again.
    s.step(Event::Opened, 0);
    s.step(Event::Frame(&reply(Verb::Complete, "Success", 0, json!({"core_id": "c"}))), 0);
    s.step(Event::Frame(&reply(Verb::Complete, "Registered", 1, json!({"core_id": "c"}))), 0);
    s.step(Event::Closed, 0);
    assert!(s.deadline().unwrap() <= 1250);
}

#[test]
fn every_wrong_frame_ends_the_session_without_panic() {
    let bad: Vec<Vec<u8>> = vec![
        b"garbage".to_vec(),
        reply(Verb::Complete, "Success", 9, json!({"core_id": "c"})),          // wrong request number
        reply(Verb::Complete, "Success", 0, json!({"core_id": ""})),           // no core id
        reply(Verb::Complete, "Success", 0, json!([1, 2])),                    // not an object
        reply(Verb::Complete, "Success", 0, json!({"core_id": 5})),
        reply(Verb::Complete, "Registered", 0, json!({"core_id": "c"})),       // wrong step
        encode(&Message::request(PING, "ping", 0, Body::None)).unwrap(),       // request before registered
    ];
    for f in bad {
        let mut s = Session::new(id(), None, Timing::default(), 1);
        s.step(Event::Start, 0); s.step(Event::Opened, 0);
        let a = s.step(Event::Frame(&f), 0);
        assert!(a.contains(&Action::Lost(Reason::Protocol)), "{f:?}");
        assert_eq!(s.state(), State::Backoff);
    }
    // The core refuses at the last step.
    let mut s = Session::new(id(), None, Timing::default(), 1);
    s.step(Event::Start, 0); s.step(Event::Opened, 0);
    s.step(Event::Frame(&reply(Verb::Complete, "Success", 0, json!({"core_id": "c"}))), 0);
    assert!(s.step(Event::Frame(&reply(Verb::Complete, "InvalidToken", 1, json!({}))), 0).contains(&Action::Lost(Reason::Refused)));
}

#[test]
fn hostile_token_is_not_kept_and_events_in_any_state_are_safe() {
    let mut s = Session::new(id(), None, Timing::default(), 1);
    let a = to_registered(&mut s, "bad token\u{1b}");
    assert!(!a.iter().any(|x| matches!(x, Action::SaveToken(_))));
    assert!(Token::new(&"x".repeat(257)).is_none() && Token::new("").is_none());
    assert_eq!(format!("{:?}", Token::new("SECRET").unwrap()), "Token(..)");
    // Random events from any state never panic and never leave the machine without a way forward.
    let mut x = 12345u64;
    let mut s = Session::new(id(), None, Timing::default(), 3);
    let (mut now, frames) = (0u64, [reply(Verb::Complete, "Success", 0, json!({"core_id": "c"})), reply(Verb::Complete, "Registered", 1, json!({"core_id": "c"})), b"x".to_vec()]);
    for _ in 0..20000 {
        x ^= x << 13; x ^= x >> 7; x ^= x << 17; now += x % 5000;
        let ev = match x % 7 { 0 => Event::Start, 1 => Event::Stop, 2 => Event::Opened, 3 => Event::Closed, 4 => Event::Tick, _ => Event::Frame(&frames[(x >> 8) as usize % 3]) };
        let _ = s.step(ev, now);
        if matches!(s.state(), State::Connecting | State::AwaitInfo | State::AwaitRegistered | State::Backoff) { assert!(s.deadline().is_some()); }
    }
}
