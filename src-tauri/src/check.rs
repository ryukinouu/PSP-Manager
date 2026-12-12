//! Checking the memory stick itself. What is on it is read twice, past the system's cache, and
//! the two reads are compared. A memory stick that is failing can give back different bytes for
//! the same unchanged file, with no error, through the PSP in USB mode and through a card reader
//! alike; games then crash, refuse to start or show garbled pictures at random, which nothing in
//! software causes. Nothing is written to the stick.
//!
//! The stick's files are read in pieces of 1 MiB. A quick check reads 512 of them, spread over
//! the files: three quarters over the games and apps (`ISO`, `PSP/GAME`), more of the larger
//! ones; an eighth over the largest files of the saves; an eighth over the rest. What one of
//! these does not need goes to the others. Through the PSP's USB cable a stick reads at about 10
//! MB a second, so that takes about two minutes. A full check reads every piece of every file:
//! about an hour for every 15 GB through the PSP.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::os::Uncached;
use crate::stick;
use crate::transfer::State;

/// One piece: read twice and compared.
pub const PIECE: u64 = 1024 * 1024;
/// How many pieces a quick check reads.
pub const QUICK: u64 = 512;
/// A read past the cache goes into memory that starts at a multiple of this and asks for a
/// multiple of it: a page, which is a whole number of sectors on any drive.
const ALIGN: usize = 4096;
/// How many files with faults a report names; the rest are only counted.
const MAX_NAMED: usize = 200;

// ---- reading a piece twice --------------------------------------------------------------------

/// Memory for one piece that starts at a page's edge, as a read past the cache needs.
struct Aligned {
    bytes: Vec<u8>,
    start: usize,
}

impl Aligned {
    fn new(len: usize) -> Aligned {
        let bytes = vec![0u8; len + ALIGN];
        let start = (ALIGN - bytes.as_ptr() as usize % ALIGN) % ALIGN;
        Aligned { bytes, start }
    }

    /// The first `len` bytes of it.
    fn get(&mut self, len: usize) -> &mut [u8] {
        &mut self.bytes[self.start..self.start + len]
    }
}

/// What a piece is read from: a file of the stick opened past the system's cache
/// (`os::Uncached`), or in the tests a stand-in.
pub trait Reader {
    /// Reads at `offset` into `buf`. Fewer bytes than asked for only at the file's end.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

impl Reader for Uncached {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        Uncached::read_at(self, offset, buf)
    }
}

fn ended_early() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "the file ended early")
}

/// Reads the `len` bytes at `offset` (a page's edge) into `memory`. A read past the cache has to
/// ask for whole pages, so it asks for `len` rounded up; at the file's end it gets fewer.
fn fill<'a>(reader: &mut dyn Reader, offset: u64, len: usize, memory: &'a mut Aligned) -> io::Result<&'a [u8]> {
    let bytes = memory.get(len.next_multiple_of(ALIGN));
    let mut got = 0;
    while got < len {
        // A read that stopped short of a page's edge could only go on from there, which a read
        // past the cache cannot.
        if !got.is_multiple_of(ALIGN) {
            return Err(ended_early());
        }
        match reader.read_at(offset + got as u64, &mut bytes[got..]) {
            Ok(0) => return Err(ended_early()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(&bytes[..len])
}

/// Reads one piece twice and tells whether both reads gave the same bytes.
fn same_twice(reader: &mut dyn Reader, offset: u64, len: usize, first: &mut Aligned, second: &mut Aligned) -> io::Result<bool> {
    let a = fill(reader, offset, len, first)?;
    let b = fill(reader, offset, len, second)?;
    Ok(a == b)
}

/// The whole file at `path` as the drive gives it, read past the system's cache: to see that
/// what was written to the stick is there.
pub fn read_uncached(path: &Path) -> io::Result<Vec<u8>> {
    let size = std::fs::metadata(path)?.len();
    let mut reader = Uncached::open(path)?;
    let mut memory = Aligned::new(PIECE as usize);
    let mut out = Vec::with_capacity(size as usize);
    let mut offset = 0;
    while offset < size {
        let len = PIECE.min(size - offset) as usize;
        out.extend_from_slice(fill(&mut reader, offset, len, &mut memory)?);
        offset += len as u64;
    }
    Ok(out)
}

// ---- what is read ----------------------------------------------------------------------------

/// A file of the stick, as it was when the check began.
#[derive(Debug, Clone)]
struct StickFile {
    rel: String,
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

/// Every file on the stick that has something in it, by path. Links are not followed.
fn files(root: &Path) -> Vec<StickFile> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            // Not followed: a link's own metadata says it is neither a folder nor a file.
            let Ok(meta) = entry.metadata() else { continue };
            let path = entry.path();
            if meta.is_dir() {
                folders.push(path);
            } else if meta.is_file() && meta.len() > 0 {
                if let Some(rel) = stick::rel(root, &path) {
                    found.push(StickFile { rel, path, size: meta.len(), modified: meta.modified().ok() });
                }
            }
        }
    }
    found.sort_by_key(|file| file.rel.to_lowercase());
    found
}

