//! PPF patches ("PlayStation Patch File"), versions 1 to 3, as MakePPF writes them: a list of
//! places in the game's image, each with up to 255 bytes to write there. The image keeps its
//! size.
//!
//! What a patch brings to tell that it is applied to the right game is used: the image's size
//! (version 2), a piece of the game as its maker had it (versions 2 and 3), and the bytes
//! each change replaces (version 3, where the maker asked for "undo data"). ApplyPPF asks
//! whether to go on when they do not match; this app does not go on.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use super::{Error, Source};

/// Where the piece is that a patch keeps of the game it was made from, for an image of
/// 2048-byte sectors and for one of another make (the patch says which), and how long it is.
const PIECE_AT: u64 = 0x9320;
const PIECE_AT_GI: u64 = 0x80a0;
const PIECE: usize = 1024;
/// The marks around the text a patch can carry at its end.
const TEXT_START: &[u8] = b"@BEGIN_FILE_ID.DIZ";
const TEXT_END: &[u8] = b"@END_FILE_ID.DIZ";
/// How much of the patched image is made at a time.
const STEP: u64 = 1024 * 1024;
/// How many changes are compared with the game before anything is written, where a patch
/// says what each one replaces. All of them are compared as the patch is applied. Not more,
/// because each can cost a read from a slow memory stick.
const TRIED: usize = 500;

/// One change: where in the image, how many bytes, and where in the patch file they are.
#[derive(Clone, Copy)]
struct Change {
    at: u64,
    len: u8,
    data: u64,
}

pub struct Patch {
    file: BufReader<File>,
    /// Where in the patch file the reading is.
    pos: u64,
    /// The size the game's image has to have.
    size: Option<u64>,
    /// The piece of the game, and where in the image it is.
    piece: Option<(u64, Vec<u8>)>,
    /// After each change's bytes come the bytes it replaces.
    undo: bool,
    /// The changes by their place in the image.
    changes: Vec<Change>,
    /// How far into the image they reach.
    reach: u64,
    /// How far the patched image is made.
    at: u64,
}

impl Patch {
    fn read_at(&mut self, pos: u64, bytes: &mut [u8]) -> Result<(), Error> {
        // Mostly the next bytes, or ones near them: those are already read.
        self.file.seek_relative(pos as i64 - self.pos as i64).map_err(Error::Io)?;
        self.pos = pos;
        self.file.read_exact(bytes).map_err(Error::reading)?;
        self.pos += bytes.len() as u64;
        Ok(())
    }

    /// Reads the patch through once, without the bytes of its changes.
    pub fn open(mut file: File) -> Result<Patch, Error> {
        let len = file.metadata().map_err(Error::Io)?.len();
        file.seek(SeekFrom::Start(0)).map_err(Error::Io)?;
        let mut patch = Patch { file: BufReader::with_capacity(256 * 1024, file), pos: 0, size: None, piece: None, undo: false, changes: Vec::new(), reach: 0, at: 0 };
        // The kind, the way of packing (never used) and a line about the patch: 56 bytes.
        let mut head = [0u8; 60];
        patch.read_at(0, &mut head[..56])?;
        let version = head[3];
        if &head[..3] != b"PPF" || !matches!(version, b'1' | b'2' | b'3') {
            return Err(Error::Damaged("it does not start as a PPF patch does"));
        }
        let mut start = 56;
        if version >= b'2' {
            patch.read_at(56, &mut head[56..])?;
            start = 60;
        }
        let mut piece_at = None;
        if version == b'2' {
            patch.size = Some(u32::from_le_bytes([head[56], head[57], head[58], head[59]]) as u64);
            piece_at = Some(PIECE_AT);
        } else if version == b'3' {
            patch.undo = head[58] != 0;
            piece_at = (head[57] != 0).then_some(if head[56] != 0 { PIECE_AT_GI } else { PIECE_AT });
        }
        if let Some(at) = piece_at {
            let mut piece = vec![0u8; PIECE];
            patch.read_at(60, &mut piece)?;
            patch.piece = Some((at, piece));
            start = 60 + PIECE as u64;
        }
        // A text at the end, if there is one: its length is the last thing in the file,
        // behind the mark that ends it.
        let mut end = len;
        let count = match version {
            b'2' => 4,
            b'3' => 2,
            _ => 0,
        };
        let tail = (TEXT_END.len() + count) as u64;
        if count != 0 && len >= start + TEXT_START.len() as u64 + tail {
            let mut bytes = [0u8; 20];
            let bytes = &mut bytes[..tail as usize];
            patch.read_at(len - tail, bytes)?;
            if bytes.starts_with(TEXT_END) {
                let text = bytes[TEXT_END.len()..].iter().rev().fold(0u64, |value, byte| (value << 8) | *byte as u64);
                end = len.checked_sub(TEXT_START.len() as u64 + text + tail).filter(|end| *end >= start).ok_or(Error::Damaged("the text at its end is longer than the file"))?;
            }
        }
        // The changes: a place (four bytes, eight in version 3), a count, and the bytes.
        let place = if version == b'3' { 8 } else { 4 };
        let mut pos = start;
        while pos < end {
            let mut bytes = [0u8; 9];
            if pos + place as u64 + 1 > end {
                return Err(Error::Damaged("the patch ends too early"));
            }
            patch.read_at(pos, &mut bytes[..place + 1])?;
            let at = bytes[..place].iter().rev().fold(0u64, |value, byte| (value << 8) | *byte as u64);
            let count = bytes[place];
            let data = pos + place as u64 + 1;
            pos = data + count as u64 * if patch.undo { 2 } else { 1 };
            let reach = at.checked_add(count as u64).ok_or(Error::Damaged("a change is at a place no file has"))?;
            if pos > end {
                return Err(Error::Damaged("the patch ends too early"));
            }
            if count != 0 {
                patch.changes.push(Change { at, len: count, data });
                patch.reach = patch.reach.max(reach);
            }
        }
        if patch.changes.is_empty() {
            return Err(Error::Damaged("it changes nothing"));
        }
        // Kept in the order of the patch among changes at one place.
        patch.changes.sort_by_key(|change| change.at);
        Ok(patch)
    }

