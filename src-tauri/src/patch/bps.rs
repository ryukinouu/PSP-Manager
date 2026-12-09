//! BPS patches, as Floating IPS (Flips) and beat write them: a list of actions that make the
//! patched image from start to end, each taking bytes from the game at the same place, from
//! the patch, from another place in the game, or from what was made before.
//!
//! A patch ends with three CRC-32 checksums: of the game it was made from, of the image it
//! makes, and of the patch itself. All three are checked: the patch when it is opened, the
//! game before anything is made (the whole game is read for it), and what was made before it
//! is put in place.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use super::{Error, Source};

pub const MAGIC: &[u8; 4] = b"BPS1";
/// The three checksums at the end of a patch.
const FOOTER: u64 = 12;
/// How much of the patched image is made at a time.
const STEP: usize = 1024 * 1024;
/// How much of what was made before is kept at hand for copies from it. A copy from further
/// back reads it again from the file the image is being written to. The tests keep little, so
/// that they reach that file with small images.
const KEPT: usize = if cfg!(test) { 4096 } else { 16 * 1024 * 1024 };

#[cfg(test)]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// The four kinds of action, by their number in the patch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    /// Bytes of the game at the place being made.
    SourceRead,
    /// Bytes that are in the patch.
    TargetRead,
    /// Bytes of the game from elsewhere.
    SourceCopy,
    /// Bytes of what was made before.
    TargetCopy,
}

pub struct Patch {
    file: BufReader<File>,
    /// Where in the patch file the reading is, and where its actions start and end.
    pos: u64,
    start: u64,
    end: u64,
    source_size: u64,
    target_size: u64,
    source_crc: u32,
    target_crc: u32,
    /// How much of the image is made, and what is left of the action being carried out.
    made: u64,
    action: Option<(Action, u64)>,
    /// Where the next byte of a copy from the game, and of one from what was made, comes from.
    source_at: u64,
    target_at: u64,
    crc: flate2::Crc,
    /// The last of what was made before the stretch being made: it ends where that starts.
    kept: Vec<u8>,
    /// The file the patched image is being written to, for copies from further back.
    back: Option<File>,
}

impl Patch {
    fn byte(&mut self) -> Result<u8, Error> {
        let mut byte = [0u8];
        self.file.read_exact(&mut byte).map_err(Error::reading)?;
        self.pos += 1;
        Ok(byte[0])
    }

    /// A number as BPS writes it: seven bits a byte, the lowest first, and the last byte marked
    /// by its top bit. Each byte after the first also counts one more of its place, so that no
    /// number can be written in two ways.
    fn number(&mut self) -> Result<u64, Error> {
        const LARGE: Error = Error::Damaged("a number is too large");
        let (mut value, mut shift) = (0u64, 1u64);
        loop {
            let byte = self.byte()?;
            value = ((byte & 0x7f) as u64).checked_mul(shift).and_then(|part| value.checked_add(part)).ok_or(LARGE)?;
            if byte & 0x80 != 0 {
                return Ok(value);
            }
            shift = shift.checked_mul(128).ok_or(LARGE)?;
            value = value.checked_add(shift).ok_or(LARGE)?;
        }
    }

    /// Reads the patch's head and its checksums, and checks the patch against its own.
    pub fn open(file: File) -> Result<Patch, Error> {
        let len = file.metadata().map_err(Error::Io)?.len();
        let mut patch = Patch {
            file: BufReader::with_capacity(256 * 1024, file),
            pos: 0,
            start: 0,
            end: 0,
            source_size: 0,
            target_size: 0,
            source_crc: 0,
            target_crc: 0,
            made: 0,
            action: None,
            source_at: 0,
            target_at: 0,
            crc: flate2::Crc::new(),
            kept: Vec::new(),
            back: None,
        };
        if len < MAGIC.len() as u64 + 3 + FOOTER {
            return Err(Error::Damaged("the patch ends too early"));
        }
        // The checksum of the patch covers everything but itself.
        patch.go_to(0)?;
        let mut crc = flate2::Crc::new();
        let mut buffer = vec![0u8; 256 * 1024];
        let mut left = len - 4;
        while left > 0 {
            let n = buffer.len().min(left as usize);
            patch.file.read_exact(&mut buffer[..n]).map_err(Error::reading)?;
            crc.update(&buffer[..n]);
            left -= n as u64;
        }
        let mut footer = [0u8; FOOTER as usize];
        patch.go_to(len - FOOTER)?;
        patch.file.read_exact(&mut footer).map_err(Error::reading)?;
        let word = |at: usize| u32::from_le_bytes([footer[at], footer[at + 1], footer[at + 2], footer[at + 3]]);
        if crc.sum() != word(8) {
            return Err(Error::Damaged("the patch's own checksum does not match"));
        }
        (patch.source_crc, patch.target_crc) = (word(0), word(4));

        patch.go_to(0)?;
        let mut magic = [0u8; 4];
        patch.file.read_exact(&mut magic).map_err(Error::reading)?;
        patch.pos = 4;
        if &magic != MAGIC {
            return Err(Error::Damaged("it does not start as a BPS patch does"));
        }
        patch.source_size = patch.number()?;
        patch.target_size = patch.number()?;
        // Notes of the patch's maker, which nothing here needs.
        let notes = patch.number()?;
        patch.end = len - FOOTER;
        if patch.pos.checked_add(notes).is_none_or(|start| start > patch.end) {
            return Err(Error::Damaged("the patch ends too early"));
        }
        patch.start = patch.pos + notes;
        patch.rewind()?;
        Ok(patch)
    }

