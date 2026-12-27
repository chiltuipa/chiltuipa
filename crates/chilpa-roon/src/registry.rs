//! Registration, pairing and reconnecting as one state machine with no I/O.
//!
//! The caller owns the socket and the clock. It feeds [`Event`]s with the current time in
//! milliseconds and carries out the [`Action`]s returned. Nothing here sleeps, so every path,
//! including the timeouts and the back-off, is a plain function call in a test.
//!
//! The pairing token is data the caller stores (`Action::SaveToken`) and hands back at the next
//! start; this crate writes no file. A [`Token`] never shows itself in `Debug`.
use crate::message::{encode, parse, Body, Message, Verb};
use serde_json::{json, Value};

pub const REGISTRY: &str = "com.roonlabs.registry:1";
pub const PING: &str = "com.roonlabs.ping:1";

/// Who the extension says it is. The core shows `display_name` in Settings, Extensions, where the
/// owner allows it once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub extension_id: String, pub display_name: String, pub display_version: String,
    pub publisher: String, pub email: String,
    pub required: Vec<String>, pub optional: Vec<String>, pub provided: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);
impl Token {
    /// A token as the core wrote it: printable ASCII, 1 to 256 characters.
    pub fn new(s: &str) -> Option<Self> { (!s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic())).then(|| Self(s.into())) }
    pub fn expose(&self) -> &str { &self.0 }
}
impl std::fmt::Debug for Token { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Token(..)") } }

/// What the core said about itself. Text is cleaned: controls dropped, 128 characters at most.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Core { pub id: String, pub name: String, pub version: String, pub http_port: Option<u16> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub connect_ms: u64, pub handshake_ms: u64,
    /// The owner may take time to allow the extension in Roon.
    pub approval_ms: u64,
    pub backoff_base_ms: u64, pub backoff_cap_ms: u64,
}
impl Default for Timing {
    fn default() -> Self { Self { connect_ms: 10_000, handshake_ms: 10_000, approval_ms: 300_000, backoff_base_ms: 1_000, backoff_cap_ms: 60_000 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Idle, Connecting, AwaitInfo, AwaitRegistered, Registered, Backoff }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason { Closed, Timeout, Protocol, Refused, Stopped }

pub enum Event<'a> { Start, Stop, Opened, Closed, Frame(&'a [u8]), Tick }

#[derive(Debug, PartialEq)]
pub enum Action {
    /// Open the WebSocket to the core.
    Open,
    Send(Vec<u8>),
    Close,
    /// Keep this for the next start.
    SaveToken(Token),
    Registered(Core),
    Lost(Reason),
    /// A message for a service layer above this one (transport, browse).
    Deliver(Message),
}

pub struct Session {
    id: Identity, token: Option<Token>, timing: Timing, state: State, next: u64, pending: Option<u64>,
    deadline: Option<u64>, failures: u32, rng: u64,
}

fn clean(s: &str) -> String { crate::text::display_text(s).chars().take(128).collect() }

impl Session {
    /// `seed` feeds the jitter of the back-off; any value but 0 will do.
    pub fn new(id: Identity, token: Option<Token>, timing: Timing, seed: u64) -> Self {
        let mut id = id;
        if !id.provided.iter().any(|s| s == PING) { id.provided.push(PING.into()); }
        Self { id, token, timing, state: State::Idle, next: 0, pending: None, deadline: None, failures: 0, rng: seed | 1 }
    }
    pub fn state(&self) -> State { self.state }
    /// When the caller should call with `Event::Tick`, if at all.
    pub fn deadline(&self) -> Option<u64> { self.deadline }

    pub fn step(&mut self, ev: Event<'_>, now: u64) -> Vec<Action> {
        let mut out = Vec::new();
        match ev {
            Event::Start => if self.state == State::Idle { self.connect(now, &mut out) },
            Event::Stop => {
                if !matches!(self.state, State::Idle | State::Backoff) { out.push(Action::Close); out.push(Action::Lost(Reason::Stopped)); }
                self.state = State::Idle; self.deadline = None; self.pending = None; self.failures = 0;
            }
            Event::Opened => if self.state == State::Connecting { self.ask(now, "info", Body::None, State::AwaitInfo, self.timing.handshake_ms, &mut out) },
            Event::Closed => if !matches!(self.state, State::Idle | State::Backoff) { self.fail(Reason::Closed, now, false, &mut out) },
            Event::Tick => if self.deadline.is_some_and(|d| now >= d) {
                if self.state == State::Backoff { self.connect(now, &mut out) } else { self.fail(Reason::Timeout, now, true, &mut out) }
            },
            Event::Frame(bytes) => if !matches!(self.state, State::Idle | State::Backoff | State::Connecting) { self.frame(bytes, now, &mut out) },
        }
        out
    }

