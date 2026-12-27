//! MOO, the framing Roon extensions speak over a WebSocket, one message per binary frame:
//!
//! ```text
//! MOO/1 REQUEST com.roonlabs.registry:1/info\n
//! Request-Id: 0\n
//! Content-Length: 17\n
//! Content-Type: application/json\n
//! \n
//! {"subscription_key":0}
//! ```
//!
//! A request names `service/method`; a response (`CONTINUE` while more follows, `COMPLETE` as
//! the last) names a status word such as `Success`, and carries the `Request-Id` of the request.
//! Reading is stricter than Roon's own reference reader on purpose: lengths must match, names
//! are printable ASCII, every count and size is bounded, and a frame that does not fit is an
//! error and never a guess.
use crate::{Error, Result};
use serde_json::Value;

/// Bounds on what is read. The defaults suit a Roon core; a caller may lower them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits { pub frame: usize, pub json: usize, pub headers: usize, pub line: usize, pub depth: usize }
impl Default for Limits {
    fn default() -> Self { Self { frame: 16 << 20, json: 4 << 20, headers: 32, line: 1024, depth: 64 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb { Request, Continue, Complete }
impl Verb {
    fn word(self) -> &'static str { match self { Self::Request => "REQUEST", Self::Continue => "CONTINUE", Self::Complete => "COMPLETE" } }
}

#[derive(Clone, PartialEq)]
pub enum Body { None, Json(Value), Bytes { content_type: String, data: Vec<u8> } }

/// One message. `service` is set for a request only. Headers other than `Request-Id`,
/// `Content-Length` and `Content-Type` are kept in order.
#[derive(Clone, PartialEq)]
pub struct Message {
    pub verb: Verb,
    pub service: Option<String>,
    pub name: String,
    pub request_id: u64,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

/// A body can hold a pairing token, so a debug print shows its size and never its content.
impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Body::None => f.write_str("none"),
            Body::Json(Value::Object(o)) => write!(f, "json object, {} keys", o.len()),
            Body::Json(Value::Array(a)) => write!(f, "json array, {} items", a.len()),
            Body::Json(_) => f.write_str("json value"),
            Body::Bytes { data, .. } => write!(f, "bytes, {}", data.len()),
        }
    }
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let body = format!("{:?}", self.body);
        write!(f, "Message {{ {:?} {}{}{} #{}, {} headers, body: {} }}", self.verb, self.service.as_deref().unwrap_or(""),
            if self.service.is_some() { "/" } else { "" }, self.name, self.request_id, self.headers.len(), body)
    }
}

