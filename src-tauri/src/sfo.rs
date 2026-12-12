//! PARAM.SFO: the small table of names and values that describes a game, an app or a save.

use std::collections::HashMap;

/// The values of one PARAM.SFO.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sfo {
    text: HashMap<String, String>,
    numbers: HashMap<String, u32>,
}

/// More entries than any real file has; a file that claims more is not read.
const MAX_ENTRIES: usize = 1024;

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// The text up to the first zero byte. Bytes that are not UTF-8 are replaced, not refused.
fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

impl Sfo {
    /// Reads a PARAM.SFO. `None` if the bytes are not one, or are cut short.
    pub fn parse(bytes: &[u8]) -> Option<Sfo> {
        if bytes.get(..4)? != b"\0PSF" {
            return None;
        }
        let keys = u32_at(bytes, 8)?;
        let data = u32_at(bytes, 12)?;
        let count = u32_at(bytes, 16)?;
        if count > MAX_ENTRIES {
            return None;
        }
        let mut sfo = Sfo::default();
        for i in 0..count {
            let entry = 20 + i * 16;
            let key_at = keys.checked_add(u16_at(bytes, entry)?)?;
            let format = u16_at(bytes, entry + 2)?;
            let len = u32_at(bytes, entry + 4)?;
            let value_at = data.checked_add(u32_at(bytes, entry + 12)?)?;
            let key = cstr(bytes.get(key_at..)?);
            let value = bytes.get(value_at..value_at.checked_add(len)?)?;
            if format == 0x0404 {
                sfo.numbers.insert(key, u32_at(value, 0)? as u32);
            } else {
                sfo.text.insert(key, cstr(value));
            }
        }
        Some(sfo)
    }

    /// A text value, without the spaces and line breaks around it; `None` if absent or empty.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.text.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
    }

    pub fn number(&self, key: &str) -> Option<u32> {
        self.numbers.get(key).copied()
    }

    /// The title on one line: some games break theirs over two.
    pub fn title(&self) -> Option<String> {
        self.get("TITLE").map(one_line)
    }

    /// `CATEGORY`: `UG` a UMD game, `MG` an app on the memory stick, `ME` a PS1 classic, `EG` a
    /// game from the PlayStation Store, `MS` a save.
    pub fn category(&self) -> &str {
        self.get("CATEGORY").unwrap_or("")
    }

    pub fn disc_id(&self) -> Option<&str> {
        self.get("DISC_ID")
    }

    /// `HRKGMP_VER`: the version of the game's OPNSSMP.BIN, a module some games load as they
    /// start; 0 for a game that has none. ARK-4 keeps it in its list of games (isocache.rs).
    pub fn hrkgmp_ver(&self) -> u32 {
        self.number("HRKGMP_VER").unwrap_or(0)
    }
}

/// Text on one line, with single spaces.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sfo;

    #[test]
    fn reads_text_and_numbers() {
        let bytes = sfo(&[("CATEGORY", "UG"), ("DISC_ID", "ULUS10041"), ("TITLE", "Lumen  Drift\nRemix")], &[("PARENTAL_LEVEL", 5)]);
        let s = Sfo::parse(&bytes).unwrap();
        assert_eq!(s.category(), "UG");
        assert_eq!(s.disc_id(), Some("ULUS10041"));
        assert_eq!(s.title().as_deref(), Some("Lumen Drift Remix"));
        assert_eq!(s.number("PARENTAL_LEVEL"), Some(5));
        assert_eq!(s.get("MISSING"), None);
        assert_eq!(s.hrkgmp_ver(), 0);
        assert_eq!(Sfo::parse(&sfo(&[("TITLE", "Dissidia")], &[("HRKGMP_VER", 1)])).unwrap().hrkgmp_ver(), 1);
    }

    #[test]
    fn refuses_what_is_not_an_sfo() {
        assert_eq!(Sfo::parse(b""), None);
        assert_eq!(Sfo::parse(b"\0PBP and more bytes after it"), None);
        // Cut short in the middle of the table.
        let bytes = sfo(&[("TITLE", "A game")], &[]);
        assert_eq!(Sfo::parse(&bytes[..30]), None);
        // An entry that points past the end.
        let mut wrong = bytes.clone();
        wrong[20 + 12] = 0xff;
        wrong[20 + 13] = 0xff;
        assert_eq!(Sfo::parse(&wrong), None);
    }

    #[test]
    fn an_empty_value_counts_as_absent() {
        let s = Sfo::parse(&sfo(&[("TITLE", "  ")], &[])).unwrap();
        assert_eq!(s.title(), None);
    }
}