    fn connect(&mut self, now: u64, out: &mut Vec<Action>) {
        self.state = State::Connecting; self.deadline = Some(now.saturating_add(self.timing.connect_ms)); self.pending = None; self.next = 0;
        out.push(Action::Open);
    }

    fn ask(&mut self, now: u64, method: &str, body: Body, to: State, wait: u64, out: &mut Vec<Action>) {
        let id = self.next; self.next += 1;
        match encode(&Message::request(REGISTRY, method, id, body)) {
            Ok(f) => { out.push(Action::Send(f)); self.pending = Some(id); self.state = to; self.deadline = Some(now.saturating_add(wait)); }
            Err(_) => self.fail(Reason::Protocol, now, true, out),
        }
    }

    fn fail(&mut self, why: Reason, now: u64, close: bool, out: &mut Vec<Action>) {
        if close { out.push(Action::Close); }
        out.push(Action::Lost(why));
        self.rng ^= self.rng << 13; self.rng ^= self.rng >> 7; self.rng ^= self.rng << 17;
        let t = self.timing;
        let exp = t.backoff_base_ms.saturating_mul(1u64 << self.failures.min(20)).min(t.backoff_cap_ms);
        let wait = exp + self.rng % (exp / 4 + 1);
        self.failures = self.failures.saturating_add(1);
        self.state = State::Backoff; self.pending = None; self.deadline = Some(now.saturating_add(wait));
    }

    fn frame(&mut self, bytes: &[u8], now: u64, out: &mut Vec<Action>) {
        let Ok(m) = parse(bytes) else { return self.fail(Reason::Protocol, now, true, out) };
        // Requests from the core: ping is answered here, the rest goes up once registered.
        if m.verb == Verb::Request {
            if self.state != State::Registered { return self.fail(Reason::Protocol, now, true, out); }
            if m.service.as_deref() == Some(PING) {
                if let Ok(f) = encode(&Message::response(Verb::Complete, "Success", m.request_id, Body::None)) { out.push(Action::Send(f)); }
            } else { out.push(Action::Deliver(m)); }
            return;
        }
        if self.state == State::Registered { out.push(Action::Deliver(m)); return; }
        if Some(m.request_id) != self.pending { return self.fail(Reason::Protocol, now, true, out); }
        if m.verb == Verb::Continue { return; }
        let obj = match &m.body { Body::Json(Value::Object(o)) => Some(o), _ => None };
        let text = |k: &str| obj.and_then(|o| o.get(k)).and_then(Value::as_str).map(clean);
        match self.state {
            State::AwaitInfo if m.name == "Success" && text("core_id").is_some_and(|s| !s.is_empty()) => {
                let mut body = json!({
                    "extension_id": self.id.extension_id, "display_name": self.id.display_name, "display_version": self.id.display_version,
                    "publisher": self.id.publisher, "email": self.id.email,
                    "required_services": self.id.required, "optional_services": self.id.optional, "provided_services": self.id.provided,
                });
                if let Some(t) = &self.token { body["token"] = json!(t.expose()); }
                self.ask(now, "register", Body::Json(body), State::AwaitRegistered, self.timing.approval_ms, out);
            }
            State::AwaitRegistered if m.name == "Registered" && text("core_id").is_some_and(|s| !s.is_empty()) => {
                if let Some(t) = text("token").and_then(|t| Token::new(&t)) {
                    if self.token.as_ref() != Some(&t) { out.push(Action::SaveToken(t.clone())); }
                    self.token = Some(t);
                }
                let port = obj.and_then(|o| o.get("http_port")).and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok());
                out.push(Action::Registered(Core { id: text("core_id").unwrap_or_default(), name: text("display_name").unwrap_or_default(), version: text("display_version").unwrap_or_default(), http_port: port }));
                self.state = State::Registered; self.pending = None; self.deadline = None; self.failures = 0;
            }
            State::AwaitRegistered => self.fail(Reason::Refused, now, true, out),
            _ => self.fail(Reason::Protocol, now, true, out),
        }
    }
}
