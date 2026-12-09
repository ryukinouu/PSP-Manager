//! Patches for a game's disc image, such as a fan translation: a small file that says how to
//! turn the game as it was sold into the changed one. Three kinds are read:
//!
//! - xdelta (`.xdelta`, `.xdelta3`, `.vcdiff`, `.delta`), as xdelta3 and the programs built on
//!   it (xdelta UI, Delta Patcher) write it: vcdiff.rs, with the three ways such a patch can
//!   be packed in djw.rs, fgk.rs and xz.rs;
//! - BPS, as Floating IPS (Flips) and beat write it: bps.rs;
//! - PPF, versions 1 to 3: ppf.rs.
//!
//! The game is never changed: the patched image comes out as bytes to read (`Patched`), and
//! whoever reads them writes a new file. The game is read wherever the patch asks, a piece at
//! a time, so neither it nor the patch is ever in memory as a whole.
//!
//! IPS and UPS are not read. They are made for cartridge games: IPS cannot reach past the
//! first 16 MB of a file, and no PSP patch was found that uses UPS.

pub mod bps;
pub mod djw;
pub mod fgk;
pub mod ppf;
pub mod vcdiff;
pub mod xz;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::disc::{self, Disc};

/// How much of a file shows whether it is a patch, and of which kind.
pub const SNIFF: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Xdelta,
    Bps,
    Ppf,
}

/// The extensions patches have, those of the kinds this app does not read among them: for
/// those the user is told so.
pub fn is_patch_name(ext: &str) -> bool {
    matches!(ext, "xdelta" | "xdelta3" | "vcdiff" | "delta" | "ppf" | "ips" | "bps" | "ups")
}

/// Which kind of patch a file is, by its first bytes. `Err(Some(..))` for a patch of a kind
/// this app does not read, with what to tell the user; `Err(None)` for what is no patch.
pub fn sniff(head: &[u8]) -> Result<Format, Option<String>> {
    let other = |what: &str| Err(Some(format!("This is {what}, which this app cannot apply. It applies xdelta, BPS and PPF patches.")));
    if head.starts_with(&vcdiff::MAGIC) {
        return if head.get(3) == Some(&0) { Ok(Format::Xdelta) } else { other("a VCDIFF patch of a later version") };
    }
    if head.starts_with(b"PPF") {
        return if matches!(head.get(3), Some(b'1' | b'2' | b'3')) { Ok(Format::Ppf) } else { other("a PPF patch of a later version") };
    }
    if head.starts_with(b"%XDELTA%") || head.starts_with(b"%XDZ") {
        return other("a patch made with xdelta 1 (before 2007)");
    }
    if head.starts_with(b"PATCH") {
        return other("an IPS patch (a kind made for cartridge games)");
    }
    if head.starts_with(bps::MAGIC) {
        return Ok(Format::Bps);
    }
    if head.starts_with(b"UPS1") {
        return other("a UPS patch (a kind made for cartridge games)");
    }
    Err(None)
}

