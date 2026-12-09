//! Disc images of PSP games: plain ISO files, and the compressed CSO and ZSO. Enough of the
//! disc's file system (ISO 9660) is read to find PSP_GAME/PARAM.SFO and PSP_GAME/ICON0.PNG.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::sfo::Sfo;

const SECTOR: u64 = 2048;
/// A folder or file on the disc that claims to be larger than this is not read.
const MAX_READ: u64 = 2 * 1024 * 1024;

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

/// A disc that bytes can be read from, wherever they are in the image file.
pub trait Disc {
    fn read_at(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>>;
    /// How many bytes the disc has.
    fn size(&self) -> u64;
}

/// A plain ISO: the disc's bytes as they are.
struct Plain<R> {
    file: R,
    size: u64,
}

impl<R: Read + Seek> Plain<R> {
    fn open(mut file: R) -> io::Result<Self> {
        let size = file.seek(SeekFrom::End(0))?;
        Ok(Plain { file, size })
    }
}

impl<R: Read + Seek> Disc for Plain<R> {
    fn read_at(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if offset.checked_add(len).is_none_or(|end| end > self.size) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the disc"));
        }
        let mut bytes = vec![0u8; len as usize];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn size(&self) -> u64 {
        self.size
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Packing {
    Deflate,
    Lz4,
}

/// A CSO or ZSO: the disc cut into blocks, each compressed on its own, after a table of where
/// each block starts.
struct Packed<R> {
    file: R,
    packing: Packing,
    block: u64,
    shift: u8,
    size: u64,
}

const PACKED_HEADER: u64 = 24;

impl<R: Read + Seek> Packed<R> {
    fn open(mut file: R, packing: Packing) -> io::Result<Self> {
        let mut h = [0u8; PACKED_HEADER as usize];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut h)?;
        let size = u64::from_le_bytes(h[8..16].try_into().unwrap());
        let block = u32::from_le_bytes(h[16..20].try_into().unwrap()) as u64;
        let (version, shift) = (h[20], h[21]);
        if version > 1 || block == 0 || block > 1024 * 1024 || shift > 16 {
            return Err(bad("a kind of compressed image this app does not read"));
        }
        Ok(Packed { file, packing, block, shift, size })
    }

    fn block(&mut self, index: u64) -> io::Result<Vec<u8>> {
        let mut entry = [0u8; 8];
        self.file.seek(SeekFrom::Start(PACKED_HEADER + index * 4))?;
        self.file.read_exact(&mut entry)?;
        let here = u32::from_le_bytes(entry[..4].try_into().unwrap());
        let next = u32::from_le_bytes(entry[4..].try_into().unwrap());
        let stored = here & 0x8000_0000 != 0;
        let start = ((here & 0x7fff_ffff) as u64) << self.shift;
        let end = ((next & 0x7fff_ffff) as u64) << self.shift;
        if end < start || end - start > self.block * 2 + 4096 {
            return Err(bad("the image's block table is damaged"));
        }
        let mut packed = vec![0u8; (end - start) as usize];
        self.file.seek(SeekFrom::Start(start))?;
        self.file.read_exact(&mut packed)?;
        let size = self.block as usize;
        if stored {
            packed.truncate(size);
            return Ok(packed);
        }
        let mut out = match self.packing {
            Packing::Deflate => {
                let mut out = Vec::with_capacity(size);
                flate2::read::DeflateDecoder::new(&packed[..]).take(self.block).read_to_end(&mut out)?;
                out
            }
            Packing::Lz4 => lz4_block(&packed, size).ok_or_else(|| bad("a damaged block"))?,
        };
        out.resize(size, 0);
        Ok(out)
    }
}

impl<R: Read + Seek> Disc for Packed<R> {
    fn read_at(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if offset.checked_add(len).is_none_or(|end| end > self.size) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the disc"));
        }
        let mut out = Vec::with_capacity(len as usize);
        let mut at = offset;
        while (out.len() as u64) < len {
            let block = self.block(at / self.block)?;
            let skip = (at % self.block) as usize;
            let take = (block.len() - skip).min(len as usize - out.len());
            out.extend_from_slice(&block[skip..skip + take]);
            at += take as u64;
        }
        Ok(out)
    }

