//! The page about a track and its album: Chilpa's two answers (the track's and the record's) and
//! what the transport says of the signal path, as rows `(key, text)` for a sheet.
//!
//! Why: the answers are JSON from the facade, filled in on a background thread, so this crate only
//! reads them; it never fetches, never touches the terminal and never trusts their shape. A
//! missing or odd part is left out. Text is wrapped here and cut by the caller (`ui::fit`), since
//! only the caller knows the controls and the width of the screen.
//!
//! Invariants: a heading row has an empty key and no `:` and no double space in its text (the
//! sheet draws those bold); every other row has a key that is not empty.

use serde_json::Value;

/// A row of the page: `(key, text)`.
pub type Row = (String, String);

/// What the transport says of the track that plays; empty for a track that does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub source: String,
    pub output: String,
    pub status: String,
    pub summary: String,
    pub processing: String,
}

/// An answer that is not JSON of the expected kind.
#[derive(Debug, PartialEq)]
pub enum Error {
    NotAnObject,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotAnObject => f.write_str(&chilpa_i18n::t(
                "The answer about the track could not be read",
            )),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// One answer of the facade, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub facts: Vec<Row>,
    pub quality: Vec<Row>,
    pub credits: Vec<Row>,
    pub origin: String,
    pub link: String,
    pub description: String,
    pub file: Option<Row>,
    pub loading: bool,
    pub failed: bool,
}

/// The longest description kept, in bytes, and the most lines of it shown. A server's text is not
/// ours to hold whole.
const MAX_BYTES: usize = 64 * 1024;
const MAX_LINES: usize = 200;

/// `said` cut to `MAX_BYTES` at a character boundary.
fn capped(said: &str) -> String {
    let mut end = said.len().min(MAX_BYTES);
    while !said.is_char_boundary(end) {
        end -= 1;
    }
    said[..end].to_string()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

fn pairs(v: &Value) -> Vec<Row> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|f| (text(&f["label"]), text(&f["value"])))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

fn roles(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Array(a) => a
            .iter()
            .map(|r| {
                if r.is_string() {
                    text(r)
                } else {
                    text(&r["name"])
                }
            })
            .filter(|r| !r.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

/// Reads an answer of `now_track_about`, `track_about` or `album_about`. An empty answer (`{}`,
/// nothing chosen) is an empty part.
pub fn parse(answer: &str) -> Result<Part> {
    let v: Value = serde_json::from_str(answer).map_err(|_| Error::NotAnObject)?;
    if !v.is_object() {
        return Err(Error::NotAnObject);
    }
    let credits = v["credits"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| (text(&c["name"]), roles(&c["roles"])))
        .filter(|(n, _)| !n.is_empty())
        .collect();
    let file = v["file"]
        .as_object()
        .map(|_| {
            let note = text(&v["file"]["note"]);
            let value = text(&v["file"]["value"]);
            (
                text(&v["file"]["title"]),
                if note.is_empty() {
                    value
                } else {
                    format!("{note}: {value}")
                },
            )
        })
        .filter(|(k, v)| !k.is_empty() && !v.is_empty());
    Ok(Part {
        title: text(&v["heading"]["title"]),
        artist: text(&v["heading"]["artist"]),
        album: text(&v["heading"]["album"]),
        facts: pairs(&v["facts"]),
        quality: pairs(&v["technical"]),
        credits,
        origin: text(&v["origin"]),
        link: text(&v["link"]),
        description: capped(&text(&v["description"])),
        file,
        loading: v["loading"] == true,
        failed: v["failed"] == true,
    })
}

/// `text` cut into lines of at most `width` columns at spaces; a word longer than a line stays whole
/// (the caller cuts it). Columns are counted as characters, which is exact for the scripts that
/// use spaces and generous for the rest.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let (used, add) = (line.chars().count(), word.chars().count());
            if !line.is_empty() && used + 1 + add > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

fn heading(rows: &mut Vec<Row>, what: String) {
    rows.push((String::new(), what));
}

fn section(rows: &mut Vec<Row>, what: String, body: Vec<Row>) {
    if !body.is_empty() {
        heading(rows, what);
        rows.extend(body);
    }
}

/// The rows of the page: the track, its album, the signal path. A long text is one row a line of
/// the text, with the key " " (a continuation); `wrap_rows` cuts them for a width, once.
pub fn rows(track: &Part, album: &Part, path: &Path) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut about: Vec<Row> = Vec::new();
    let said_album = if album.album.is_empty() {
        &track.album
    } else {
        &album.album
    };
    for (what, said) in [
        (chilpa_i18n::t("Title"), &track.title),
        (chilpa_i18n::t("Artist"), &track.artist),
        (chilpa_i18n::t("Album"), said_album),
    ] {
        if !said.is_empty() {
            about.push((what, said.clone()));
        }
    }
    about.extend(track.facts.iter().cloned());
    about.extend(track.file.iter().cloned());
    section(&mut rows, chilpa_i18n::t("Track"), about);
    section(&mut rows, chilpa_i18n::t("Credits"), track.credits.clone());
    section(&mut rows, chilpa_i18n::t("Quality"), track.quality.clone());
    let mut sig = Vec::new();
    for (what, said) in [
        (chilpa_i18n::t("Source"), &path.source),
        (chilpa_i18n::t("Output"), &path.output),
        (chilpa_i18n::t("Verdict"), &path.status),
        (chilpa_i18n::t("Summary"), &path.summary),
        (chilpa_i18n::t("Processing"), &path.processing),
    ] {
        if !said.is_empty() {
            sig.push((what, said.clone()));
        }
    }
    section(&mut rows, chilpa_i18n::t("Signal path"), sig);
    let mut record = album.facts.clone();
    record.extend(album.quality.iter().cloned());
    section(&mut rows, chilpa_i18n::t("Album"), record);
    section(
        &mut rows,
        chilpa_i18n::t("Album credits"),
        album.credits.clone(),
    );
    if !album.description.is_empty() {
        heading(&mut rows, chilpa_i18n::t("About the album"));
        rows.extend(
            album
                .description
                .lines()
                .take(MAX_LINES)
                .map(|l| (" ".to_string(), l.to_string())),
        );
    }
    let mut origin: Vec<Row> = Vec::new();
    for part in [track, album] {
        if !part.origin.is_empty() && !origin.iter().any(|(_, o)| *o == part.origin) {
            origin.push((chilpa_i18n::t("Source of the text"), part.origin.clone()));
        }
        if !part.link.is_empty() {
            origin.push((chilpa_i18n::t("Link"), part.link.clone()));
        }
    }
    section(&mut rows, chilpa_i18n::t("Where it comes from"), origin);
    if track.loading || album.loading {
        rows.push((
            " ".into(),
            chilpa_i18n::t("Fetching more about it from the internet…"),
        ));
    } else if track.failed || album.failed {
        rows.push((
            " ".into(),
            chilpa_i18n::t("More about it could not be fetched; this is what is on disk"),
        ));
    }
    if rows.is_empty() {
        rows.push((" ".into(), chilpa_i18n::t("Nothing is known about it")));
    }
    rows
}

/// The continuation rows (key " ") cut to `width` columns at spaces, once; the others as they are.
pub fn wrap_rows(rows: &[Row], width: usize) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len());
    for (key, said) in rows {
        if key == " " {
            let lines = wrap(said, width);
            if lines.is_empty() {
                out.push((key.clone(), String::new()));
            }
            out.extend(lines.into_iter().map(|l| (key.clone(), l)));
        } else {
            out.push((key.clone(), said.clone()));
        }
    }
    out
}

#[cfg(test)]
mod tests;
