//! 7z archives: what is in one, the first bytes of a file in it, and its files unpacked.
//!
//! Most 7z archives are "solid": their files are packed as one stream, and a file cannot be
//! reached without unpacking all that come before it. So everything wanted from an archive is
//! taken in one pass, and the unpacking stops with the last byte that is wanted.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sevenz_rust2::{Archive, BlockDecoder, EncoderMethod, Error, Password};

use crate::source::Problem;

/// One entry of an archive. Its number in the archive is its place in the list.
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub size: u64,
}

/// The ways of packing this app can undo: what 7-Zip offers for a 7z archive, and the filters
/// it puts in front of them.
const METHODS: [&[u8]; 14] = [
    EncoderMethod::ID_COPY,
    EncoderMethod::ID_LZMA,
    EncoderMethod::ID_LZMA2,
    EncoderMethod::ID_PPMD,
    EncoderMethod::ID_BZIP2,
    EncoderMethod::ID_BCJ_X86,
    EncoderMethod::ID_BCJ_PPC,
    EncoderMethod::ID_BCJ_IA64,
    EncoderMethod::ID_BCJ_ARM,
    EncoderMethod::ID_BCJ_ARM64,
    EncoderMethod::ID_BCJ_ARM_THUMB,
    EncoderMethod::ID_BCJ_SPARC,
    EncoderMethod::ID_DELTA,
    EncoderMethod::ID_BCJ2,
];

/// The most memory an unpacker may ask for, in KiB. 7-Zip's "Ultra" needs 64 MB; an archive
/// that asks for more than 2 GB is damaged, or made to bring the app down.
const MEMORY_KB: usize = 2 * 1024 * 1024;
/// A file behind more than this of other files in a solid archive is not looked into (its
/// first bytes would cost unpacking all of those). It is still unpacked when it is copied.
/// The tests have a smaller limit, so that they can get past it with small files.
pub const MAX_SKIP: u64 = if cfg!(test) { 4 } else { 96 } * 1024 * 1024;

fn problem(error: &Error) -> Problem {
    match error {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => Problem::Password,
        // Names locked too: the list of files is itself packed with the password.
        Error::UnsupportedCompressionMethod(name) if name.contains("AES") => Problem::Password,
        Error::UnsupportedCompressionMethod(name) => Problem::Method(name.clone()),
        _ => Problem::Damaged,
    }
}

/// Opens an archive and reads its list of files. An archive that could not be unpacked later
/// is refused here, so that it is refused before anything is copied.
fn open(path: &Path) -> Result<(File, Archive), Problem> {
    let mut file = File::open(path).map_err(|_| Problem::Damaged)?;
    let archive = Archive::read_with_memory_limit(&mut file, &Password::empty(), MEMORY_KB).map_err(|e| problem(&e))?;
    for coder in archive.blocks.iter().flat_map(|block| &block.coders) {
        let id = coder.encoder_method_id();
        if id == EncoderMethod::ID_AES256_SHA256 {
            return Err(Problem::Password);
        }
        if !METHODS.contains(&id) {
            return Err(Problem::Method(EncoderMethod::by_id(id).map(|method| method.name().to_string()).unwrap_or_else(|| "an unknown method".into())));
        }
    }
    Ok((file, archive))
}

/// What is in the archive.
pub fn list(path: &Path) -> Result<Vec<Entry>, Problem> {
    let (_, archive) = open(path)?;
    Ok(archive.files.iter().map(|file| Entry { name: file.name.clone(), folder: file.is_directory, size: file.size }).collect())
}

/// How much of other files has to be unpacked to get at the file with this number: the files
/// packed before it in the same stream.
fn in_the_way(archive: &Archive, index: usize) -> Option<u64> {
    let block = archive.stream_map.file_block_index.get(index).copied().flatten()?;
    let first = archive.stream_map.block_first_file_index[block];
    Some(archive.files[first..index].iter().map(|before| before.size).sum())
}