    fn go_to(&mut self, at: u64) -> Result<(), Error> {
        self.file.seek(SeekFrom::Start(at)).map_err(Error::Io)?;
        self.pos = at;
        Ok(())
    }

    /// Back to the first action, with nothing made.
    pub fn rewind(&mut self) -> Result<(), Error> {
        self.go_to(self.start)?;
        (self.made, self.action, self.source_at, self.target_at) = (0, None, 0, 0);
        self.crc = flate2::Crc::new();
        self.kept.clear();
        Ok(())
    }

    pub fn size(&self) -> u64 {
        self.target_size
    }

    /// The file the patched image is being written to, for copies from what was made long
    /// before. Without it such a copy cannot be made.
    pub fn read_back(&mut self, file: File) {
        self.back = Some(file);
    }

    /// Whether the patch is for this game: its size, and the checksum of all of it.
    pub fn fit(&mut self, source: &mut Source) -> Result<u64, Error> {
        let size = source.size();
        if size != self.source_size && size != self.target_size {
            return Err(Error::Mismatch);
        }
        let crc = source.crc32().map_err(Error::Io)?;
        if size == self.source_size && crc == self.source_crc {
            self.rewind()?;
            return Ok(self.target_size);
        }
        // The game the patch makes, given to it again.
        Err(if size == self.target_size && crc == self.target_crc { Error::Applied } else { Error::Mismatch })
    }

    /// Appends the bytes of what was made at `at..at + len`, all before `stretch` (where the
    /// stretch being made starts), to `out`.
    fn made_before(&mut self, at: u64, len: u64, stretch: u64, out: &mut Vec<u8>) -> Result<(), Error> {
        let kept_from = stretch - self.kept.len() as u64;
        let mut at = at;
        let end = at + len;
        if at < kept_from {
            let upto = end.min(kept_from);
            let back = self.back.as_mut().ok_or_else(|| Error::Io(std::io::Error::other("what was made before cannot be read again")))?;
            let from = out.len();
            out.resize(from + (upto - at) as usize, 0);
            back.seek(SeekFrom::Start(at)).and_then(|_| back.read_exact(&mut out[from..])).map_err(Error::Io)?;
            at = upto;
        }
        if at < end {
            out.extend_from_slice(&self.kept[(at - kept_from) as usize..(end - kept_from) as usize]);
        }
        Ok(())
    }