    fn size(&self) -> u64 {
        self.size
    }
}

/// Unpacks one LZ4 block of a ZSO until `size` bytes are out. The block's packed length is not
/// known exactly (the table rounds it up), so the end is found by counting what comes out.
fn lz4_block(src: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut i = 0;
    let length = |i: &mut usize, start: usize| -> Option<usize> {
        let mut n = start;
        if start == 15 {
            loop {
                let b = *src.get(*i)?;
                *i += 1;
                n += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        Some(n)
    };
    while out.len() < size {
        let token = *src.get(i)?;
        i += 1;
        let literals = length(&mut i, (token >> 4) as usize)?;
        out.extend_from_slice(src.get(i..i.checked_add(literals)?)?);
        i += literals;
        if out.len() >= size {
            break;
        }
        let back = u16::from_le_bytes([*src.get(i)?, *src.get(i + 1)?]) as usize;
        i += 2;
        if back == 0 || back > out.len() {
            return None;
        }
        let copy = length(&mut i, (token & 15) as usize)? + 4;
        let from = out.len() - back;
        for k in 0..copy {
            out.push(out[from + k]);
        }
    }
    out.truncate(size);
    Some(out)
}

/// Opens a disc image: CSO and ZSO by their first four bytes, anything else as a plain ISO.
pub fn open(path: &Path) -> io::Result<Box<dyn Disc + Send>> {
    let mut file = File::open(path)?;
    let mut magic = [0u8; 4];
    let read = file.read(&mut magic)?;
    Ok(match &magic[..read] {
        b"CISO" => Box::new(Packed::open(file, Packing::Deflate)?),
        b"ZISO" => Box::new(Packed::open(file, Packing::Lz4)?),
        _ => Box::new(Plain::open(file)?),
    })
}

/// What a disc image holds.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DiscInfo {
    /// It has a PSP_GAME folder: a PSP game.
    pub game: bool,
    /// It has a UMD_VIDEO folder: a film.
    pub video: bool,
    pub sfo: Option<Sfo>,
    /// Where PSP_GAME/ICON0.PNG is: its offset on the disc and its size.
    pub icon: Option<(u64, u64)>,
}

struct Entry {
    name: String,
    at: u64,
    size: u64,
    folder: bool,
}

fn le32(bytes: &[u8], at: usize) -> u64 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as u64
}

/// The entries of one folder of the disc.
fn folder(disc: &mut dyn Disc, at: u64, size: u64) -> io::Result<Vec<Entry>> {
    let bytes = disc.read_at(at, size.min(MAX_READ))?;
    let mut entries = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let len = bytes[i] as usize;
        if len == 0 {
            // The rest of this sector is empty; entries go on in the next one.
            i = (i / SECTOR as usize + 1) * SECTOR as usize;
            continue;
        }
        if len < 34 || i + len > bytes.len() {
            break;
        }
        let record = &bytes[i..i + len];
        let name_len = record[32] as usize;
        if 33 + name_len <= len {
            let raw = String::from_utf8_lossy(&record[33..33 + name_len]);
            let name = raw.split(';').next().unwrap_or("").trim_end_matches('.').to_ascii_uppercase();
            entries.push(Entry { name, at: le32(record, 2) * SECTOR, size: le32(record, 10), folder: record[25] & 2 != 0 });
        }
        i += len;
    }
    Ok(entries)
}

/// Looks into a disc image. An image that is not an ISO 9660 disc is an error.
pub fn inspect(disc: &mut dyn Disc) -> io::Result<DiscInfo> {
    let volume = disc.read_at(16 * SECTOR, SECTOR)?;
    if volume[0] != 1 || &volume[1..6] != b"CD001" {
        return Err(bad("not a disc image"));
    }
    let root = folder(disc, le32(&volume, 156 + 2) * SECTOR, le32(&volume, 156 + 10))?;
    let mut info = DiscInfo { video: root.iter().any(|e| e.folder && e.name == "UMD_VIDEO"), ..DiscInfo::default() };
    if let Some(game) = root.iter().find(|e| e.folder && e.name == "PSP_GAME") {
        info.game = true;
        for entry in folder(disc, game.at, game.size)? {
            if entry.folder || entry.size == 0 || entry.size > MAX_READ {
                continue;
            }
            if entry.name == "PARAM.SFO" {
                info.sfo = Sfo::parse(&disc.read_at(entry.at, entry.size)?);
            } else if entry.name == "ICON0.PNG" {
                info.icon = Some((entry.at, entry.size));
            }
        }
    }
    Ok(info)
}

