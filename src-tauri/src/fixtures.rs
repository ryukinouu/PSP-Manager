//! The files in `src-tauri/fixtures`: archives and patches made by the real tools (7-Zip,
//! xdelta3, MakePPF) from made-up files. The made-up files are not kept in the repository:
//! they are made again here each time, so a test can compare what comes out of an archive or
//! a patch with what went in. fixtures/make.sh says how the fixtures were made; if anything
//! here changes what `game`, `tool`, `before` or the `after`s give, they have to be made again.

use std::path::{Path, PathBuf};

use crate::testkit::{iso, pbp, put, sfo, PNG};

/// A file of `src-tauri/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name)
}

pub fn read(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap_or_else(|e| panic!("fixtures/{name}: {e}"))
}

/// Bytes that look random and are the same on every run: they cannot be packed smaller.
pub fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

const JAPANESE: [&str; 16] =
    ["sore", "wa", "nan", "desu", "ka", "watashi", "no", "namae", "hikari", "michi", "hashire", "yoru", "machi", "kaze", "tooi", "ima"];
const ENGLISH: [&str; 16] =
    ["what", "is", "that", "my", "name", "the", "light", "road", "run", "night", "city", "wind", "far", "now", "drift", "again"];

/// Lines of made-up dialogue, the same on every run: bytes that pack well.
pub fn script(seed: u64, len: usize, words: &[&str]) -> Vec<u8> {
    let picks = noise(seed, len);
    let mut text = Vec::with_capacity(len + 16);
    let mut pick = picks.iter();
    while text.len() < len {
        let count = 3 + pick.next().copied().unwrap_or(0) as usize % 6;
        for word in 0..count {
            if word > 0 {
                text.push(b' ');
            }
            text.extend_from_slice(words[pick.next().copied().unwrap_or(0) as usize % words.len()].as_bytes());
        }
        text.extend_from_slice(b".\n");
    }
    text.truncate(len);
    text
}

// ---- what the 7z archives hold ------------------------------------------------------------------

pub const README: &[u8] = b"About this game: it is made up, for the tests of PSP-Manager.\n";
pub const COVER: &[u8] = b"\xff\xd8\xff\xe0 not really a picture, but named like one";

/// `Lumen Drift (USA).iso` in the archives: a game, with some text after it so that there is
/// something to pack.
pub fn game() -> Vec<u8> {
    let mut image = iso(Some((&sfo(&[("TITLE", "Lumen Drift"), ("DISC_ID", "ULUS10041"), ("CATEGORY", "UG")], &[]), Some(PNG))), false);
    image.extend(script(21, 60_000, &ENGLISH));
    image
}

/// `Tool/EBOOT.PBP` in tool.7z.
pub fn tool() -> Vec<u8> {
    pbp(&sfo(&[("TITLE", "Tiny Tool"), ("CATEGORY", "MG")], &[]), Some(PNG))
}

// ---- what the patches were made from ------------------------------------------------------------

/// The text at the end of text.ppf.
pub const FILE_ID: &[u8] = b"Lumen Drift in English
A made-up patch, for the tests of PSP-Manager.
";

const SECTOR: usize = 2048;

/// A game's disc with these files after its PARAM.SFO and icon, each starting at a sector.
fn disc(title: &str, files: &[Vec<u8>]) -> Vec<u8> {
    let mut image = iso(Some((&sfo(&[("TITLE", title), ("DISC_ID", "ULJM05041"), ("CATEGORY", "UG")], &[]), Some(PNG))), false);
    for file in files {
        image.extend(file);
        image.resize(image.len().div_ceil(SECTOR) * SECTOR, 0);
    }
    image
}

/// The game as it was released: its title and its script are in Japanese (in Latin letters).
pub fn before() -> Vec<u8> {
    disc("Rumen Dorifuto", &[noise(1, 400_000), script(2, 12_000, &JAPANESE), noise(3, 500_000), script(4, 10_000, &JAPANESE), noise(5, 250_000)])
}