/// Whether the file with this number can be had without unpacking much else (`MAX_SKIP`).
pub fn within_reach(path: &Path, index: usize) -> bool {
    open(path).is_ok_and(|(_, archive)| archive.files.get(index).is_some_and(|file| !file.has_stream) || in_the_way(&archive, index).is_some_and(|bytes| bytes <= MAX_SKIP))
}

/// The first bytes of the file with this number, at most `max`. Nothing if they cannot be had.
pub fn head(path: &Path, index: usize, max: usize) -> Vec<u8> {
    let Ok((mut file, archive)) = open(path) else { return Vec::new() };
    let Some(block) = archive.stream_map.file_block_index.get(index).copied().flatten() else { return Vec::new() };
    let first = archive.stream_map.block_first_file_index[block];
    if !archive.files[index].has_stream || in_the_way(&archive, index).is_none_or(|bytes| bytes > MAX_SKIP) {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    let mut at = first;
    let password = Password::empty();
    let read = BlockDecoder::new_with_memory_limit(1, MEMORY_KB, block, &archive, &password, &mut file).for_each_entries(&mut |_, reader| {
        at += 1;
        if at <= index {
            // A file before the wanted one: the decoder unpacks it to get past it.
            return Ok(true);
        }
        reader.take(max as u64).read_to_end(&mut bytes)?;
        // Enough: the rest of the file, and of the archive, stays packed.
        Ok(false)
    });
    if read.is_err() {
        bytes.clear();
    }
    bytes
}

/// Why an archive cannot be unpacked, as the end of a sentence ("... could not be copied: ").
fn said(problem: &Problem) -> String {
    match problem {
        Problem::Password => "the archive needs a password".into(),
        Problem::Method(name) => format!("the archive is packed with {name}, which this app cannot unpack"),
        Problem::Damaged => "the archive is damaged".into(),
    }
}

/// What went wrong while unpacking. A failure of the disk the archive is on is told as it is;
/// anything else is the archive's own fault.
fn told(error: &Error) -> String {
    match error {
        Error::Io(e, _) if e.raw_os_error().is_some() => e.to_string(),
        other => said(&problem(other)),
    }
}

/// A file's bytes as they come out of the archive, with the archive's own failures (a checksum
/// that does not match) put into words.
struct Checked<'a>(&'a mut dyn Read);

impl Read for Checked<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, told(&Error::from(e))))
    }
}