    pub fn checked(&self) -> bool {
        self.size.is_some() || self.piece.is_some() || self.undo
    }

    /// Whether the patch fits the game, by all it brings to tell.
    pub fn fit(&mut self, source: &mut Source) -> Result<u64, Error> {
        // MakePPF only makes patches between images of one size, so a change past the end of
        // the game is for a larger one.
        if self.size.is_some_and(|size| size != source.size()) || self.reach > source.size() {
            return Err(Error::Mismatch);
        }
        let mut found = Vec::new();
        if let Some((at, piece)) = &self.piece {
            if at + PIECE as u64 > source.size() {
                return Err(Error::Mismatch);
            }
            source.read(*at, PIECE, &mut found).map_err(Error::Io)?;
            if found != *piece {
                return Err(Error::Mismatch);
            }
        }
        if self.undo {
            // What each change replaces has to be what the game has there. If the game has
            // what the changes write instead, the patch was applied to it before.
            let (mut fits, mut applied) = (true, true);
            let mut bytes = [0u8; 510];
            for change in self.changes.iter().take(TRIED).copied().collect::<Vec<_>>() {
                let len = change.len as usize;
                self.read_at(change.data, &mut bytes[..len * 2])?;
                found.clear();
                source.read(change.at, len, &mut found).map_err(Error::Io)?;
                fits &= found == bytes[len..len * 2];
                applied &= found == bytes[..len];
            }
            if !fits {
                return Err(if applied { Error::Applied } else { Error::Mismatch });
            }
        }
        self.at = 0;
        Ok(source.size())
    }

    /// Makes the next stretch of the patched image into `out`; false when the image is whole.
    pub fn next(&mut self, source: &mut Source, out: &mut Vec<u8>) -> Result<bool, Error> {
        out.clear();
        let from = self.at;
        if from >= source.size() {
            return Ok(false);
        }
        let to = from + STEP.min(source.size() - from);
        source.read(from, (to - from) as usize, out).map_err(Error::Io)?;
        // The changes that touch this stretch, in the order the patch has them: where two
        // write the same byte, the later one stays.
        let first = self.changes.partition_point(|change| change.at.saturating_add(u8::MAX as u64) <= from);
        let mut here: Vec<Change> = self.changes[first..].iter().take_while(|change| change.at < to).filter(|change| change.at.saturating_add(change.len as u64) > from).copied().collect();
        here.sort_by_key(|change| change.data);
        let game = (self.undo && !here.is_empty()).then(|| out.clone());
        let mut bytes = [0u8; 510];
        for change in here {
            let len = change.len as usize;
            let stored = if self.undo { len * 2 } else { len };
            self.read_at(change.data, &mut bytes[..stored])?;
            // The part of the change that is in this stretch, counted in the change and in
            // the stretch.
            let (start, end) = (change.at.max(from), change.at.saturating_add(len as u64).min(to));
            let (a, b) = ((start - change.at) as usize, (end - change.at) as usize);
            let (x, y) = ((start - from) as usize, (end - from) as usize);
            if game.as_ref().is_some_and(|game| game[x..y] != bytes[len + a..len + b]) {
                return Err(Error::Mismatch);
            }
            out[x..y].copy_from_slice(&bytes[a..b]);
        }
        self.at = to;
        Ok(true)
    }
}