/// The game translated, as a patch made with xdelta3 leaves it: the script is longer, files
/// have moved, small fixes are all over, and a file was added. Its size is another.
pub fn after() -> Vec<u8> {
    let mut sound = noise(1, 400_000);
    for at in (1500..sound.len() - 2).step_by(2900) {
        sound[at] ^= 0xff;
        sound[at + 1] = (at / 2900) as u8;
    }
    let mut pictures = noise(3, 500_000);
    let moved: Vec<u8> = pictures.drain(20_000..26_000).collect();
    pictures.splice(300_000..300_000, moved);
    let mut menu = script(4, 10_000, &JAPANESE);
    for (n, at) in (500..9_000).step_by(1700).enumerate() {
        menu.splice(at..at + 300, script(30 + n as u64, 340 + n * 25, &ENGLISH));
    }
    disc("Lumen Drift", &[sound, script(6, 14_500, &ENGLISH), pictures, menu, noise(5, 250_000), noise(7, 3_000)])
}

/// The game translated, as a PPF patch leaves it: bytes are written over where they are, and
/// nothing moves.
pub fn after_in_place() -> Vec<u8> {
    let mut image = before();
    let title = image.windows(14).position(|bytes| bytes == b"Rumen Dorifuto").expect("the title is in the image");
    image[title..title + 14].copy_from_slice(b"Lumen Drift\0\0\0");
    let japanese = script(2, 12_000, &JAPANESE);
    let text = image.windows(40).position(|bytes| bytes == &japanese[..40]).expect("the script is in the image");
    let english = script(6, 12_000, &ENGLISH);
    image[text..text + english.len()].copy_from_slice(&english);
    // A picture drawn anew: every byte of it is another, so its changes are as long as a
    // change can be.
    for byte in &mut image[450_000..450_700] {
        *byte ^= 0xff;
    }
    for at in (700_000..image.len()).step_by(41_000) {
        image[at] ^= 0x5a;
    }
    image
}

/// Writes the made-up files for fixtures/make.sh to pack and to make patches from.
#[test]
#[ignore = "makes the fixtures' inputs: run it by name, with PSP_MANAGER_FIXTURE_INPUTS set"]
fn fixture_inputs() {
    let base = PathBuf::from(std::env::var_os("PSP_MANAGER_FIXTURE_INPUTS").expect("PSP_MANAGER_FIXTURE_INPUTS names the folder to make them in"));
    put(&base, "7z/game/Lumen Drift (USA).iso", &game());
    put(&base, "7z/game/readme.txt", README);
    put(&base, "7z/game/cover.jpg", COVER);
    put(&base, "7z/tool/Tool/EBOOT.PBP", &tool());
    put(&base, "7z/tool/Tool/data/font.bin", &noise(12, 3000));
    put(&base, "7z/tool/Tool/data/empty.txt", b"");
    std::fs::create_dir_all(base.join("7z/tool/Tool/saves")).unwrap();
    put(&base, "patch/before.iso", &before());
    put(&base, "patch/after.iso", &after());
    put(&base, "patch/after-in-place.iso", &after_in_place());
    put(&base, "patch/file_id.diz", FILE_ID);
}

#[test]
fn the_made_up_files_are_what_the_fixtures_were_made_from() {
    // A change to the files above without making the fixtures again would let tests that
    // compare with them fail in confusing ways; this one says what happened.
    let sums: Vec<u32> = [game(), tool(), before(), after(), after_in_place()].iter().map(|bytes| crate::patch::adler32(bytes)).collect();
    assert_eq!(sums, SUMS, "the made-up files have changed: make the fixtures again (fixtures/make.sh) and put these sums here");
    assert_eq!((before().len(), after().len(), after_in_place().len()), (1_224_704, 1_234_944, 1_224_704));
    assert_ne!(before(), after_in_place());
}

/// The Adler-32 sums of `game`, `tool`, `before`, `after` and `after_in_place`.
const SUMS: [u32; 5] = [2_052_391_296, 768_221_667, 1_340_754_796, 1_934_756_071, 2_567_111_846];
