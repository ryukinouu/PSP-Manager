//! xdelta patches: the VCDIFF format (RFC 3284) with what xdelta3 adds to it, which is a
//! checksum on every stretch of the result and three ways of packing the patch itself.
//!
//! A patch is a row of windows. Each one makes the next stretch of the patched image out of
//! three lists: instructions (add new bytes, repeat one byte, copy bytes), the new bytes, and
//! the places to copy from. A copy takes its bytes from one part of the game, which the
//! window names, or from what the same window has written so far.
//!
//! Not read, because xdelta3 never writes them: windows that copy from the patched image
//! instead of the game (`VCD_TARGET`), and patches that bring instruction codes of their own.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use super::fgk::Fgk;
use super::xz::Xz;
use super::{adler32, djw, Error, Source};

pub const MAGIC: [u8; 3] = [0xd6, 0xc3, 0xc4];

// What the patch's first flags say comes before the windows.
const HAS_PACKING: u8 = 1;
const HAS_CODES: u8 = 2;
const HAS_APP_DATA: u8 = 4;
// What a window's first flags say.
const FROM_GAME: u8 = 1;
const FROM_RESULT: u8 = 2;
const HAS_SUM: u8 = 4;

/// The largest stretch one window may make. xdelta3 makes none over 64 MB; one that claims
/// more is damage, and would only use up memory.
const MAX_WINDOW: u64 = 256 * 1024 * 1024;
/// A window's lists are never much longer than what it makes.
const MAX_LIST: u64 = MAX_WINDOW + 1024 * 1024;
/// How much is tried to see whether a patch fits a game: until a checksum has confirmed a
/// stretch that was copied from the game, but not more than this many windows.
const TRIED: usize = 4;

/// How the lists of a window are packed, if they are (xdelta3's `-S`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Packing {
    None,
    Djw,
    Lzma,
    Fgk,
}

// The kinds of instruction; a copy's kind is `COPY` plus the way its place is written.
const NOOP: u8 = 0;
const ADD: u8 = 1;
const RUN: u8 = 2;
const COPY: u8 = 3;

/// What each of the 256 instruction codes stands for: one or two instructions, each a kind
/// and a size (0: the size follows as a number). This is the table of RFC 3284, section 5.6.
fn codes() -> [[u8; 4]; 256] {
    let mut table = [[NOOP; 4]; 256];
    let mut at = 0;
    let mut put = |first: (u8, u8), second: (u8, u8)| {
        table[at] = [first.0, first.1, second.0, second.1];
        at += 1;
    };
    put((RUN, 0), (NOOP, 0));
    for size in 0..=17 {
        put((ADD, size), (NOOP, 0));
    }
    for mode in 0..9 {
        put((COPY + mode, 0), (NOOP, 0));
        for size in 4..=18 {
            put((COPY + mode, size), (NOOP, 0));
        }
    }
    for mode in 0..9 {
        for add in 1..=4 {
            for copy in 4..=(if mode < 6 { 6 } else { 4 }) {
                put((ADD, add), (COPY + mode, copy));
            }
        }
    }
    for mode in 0..9 {
        put((COPY + mode, 4), (ADD, 1));
    }
    debug_assert_eq!(at, 256);
    table
}