/// PPF patches written here, for the tests: what MakePPF would write for these two images.
#[cfg(test)]
pub mod make {
    use super::*;

    /// Where `after` differs from `before`, as (place, new bytes, old bytes), cut where MakePPF
    /// cuts: at 255 bytes.
    pub fn changes(before: &[u8], after: &[u8]) -> Vec<(u64, Vec<u8>, Vec<u8>)> {
        assert_eq!(before.len(), after.len(), "a PPF patch is between images of one size");
        let mut changes = Vec::new();
        let mut at = 0;
        while at < before.len() {
            if before[at] == after[at] {
                at += 1;
                continue;
            }
            let mut end = at;
            while end < before.len() && end - at < 255 && before[end] != after[end] {
                end += 1;
            }
            changes.push((at as u64, after[at..end].to_vec(), before[at..end].to_vec()));
            at = end;
        }
        changes
    }

    fn head(version: u8, about: &str) -> Vec<u8> {
        let mut out = format!("PPF{version}0").into_bytes();
        out.push(version - 1);
        let mut line = about.as_bytes().to_vec();
        line.resize(50, b' ');
        out.extend(line);
        out
    }

    fn text(out: &mut Vec<u8>, text: Option<&str>, count: usize) {
        if let Some(text) = text {
            out.extend(TEXT_START);
            out.extend(text.as_bytes());
            out.extend(TEXT_END);
            out.extend(&(text.len() as u32).to_le_bytes()[..count]);
        }
    }

