//! EBOOT.PBP: the package a PSP app or downloaded game comes in. It starts with the offsets of
//! its eight parts; the first two are PARAM.SFO and ICON0.PNG.

use std::io::{self, Read, Seek, SeekFrom};

use crate::sfo::Sfo;

const HEADER: usize = 40;
/// Larger than any real PARAM.SFO or icon; a file that claims more is not read.
const MAX_PART: u64 = 1024 * 1024;

/// Where each part starts. A part ends where the next one starts.
fn offsets(header: &[u8]) -> Option<[u64; 8]> {
    if header.len() < HEADER || &header[..4] != b"\0PBP" {
        return None;
    }
    let mut out = [0u64; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        let at = 8 + i * 4;
        *slot = u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]) as u64;
    }
    Some(out)
}

/// PARAM.SFO from the first bytes of a PBP (a few kilobytes are enough), as when the file is
/// inside an archive and cannot be searched.
pub fn sfo_from_head(head: &[u8]) -> Option<Sfo> {
    let o = offsets(head)?;
    let (start, end) = (o[0] as usize, o[1] as usize);
    Sfo::parse(head.get(start..end.max(start))?)
}

fn part(file: &mut (impl Read + Seek), index: usize) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; HEADER];
    file.seek(SeekFrom::Start(0))?;
    if file.read_exact(&mut header).is_err() {
        return Ok(None);
    }
    let Some(o) = offsets(&header) else { return Ok(None) };
    let (start, end) = (o[index], o[index + 1]);
    if end <= start || end - start > MAX_PART {
        return Ok(None);
    }
    let mut bytes = vec![0u8; (end - start) as usize];
    file.seek(SeekFrom::Start(start))?;
    match file.read_exact(&mut bytes) {
        Ok(()) => Ok(Some(bytes)),
        Err(_) => Ok(None),
    }
}

/// PARAM.SFO of a PBP file; `None` if the file is not a PBP or has none.
pub fn sfo(file: &mut (impl Read + Seek)) -> io::Result<Option<Sfo>> {
    Ok(part(file, 0)?.and_then(|bytes| Sfo::parse(&bytes)))
}

/// ICON0.PNG of a PBP file, if it has one.
pub fn icon(file: &mut (impl Read + Seek)) -> io::Result<Option<Vec<u8>>> {
    Ok(part(file, 1)?.filter(|bytes| bytes.starts_with(b"\x89PNG")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{pbp, sfo as make_sfo, PNG};
    use std::io::Cursor;

    #[test]
    fn reads_the_sfo_and_the_icon() {
        let bytes = pbp(&make_sfo(&[("TITLE", "Tiny Tool"), ("CATEGORY", "MG")], &[]), Some(PNG));
        let mut file = Cursor::new(&bytes);
        assert_eq!(sfo(&mut file).unwrap().unwrap().title().as_deref(), Some("Tiny Tool"));
        assert_eq!(icon(&mut file).unwrap().as_deref(), Some(PNG));
        // The start of the file is enough for its values.
        assert_eq!(sfo_from_head(&bytes[..bytes.len() - 30]).unwrap().category(), "MG");
    }

    #[test]
    fn a_pbp_without_an_icon_has_none() {
        let bytes = pbp(&make_sfo(&[("TITLE", "Plain")], &[]), None);
        assert_eq!(icon(&mut Cursor::new(&bytes)).unwrap(), None);
    }

    #[test]
    fn other_files_are_not_pbps() {
        assert!(sfo(&mut Cursor::new(b"MZ this is a program".to_vec())).unwrap().is_none());
        assert!(sfo(&mut Cursor::new(Vec::new())).unwrap().is_none());
        assert!(sfo_from_head(b"\0PBP").is_none());
    }
}