/// Whether a file is as it was when the check began. One that was changed meanwhile (by
/// another program) may well read differently, which is no fault of the stick.
fn unchanged(file: &StickFile) -> bool {
    std::fs::metadata(&file.path).is_ok_and(|meta| meta.len() == file.size && meta.modified().ok() == file.modified)
}

/// The parts of a stick a quick check shares its pieces between.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Group {
    /// Games and apps: `ISO` and `PSP/GAME`.
    Games,
    Saves,
    Rest,
}

fn group(rel: &str) -> Group {
    let rel = rel.to_ascii_lowercase();
    if rel.starts_with("iso/") || rel.starts_with("psp/game/") {
        Group::Games
    } else if rel.starts_with("psp/savedata/") {
        Group::Saves
    } else {
        Group::Rest
    }
}

/// One piece of a file to read twice: the file's place in the list, and where the piece is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    file: usize,
    offset: u64,
    len: u64,
}

/// How many pieces each of these files gets, out of `budget`, for files of `counts` pieces: all
/// of them if they fit. Otherwise one each for as many as can have one, the largest first, and
/// what is left shared out by size.
fn share(counts: &[u64], budget: u64) -> Vec<u64> {
    if counts.iter().sum::<u64>() <= budget {
        return counts.to_vec();
    }
    let mut order: Vec<usize> = (0..counts.len()).filter(|&i| counts[i] > 0).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(counts[i]));
    let mut given = vec![0u64; counts.len()];
    if order.len() as u64 >= budget {
        for &i in order.iter().take(budget as usize) {
            given[i] = 1;
        }
        return given;
    }
    for &i in &order {
        given[i] = 1;
    }
    // There is more room than is left, since the files have more pieces than the budget.
    let left = budget - order.len() as u64;
    let room: u64 = order.iter().map(|&i| counts[i] - 1).sum();
    for &i in &order {
        given[i] += (left as u128 * (counts[i] - 1) as u128 / room as u128) as u64;
    }
    // What rounding down left over: one more each, the largest files first. Each file that has
    // room for more still has room for one.
    let mut rest = budget - given.iter().sum::<u64>();
    for &i in &order {
        if rest == 0 {
            break;
        }
        if given[i] < counts[i] {
            given[i] += 1;
            rest -= 1;
        }
    }
    given
}