    /// Makes the next stretch of the patched image into `out`; false when the image is whole
    /// and has the checksum the patch gives it.
    pub fn next(&mut self, source: &mut Source, out: &mut Vec<u8>) -> Result<bool, Error> {
        out.clear();
        let stretch = self.made;
        while out.len() < STEP {
            let (action, left) = match self.action {
                Some(action) => action,
                None if self.pos >= self.end => break,
                None => {
                    let data = self.number()?;
                    let action = [Action::SourceRead, Action::TargetRead, Action::SourceCopy, Action::TargetCopy][(data & 3) as usize];
                    let len = (data >> 2) + 1;
                    if self.made + (out.len() as u64) + len > self.target_size {
                        return Err(Error::Damaged("the patch makes more than it says"));
                    }
                    if matches!(action, Action::SourceCopy | Action::TargetCopy) {
                        // Where the copy starts, as a step forwards or backwards from where
                        // the last copy of its kind ended.
                        let step = self.number()?;
                        let (at, from) = if action == Action::SourceCopy { (&mut self.source_at, source.size()) } else { (&mut self.target_at, 0) };
                        *at = if step & 1 == 0 { at.checked_add(step >> 1) } else { at.checked_sub(step >> 1) }.ok_or(Error::Damaged("a copy is from before the start"))?;
                        if action == Action::SourceCopy && *at >= from {
                            return Err(Error::Damaged("a copy is from past the end of the game"));
                        }
                    }
                    if self.pos > self.end {
                        return Err(Error::Damaged("the patch ends too early"));
                    }
                    (action, len)
                }
            };
            let here = stretch + out.len() as u64;
            let take = left.min((STEP - out.len()) as u64);
            match action {
                Action::SourceRead => source.read(here, take as usize, out).map_err(|_| Error::Damaged("the patch reads past the end of the game"))?,
                Action::TargetRead => {
                    if self.pos + take > self.end {
                        return Err(Error::Damaged("the patch ends too early"));
                    }
                    let from = out.len();
                    out.resize(from + take as usize, 0);
                    self.file.read_exact(&mut out[from..]).map_err(Error::reading)?;
                    self.pos += take;
                }
                Action::SourceCopy => {
                    source.read(self.source_at, take as usize, out).map_err(|_| Error::Damaged("a copy is from past the end of the game"))?;
                    self.source_at += take;
                }
                Action::TargetCopy => {
                    if self.target_at >= here {
                        return Err(Error::Damaged("a copy is from what is not made yet"));
                    }
                    let mut left = take;
                    if self.target_at < stretch {
                        // From before this stretch.
                        let part = left.min(stretch - self.target_at);
                        self.made_before(self.target_at, part, stretch, out)?;
                        self.target_at += part;
                        left -= part;
                    }
                    // From this stretch, maybe up to the byte being made: then the bytes
                    // repeat, and go one at a time.
                    if left > 0 {
                        let from = (self.target_at - stretch) as usize;
                        for at in from..from + left as usize {
                            let byte = out[at];
                            out.push(byte);
                        }
                        self.target_at += left;
                    }
                }
            }
            self.action = (left > take).then_some((action, left - take));
        }
        if out.is_empty() {
            if self.made != self.target_size {
                return Err(Error::Damaged("the patch makes less than it says"));
            }
            // A patch whose own checksum matched, applied to the game it was made from, makes
            // what it should; this is the last word on it all the same.
            return if self.crc.sum() == self.target_crc { Ok(false) } else { Err(Error::Mismatch) };
        }
        self.made += out.len() as u64;
        self.crc.update(out);
        self.kept.extend_from_slice(out);
        if self.kept.len() > 2 * KEPT {
            self.kept.drain(..self.kept.len() - KEPT);
        }
        Ok(true)
    }
}

/// BPS patches written here, for the tests: the actions are given, the rest is worked out.
#[cfg(test)]
pub mod make {
    use super::*;

    /// An action for `patch`: what kind, how many bytes, and for a copy the place it is from
    /// (in the game or in what was made); for a `TargetRead` the bytes.
    pub enum Do {
        Same(u64),
        New(Vec<u8>),
        Game { at: u64, len: u64 },
        Made { at: u64, len: u64 },
    }