/// Why a patch cannot be applied.
#[derive(Debug)]
pub enum Error {
    /// The patch is for another file than the one it is applied to.
    Mismatch,
    /// The game has the patch's changes already.
    Applied,
    /// The patch file itself is not in order; what was found, for whoever looks into it.
    Damaged(&'static str),
    /// A patch that is in order, but made in a way this app does not read; said so that it
    /// fits after "the patch".
    Unsupported(&'static str),
    /// The patch or the game could not be read.
    Io(io::Error),
}

impl Error {
    /// What went wrong, as the end of a sentence ("... could not be patched: ").
    pub fn said(&self) -> String {
        match self {
            Error::Mismatch => "the patch does not fit this game (it is for another version or region of it)".into(),
            Error::Applied => "this game has that patch already".into(),
            Error::Damaged(_) => "the patch file is damaged or not complete".into(),
            Error::Unsupported(how) => format!("the patch {how}"),
            Error::Io(e) => e.to_string(),
        }
    }

    /// The same as a sentence of its own.
    pub fn note(&self) -> String {
        match self {
            Error::Mismatch => "This patch does not fit this game. It is for another version or region of it.".into(),
            Error::Applied => "This game has that patch already.".into(),
            Error::Damaged(_) => "This patch file is damaged or not complete.".into(),
            Error::Unsupported(how) => format!("This patch {how}."),
            Error::Io(e) => format!("The patch could not be checked: {e}"),
        }
    }

    /// For a failure while reading the patch file: one that ends too early is damaged.
    fn reading(e: io::Error) -> Error {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            Error::Damaged("the patch ends too early")
        } else {
            Error::Io(e)
        }
    }
}

impl From<Error> for io::Error {
    fn from(error: Error) -> io::Error {
        match error {
            Error::Io(e) => e,
            other => io::Error::new(io::ErrorKind::InvalidData, other.said()),
        }
    }
}

/// The checksum xdelta3 puts on what a patch makes.
pub fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // As many bytes as can be added up before the sums have to be cut down.
    for chunk in bytes.chunks(5552) {
        for byte in chunk {
            a += *byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// The game a patch is applied to: its disc image (an ISO, or a CSO or ZSO, which is unpacked
/// as it is read), read in pieces wherever the patch asks.
///
/// The pieces read last are kept: as much of the game as xdelta3 looks at while it makes a
/// patch (its "source window", 64 MB unless it was told otherwise). A patch that copies many
/// small stretches from all over that part of the game then reads each piece of it once,
/// which matters when the game is on a memory stick at the end of a USB cable.
pub struct Source {
    disc: Box<dyn Disc + Send>,
    size: u64,
    /// The pieces kept, by number, with when each was last used.
    kept: HashMap<u64, (Vec<u8>, u64)>,
    clock: u64,
}

const PIECE: u64 = 64 * 1024;
const KEPT: usize = 1024;

impl Source {
    pub fn open(path: &Path) -> io::Result<Source> {
        let disc = disc::open(path)?;
        Ok(Source { size: disc.size(), disc, kept: HashMap::new(), clock: 0 })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// The piece with this number, from what is kept or from the disc.
    fn piece(&mut self, number: u64) -> io::Result<&[u8]> {
        self.clock += 1;
        if !self.kept.contains_key(&number) {
            let start = number * PIECE;
            let bytes = self.disc.read_at(start, PIECE.min(self.size.saturating_sub(start)))?;
            if self.kept.len() >= KEPT {
                // The piece that was used longest ago makes room.
                let oldest = self.kept.iter().min_by_key(|(_, (_, used))| *used).map(|(number, _)| *number);
                if let Some(oldest) = oldest {
                    self.kept.remove(&oldest);
                }
            }
            self.kept.insert(number, (bytes, 0));
        }
        let (bytes, used) = self.kept.get_mut(&number).expect("the piece was just kept");
        *used = self.clock;
        Ok(bytes)
    }

    /// The CRC-32 of the whole game, read from start to end past the pieces kept.
    pub fn crc32(&mut self) -> io::Result<u32> {
        let mut crc = flate2::Crc::new();
        let mut at = 0;
        while at < self.size {
            let bytes = self.disc.read_at(at, (16 * PIECE).min(self.size - at))?;
            crc.update(&bytes);
            at += bytes.len() as u64;
        }
        Ok(crc.sum())
    }

    /// Puts the `len` bytes at `offset` at the end of `out`.
    pub fn read(&mut self, offset: u64, len: usize, out: &mut Vec<u8>) -> io::Result<()> {
        if offset.checked_add(len as u64).is_none_or(|end| end > self.size) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the game"));
        }
        let (mut at, end) = (offset, offset + len as u64);
        while at < end {
            let piece = self.piece(at / PIECE)?;
            let skip = (at % PIECE) as usize;
            let take = (piece.len().saturating_sub(skip)).min((end - at) as usize);
            if take == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the game's file is shorter than it says"));
            }
            out.extend_from_slice(&piece[skip..skip + take]);
            at += take as u64;
        }
        Ok(())
    }
}

enum Kind {
    Xdelta(Box<vcdiff::Patch>),
    Bps(Box<bps::Patch>),
    Ppf(ppf::Patch),
}

/// A patch file, opened and read through once: what it says of itself is known, nothing of it
/// is applied yet.
pub struct Patch(Kind);

impl Patch {
    pub fn open(path: &Path) -> Result<Patch, Error> {
        let mut file = File::open(path).map_err(Error::Io)?;
        let mut head = Vec::new();
        file.by_ref().take(SNIFF as u64).read_to_end(&mut head).map_err(Error::Io)?;
        match sniff(&head) {
            Ok(Format::Xdelta) => Ok(Patch(Kind::Xdelta(Box::new(vcdiff::Patch::open(file)?)))),
            Ok(Format::Bps) => Ok(Patch(Kind::Bps(Box::new(bps::Patch::open(file)?)))),
            Ok(Format::Ppf) => Ok(Patch(Kind::Ppf(ppf::Patch::open(file)?))),
            Err(_) => Err(Error::Unsupported("is of a kind this app cannot apply (it applies xdelta, BPS and PPF patches)")),
        }
    }

    pub fn format(&self) -> Format {
        match &self.0 {
            Kind::Xdelta(_) => Format::Xdelta,
            Kind::Bps(_) => Format::Bps,
            Kind::Ppf(_) => Format::Ppf,
        }
    }

    /// Whether the patch can tell that it is applied to the right game: it carries checksums
    /// of what it makes, or a piece of the game it was made from. Without that, a patch for
    /// another version of the game is applied all the same and makes a game that does not run.
    pub fn checked(&self) -> bool {
        match &self.0 {
            Kind::Xdelta(patch) => patch.checked(),
            Kind::Bps(_) => true,
            Kind::Ppf(patch) => patch.checked(),
        }
    }

    /// How large the patched image is, where the patch says so itself. A PPF patch does not:
    /// what it makes is as large as the game.
    pub fn size(&self) -> Option<u64> {
        match &self.0 {
            Kind::Xdelta(patch) => Some(patch.size()),
            Kind::Bps(patch) => Some(patch.size()),
            Kind::Ppf(_) => None,
        }
    }

    /// Checks the patch against the game it is to be applied to, as far as that can be done
    /// before applying it: `Error::Mismatch` if it is for another one. Gives the size of the
    /// patched image. For a BPS patch this reads the whole game.
    pub fn fit(&mut self, source: &mut Source) -> Result<u64, Error> {
        match &mut self.0 {
            Kind::Xdelta(patch) => patch.fit(source),
            Kind::Bps(patch) => patch.fit(source),
            Kind::Ppf(patch) => patch.fit(source),
        }
    }

    /// The patched image, as bytes to read. Whatever does not fit is found on the way and
    /// ends the reading with an error.
    pub fn apply(mut self, source: Source) -> Patched {
        match &mut self.0 {
            Kind::Xdelta(patch) => patch.rewind(),
            // A failure here fails the first read again.
            Kind::Bps(patch) => drop(patch.rewind()),
            Kind::Ppf(_) => {}
        }
        Patched { patch: self, source, part: Vec::new(), at: 0, ended: false }
    }
}

pub struct Patched {
    patch: Patch,
    source: Source,
    /// The stretch of the image that was made last, and how much of it is given out.
    part: Vec<u8>,
    at: usize,
    ended: bool,
}

impl Patched {
    /// The next stretch of the patched image; false when there is no more.
    fn make(&mut self) -> Result<bool, Error> {
        match &mut self.patch.0 {
            Kind::Xdelta(patch) => patch.next(&mut self.source, &mut self.part).map(|window| window.is_some()),
            Kind::Bps(patch) => patch.next(&mut self.source, &mut self.part),
            Kind::Ppf(patch) => patch.next(&mut self.source, &mut self.part),
        }
    }

    /// The file the patched image is being written to, opened once more for reading: a BPS
    /// patch can copy from what it made long before, and reads that from there. Everything
    /// given out so far has to be in that file before more is read.
    pub fn read_back(&mut self, file: File) {
        if let Kind::Bps(patch) = &mut self.patch.0 {
            patch.read_back(file);
        }
    }
}

impl Read for Patched {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.at == self.part.len() {
            if self.ended {
                return Ok(0);
            }
            self.at = 0;
            if !self.make()? {
                self.part.clear();
                self.ended = true;
            }
        }
        let take = buffer.len().min(self.part.len() - self.at);
        buffer[..take].copy_from_slice(&self.part[self.at..self.at + take]);
        self.at += take;
        Ok(take)
    }
}

/// Applies the patch at `patch` to the image at `game`, for the tests: the whole patched image.
/// It is written to a file beside the game on the way, as the copy writes it.
#[cfg(test)]
pub fn patched(game: &Path, patch: &Path) -> Result<Vec<u8>, Error> {
    use std::io::Write;
    let mut source = Source::open(game).map_err(Error::Io)?;
    let mut patch = Patch::open(patch)?;
    let size = patch.fit(&mut source)?;
    let mut reader = patch.apply(source);
    let made = game.with_extension("made");
    let mut to = File::create(&made).map_err(Error::Io)?;
    reader.read_back(File::open(&made).map_err(Error::Io)?);
    let written = (|| {
        while reader.make()? {
            to.write_all(&reader.part).map_err(Error::Io)?;
        }
        Ok(())
    })();
    drop((reader, to));
    let out = std::fs::read(&made).map_err(Error::Io);
    let _ = std::fs::remove_file(&made);
    written?;
    let out = out?;
    assert_eq!(out.len() as u64, size, "the patch says how large the image becomes");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{cso, scratch};

    #[test]
    fn a_patch_is_known_by_its_first_bytes() {
        assert_eq!(sniff(&[0xd6, 0xc3, 0xc4, 0, 5, 0]), Ok(Format::Xdelta));
        assert_eq!(sniff(b"PPF30\x02A patch"), Ok(Format::Ppf));
        assert_eq!(sniff(b"PPF10"), Ok(Format::Ppf));
        assert_eq!(sniff(b"BPS1\x80\x80\x80"), Ok(Format::Bps));
        for other in [&b"PATCH\0\0\0"[..], b"UPS1....", b"%XDELTA%", b"%XDZ004%", b"PPF40", &[0xd6, 0xc3, 0xc4, 1]] {
            let told = sniff(other).unwrap_err().expect("it is said what it is");
            assert!(told.contains("cannot apply") && told.contains("xdelta, BPS and PPF"), "{told}");
        }
        for none in [&b""[..], b"PP", b"Rar!\x1a\x07", b"\0PBP", b"just some text in a .delta file"] {
            assert_eq!(sniff(none), Err(None));
        }
        assert!(["xdelta", "xdelta3", "vcdiff", "delta", "ppf", "ips", "bps", "ups"].iter().all(|ext| is_patch_name(ext)));
        assert!(!is_patch_name("iso") && !is_patch_name("patch") && !is_patch_name(""));
    }

    #[test]
    fn the_checksum_is_adler_32() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        // Long enough that the sums have to be cut down on the way: against the sums cut
        // down after every byte.
        let long: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8 | 0x80).collect();
        let (mut a, mut b) = (1u64, 0u64);
        for byte in &long {
            a = (a + *byte as u64) % 65521;
            b = (b + a) % 65521;
        }
        assert_eq!(adler32(&long) as u64, (b << 16) | a);
    }

    #[test]
    fn a_game_is_read_in_pieces_wherever_asked() {
        let dir = scratch("patch-source");
        let image: Vec<u8> = (0..700_000u32).map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8).collect();
        std::fs::write(dir.join("game.iso"), &image).unwrap();
        std::fs::write(dir.join("game.cso"), cso(&image[..698_368])).unwrap();
        let mut source = Source::open(&dir.join("game.iso")).unwrap();
        assert_eq!(source.size(), 700_000);
        let mut out = Vec::new();
        // Across two pieces, back to the first, the last bytes, and all of it.
        for (offset, len) in [(PIECE - 100, 200), (5, 10), (699_990, 10), (0, 700_000)] {
            out.clear();
            source.read(offset, len, &mut out).unwrap();
            assert_eq!(out, &image[offset as usize..offset as usize + len], "{offset}");
        }
        assert!(source.read(699_990, 11, &mut out).is_err());
        assert!(source.read(u64::MAX, 2, &mut out).is_err());
        // More pieces than are kept at once: the one used longest ago makes room, and one
        // that is used again stays.
        let size = (KEPT as u64 + 100) * PIECE;
        File::create(dir.join("large.iso")).unwrap().set_len(size).unwrap();
        let mut large = Source::open(&dir.join("large.iso")).unwrap();
        for at in (0..size).step_by(PIECE as usize) {
            out.clear();
            large.read(at, 3, &mut out).unwrap();
            large.read(5, 3, &mut out).unwrap();
        }
        assert_eq!(large.kept.len(), KEPT);
        assert!(large.kept.contains_key(&0) && !large.kept.contains_key(&1) && large.kept.contains_key(&(KEPT as u64 + 99)));
        // A packed image is read as the disc it holds.
        let mut packed = Source::open(&dir.join("game.cso")).unwrap();
        assert_eq!(packed.size(), 698_368);
        out.clear();
        packed.read(300_000, 5000, &mut out).unwrap();
        assert_eq!(out, &image[300_000..305_000]);
        drop((source, large, packed));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_no_patch_is_not_opened_as_one() {
        let dir = scratch("patch-none");
        std::fs::write(dir.join("notes.delta"), b"just some text").unwrap();
        assert!(matches!(Patch::open(&dir.join("notes.delta")), Err(Error::Unsupported(_))));
        assert!(matches!(Patch::open(&dir.join("missing.xdelta")), Err(Error::Io(_))));
        // Each failure reads as the end of a sentence and as a sentence of its own.
        for error in [Error::Mismatch, Error::Applied, Error::Damaged("x"), Error::Unsupported("is odd")] {
            assert!(error.said().starts_with("th") && error.note().ends_with('.'), "{error:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
