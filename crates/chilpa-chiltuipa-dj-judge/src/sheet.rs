//! Where to look, from a mix sheet.
//!
//! Only places are read. What the sheet says about gains, speeds, the bass and its own reasons is left aside: that
//! is what the judge measures.
use crate::{Error, Result};
use serde_json::Value;

/// The places of one change, in seconds of the two songs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hint {
    /// Where the old song begins to leave, and where it is heard last.
    pub leave: (f64, f64),
    /// Where the new song comes in.
    pub enter: f64,
}

impl Hint {
    /// Reads the places of change `n`, counted from 0. In a sheet with more than one change `n` has to be said.
    pub fn from_sheet(text: &str, n: Option<usize>) -> Result<Hint> {
        let wrong = |why: &str| Error::Sheet(why.into());
        let sheet: Value = serde_json::from_str(text).map_err(|e| Error::Sheet(e.to_string()))?;
        let changes = sheet.get("changes").and_then(Value::as_array).ok_or_else(|| wrong("it has no list `changes`"))?;
        if n.is_none() && changes.len() > 1 { return Err(Error::Sheet(format!("it has {} changes; say which one with --change N", changes.len()))); }
        let change = changes.get(n.unwrap_or(0)).ok_or_else(|| wrong("it has no such change"))?;
        let time = |place: &str| {
            let time = change.pointer(place).and_then(Value::as_f64).filter(|t| (0.0..=1e6).contains(t));
            time.ok_or_else(|| Error::Sheet(format!("{place} of the change is not a time")))
        };
        let hint = Hint { leave: (time("/leave/begin")?, time("/leave/end")?), enter: time("/enter/from")? };
        if hint.leave.1 < hint.leave.0 { return Err(wrong("the old song ends before it begins to leave")); }
        Ok(hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_places_are_read_and_a_wrong_sheet_is_told() {
        let change = r#"{ "kind": "fade", "leave": { "begin": 160.5, "end": 176 }, "enter": { "after": 2.0, "from": 0.5 }, "later": 1 }"#;
        let one = format!(r#"{{ "version": 9, "changes": [{change}] }}"#);
        assert_eq!(Hint::from_sheet(&one, None), Ok(Hint { leave: (160.5, 176.0), enter: 0.5 }));
        assert!(Hint::from_sheet(&one, Some(1)).is_err());
        let two = format!(r#"{{ "changes": [{change}, {change}] }}"#);
        assert!(Hint::from_sheet(&two, None).unwrap_err().to_string().contains("--change"));
        assert!(Hint::from_sheet(&two, Some(1)).is_ok());
        for wrong in ["", "[]", "{}", r#"{ "changes": [{}] }"#, &one.replace("160.5", "-1"), &one.replace("176", "17")] {
            assert!(Hint::from_sheet(wrong, None).is_err(), "{wrong}");
        }
    }
}