/// A number as VCDIFF writes it: seven bits to a byte, the highest first, and every byte but
/// the last with its top bit set.
fn number(bytes: &[u8], at: &mut usize) -> Result<u64, Error> {
    let mut value = 0u64;
    loop {
        let byte = *bytes.get(*at).ok_or(Error::Damaged("a list ends in the middle of a number"))?;
        *at += 1;
        if value >> 57 != 0 {
            return Err(Error::Damaged("a number is too large"));
        }
        value = (value << 7) | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
}

/// The patch file, with where in it the reading is.
struct Input {
    file: BufReader<File>,
    at: u64,
    len: u64,
}

impl Input {
    fn byte(&mut self) -> Result<u8, Error> {
        let mut byte = [0u8];
        self.file.read_exact(&mut byte).map_err(Error::reading)?;
        self.at += 1;
        Ok(byte[0])
    }

    fn number(&mut self) -> Result<u64, Error> {
        let mut value = 0u64;
        loop {
            let byte = self.byte()?;
            if value >> 57 != 0 {
                return Err(Error::Damaged("a number is too large"));
            }
            value = (value << 7) | (byte & 0x7f) as u64;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
    }

    /// Whether `len` more bytes are there: asked before memory is set aside for them.
    fn has(&self, len: u64) -> Result<(), Error> {
        if self.at.checked_add(len).is_none_or(|end| end > self.len) {
            return Err(Error::Damaged("the patch ends too early"));
        }
        Ok(())
    }

    fn bytes(&mut self, len: usize) -> Result<Vec<u8>, Error> {
        self.has(len as u64)?;
        let mut bytes = vec![0u8; len];
        self.file.read_exact(&mut bytes).map_err(Error::reading)?;
        self.at += len as u64;
        Ok(bytes)
    }

    fn skip(&mut self, len: u64) -> Result<(), Error> {
        self.has(len)?;
        self.file.seek_relative(len as i64).map_err(Error::Io)?;
        self.at += len;
        Ok(())
    }

    fn go_to(&mut self, at: u64) -> Result<(), Error> {
        self.file.seek(SeekFrom::Start(at)).map_err(Error::Io)?;
        self.at = at;
        Ok(())
    }
}

/// What a window says of itself before its lists.
struct Window {
    /// The part of the game it copies from: where that starts, and how long it is.
    from: u64,
    from_len: u64,
    /// How many bytes it makes.
    size: usize,
    /// Which of its lists are packed, and how long each is: new bytes, instructions, places.
    packed: u8,
    lists: [usize; 3],
    /// The checksum of what it makes.
    sum: Option<u32>,
}

impl Window {
    /// The next window's start; `None` at the end of the patch.
    fn read(input: &mut Input) -> Result<Option<Window>, Error> {
        if input.at >= input.len {
            return Ok(None);
        }
        let flags = input.byte()?;
        if flags & !(FROM_GAME | FROM_RESULT | HAS_SUM) != 0 {
            return Err(Error::Damaged("a window starts with flags that mean nothing"));
        }
        if flags & FROM_RESULT != 0 {
            return Err(Error::Unsupported("was made by another program than xdelta3, in a way this app cannot read"));
        }
        let (from_len, from) = if flags & FROM_GAME != 0 { (input.number()?, input.number()?) } else { (0, 0) };
        let length = input.number()?;
        let start = input.at;
        let size = input.number()?;
        let packed = input.byte()?;
        let lists = [input.number()?, input.number()?, input.number()?];
        let sum = if flags & HAS_SUM != 0 { Some(u32::from_be_bytes([input.byte()?, input.byte()?, input.byte()?, input.byte()?])) } else { None };
        if size > MAX_WINDOW || lists.iter().any(|len| *len > MAX_LIST) || from.checked_add(from_len).is_none() {
            return Err(Error::Damaged("a window is larger than any that xdelta3 makes"));
        }
        if packed & !7 != 0 {
            return Err(Error::Damaged("a window's lists are packed in a way that means nothing"));
        }
        // xdelta3 checks this too: the window's length is written twice over.
        if length != input.at - start + lists.iter().sum::<u64>() {
            return Err(Error::Damaged("a window's length does not add up"));
        }
        input.has(lists.iter().sum())?;
        Ok(Some(Window { from, from_len, size: size as usize, packed, lists: lists.map(|len| len as usize), sum }))
    }
}

pub struct Patch {
    input: Input,
    packing: Packing,
    /// Where the first window starts.
    first: u64,
    codes: [[u8; 4]; 256],
    /// The unpackers for the three lists: they go on from window to window.
    fgk: [Fgk; 3],
    xz: [Xz; 3],
    /// How large the patched image is, and whether every window has a checksum.
    size: u64,
    checked: bool,
    /// How far into the game the patch reads.
    reach: u64,
}

impl Patch {
    /// Reads the patch through once, without its lists: how large the result is, and whether
    /// the file is whole.
    pub fn open(file: File) -> Result<Patch, Error> {
        let len = file.metadata().map_err(Error::Io)?.len();
        let mut input = Input { file: BufReader::with_capacity(256 * 1024, file), at: 0, len };
        input.go_to(0)?;
        let magic = input.bytes(4)?;
        if magic[..3] != MAGIC || magic[3] != 0 {
            return Err(Error::Damaged("it does not start as an xdelta patch does"));
        }
        let flags = input.byte()?;
        if flags & !(HAS_PACKING | HAS_CODES | HAS_APP_DATA) != 0 {
            return Err(Error::Damaged("it starts with flags that mean nothing"));
        }
        let packing = if flags & HAS_PACKING == 0 {
            Packing::None
        } else {
            match input.byte()? {
                1 => Packing::Djw,
                2 => Packing::Lzma,
                16 => Packing::Fgk,
                _ => return Err(Error::Unsupported("is packed in a way this app does not know")),
            }
        };
        if flags & HAS_CODES != 0 {
            return Err(Error::Unsupported("was made by another program than xdelta3, in a way this app cannot read"));
        }
        if flags & HAS_APP_DATA != 0 {
            // What xdelta3 notes for itself: the names the two files had. Not needed.
            let len = input.number()?;
            input.skip(len)?;
        }
        let first = input.at;
        let (mut size, mut checked, mut reach, mut windows) = (0u64, true, 0u64, 0usize);
        while let Some(window) = Window::read(&mut input)? {
            input.skip(window.lists.iter().map(|len| *len as u64).sum())?;
            size = size.checked_add(window.size as u64).ok_or(Error::Damaged("the result is larger than any file"))?;
            checked &= window.sum.is_some();
            if window.from_len > 0 {
                reach = reach.max(window.from + window.from_len);
            }
            windows += 1;
        }
        if windows == 0 {
            // Nothing after the first bytes: the rest of the file is missing.
            return Err(Error::Damaged("the patch ends too early"));
        }
        let mut patch = Patch { input, packing, first, codes: codes(), fgk: std::array::from_fn(|_| Fgk::new()), xz: Default::default(), size, checked, reach };
        patch.rewind();
        Ok(patch)
    }

    pub fn checked(&self) -> bool {
        self.checked
    }

    /// How large the patched image is.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Back to the first window, with the unpackers as new.
    pub fn rewind(&mut self) {
        // A seek inside a file that was read to its end does not fail; if it did, the next
        // read would say so.
        let _ = self.input.go_to(self.first);
        self.fgk = std::array::from_fn(|_| Fgk::new());
        self.xz = Default::default();
    }

    /// Whether the patch fits the game, as far as its first windows show: the game must be as
    /// long as the patch reads into it, and what the first windows make of it must have the
    /// checksums the patch gives. The rest is checked as the patch is applied.
    pub fn fit(&mut self, source: &mut Source) -> Result<u64, Error> {
        if self.reach > source.size() {
            return Err(Error::Mismatch);
        }
        self.rewind();
        let mut made = Vec::new();
        for _ in 0..TRIED {
            match self.next(source, &mut made) {
                Ok(Some(true)) | Ok(None) => break,
                Ok(Some(false)) => {}
                Err(e) => {
                    self.rewind();
                    return Err(e);
                }
            }
        }
        self.rewind();
        Ok(self.size)
    }

    /// One packed list, unpacked. `kind` is 0 for new bytes, 1 for instructions, 2 for places.
    fn unpack(&mut self, kind: usize, list: Vec<u8>) -> Result<Vec<u8>, Error> {
        let mut at = 0;
        let size = number(&list, &mut at)?;
        if size == 0 || size > MAX_LIST {
            return Err(Error::Damaged("a packed list gives a size it cannot have"));
        }
        let (packed, size) = (&list[at..], size as usize);
        let (out, used) = match self.packing {
            Packing::None => return Err(Error::Damaged("a list is packed, but the patch does not say how")),
            Packing::Djw => djw::unpack(packed, size).map_err(Error::Damaged)?,
            Packing::Fgk => self.fgk[kind].unpack(packed, size).map_err(Error::Damaged)?,
            // What a list leaves over belongs to the next one of its kind.
            Packing::Lzma => (self.xz[kind].unpack(packed, size).map_err(Error::Damaged)?, packed.len()),
        };
        if used != packed.len() {
            return Err(Error::Damaged("a packed list is longer than what is in it"));
        }
        Ok(out)
    }

    /// Makes the next window's stretch of the patched image into `out`. `None` at the end of
    /// the patch; otherwise whether a checksum has confirmed bytes that came from the game.
    pub fn next(&mut self, source: &mut Source, out: &mut Vec<u8>) -> Result<Option<bool>, Error> {
        out.clear();
        let Some(window) = Window::read(&mut self.input)? else { return Ok(None) };
        if window.from_len > 0 && window.from + window.from_len > source.size() {
            return Err(Error::Mismatch);
        }
        let mut lists: [Vec<u8>; 3] = Default::default();
        for kind in 0..3 {
            let list = self.input.bytes(window.lists[kind])?;
            lists[kind] = if window.packed & (1 << kind) != 0 { self.unpack(kind, list)? } else { list };
        }
        self.make(&window, &lists, source, out)?;
        match window.sum {
            // A patch that is whole and makes something else than it should was given another
            // file than the one it was made from.
            Some(sum) if adler32(out) != sum => Err(Error::Mismatch),
            Some(_) => Ok(Some(window.from_len > 0)),
            None => Ok(Some(false)),
        }
    }

    /// Carries out a window's instructions.
    fn make(&self, window: &Window, lists: &[Vec<u8>; 3], source: &mut Source, out: &mut Vec<u8>) -> Result<(), Error> {
        const SHORT: Error = Error::Damaged("a window's new bytes run out");
        let [fresh, instructions, places] = lists;
        out.reserve(window.size);
        // Where the three lists are read, and the places of the last copies: a place is
        // often written as its distance from one of them.
        let (mut f, mut i, mut p) = (0usize, 0usize, 0usize);
        let (mut near, mut slot, mut same) = ([0u64; 4], 0usize, vec![0u64; 3 * 256]);
        while i < instructions.len() {
            let code = self.codes[instructions[i] as usize];
            i += 1;
            for (kind, size) in [(code[0], code[1]), (code[2], code[3])] {
                if kind == NOOP {
                    continue;
                }
                let size = if size == 0 { number(instructions, &mut i)? } else { size as u64 };
                if size > (window.size - out.len()) as u64 {
                    return Err(Error::Damaged("a window makes more than it says"));
                }
                let size = size as usize;
                match kind {
                    ADD => {
                        out.extend_from_slice(fresh.get(f..f + size).ok_or(SHORT)?);
                        f += size;
                    }
                    RUN => {
                        let byte = *fresh.get(f).ok_or(SHORT)?;
                        f += 1;
                        out.resize(out.len() + size, byte);
                    }
                    _ => {
                        // Places count through the game's part first and go on through
                        // what the window has written; `here` is where it writes now.
                        let here = window.from_len + out.len() as u64;
                        let place = match kind - COPY {
                            0 => number(places, &mut p)?,
                            1 => here.checked_sub(number(places, &mut p)?).ok_or(Error::Damaged("a copy is from before the start"))?,
                            mode @ 2..=5 => near[mode as usize - 2].checked_add(number(places, &mut p)?).ok_or(Error::Damaged("a number is too large"))?,
                            mode => {
                                let byte = *places.get(p).ok_or(Error::Damaged("a window's places run out"))?;
                                p += 1;
                                same[(mode as usize - 6) * 256 + byte as usize]
                            }
                        };
                        if place >= here {
                            return Err(Error::Damaged("a copy is from what is not written yet"));
                        }
                        near[slot] = place;
                        slot = (slot + 1) % near.len();
                        let last = (place % same.len() as u64) as usize;
                        same[last] = place;
                        if place < window.from_len {
                            if place + size as u64 > window.from_len {
                                return Err(Error::Damaged("a copy runs out of the game's part"));
                            }
                            source.read(window.from + place, size, out).map_err(Error::Io)?;
                        } else {
                            // From what this window wrote, maybe up to the byte being
                            // written: then the bytes repeat, and go one at a time.
                            let start = (place - window.from_len) as usize;
                            if start + size <= out.len() {
                                out.extend_from_within(start..start + size);
                            } else {
                                for at in start..start + size {
                                    let byte = out[at];
                                    out.push(byte);
                                }
                            }
                        }
                    }
                }
            }
        }
        if out.len() != window.size || f != fresh.len() || p != places.len() {
            return Err(Error::Damaged("a window does not make what it says"));
        }
        Ok(())
    }
}

/// A patch written by hand, for the tests here and elsewhere: one window that copies the
/// start of the game up to `at`, puts `fresh` in, and copies the game on from `resume`, with
/// the checksum of what that makes. Not packed, and with no notes of xdelta3's.
#[cfg(test)]
pub fn simple(game: &[u8], at: usize, fresh: &[u8], resume: usize) -> Vec<u8> {
    fn number(mut value: u64, out: &mut Vec<u8>) {
        let mut bytes = vec![(value & 0x7f) as u8];
        value >>= 7;
        while value != 0 {
            bytes.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        out.extend(bytes.iter().rev());
    }
    let result = [&game[..at], fresh, &game[resume..]].concat();
    let (mut instructions, mut places) = (Vec::new(), Vec::new());
    // Code 19: a copy with its place written out and its size to follow. Code 1: an add
    // with its size to follow.
    for (code, size, place) in [(19u8, at, Some(0)), (1, fresh.len(), None), (19, game.len() - resume, Some(resume))] {
        if size == 0 {
            continue;
        }
        instructions.push(code);
        number(size as u64, &mut instructions);
        if let Some(place) = place {
            number(place as u64, &mut places);
        }
    }
    let mut body = Vec::new();
    number(result.len() as u64, &mut body);
    body.push(0);
    for list in [fresh, &instructions[..], &places[..]] {
        number(list.len() as u64, &mut body);
    }
    body.extend(adler32(&result).to_be_bytes());
    for list in [fresh, &instructions[..], &places[..]] {
        body.extend_from_slice(list);
    }
    let mut patch = vec![MAGIC[0], MAGIC[1], MAGIC[2], 0, 0, FROM_GAME | HAS_SUM];
    number(game.len() as u64, &mut patch);
    number(0, &mut patch);
    number(body.len() as u64, &mut patch);
    patch.extend(body);
    patch
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::patch::patched;
    use crate::testkit::{cso, put, scratch};
    use std::path::{Path, PathBuf};

    /// What `xdelta3 printhdr` shows of a patch, as far as the tests ask for it.
    fn packing(path: &Path) -> (Packing, bool, usize) {
        let patch = Patch::open(File::open(path).unwrap()).unwrap();
        let mut input = Input { file: BufReader::new(File::open(path).unwrap()), at: 0, len: patch.input.len };
        input.go_to(patch.first).unwrap();
        let mut windows = 0;
        while let Some(window) = Window::read(&mut input).unwrap() {
            input.skip(window.lists.iter().map(|len| *len as u64).sum()).unwrap();
            windows += 1;
        }
        (patch.packing, patch.checked, windows)
    }

    /// The two images the patches in fixtures/patch were made from and for.
    fn images(name: &str) -> (PathBuf, PathBuf, Vec<u8>) {
        let dir = scratch(name);
        let before = put(&dir, "before.iso", &fixtures::before());
        (dir, before, fixtures::after())
    }

    #[test]
    fn the_instruction_codes_are_those_of_the_standard() {
        let table = codes();
        assert_eq!(table[0], [RUN, 0, NOOP, 0]);
        assert_eq!((table[1], table[18]), ([ADD, 0, NOOP, 0], [ADD, 17, NOOP, 0]));
        assert_eq!((table[19], table[20], table[34]), ([COPY, 0, NOOP, 0], [COPY, 4, NOOP, 0], [COPY, 18, NOOP, 0]));
        assert_eq!(table[162], [COPY + 8, 18, NOOP, 0]);
        assert_eq!((table[163], table[174]), ([ADD, 1, COPY, 4], [ADD, 4, COPY, 6]));
        assert_eq!((table[235], table[246]), ([ADD, 1, COPY + 6, 4], [ADD, 4, COPY + 8, 4]));
        assert_eq!((table[247], table[255]), ([COPY, 4, ADD, 1], [COPY + 8, 4, ADD, 1]));
    }

    #[test]
    fn patches_made_by_xdelta3_give_the_image_they_were_made_for() {
        let (dir, before, after) = images("vcdiff-real");
        // How each was made is in fixtures/make.sh. Every way of packing, small windows
        // and large, with and without checksums, by the old xdelta3 and the current one.
        let expected = [
            ("plain.xdelta", Packing::None, true),
            ("djw.xdelta", Packing::Djw, true),
            ("fgk.xdelta", Packing::Fgk, true),
            ("lzma.xdelta", Packing::Lzma, true),
            ("djw-small-windows.xdelta", Packing::Djw, true),
            ("lzma-small-windows.xdelta", Packing::Lzma, true),
            ("fgk-windows.xdelta", Packing::Fgk, true),
            ("small-source-window.xdelta", Packing::Lzma, true),
            ("no-checksum.xdelta", Packing::None, false),
            ("default.xdelta", Packing::Lzma, true),
            ("3.1-default.xdelta", Packing::Lzma, true),
            ("3.1-djw.xdelta", Packing::Djw, true),
            ("3.1-fgk.xdelta", Packing::Fgk, true),
        ];
        for (name, how, checked) in expected {
            let path = fixture(&format!("patch/{name}"));
            let (packing, has_sums, windows) = packing(&path);
            assert_eq!((packing, has_sums), (how, checked), "{name}");
            assert_eq!(name.contains("small-windows"), windows > 20, "{name}: {windows} windows");
            let made = patched(&before, &path).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(made == after, "{name} makes another image");
        }
        assert!(std::fs::read(&before).unwrap() == fixtures::before(), "the game is as it was");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_xdelta3_cannot_read_of_its_own_patches_is_refused_here_too() {
        // xdelta3 has a fault in its fgk packer: with more than one window it mostly writes
        // patches that it cannot read itself ("secondary decoder finished with unused
        // input"). This is one. Nobody can have used it, so it only matters that it is
        // refused as damaged and not made into a wrong image.
        let (dir, before, _) = images("vcdiff-unreadable");
        let path = fixture("patch/fgk-unreadable.xdelta");
        assert_eq!(packing(&path), (Packing::Fgk, true, 76));
        assert!(matches!(patched(&before, &path), Err(Error::Damaged(_))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_packed_game_is_patched_as_the_image_it_holds() {
        let (dir, _, after) = images("vcdiff-cso");
        let packed = put(&dir, "before.cso", &cso(&fixtures::before()));
        assert!(patched(&packed, &fixture("patch/lzma.xdelta")).unwrap() == after);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_for_another_game_is_refused() {
        let (dir, before, _) = images("vcdiff-other");
        // Another version of the game: one byte of it differs, where the patch copies.
        let mut other = fixtures::before();
        other[300_000] ^= 1;
        let other = put(&dir, "other.iso", &other);
        // Shorter than the patch reads into it.
        let short = put(&dir, "short.iso", &fixtures::before()[..900_000]);
        // The patched game itself: the patch is not for that either.
        let already = put(&dir, "after.iso", &fixtures::after());
        for name in ["plain.xdelta", "djw.xdelta", "fgk.xdelta", "lzma.xdelta", "lzma-small-windows.xdelta", "fgk-windows.xdelta"] {
            let path = fixture(&format!("patch/{name}"));
            for game in [&other, &short, &already] {
                assert!(matches!(patched(game, &path), Err(Error::Mismatch)), "{name} on {}", game.display());
            }
        }
        // With small windows the first ones are fine and the fault comes later: only found
        // while the patch is applied.
        let mut late = fixtures::before();
        late[1_100_000] ^= 1;
        let late = put(&dir, "late.iso", &late);
        let path = fixture("patch/lzma-small-windows.xdelta");
        let mut source = Source::open(&late).unwrap();
        assert!(Patch::open(File::open(&path).unwrap()).unwrap().fit(&mut source).is_ok());
        assert!(matches!(patched(&late, &path), Err(Error::Mismatch)));
        // Without checksums nothing can tell: the patch is applied and makes something else.
        let unchecked = fixture("patch/no-checksum.xdelta");
        assert!(patched(&other, &unchecked).unwrap() != fixtures::after());
        assert!(matches!(patched(&short, &unchecked), Err(Error::Mismatch)));
        assert!(patched(&before, &unchecked).unwrap() == fixtures::after());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_that_is_cut_off_or_changed_is_refused() {
        let (dir, before, _) = images("vcdiff-cut");
        for name in ["plain.xdelta", "djw.xdelta", "fgk.xdelta", "lzma.xdelta", "lzma-small-windows.xdelta", "fgk-windows.xdelta"] {
            let whole = std::fs::read(fixture(&format!("patch/{name}"))).unwrap();
            // Cut anywhere: in the first bytes, in a window's start, in its lists, one byte
            // before the end.
            for len in [0, 3, 4, 5, 9, 30, whole.len() / 3, whole.len() / 2, whole.len() - 1] {
                let cut = put(&dir, "cut.xdelta", &whole[..len]);
                let result = patched(&before, &cut);
                assert!(matches!(result, Err(Error::Damaged(_)) | Err(Error::Unsupported(_))), "{name} cut to {len}: {:?}", result.map(|out| out.len()));
            }
            // Cut exactly between two windows, a patch cannot be told from a whole one: the
            // format has no mark for its end. It makes the start of the image, and the copy
            // (transfer.rs) finds that the disc in it is not whole.
            if name.contains("small-windows") {
                let mut input = Input { file: BufReader::new(File::open(fixture(&format!("patch/{name}"))).unwrap()), at: 0, len: whole.len() as u64 };
                input.go_to(Patch::open(File::open(fixture(&format!("patch/{name}"))).unwrap()).unwrap().first).unwrap();
                let window = Window::read(&mut input).unwrap().unwrap();
                let end = input.at as usize + window.lists.iter().sum::<usize>();
                let made = patched(&before, &put(&dir, "cut.xdelta", &whole[..end])).unwrap();
                assert!(made.len() == window.size && fixtures::after().starts_with(&made));
            }
            // A byte changed anywhere: an error of some kind, or (in the notes xdelta3
            // keeps for itself) no harm; never a crash, never another image passed off.
            for at in (0..whole.len()).step_by(whole.len() / 150 + 1) {
                let mut changed = whole.clone();
                changed[at] ^= 0x41;
                let changed = put(&dir, "changed.xdelta", &changed);
                if let Ok(made) = patched(&before, &changed) {
                    assert!(made == fixtures::after(), "{name} with byte {at} changed");
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_xdelta3_never_writes_is_told_apart_from_damage() {
        let dir = scratch("vcdiff-odd");
        let game = fixtures::noise(8, 5000);
        let patch = simple(&game, 1000, b"new bytes", 1200);
        let path = put(&dir, "simple.xdelta", &patch);
        let game_path = put(&dir, "game.iso", &game);
        assert!(patched(&game_path, &path).unwrap() == [&game[..1000], b"new bytes", &game[1200..]].concat());
        let open = |bytes: &[u8]| Patch::open(File::open(put(&dir, "odd.xdelta", bytes)).unwrap()).map(|_| ());
        // Instruction codes of the patch's own, a window that copies from the result, a way
        // of packing that is not known.
        let mut own_codes = patch.clone();
        own_codes[4] = HAS_CODES;
        assert!(matches!(open(&own_codes), Err(Error::Unsupported(_))));
        let mut from_result = patch.clone();
        from_result[5] = FROM_RESULT | HAS_SUM;
        assert!(matches!(open(&from_result), Err(Error::Unsupported(_))));
        let mut packed = patch[..4].to_vec();
        packed.extend([HAS_PACKING, 77]);
        packed.extend(&patch[5..]);
        assert!(matches!(open(&packed), Err(Error::Unsupported(_))));
        // Flags that mean nothing, a later version, lists said to be packed in a patch that
        // names no way of packing.
        let mut flags = patch.clone();
        flags[4] = 0x10;
        assert!(matches!(open(&flags), Err(Error::Damaged(_))));
        let mut version = patch.clone();
        version[3] = 1;
        assert!(matches!(open(&version), Err(Error::Damaged(_))));
        // The byte after the window's size, which is the 13th of this patch.
        let mut said_packed = patch.clone();
        assert_eq!(said_packed[12], 0);
        said_packed[12] = 1;
        assert!(matches!(patched(&game_path, &put(&dir, "said.xdelta", &said_packed)), Err(Error::Damaged(_))));
        // Nothing after the first bytes.
        assert!(matches!(open(&patch[..5]), Err(Error::Damaged(_))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copies_may_repeat_what_the_window_is_writing() {
        // A window without the game: "ab", then ten bytes copied from two back.
        let mut patch = vec![MAGIC[0], MAGIC[1], MAGIC[2], 0, 0, 0];
        let fresh = b"ab";
        let instructions = [1 + 2, 19 + 10 - 3];
        let places = [0];
        let body = [&[12, 0, 2, 2, 1][..], fresh, &instructions, &places].concat();
        patch.push(body.len() as u8);
        patch.extend(body);
        let dir = scratch("vcdiff-repeat");
        let path = put(&dir, "repeat.xdelta", &patch);
        let game = put(&dir, "game.iso", b"");
        assert_eq!(patched(&game, &path).unwrap(), b"abababababab");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