/// How many pieces each file gets in a quick check.
fn quick_share(files: &[StickFile], counts: &[u64]) -> Vec<u64> {
    const GROUPS: [Group; 3] = [Group::Games, Group::Saves, Group::Rest];
    let wanted = [QUICK * 3 / 4, QUICK / 8, QUICK / 8];
    let members: Vec<Vec<usize>> = GROUPS.iter().map(|&g| (0..files.len()).filter(|&i| group(&files[i].rel) == g).collect()).collect();
    let need: Vec<u64> = members.iter().map(|m| m.iter().map(|&i| counts[i]).sum()).collect();
    let mut budget: Vec<u64> = (0..GROUPS.len()).map(|g| need[g].min(wanted[g])).collect();
    // What a group does not need goes to the others, games first.
    let mut left = QUICK - budget.iter().sum::<u64>();
    for g in 0..GROUPS.len() {
        let more = left.min(need[g] - budget[g]);
        budget[g] += more;
        left -= more;
    }
    let mut given = vec![0u64; files.len()];
    for (g, members) in members.iter().enumerate() {
        let shared = share(&members.iter().map(|&i| counts[i]).collect::<Vec<_>>(), budget[g]);
        for (&i, n) in members.iter().zip(shared) {
            given[i] = n;
        }
    }
    given
}

/// The pieces to read: all of every file, or a quick check's. A file's pieces are spread evenly
/// over it, from its start; they are read in the order of the files.
fn plan(files: &[StickFile], full: bool) -> Vec<Piece> {
    let counts: Vec<u64> = files.iter().map(|file| file.size.div_ceil(PIECE)).collect();
    let given = if full { counts.clone() } else { quick_share(files, &counts) };
    let mut pieces = Vec::new();
    for (file, (&n, &k)) in counts.iter().zip(&given).enumerate() {
        for j in 0..k {
            let offset = j * n / k * PIECE;
            pieces.push(Piece { file, offset, len: PIECE.min(files[file].size - offset) });
        }
    }
    pieces
}

// ---- the check --------------------------------------------------------------------------------

/// A file with pieces that read differently (and the bytes in them) or could not be read.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Faulty {
    pub rel: String,
    pub different: u64,
    pub different_bytes: u64,
    pub unreadable: u64,
}

/// What a check found.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Every piece of every file was to be read, not a sample.
    pub full: bool,
    /// What was read is all there is on the stick (a quick check of a stick with little on it
    /// reads it all).
    pub whole: bool,
    /// Stopped before the end: the numbers are for what was read until then.
    pub stopped: bool,
    /// What is on the stick: its files and their bytes.
    pub files: u64,
    pub bytes: u64,
    /// Bytes read twice and compared, and in how many pieces.
    pub compared: u64,
    pub pieces: u64,
    /// Pieces that read differently the second time, and the bytes in them.
    pub different: u64,
    pub different_bytes: u64,
    /// Pieces that could not be read: the stick answered with an error.
    pub unreadable: u64,
    /// Files that could not be opened (the system's own, say), and so were not read.
    pub skipped: u64,
    /// The files the different and unreadable pieces are in, those with the most first.
    pub faulty: Vec<Faulty>,
    /// How many more files had such pieces than `faulty` names.
    pub more: u64,
}

/// How far a check is, for the window.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub state: State,
    /// Bytes of the pieces already read, and of all of them.
    pub done: u64,
    pub total: u64,
    /// The file being read, as a path inside the stick.
    pub file: String,
    pub full: bool,
    /// What was found, once the check has ended (also when it was stopped or failed).
    pub report: Option<Report>,
    pub error: Option<String>,
}

/// Checks the stick at `root`: the pieces of a quick check, or with `full` every piece of every
/// file, each read twice past the system's cache. `tell` hears how far it is, and at the end
/// (done, stopped or failed) what was found.
pub fn run(root: &Path, full: bool, cancel: &AtomicBool, tell: &mut dyn FnMut(Progress)) -> State {
    let mut open = |path: &Path| Uncached::open(path).map(|file| Box::new(file) as Box<dyn Reader>);
    run_with(root, full, &mut open, cancel, tell)
}

