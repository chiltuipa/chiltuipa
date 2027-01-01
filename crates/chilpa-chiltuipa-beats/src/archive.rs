//! The weights inside the model file. PyTorch writes a ZIP archive in which nothing is compressed, with one entry
//! `data/N` for each list of numbers, counted in the order of the layers. The file is known by its checksum before
//! it is opened, so its table of names and shapes (a Python pickle, which can hold a program) is never read.
use crate::{Error, Result};

pub(crate) struct Archive<'a> {
    file: &'a [u8],
    /// For each number the place of its entry in the table at the end of the file.
    entries: Vec<Option<(usize, usize)>>,
    next: usize,
}

impl<'a> Archive<'a> {
    pub fn open(file: &'a [u8]) -> Result<Archive<'a>> {
        Archive::table(file).map(|entries| Archive { file, entries, next: 0 }).ok_or(Error::BrokenModel)
    }

    /// The table of the archive: where the numbers of `data/N` begin, and how many bytes they have.
    fn table(file: &[u8]) -> Option<Vec<Option<(usize, usize)>>> {
        let end = file.len().checked_sub(22)?;
        let end = (0..=end).rev().take(1 << 16).find(|at| file[*at..].starts_with(b"PK\x05\x06"))?;
        let (count, mut at) = (word(file, end + 10, 2)?, word(file, end + 16, 4)?);
        let mut entries = Vec::new();
        for _ in 0..count {
            if !file.get(at..)?.starts_with(b"PK\x01\x02") { return None; }
            let (method, size, begin) = (word(file, at + 10, 2)?, word(file, at + 20, 4)?, word(file, at + 42, 4)?);
            let (name, extra, comment) = (word(file, at + 28, 2)?, word(file, at + 30, 2)?, word(file, at + 32, 2)?);
            let text = core::str::from_utf8(file.get(at + 46..at + 46 + name)?).ok()?;
            if let Some(n) = text.rsplit_once("/data/").and_then(|(_, n)| n.parse::<usize>().ok()).filter(|n| *n < 4_096) {
                if method != 0 { return None; }
                let numbers = begin + 30 + word(file, begin + 26, 2)? + word(file, begin + 28, 2)?;
                if entries.len() <= n { entries.resize(n + 1, None); }
                entries[n] = Some((numbers, size));
            }
            at += 46 + name + extra + comment;
        }
        Some(entries)
    }

    /// The next list, which has to hold exactly `count` numbers.
    pub fn take(&mut self, count: usize) -> Result<Vec<f32>> {
        let bytes = self.bytes(count * 4)?;
        Ok(bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
    }

    /// Passes over a list that is only of use for teaching the model.
    pub fn skip(&mut self, bytes: usize) -> Result<()> { self.bytes(bytes).map(|_| ()) }

    fn bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        let entry = self.entries.get(self.next).copied().flatten();
        self.next += 1;
        entry.filter(|e| e.1 == count).and_then(|(at, size)| self.file.get(at..at.checked_add(size)?)).ok_or(Error::BrokenModel)
    }
}

/// A number of up to four bytes, the lowest first.
fn word(file: &[u8], at: usize, bytes: usize) -> Option<usize> {
    Some(file.get(at..at.checked_add(bytes)?)?.iter().rev().fold(0, |sum, b| sum << 8 | usize::from(*b)))
}