impl Message {
    pub fn request(service: &str, method: &str, request_id: u64, body: Body) -> Self {
        Self { verb: Verb::Request, service: Some(service.into()), name: method.into(), request_id, headers: Vec::new(), body }
    }
    pub fn response(verb: Verb, status: &str, request_id: u64, body: Body) -> Self {
        Self { verb, service: None, name: status.into(), request_id, headers: Vec::new(), body }
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// A word that is safe to print and to put in a first line: printable ASCII, no spaces.
fn is_word(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_graphic())
}
/// A header value: text with no control characters but the tab.
fn is_value(s: &str) -> bool { s.chars().all(|c| (!c.is_control() || c == '\t') && !crate::text::is_format(c)) }
fn is_json(content_type: &str) -> bool {
    content_type.split(';').next().is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

pub fn parse(frame: &[u8]) -> Result<Message> { parse_with(frame, &Limits::default()) }

pub fn parse_with(frame: &[u8], limits: &Limits) -> Result<Message> {
    if frame.is_empty() { return Err(Error::Empty); }
    if frame.len() > limits.frame { return Err(Error::TooLarge); }
    // The headers end at the first blank line; the body is the rest, exactly.
    let end = frame.windows(2).position(|w| w == b"\n\n").ok_or(Error::Unterminated)?;
    let head = std::str::from_utf8(&frame[..end]).map_err(|_| Error::NotUtf8)?;
    let rest = &frame[end + 2..];
    let mut lines = head.split('\n');
    let first = lines.next().ok_or(Error::FirstLine)?;
    if first.len() > limits.line { return Err(Error::TooLarge); }
    let mut parts = first.splitn(3, ' ');
    if parts.next() != Some("MOO/1") { return Err(Error::FirstLine); }
    let verb = match parts.next() {
        Some("REQUEST") => Verb::Request, Some("CONTINUE") => Verb::Continue, Some("COMPLETE") => Verb::Complete, _ => return Err(Error::Verb),
    };
    let target = parts.next().ok_or(Error::FirstLine)?;
    let (service, name) = if verb == Verb::Request {
        let (s, n) = target.split_once('/').ok_or(Error::Name)?;
        if !is_word(s, 256) || !is_word(n, 256) { return Err(Error::Name); }
        (Some(s.to_string()), n.to_string())
    } else {
        if !is_word(target, 256) { return Err(Error::Name); }
        (None, target.to_string())
    };
    let (mut id, mut length, mut ctype, mut headers) = (None, None, None::<String>, Vec::new());
    for (n, line) in lines.enumerate() {
        if n >= limits.headers { return Err(Error::TooManyHeaders); }
        if line.len() > limits.line { return Err(Error::TooLarge); }
        let (k, v) = line.split_once(':').ok_or(Error::Header)?;
        let v = v.trim_start_matches(' ');
        if !is_word(k, 128) || !is_value(v) { return Err(Error::Header); }
        let dup = |taken: bool| if taken { Err(Error::DuplicateHeader) } else { Ok(()) };
        match k {
            "Request-Id" => { dup(id.is_some())?; id = Some(digits(v).ok_or(Error::RequestId)?); }
            "Content-Length" => { dup(length.is_some())?; length = Some(digits(v).ok_or(Error::ContentLength)?); }
            "Content-Type" => { dup(ctype.is_some())?; ctype = Some(v.to_string()); }
            _ => { dup(headers.iter().any(|(h, _): &(String, String)| h == k))?; headers.push((k.to_string(), v.to_string())); }
        }
    }
    let request_id = id.ok_or(Error::RequestId)?;
    let body = match length {
        None => {
            if ctype.is_some() { return Err(Error::ContentType); }
            if !rest.is_empty() { return Err(Error::BodyLength); }
            Body::None
        }
        Some(n) => {
            if n != rest.len() as u64 { return Err(Error::BodyLength); }
            if n == 0 { Body::None } else {
                let ct = ctype.ok_or(Error::ContentType)?;
                if is_json(&ct) { if rest.len() > limits.json { return Err(Error::TooLarge); } Body::Json(serde_json::from_slice(rest).map_err(|_| Error::Json)?) }
                else { Body::Bytes { content_type: ct, data: rest.to_vec() } }
            }
        }
    };
    Ok(Message { verb, service, name, request_id, headers, body })
}

/// Whether a value nests deeper than `max`, without going deeper than that itself.
fn deeper(v: &Value, max: usize) -> bool {
    match v {
        Value::Array(a) => max == 0 || a.iter().any(|x| deeper(x, max - 1)),
        Value::Object(o) => max == 0 || o.values().any(|x| deeper(x, max - 1)),
        _ => false,
    }
}

fn digits(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 19 || !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
    s.parse().ok()
}

/// Writes a message as one frame. A message that [`parse`] would refuse is refused here too,
/// so a bug in a caller cannot put a malformed frame on the wire.
pub fn encode(m: &Message) -> Result<Vec<u8>> { encode_with(m, &Limits::default()) }

pub fn encode_with(m: &Message, limits: &Limits) -> Result<Vec<u8>> {
    let target = match (&m.service, m.verb) {
        (Some(s), Verb::Request) => format!("{s}/{}", m.name),
        (None, Verb::Request) => return Err(Error::Name),
        (Some(_), _) => return Err(Error::Name),
        (None, _) => m.name.clone(),
    };
    let (ctype, data): (Option<String>, Vec<u8>) = match &m.body {
        Body::None => (None, Vec::new()),
        Body::Json(v) if deeper(v, limits.depth) => return Err(Error::Json),
        Body::Json(v) => (Some("application/json".into()), serde_json::to_vec(v).map_err(|_| Error::Json)?),
        // A binary body is non-empty and not typed as JSON: read back, either would be another body.
        Body::Bytes { data, .. } if data.is_empty() => return Err(Error::BodyLength),
        Body::Bytes { content_type, .. } if is_json(content_type) => return Err(Error::ContentType),
        Body::Bytes { content_type, data } => (Some(content_type.clone()), data.clone()),
    };
    let mut out = format!("MOO/1 {} {target}\nRequest-Id: {}\n", m.verb.word(), m.request_id);
    for (k, v) in &m.headers {
        if matches!(k.as_str(), "Request-Id" | "Content-Length" | "Content-Type") { return Err(Error::DuplicateHeader); }
        out.push_str(&format!("{k}: {v}\n"));
    }
    if let Some(ct) = &ctype {
        if !is_value(ct) || ct.is_empty() { return Err(Error::ContentType); }
        out.push_str(&format!("Content-Length: {}\nContent-Type: {ct}\n", data.len()));
    }
    out.push('\n');
    let mut frame = out.into_bytes();
    frame.extend_from_slice(&data);
    let back = parse_with(&frame, limits)?;
    // What is written must be what is read back, body and type included.
    if back.verb != m.verb || back.service != m.service || back.name != m.name || back.request_id != m.request_id
        || back.headers != m.headers { return Err(Error::Header); }
    if back.body != m.body { return Err(Error::ContentType); }
    Ok(frame)
}