/// Unpacks the files with these numbers in one pass, in the order they have in the archive.
/// `take` is given each one's number and its bytes, and says whether to go on. `Ok(false)` if
/// it said no, or if `cancel` was set while files in between were being unpacked.
pub fn unpack(path: &Path, wanted: &[usize], cancel: &AtomicBool, take: &mut dyn FnMut(usize, &mut dyn Read) -> io::Result<bool>) -> io::Result<bool> {
    let (mut file, archive) = open(path).map_err(|problem| io::Error::other(said(&problem)))?;
    let mut wanted = wanted.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.last().is_some_and(|last| *last >= archive.files.len()) {
        return Err(io::Error::other("the archive has changed"));
    }
    // An empty file has no bytes in the archive: nothing to unpack for it.
    for index in wanted.iter().filter(|index| !archive.files[**index].has_stream) {
        if !take(*index, &mut io::empty())? {
            return Ok(false);
        }
    }
    wanted.retain(|index| archive.files[*index].has_stream);
    let block_of = |index: usize| archive.stream_map.file_block_index[index];
    let mut blocks: Vec<usize> = wanted.iter().filter_map(|index| block_of(*index)).collect();
    blocks.dedup();

    let password = Password::empty();
    let mut skipped = vec![0u8; 256 * 1024];
    for block in blocks {
        let last = wanted.iter().copied().filter(|index| block_of(*index) == Some(block)).max().unwrap_or(0);
        // The decoder goes through the block's files in order; `at` is the one it is at.
        let mut at = archive.stream_map.block_first_file_index[block];
        let mut stopped = false;
        let mut failed = None;
        let decoder = BlockDecoder::new_with_memory_limit(1, MEMORY_KB, block, &archive, &password, &mut file);
        let result = decoder.for_each_entries(&mut |entry, reader| {
            let index = at;
            at += 1;
            if !entry.has_stream {
                return Ok(index < last);
            }
            if wanted.binary_search(&index).is_ok() {
                match take(index, &mut Checked(reader)) {
                    Ok(true) => {}
                    Ok(false) => stopped = true,
                    Err(e) => failed = Some(e),
                }
            } else {
                // In the way of a wanted file. Unpacked here and not left to the decoder, so
                // that a cancel does not have to wait for a large file to pass.
                while !stopped {
                    if reader.read(&mut skipped)? == 0 {
                        break;
                    }
                    stopped = cancel.load(Ordering::Relaxed);
                }
            }
            // After the last wanted file the rest of the block stays packed.
            Ok(!stopped && failed.is_none() && index < last)
        });
        if let Some(e) = failed {
            return Err(e);
        }
        result.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, told(&e)))?;
        if stopped {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::testkit::{scratch, sevenz};

    fn names(path: &Path) -> Vec<(String, bool, u64)> {
        list(path).unwrap().into_iter().map(|entry| (entry.name, entry.folder, entry.size)).collect()
    }

    /// Every wanted file's bytes, by its number.
    fn all(path: &Path, wanted: &[usize]) -> Vec<(usize, Vec<u8>)> {
        let mut out = Vec::new();
        let done = unpack(path, wanted, &AtomicBool::new(false), &mut |index, reader| {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            out.push((index, bytes));
            Ok(true)
        });
        assert!(done.unwrap());
        out
    }

    #[test]
    fn archives_made_by_7zip_are_read() {
        let game = fixtures::game();
        // Solid and not, with each of the methods 7-Zip offers, and its filters for programs.
        for name in ["solid-lzma2.7z", "solid-lzma.7z", "each-lzma2.7z", "each-lzma.7z", "ppmd.7z", "bzip2.7z", "bcj.7z", "bcj2.7z", "delta.7z", "stored.7z"] {
            let path = fixture(&format!("7z/{name}"));
            let listed = names(&path);
            let at = |wanted: &str| listed.iter().position(|(name, _, _)| name == wanted).unwrap_or_else(|| panic!("{wanted} in {name}"));
            let (iso, readme, cover) = (at("Lumen Drift (USA).iso"), at("readme.txt"), at("cover.jpg"));
            assert_eq!(listed[iso], ("Lumen Drift (USA).iso".to_string(), false, game.len() as u64), "{name}");

            // The start of the game is enough to know it; the whole of it comes out as it went in.
            assert_eq!(head(&path, iso, 40_000), game[..40_000], "{name}");
            assert_eq!(head(&path, readme, 5), b"About", "{name}");
            let found = all(&path, &[cover, iso]);
            assert_eq!(found.len(), 2, "{name}");
            for (index, bytes) in found {
                assert!(if index == iso { bytes == game } else { bytes == fixtures::COVER }, "{name}: file {index}");
            }
        }
    }

    #[test]
    fn folders_and_empty_files_are_listed() {
        let listed = names(&fixture("7z/tool.7z"));
        let folders: Vec<&str> = listed.iter().filter(|(_, folder, _)| *folder).map(|(name, _, _)| name.as_str()).collect();
        assert!(folders.contains(&"Tool/saves") && folders.contains(&"Tool"), "{folders:?}");
        let empty = listed.iter().position(|(name, _, _)| name == "Tool/data/empty.txt").unwrap();
        assert_eq!(listed[empty].2, 0);
        let eboot = listed.iter().position(|(name, _, _)| name == "Tool/EBOOT.PBP").unwrap();
        assert_eq!(all(&fixture("7z/tool.7z"), &[empty, eboot]), [(empty, Vec::new()), (eboot, fixtures::tool())]);
        assert_eq!(head(&fixture("7z/tool.7z"), empty, 10), b"");
    }

    #[test]
    fn a_password_or_damage_is_told_apart() {
        // Files locked, and files and names locked.
        assert_eq!(list(&fixture("7z/password.7z")).err(), Some(Problem::Password));
        assert_eq!(list(&fixture("7z/password-names.7z")).err(), Some(Problem::Password));
        let error = unpack(&fixture("7z/password.7z"), &[0], &AtomicBool::new(false), &mut |_, _| Ok(true)).unwrap_err();
        assert_eq!(error.to_string(), "the archive needs a password");

        let dir = scratch("sevenz-damage");
        std::fs::write(dir.join("not.7z"), b"not an archive at all").unwrap();
        assert_eq!(list(&dir.join("not.7z")).err(), Some(Problem::Damaged));
        assert_eq!(list(&dir.join("missing.7z")).err(), Some(Problem::Damaged));
        let whole = std::fs::read(fixture("7z/solid-lzma2.7z")).unwrap();
        // Cut short (a download that stopped): the list of files is at the end, and is gone.
        std::fs::write(dir.join("cut.7z"), &whole[..whole.len() / 2]).unwrap();
        assert_eq!(list(&dir.join("cut.7z")).err(), Some(Problem::Damaged));
        // A changed byte in the packed files: the list is read, the unpacking notices.
        let mut flipped = whole.clone();
        flipped[40] ^= 0x55;
        std::fs::write(dir.join("flipped.7z"), &flipped).unwrap();
        let wanted: Vec<usize> = (0..list(&dir.join("flipped.7z")).unwrap().len()).collect();
        let error = unpack(&dir.join("flipped.7z"), &wanted, &AtomicBool::new(false), &mut |_, reader| std::io::copy(reader, &mut std::io::sink()).map(|_| true)).unwrap_err();
        assert_eq!(error.to_string(), "the archive is damaged");
        assert_eq!(head(&dir.join("flipped.7z"), wanted[wanted.len() - 1], 100_000), b"");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_what_is_wanted_is_unpacked() {
        let dir = scratch("sevenz-own");
        let path = dir.join("pack.7z");
        let big = fixtures::noise(7, 3_000_000);
        sevenz(&path, &[("a.bin", &big), ("b/", b""), ("b/wanted.txt", b"the wanted one"), ("c.bin", &big), ("empty.txt", b"")], true);
        let listed = names(&path);
        let at = |wanted: &str| listed.iter().position(|(name, _, _)| name == wanted).unwrap();
        let (first, wanted, empty) = (at("a.bin"), at("b/wanted.txt"), at("empty.txt"));
        assert_eq!((listed.len(), first < wanted), (5, true));
        assert_eq!(head(&path, wanted, 8), b"the want");
        assert!(within_reach(&path, wanted) && within_reach(&path, empty) && !within_reach(&path, 9));
        assert_eq!(all(&path, &[wanted, empty]), [(empty, Vec::new()), (wanted, b"the wanted one".to_vec())]);

        // A cancel is noticed while a file in the way is unpacked, and while a wanted one is.
        let cancel = AtomicBool::new(true);
        assert!(!unpack(&path, &[wanted], &cancel, &mut |_, _| panic!("nothing is reached")).unwrap());
        assert!(!unpack(&path, &[first, wanted], &AtomicBool::new(false), &mut |_, _| Ok(false)).unwrap());
        // What the taker fails with (a full memory stick) comes back as it is.
        let error = unpack(&path, &[first], &AtomicBool::new(false), &mut |_, _| Err(io::Error::other("no room"))).unwrap_err();
        assert_eq!(error.to_string(), "no room");
        assert!(unpack(&path, &[9], &AtomicBool::new(false), &mut |_, _| Ok(true)).is_err());

        // Not solid: each file is reached on its own.
        sevenz(&path, &[("a.bin", &big), ("wanted.txt", b"the wanted one")], false);
        assert_eq!(all(&path, &[1]), [(1, b"the wanted one".to_vec())]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