fn run_with(root: &Path, full: bool, open: &mut dyn FnMut(&Path) -> io::Result<Box<dyn Reader>>, cancel: &AtomicBool, tell: &mut dyn FnMut(Progress)) -> State {
    let files = files(root);
    let pieces = plan(&files, full);
    let total: u64 = pieces.iter().map(|piece| piece.len).sum();
    let bytes: u64 = files.iter().map(|file| file.size).sum();
    let mut found = Report { full, whole: total == bytes, files: files.len() as u64, bytes, ..Report::default() };
    let mut progress = Progress { state: State::Running, done: 0, total, file: String::new(), full, report: None, error: None };
    tell(progress.clone());
    let mut last = Instant::now();
    let (mut first, mut second) = (Aligned::new(PIECE as usize), Aligned::new(PIECE as usize));
    let mut faulty: Vec<Faulty> = Vec::new();
    let mut error = None;
    let mut at = 0;
    while at < pieces.len() && error.is_none() && !found.stopped {
        let file = &files[pieces[at].file];
        let end = at + pieces[at..].iter().take_while(|piece| piece.file == pieces[at].file).count();
        progress.file = file.rel.clone();
        let mut reader = open(&file.path).map_err(|_| found.skipped += 1).ok();
        let mut fault = Faulty { rel: file.rel.clone(), different: 0, different_bytes: 0, unreadable: 0 };
        for piece in &pieces[at..end] {
            if cancel.load(Ordering::Relaxed) {
                found.stopped = true;
                break;
            }
            if let Some(reader) = reader.as_mut() {
                match same_twice(reader.as_mut(), piece.offset, piece.len as usize, &mut first, &mut second) {
                    Ok(same) => {
                        found.compared += piece.len;
                        found.pieces += 1;
                        if !same && unchanged(file) {
                            fault.different += 1;
                            fault.different_bytes += piece.len;
                        }
                    }
                    // The PSP left USB mode, or the stick was taken out: what cannot be read now
                    // says nothing about the stick.
                    Err(_) if !stick::looks_like_one(root) => {
                        error = Some("The memory stick went away during the check. Connect it again and start the check again.".to_string());
                        break;
                    }
                    Err(_) if unchanged(file) => fault.unreadable += 1,
                    Err(_) => {}
                }
            }
            progress.done += piece.len;
            if last.elapsed() >= Duration::from_millis(80) {
                tell(progress.clone());
                last = Instant::now();
            }
        }
        if fault.different + fault.unreadable > 0 {
            found.different += fault.different;
            found.different_bytes += fault.different_bytes;
            found.unreadable += fault.unreadable;
            faulty.push(fault);
        }
        at = end;
    }
    faulty.sort_by_key(|fault| std::cmp::Reverse(fault.different * 1_000_000 + fault.unreadable));
    found.more = faulty.len().saturating_sub(MAX_NAMED) as u64;
    faulty.truncate(MAX_NAMED);
    found.faulty = faulty;
    progress.state = if error.is_some() {
        State::Failed
    } else if found.stopped {
        State::Cancelled
    } else {
        State::Done
    };
    progress.error = error;
    progress.report = Some(found);
    let state = progress.state;
    tell(progress);
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{put, scratch, stick as make_stick};
    use std::collections::HashMap;

    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;

    /// A file of a made-up stick, read the way a read past the cache is (whole pages, into memory
    /// at a page's edge). `flip`: a byte whose lowest bit comes back flipped every second time it
    /// is read, as a failing stick gives it back.
    struct Flaky {
        bytes: Vec<u8>,
        flip: Option<usize>,
        reads: HashMap<u64, usize>,
    }

    impl Flaky {
        fn new(bytes: Vec<u8>, flip: Option<usize>) -> Flaky {
            Flaky { bytes, flip, reads: HashMap::new() }
        }
    }

    impl Reader for Flaky {
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            assert_eq!(offset % ALIGN as u64, 0, "a read starts at a page's edge");
            assert_eq!(buf.len() % ALIGN, 0, "and asks for whole pages");
            assert_eq!(buf.as_ptr() as usize % ALIGN, 0, "into memory that starts at a page's edge");
            let start = (offset as usize).min(self.bytes.len());
            let n = buf.len().min(self.bytes.len() - start);
            buf[..n].copy_from_slice(&self.bytes[start..start + n]);
            let reads = self.reads.entry(offset).or_insert(0);
            *reads += 1;
            if let Some(at) = self.flip.filter(|at| (start..start + n).contains(at)) {
                if reads.is_multiple_of(2) {
                    buf[at - start] ^= 1;
                }
            }
            Ok(n)
        }
    }

    fn bytes(len: usize, seed: u8) -> Vec<u8> {
        (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    #[test]
    fn a_piece_that_reads_differently_the_second_time_is_found() {
        let (mut first, mut second) = (Aligned::new(PIECE as usize), Aligned::new(PIECE as usize));
        let data = bytes(3 * PIECE as usize + 5000, 7);
        let mut steady = Flaky::new(data.clone(), None);
        for offset in [0, PIECE, 3 * PIECE] {
            let len = PIECE.min(data.len() as u64 - offset) as usize;
            assert!(same_twice(&mut steady, offset, len, &mut first, &mut second).unwrap());
            assert_eq!(fill(&mut steady, offset, len, &mut first).unwrap(), &data[offset as usize..offset as usize + len]);
        }
        // One bit, in the second piece, the second time it is read.
        let mut failing = Flaky::new(data.clone(), Some(PIECE as usize + 777));
        assert!(same_twice(&mut failing, 0, PIECE as usize, &mut first, &mut second).unwrap());
        assert!(!same_twice(&mut failing, PIECE, PIECE as usize, &mut first, &mut second).unwrap());
        // The last piece is short: the read asks for whole pages and gets the 5000 bytes there are.
        let mut tail = Flaky::new(data.clone(), Some(3 * PIECE as usize + 4999));
        assert!(!same_twice(&mut tail, 3 * PIECE, 5000, &mut first, &mut second).unwrap());
        // A file that is shorter than it was is an error, not a difference.
        let mut cut = Flaky::new(data[..PIECE as usize + 100].to_vec(), None);
        assert_eq!(same_twice(&mut cut, PIECE, PIECE as usize, &mut first, &mut second).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn pieces_are_shared_by_size_with_one_for_each_file_first() {
        assert_eq!(share(&[3, 1, 0], 10), [3, 1, 0], "all fit");
        // Fewer pieces than files: one each for the largest.
        assert_eq!(share(&[5, 9, 2, 7], 3), [1, 1, 0, 1]);
        let given = share(&[1000, 100, 10, 1, 1], 100);
        assert_eq!(given.iter().sum::<u64>(), 100);
        assert!(given.iter().all(|&n| n >= 1), "{given:?}");
        assert!(given[0] > given[1] && given[1] > given[2], "{given:?}");
        assert!(given.iter().zip([1000, 100, 10, 1, 1]).all(|(&n, most)| n <= most));
    }

    fn made_up(rel: &str, size: u64) -> StickFile {
        StickFile { rel: rel.to_string(), path: PathBuf::from(rel), size, modified: None }
    }

    #[test]
    fn a_quick_check_reads_some_of_every_game_and_the_largest_saves() {
        let mut files = vec![
            made_up("ISO/Amber Quest.cso", 740 * MB),
            made_up("ISO/Lumen Drift (USA).iso", GB + 300 * MB + 123),
            made_up("ISO/Paper Kingdoms.iso", 1600 * MB),
            made_up("ISO/Tiny.iso", 20 * MB),
            made_up("PSP/GAME/SLUS00594/EBOOT.PBP", 428 * MB),
            made_up("MUSIC/Mix/01.mp3", 6 * MB),
            made_up("VIDEO/Clip.mp4", 900 * MB),
        ];
        for i in 0..90 {
            files.push(made_up(&format!("PSP/SAVEDATA/SAVE{i:02}/DATA.BIN"), if i < 5 { 8 * MB } else { 200 * 1024 }));
        }
        files.sort_by_key(|file| file.rel.to_lowercase());
        let pieces = plan(&files, false);
        assert_eq!(pieces.len() as u64, QUICK);
        let of = |prefix: &str| pieces.iter().filter(|p| files[p.file].rel.starts_with(prefix)).count() as u64;
        assert_eq!(of("ISO/") + of("PSP/GAME/"), QUICK * 3 / 4);
        assert_eq!(of("PSP/SAVEDATA/"), QUICK / 8);
        assert_eq!(of("MUSIC/") + of("VIDEO/"), QUICK / 8);
        // Every game is read from its start, the larger ones more.
        let games: Vec<(&str, usize, bool)> = files
            .iter()
            .enumerate()
            .filter(|(_, f)| group(&f.rel) == Group::Games)
            .map(|(i, f)| (f.rel.as_str(), pieces.iter().filter(|p| p.file == i).count(), pieces.iter().any(|p| p.file == i && p.offset == 0)))
            .collect();
        assert!(games.iter().all(|(_, n, start)| *n >= 1 && *start), "{games:?}");
        let count = |name: &str| games.iter().find(|(rel, _, _)| rel.ends_with(name)).unwrap().1;
        assert!(count("Paper Kingdoms.iso") > count("Lumen Drift (USA).iso") && count("Lumen Drift (USA).iso") > count("Tiny.iso"));
        // There are more saves than pieces for them: the largest are read.
        let read = |i: usize| pieces.iter().any(|p| files[p.file].rel == format!("PSP/SAVEDATA/SAVE{i:02}/DATA.BIN"));
        assert!((0..5).all(read));
        assert_eq!((5..90).filter(|&i| read(i)).count() as u64, QUICK / 8 - 5);
        // Each piece is inside its file, and none is read twice over.
        for piece in &pieces {
            assert_eq!(piece.offset % PIECE, 0);
            assert_eq!(piece.len, PIECE.min(files[piece.file].size - piece.offset));
        }
        let mut seen: Vec<(usize, u64)> = pieces.iter().map(|p| (p.file, p.offset)).collect();
        seen.dedup();
        assert_eq!(seen.len(), pieces.len());
    }

    #[test]
    fn a_full_check_reads_every_byte_once() {
        let files = vec![made_up("ISO/a.iso", 3 * PIECE + 1), made_up("PSP/SAVEDATA/S/DATA.BIN", 10), made_up("SEPLUGINS/PLUGINS.TXT", PIECE)];
        let pieces = plan(&files, true);
        for (i, file) in files.iter().enumerate() {
            let mine: Vec<(u64, u64)> = pieces.iter().filter(|p| p.file == i).map(|p| (p.offset, p.len)).collect();
            assert_eq!(mine.iter().map(|(_, len)| len).sum::<u64>(), file.size);
            assert!(mine.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0));
        }
        // A quick check of a stick with less on it than it reads reads it all too.
        assert_eq!(plan(&files, false), pieces);
    }

    /// A stand-in stick, and a way to open its files that gives back one bit wrong every second
    /// time in `failing`.
    fn stand_in(name: &str) -> PathBuf {
        let root = make_stick(name);
        put(&root, "ISO/Lumen Drift.iso", &bytes(2 * PIECE as usize + 300, 1));
        put(&root, "PSP/SAVEDATA/ULUS10041DATA00/DATA.BIN", &bytes(5000, 2));
        put(&root, "PSP/SAVEDATA/ULUS10041DATA00/PARAM.SFO", &bytes(1200, 3));
        put(&root, "SEPLUGINS/PLUGINS.TXT", b"game, ms0:/SEPLUGINS/a.prx, on\r\n");
        put(&root, "MUSIC/empty.mp3", b"");
        root
    }

    fn check(root: &Path, failing: &'static str, at: usize, cancel: &AtomicBool) -> (State, Report, Vec<Progress>) {
        let mut open = |path: &Path| -> io::Result<Box<dyn Reader>> {
            let flip = (stick::rel(root, path).as_deref() == Some(failing)).then_some(at);
            Ok(Box::new(Flaky::new(std::fs::read(path)?, flip)))
        };
        let mut heard = Vec::new();
        let state = run_with(root, false, &mut open, cancel, &mut |progress| heard.push(progress));
        let report = heard.last().unwrap().report.clone().unwrap();
        (state, report, heard)
    }

    #[test]
    fn the_check_names_the_files_that_read_differently() {
        let root = stand_in("check-flaky");
        let (state, report, heard) = check(&root, "ISO/Lumen Drift.iso", PIECE as usize + 12, &AtomicBool::new(false));
        assert_eq!(state, State::Done);
        let all = 2 * PIECE + 300 + 5000 + 1200 + 32;
        assert_eq!((report.files, report.bytes, report.compared, report.pieces), (4, all, all, 6));
        assert!(report.whole && !report.full && !report.stopped);
        assert_eq!((report.different, report.different_bytes, report.unreadable, report.skipped), (1, PIECE, 0, 0));
        assert_eq!(report.faulty, [Faulty { rel: "ISO/Lumen Drift.iso".into(), different: 1, different_bytes: PIECE, unreadable: 0 }]);
        assert_eq!((heard[0].state, heard[0].total, heard[0].done), (State::Running, all, 0));
        assert_eq!(heard.last().unwrap().done, all);

        // A stick that gives back the same each time.
        let (_, report, _) = check(&root, "nothing", 0, &AtomicBool::new(false));
        assert_eq!((report.different, report.compared, report.faulty.len()), (0, all, 0));

        // Stopped: what was read until then is reported.
        let (state, report, _) = check(&root, "ISO/Lumen Drift.iso", 5, &AtomicBool::new(true));
        assert_eq!((state, report.stopped, report.compared), (State::Cancelled, true, 0));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_changed_during_the_check_is_not_blamed_on_the_stick() {
        let root = stand_in("check-changed");
        let list = root.join("SEPLUGINS/PLUGINS.TXT");
        let mut open = |path: &Path| -> io::Result<Box<dyn Reader>> {
            let bytes = std::fs::read(path)?;
            if path == list {
                // Another program writes the list while it is read.
                std::fs::write(path, b"game, ms0:/SEPLUGINS/a.prx, off\r\n").unwrap();
                return Ok(Box::new(Flaky::new(bytes, Some(20))));
            }
            Ok(Box::new(Flaky::new(bytes, None)))
        };
        let mut last = None;
        run_with(&root, true, &mut open, &AtomicBool::new(false), &mut |progress| last = progress.report);
        let report = last.unwrap();
        assert!(report.full);
        assert_eq!((report.different, report.faulty.len()), (0, 0));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_stick_is_read_past_the_cache() {
        let dir = scratch("check-uncached");
        // Not a whole number of pages: the last read gets less than it asks for.
        let data = bytes(PIECE as usize + 4096 + 1234, 9);
        let file = put(&dir, "big.bin", &data);
        assert!(read_uncached(&file).unwrap() == data);
        assert_eq!(read_uncached(&put(&dir, "small.bin", b"ab")).unwrap(), b"ab");
        assert_eq!(read_uncached(&put(&dir, "empty.bin", b"")).unwrap(), b"");

        // The real check of a stand-in stick: everything reads the same twice.
        let root = stand_in("check-real");
        let mut last = None;
        let state = run(&root, false, &AtomicBool::new(false), &mut |progress| last = Some(progress));
        let last = last.unwrap();
        let report = last.report.unwrap();
        assert_eq!((state, last.error), (State::Done, None));
        assert_eq!((report.compared, report.bytes, report.different, report.unreadable, report.skipped), (report.bytes, 2 * PIECE + 300 + 5000 + 1200 + 32, 0, 0, 0));
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