/// What the image file at `path` holds; `None` if it cannot be read as a disc.
pub fn inspect_file(path: &Path) -> Option<DiscInfo> {
    let mut disc = open(path).ok()?;
    inspect(disc.as_mut()).ok()
}

/// What a disc image holds, told from its first bytes alone, as when the image is inside an
/// archive and cannot be searched. `None` if they do not show it.
pub fn inspect_head(head: Vec<u8>) -> Option<DiscInfo> {
    let file = io::Cursor::new(head);
    let mut disc: Box<dyn Disc> = match file.get_ref().get(..4)? {
        b"CISO" => Box::new(Packed::open(file, Packing::Deflate).ok()?),
        b"ZISO" => Box::new(Packed::open(file, Packing::Lz4).ok()?),
        _ => Box::new(Plain::open(file).ok()?),
    };
    inspect(disc.as_mut()).ok()
}

/// The game's icon from the image file at `path`.
pub fn icon(path: &Path) -> Option<Vec<u8>> {
    let mut disc = open(path).ok()?;
    let (at, size) = inspect(disc.as_mut()).ok()?.icon?;
    disc.read_at(at, size).ok().filter(|bytes| bytes.starts_with(b"\x89PNG"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{cso, iso, scratch, sfo, zso, PNG};

    fn game() -> Vec<u8> {
        iso(Some((&sfo(&[("TITLE", "Lumen Drift"), ("DISC_ID", "ULUS10041"), ("CATEGORY", "UG")], &[]), Some(PNG))), false)
    }

    fn check(path: &Path) {
        let info = inspect_file(path).unwrap();
        assert!(info.game && !info.video);
        assert_eq!(info.sfo.unwrap().title().as_deref(), Some("Lumen Drift"));
        assert_eq!(icon(path).as_deref(), Some(PNG));
    }

    #[test]
    fn reads_a_plain_iso() {
        let dir = scratch("disc-iso");
        std::fs::write(dir.join("game.iso"), game()).unwrap();
        check(&dir.join("game.iso"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_a_cso_and_a_zso() {
        let dir = scratch("disc-packed");
        std::fs::write(dir.join("game.cso"), cso(&game())).unwrap();
        std::fs::write(dir.join("game.zso"), zso(&game())).unwrap();
        check(&dir.join("game.cso"));
        check(&dir.join("game.zso"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tells_a_film_and_other_discs_apart() {
        let dir = scratch("disc-other");
        std::fs::write(dir.join("film.iso"), iso(None, true)).unwrap();
        let film = inspect_file(&dir.join("film.iso")).unwrap();
        assert!(film.video && !film.game && film.sfo.is_none());
        std::fs::write(dir.join("empty.iso"), iso(None, false)).unwrap();
        let empty = inspect_file(&dir.join("empty.iso")).unwrap();
        assert!(!empty.video && !empty.game);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_not_a_disc_is_refused() {
        let dir = scratch("disc-not");
        std::fs::write(dir.join("short.iso"), b"hello").unwrap();
        std::fs::write(dir.join("zeros.iso"), vec![0u8; 40 * 2048]).unwrap();
        std::fs::write(dir.join("cut.cso"), &cso(&game())[..30]).unwrap();
        for name in ["short.iso", "zeros.iso", "cut.cso", "missing.iso"] {
            assert_eq!(inspect_file(&dir.join(name)), None, "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_first_bytes_are_enough_to_know_a_game() {
        for image in [game(), cso(&game()), zso(&game())] {
            let info = inspect_head(image).unwrap();
            assert_eq!(info.sfo.unwrap().disc_id(), Some("ULUS10041"));
        }
        // Cut off before the game's folder: not enough to tell.
        assert_eq!(inspect_head(game()[..18 * 2048].to_vec()), None);
        assert_eq!(inspect_head(b"abc".to_vec()), None);
    }

    #[test]
    fn lz4_copies_earlier_bytes() {
        // Three literals "abc", then nine bytes copied from three back: "abcabcabcabc".
        let packed = [0x35, b'a', b'b', b'c', 3, 0];
        assert_eq!(lz4_block(&packed, 12).as_deref(), Some(&b"abcabcabcabc"[..]));
        // A copy from before the start is damage, not a crash.
        assert_eq!(lz4_block(&[0x05, 9, 0], 12), None);
        assert_eq!(lz4_block(&[], 12), None);
    }
}