    pub fn number(mut value: u64, out: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte | 0x80);
                return;
            }
            out.push(byte);
            value -= 1;
        }
    }

    /// The patch that makes `target` from `source` with these actions, as Flips would write
    /// it (with `notes` as its maker's notes).
    pub fn patch(source: &[u8], target: &[u8], actions: &[Do], notes: &[u8]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for value in [source.len() as u64, target.len() as u64, notes.len() as u64] {
            number(value, &mut out);
        }
        out.extend_from_slice(notes);
        let (mut source_at, mut target_at) = (0i64, 0i64);
        fn step(at: u64, last: &mut i64, out: &mut Vec<u8>) {
            let delta = at as i64 - *last;
            number((delta.unsigned_abs() << 1) | u64::from(delta < 0), out);
            *last = at as i64;
        }
        for action in actions {
            match action {
                Do::Same(len) => number((len - 1) << 2, &mut out),
                Do::New(bytes) => {
                    number(((bytes.len() as u64 - 1) << 2) | 1, &mut out);
                    out.extend_from_slice(bytes);
                }
                Do::Game { at, len } => {
                    number(((len - 1) << 2) | 2, &mut out);
                    step(*at, &mut source_at, &mut out);
                    source_at += *len as i64;
                }
                Do::Made { at, len } => {
                    number(((len - 1) << 2) | 3, &mut out);
                    step(*at, &mut target_at, &mut out);
                    target_at += *len as i64;
                }
            }
        }
        out.extend(crc32(source).to_le_bytes());
        out.extend(crc32(target).to_le_bytes());
        let own = crc32(&out);
        out.extend(own.to_le_bytes());
        out
    }

    /// What the actions make of `source`, worked out plainly, to check `patch` against.
    pub fn result(source: &[u8], actions: &[Do]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        for action in actions {
            match action {
                Do::Same(len) => {
                    let at = out.len();
                    out.extend_from_slice(&source[at..at + *len as usize]);
                }
                Do::New(bytes) => out.extend_from_slice(bytes),
                Do::Game { at, len } => out.extend_from_slice(&source[*at as usize..(*at + *len) as usize]),
                Do::Made { at, len } => {
                    for n in 0..*len as usize {
                        let byte = out[*at as usize + n];
                        out.push(byte);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::make::{number, patch, result, Do};
    use super::*;
    use crate::fixtures::{self, noise};
    use crate::patch::patched;
    use crate::testkit::{cso, put, scratch};

    /// A translation as a BPS patch made by Flips has it: most of the game where it was, a
    /// file that moved, new text, text repeated from just before and from far back, and a
    /// file added at the end.
    fn translation(game: &[u8]) -> Vec<Do> {
        let len = game.len() as u64;
        vec![
            Do::Same(300_000),
            Do::Game { at: 700_000, len: 6000 },
            Do::New(b"Lumen Drift, in English. ".to_vec()),
            Do::Made { at: 306_000, len: 25 * 40 },
            Do::Made { at: 5000, len: 20_000 },
            Do::Same(1),
            Do::Game { at: 100, len: 3 },
            Do::Same(len - 327_029 - 50_000),
            Do::Game { at: 60_000, len: 50_000 },
            Do::New(noise(77, 3000)),
            Do::Made { at: 299_000, len: 9000 },
        ]
    }

    #[test]
    fn numbers_are_written_one_way_only() {
        let dir = scratch("bps-number");
        for value in [0u64, 1, 127, 128, 129, 16_511, 16_512, 1 << 40, u64::MAX >> 8] {
            let mut bytes = Vec::new();
            number(value, &mut bytes);
            let path = put(&dir, "n.bin", &bytes);
            let mut patch = Patch::open_raw(&path);
            assert_eq!(patch.number().unwrap(), value, "{value}");
        }
        // Too large for any file, and a number that never ends.
        let path = put(&dir, "n.bin", &[0x7f; 12]);
        assert!(matches!(Patch::open_raw(&path).number(), Err(Error::Damaged(_))));
        std::fs::remove_dir_all(dir).unwrap();
        let mut bytes = Vec::new();
        number(128, &mut bytes);
        assert_eq!(bytes, [0x00, 0x80], "128 is 0 with one more of the second place");
    }

    impl Patch {
        /// A file read as a patch's bytes, without its head, for the tests of numbers.
        fn open_raw(path: &std::path::Path) -> Patch {
            let file = File::open(path).unwrap();
            let len = file.metadata().unwrap().len();
            Patch {
                file: BufReader::new(file),
                pos: 0,
                start: 0,
                end: len,
                source_size: 0,
                target_size: 0,
                source_crc: 0,
                target_crc: 0,
                made: 0,
                action: None,
                source_at: 0,
                target_at: 0,
                crc: flate2::Crc::new(),
                kept: Vec::new(),
                back: None,
            }
        }
    }

    #[test]
    fn a_patch_makes_the_image_it_was_made_for() {
        let dir = scratch("bps-apply");
        let game = fixtures::before();
        let actions = translation(&game);
        let wanted = result(&game, &actions);
        assert_eq!(wanted.len(), game.len() + 12_000);
        let bytes = patch(&game, &wanted, &actions, b"<notes>made up</notes>");
        let path = put(&dir, "english.bps", &bytes);
        let game_path = put(&dir, "game.iso", &game);
        assert!(patched(&game_path, &path).unwrap() == wanted);
        // A packed game is patched as the image it holds.
        let packed = put(&dir, "game.cso", &cso(&game));
        assert!(patched(&packed, &path).unwrap() == wanted);
        // The game is as it was.
        assert!(std::fs::read(&game_path).unwrap() == game);

        // Actions longer than a stretch, a copy that repeats one byte over a whole stretch,
        // and a copy that runs from what was made before into what is being made.
        let long = vec![
            Do::Same(5),
            Do::Made { at: 4, len: 2 * STEP as u64 + 17 },
            Do::Game { at: 9, len: STEP as u64 + 3 },
            Do::Made { at: STEP as u64 - 10, len: 3 * STEP as u64 },
            Do::New(vec![7; STEP + 1]),
        ];
        let wanted = result(&game, &long);
        let path = put(&dir, "long.bps", &patch(&game, &wanted, &long, b""));
        assert!(patched(&game_path, &path).unwrap() == wanted);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_for_another_game_is_refused() {
        let dir = scratch("bps-other");
        let game = fixtures::before();
        let actions = translation(&game);
        let wanted = result(&game, &actions);
        let path = put(&dir, "english.bps", &patch(&game, &wanted, &actions, b""));
        // Another version of the game: one byte differs, anywhere, even where the patch does
        // not read. Or it is shorter, or longer.
        let mut other = game.clone();
        other[1_000_000] ^= 1;
        let other = put(&dir, "other.iso", &other);
        let short = put(&dir, "short.iso", &game[..game.len() - 2048]);
        let long = put(&dir, "long.iso", &[&game[..], &[0; 2048]].concat());
        for game in [&other, &short, &long] {
            assert!(matches!(patched(game, &path), Err(Error::Mismatch)), "{}", game.display());
        }
        // The game the patch makes: it has the patch already.
        let done = put(&dir, "done.iso", &wanted);
        assert!(matches!(patched(&done, &path), Err(Error::Applied)));
        // And the patch for one of the same size as the game.
        let same_size = vec![Do::Same(1000), Do::New(b"X".to_vec()), Do::Same(game.len() as u64 - 1001)];
        let wanted = result(&game, &same_size);
        let path = put(&dir, "fix.bps", &patch(&game, &wanted, &same_size, b""));
        let done = put(&dir, "done.iso", &wanted);
        assert!(matches!(patched(&done, &path), Err(Error::Applied)));
        let game_path = put(&dir, "game.iso", &game);
        assert!(patched(&game_path, &path).unwrap() == wanted);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_that_is_cut_off_or_changed_is_refused() {
        let dir = scratch("bps-cut");
        let game = fixtures::before();
        let game_path = put(&dir, "game.iso", &game);
        let actions = translation(&game);
        let wanted = result(&game, &actions);
        let whole = patch(&game, &wanted, &actions, b"notes");
        for len in [0, 3, 4, 10, 18, 40, whole.len() / 2, whole.len() - 1] {
            // Cut in its first four bytes, it is not known for a BPS patch any more.
            let cut = put(&dir, "cut.bps", &whole[..len]);
            assert!(matches!(patched(&game_path, &cut), Err(Error::Damaged(_)) | Err(Error::Unsupported(_))), "cut to {len}");
        }
        // A byte changed anywhere: the patch's own checksum says so.
        for at in (0..whole.len()).step_by(whole.len() / 60 + 1) {
            let mut changed = whole.clone();
            changed[at] ^= 0x10;
            let changed = put(&dir, "changed.bps", &changed);
            let refused = patched(&game_path, &changed);
            assert!(matches!(refused, Err(Error::Damaged(_))) || (at < 4 && matches!(refused, Err(Error::Unsupported(_)))), "byte {at}");
        }
        // Patches that are whole but say impossible things: they are damaged, never a crash.
        // Each says it makes this many bytes.
        let odd: [(&str, Vec<Do>, usize); 5] = [
            ("reads past the game", vec![Do::Same(game.len() as u64 + 10)], game.len() + 10),
            ("copies from past the game", vec![Do::Game { at: game.len() as u64 + 5, len: 3 }], 3),
            ("copies from what is not made", vec![Do::New(b"ab".to_vec()), Do::Made { at: 2, len: 4 }], 6),
            ("makes less", vec![Do::Same(10)], 60),
            ("makes more", vec![Do::Same(10), Do::New(vec![1; 60])], 60),
        ];
        for (what, actions, len) in odd {
            let path = put(&dir, "odd.bps", &patch(&game, &vec![0; len], &actions, b""));
            assert!(matches!(patched(&game_path, &path), Err(Error::Damaged(_))), "{what}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