    pub fn ppf1(changes: &[(u64, Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut out = head(1, "A patch of version 1");
        for (at, new, _) in changes {
            out.extend((*at as u32).to_le_bytes());
            out.push(new.len() as u8);
            out.extend(new);
        }
        out
    }

    pub fn ppf2(before: &[u8], changes: &[(u64, Vec<u8>, Vec<u8>)], about: Option<&str>) -> Vec<u8> {
        let mut out = head(2, "A patch of version 2");
        out.extend((before.len() as u32).to_le_bytes());
        out.extend(&before[PIECE_AT as usize..PIECE_AT as usize + PIECE]);
        for (at, new, _) in changes {
            out.extend((*at as u32).to_le_bytes());
            out.push(new.len() as u8);
            out.extend(new);
        }
        text(&mut out, about, 4);
        out
    }

    pub fn ppf3(before: &[u8], changes: &[(u64, Vec<u8>, Vec<u8>)], piece: bool, undo: bool, about: Option<&str>) -> Vec<u8> {
        let mut out = head(3, "A patch of version 3");
        out.extend([0, piece as u8, undo as u8, 0]);
        if piece {
            out.extend(&before[PIECE_AT as usize..PIECE_AT as usize + PIECE]);
        }
        for (at, new, old) in changes {
            out.extend(at.to_le_bytes());
            out.push(new.len() as u8);
            out.extend(new);
            if undo {
                out.extend(old);
            }
        }
        text(&mut out, about, 2);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::make::{changes, ppf1, ppf2, ppf3};
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::patch::patched;
    use crate::testkit::{cso, put, scratch};

    fn open(path: &std::path::Path) -> Result<Patch, Error> {
        Patch::open(File::open(path).unwrap())
    }

    #[test]
    fn patches_made_by_makeppf_give_the_image_they_were_made_for() {
        let dir = scratch("ppf-real");
        let before = put(&dir, "before.iso", &fixtures::before());
        let after = fixtures::after_in_place();
        // How each was made is in fixtures/make.sh: with the piece of the game for
        // checking, with what each change replaces, with neither, and with a text at its end.
        for (name, piece, undo) in [("plain.ppf", true, false), ("undo.ppf", true, true), ("no-check.ppf", false, false), ("text.ppf", true, true)] {
            let path = fixture(&format!("patch/{name}"));
            let patch = open(&path).unwrap();
            assert_eq!((patch.piece.is_some(), patch.undo, patch.size), (piece, undo, None), "{name}");
            assert_eq!(patch.checked(), piece || undo, "{name}");
            assert_eq!(patch.changes.len(), changes(&fixtures::before(), &after).len(), "{name}");
            assert!(patched(&before, &path).unwrap() == after, "{name} makes another image");
        }
        assert!(std::fs::read(&before).unwrap() == fixtures::before(), "the game is as it was");
        // A packed game is patched as the image it holds.
        let packed = put(&dir, "before.cso", &cso(&fixtures::before()));
        assert!(patched(&packed, &fixture("patch/undo.ppf")).unwrap() == after);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_version_is_read() {
        let dir = scratch("ppf-versions");
        let (before, after) = (fixtures::before(), fixtures::after_in_place());
        let game = put(&dir, "before.iso", &before);
        let list = changes(&before, &after);
        assert!(list.len() > 50 && list.iter().any(|(_, new, _)| new.len() == 255));
        let patches = [
            ("1.ppf", ppf1(&list), false),
            ("2.ppf", ppf2(&before, &list, None), true),
            ("2-text.ppf", ppf2(&before, &list, Some("A text\r\nof two lines")), true),
            ("3.ppf", ppf3(&before, &list, false, false, None), false),
            ("3-piece.ppf", ppf3(&before, &list, true, false, Some("About this patch")), true),
            ("3-undo.ppf", ppf3(&before, &list, false, true, Some("x")), true),
            ("3-both.ppf", ppf3(&before, &list, true, true, None), true),
        ];
        for (name, bytes, checked) in &patches {
            let path = put(&dir, name, bytes);
            assert_eq!(open(&path).unwrap().checked(), *checked, "{name}");
            assert!(patched(&game, &path).unwrap() == after, "{name}");
        }
        // The same bytes as the patch MakePPF made of these images, but for its line of text.
        let real = fixtures::read("patch/undo.ppf");
        assert!(real[56..] == ppf3(&before, &list, true, true, None)[56..]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_for_another_game_is_refused() {
        let dir = scratch("ppf-other");
        let (before, after) = (fixtures::before(), fixtures::after_in_place());
        let list = changes(&before, &after);
        // Another version of the game: it differs in the piece the patches keep, ...
        let mut other = before.clone();
        other[PIECE_AT as usize + 300] ^= 1;
        let other = put(&dir, "other.iso", &other);
        // ... or only where one of the last changes is, ...
        let mut late = before.clone();
        late[list.last().unwrap().0 as usize] ^= 0x80;
        let late = put(&dir, "late.iso", &late);
        // ... or it is longer or shorter.
        let longer = put(&dir, "longer.iso", &[&before[..], &[0u8; 2048]].concat());
        let shorter = put(&dir, "shorter.iso", &before[..1_000_000]);
        let patched_game = put(&dir, "after.iso", &after);

        let with_piece = put(&dir, "piece.ppf", &ppf3(&before, &list, true, false, None));
        let with_undo = put(&dir, "undo.ppf", &ppf3(&before, &list, false, true, None));
        let with_size = put(&dir, "size.ppf", &ppf2(&before, &list, None));
        let with_nothing = put(&dir, "nothing.ppf", &ppf1(&list));
        let refused = |game: &std::path::Path, patch: &std::path::Path| matches!(patched(game, patch), Err(Error::Mismatch));
        assert!(refused(&other, &with_piece) && refused(&other, &with_size) && refused(&other, &fixture("patch/plain.ppf")));
        assert!(refused(&late, &with_undo) && refused(&late, &fixture("patch/undo.ppf")));
        assert!(refused(&longer, &with_size) && refused(&shorter, &with_size));
        assert!(refused(&shorter, &with_nothing), "it changes bytes the shorter game does not have");
        // The game that has the patch already: said so, where the patch can tell.
        assert!(matches!(patched(&patched_game, &with_undo), Err(Error::Applied)));
        assert!(matches!(patched(&patched_game, &fixture("patch/undo.ppf")), Err(Error::Applied)));
        // What a patch cannot tell, it does not refuse: version 1 brings nothing to check by,
        // and a piece of the game says nothing of the rest of it.
        assert!(patched(&other, &with_nothing).is_ok() && patched(&late, &with_piece).is_ok());
        assert!(!open(&with_nothing).unwrap().checked());
        // A change that only fails to match late in the image is found while it is applied.
        let far = ppf3(&before, &list[list.len() - 1..], false, true, None);
        let mut source = Source::open(&late).unwrap();
        let mut patch = open(&put(&dir, "far.ppf", &far)).unwrap();
        assert!(matches!(patch.fit(&mut source), Err(Error::Mismatch)));
        // Of a patch with very many changes only the first are compared beforehand; the rest
        // are compared as they are applied, and a change that does not match stops it there.
        let many: Vec<(u64, Vec<u8>, Vec<u8>)> = (0..TRIED as u64 + 100).map(|n| (50_000 + n * 1000, vec![before[50_000 + n as usize * 1000] ^ 1], vec![before[50_000 + n as usize * 1000]])).collect();
        let many_path = put(&dir, "many.ppf", &ppf3(&before, &many, false, true, None));
        let mut wrong = before.clone();
        wrong[many.last().unwrap().0 as usize] ^= 0x80;
        let wrong = put(&dir, "wrong.iso", &wrong);
        assert!(open(&many_path).unwrap().fit(&mut Source::open(&wrong).unwrap()).is_ok());
        assert!(refused(&wrong, &many_path));
        assert!(patched(&put(&dir, "before.iso", &before), &many_path).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_that_is_cut_off_is_refused() {
        let dir = scratch("ppf-cut");
        let (before, after) = (fixtures::before(), fixtures::after_in_place());
        let game = put(&dir, "before.iso", &before);
        let list = changes(&before, &after);
        let whole = [
            fixtures::read("patch/plain.ppf"),
            fixtures::read("patch/text.ppf"),
            ppf1(&list),
            ppf2(&before, &list, Some("About")),
            ppf3(&before, &list, false, true, None),
        ];
        for (n, whole) in whole.iter().enumerate() {
            // In the first bytes, in the piece of the game, in the middle of a change, one
            // byte before the end.
            for len in [3, 5, 40, 58, 500, 1090, whole.len() / 2 + 1, whole.len() - 1] {
                let cut = put(&dir, "cut.ppf", &whole[..len.min(whole.len() - 1)]);
                // Mostly the patch is found to be cut. Where the cut falls exactly behind a
                // change, or leaves a text without its end, it cannot be told from a whole
                // patch with fewer changes or other ones: then it does not fit the game, or
                // makes something else than the whole patch does.
                match patched(&game, &cut) {
                    Err(Error::Damaged(_)) | Err(Error::Unsupported(_)) | Err(Error::Mismatch) => {}
                    Ok(made) => assert!(made != after, "patch {n} cut to {len}"),
                    Err(other) => panic!("patch {n} cut to {len}: {other:?}"),
                }
            }
        }
        // In the middle of a change, it is always found.
        let first = ppf1(&list[..1]);
        for len in 57..first.len() {
            assert!(matches!(patched(&game, &put(&dir, "cut.ppf", &first[..len])), Err(Error::Damaged(_))), "cut to {len}");
        }
        // A text that claims to be longer than the file.
        let mut long_text = ppf3(&before, &list, false, false, Some("About"));
        let at = long_text.len() - 2;
        long_text[at..].copy_from_slice(&60_000u16.to_le_bytes());
        assert!(matches!(patched(&game, &put(&dir, "text.ppf", &long_text)), Err(Error::Damaged(_))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn where_changes_overlap_the_later_one_stays() {
        let dir = scratch("ppf-overlap");
        let before = vec![b'.'; 3 * STEP as usize + 10];
        let game = put(&dir, "game.iso", &before);
        // The second change starts before the first and covers its start; the third lies
        // across two stretches of the image; the last is its very end.
        let far = 2 * STEP - 2;
        let list = vec![
            (100u64, b"first".to_vec(), Vec::new()),
            (98, b"later".to_vec(), Vec::new()),
            (far, b"across".to_vec(), Vec::new()),
            (before.len() as u64 - 3, b"end".to_vec(), Vec::new()),
        ];
        let made = patched(&game, &put(&dir, "overlap.ppf", &ppf1(&list))).unwrap();
        assert_eq!(&made[96..108], b"..laterst...");
        assert_eq!(&made[far as usize - 1..far as usize + 7], b".across.");
        assert!(made.ends_with(b"...end") && made.len() == before.len());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
