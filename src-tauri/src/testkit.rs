//! Made-up PSP files for the tests: PARAM.SFO, EBOOT.PBP, disc images, archives and a stand-in
//! memory stick in a scratch folder. Nothing here touches a real PSP.

use std::io::Write;
use std::path::{Path, PathBuf};

/// A 1×1 picture: the smallest PNG there is.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01,
    0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41,
    0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// An empty scratch folder of its own for one test.
pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("psp-manager-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Keeps the tests away from the settings of the person running them: the app's settings folder
/// is a scratch folder for this run.
pub fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| std::env::set_var("PSP_MANAGER_DATA", scratch("settings")));
}

/// A scratch folder laid out like a memory stick.
pub fn stick(name: &str) -> PathBuf {
    let root = scratch(name);
    for dir in ["PSP/GAME", "PSP/SAVEDATA", "ISO", "SEPLUGINS", "MUSIC", "PICTURE", "VIDEO"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    root
}

/// Writes a file, making its folders.
pub fn put(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A PARAM.SFO with these text and number values.
pub fn sfo(text: &[(&str, &str)], numbers: &[(&str, u32)]) -> Vec<u8> {
    let mut entries: Vec<(&str, u16, Vec<u8>)> = Vec::new();
    for (key, value) in text {
        let mut bytes = value.as_bytes().to_vec();
        bytes.push(0);
        entries.push((key, 0x0204, bytes));
    }
    for (key, value) in numbers {
        entries.push((key, 0x0404, value.to_le_bytes().to_vec()));
    }
    let mut index = Vec::new();
    let mut keys = Vec::new();
    let mut data = Vec::new();
    for (key, format, value) in &entries {
        let padded = value.len().div_ceil(4) * 4;
        index.extend_from_slice(&(keys.len() as u16).to_le_bytes());
        index.extend_from_slice(&format.to_le_bytes());
        index.extend_from_slice(&(value.len() as u32).to_le_bytes());
        index.extend_from_slice(&(padded as u32).to_le_bytes());
        index.extend_from_slice(&(data.len() as u32).to_le_bytes());
        keys.extend_from_slice(key.as_bytes());
        keys.push(0);
        data.extend_from_slice(value);
        data.resize(data.len() + padded - value.len(), 0);
    }
    keys.resize(keys.len().div_ceil(4) * 4, 0);
    let keys_at = 20 + index.len();
    let mut out = b"\0PSF".to_vec();
    out.extend_from_slice(&0x0101u32.to_le_bytes());
    out.extend_from_slice(&(keys_at as u32).to_le_bytes());
    out.extend_from_slice(&((keys_at + keys.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend(index);
    out.extend(keys);
    out.extend(data);
    out
}

/// An EBOOT.PBP with this PARAM.SFO, maybe an icon, and a few bytes of program.
pub fn pbp(sfo: &[u8], icon: Option<&[u8]>) -> Vec<u8> {
    let icon = icon.unwrap_or(&[]);
    let program = b"~PSP made-up program";
    let sfo_at = 40;
    let icon_at = sfo_at + sfo.len();
    let rest_at = icon_at + icon.len();
    let end = rest_at + program.len();
    let mut out = b"\0PBP".to_vec();
    out.extend_from_slice(&0x0001_0000u32.to_le_bytes());
    for offset in [sfo_at, icon_at, rest_at, rest_at, rest_at, rest_at, rest_at, end] {
        out.extend_from_slice(&(offset as u32).to_le_bytes());
    }
    out.extend_from_slice(sfo);
    out.extend_from_slice(icon);
    out.extend_from_slice(program);
    out
}

const SECTOR: usize = 2048;

fn record(name: &[u8], sector: usize, size: usize, folder: bool) -> Vec<u8> {
    let len = (33 + name.len()).div_ceil(2) * 2;
    let mut r = vec![0u8; len];
    r[0] = len as u8;
    r[2..6].copy_from_slice(&(sector as u32).to_le_bytes());
    r[6..10].copy_from_slice(&(sector as u32).to_be_bytes());
    r[10..14].copy_from_slice(&(size as u32).to_le_bytes());
    r[14..18].copy_from_slice(&(size as u32).to_be_bytes());
    r[25] = if folder { 2 } else { 0 };
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    r
}

/// A disc image. `game` gives it a PSP_GAME folder with this PARAM.SFO and maybe an icon;
/// `video` gives it a UMD_VIDEO folder.
pub fn iso(game: Option<(&[u8], Option<&[u8]>)>, video: bool) -> Vec<u8> {
    const ROOT: usize = 18;
    const GAME: usize = 19;
    const VIDEO: usize = 20;
    const FILES: usize = 21;
    let mut sectors: Vec<Vec<u8>> = vec![Vec::new(); FILES];

    let mut volume = vec![0u8; SECTOR];
    volume[0] = 1;
    volume[1..6].copy_from_slice(b"CD001");
    volume[6] = 1;
    let root_record = record(&[0], ROOT, SECTOR, true);
    volume[156..156 + root_record.len()].copy_from_slice(&root_record);
    sectors[16] = volume;
    let mut end = vec![0u8; SECTOR];
    end[0] = 255;
    end[1..6].copy_from_slice(b"CD001");
    sectors[17] = end;

    let mut root = [record(&[0], ROOT, SECTOR, true), record(&[1], ROOT, SECTOR, true)].concat();
    if let Some((sfo, icon)) = game {
        root.extend(record(b"PSP_GAME", GAME, SECTOR, true));
        let mut dir = [record(&[0], GAME, SECTOR, true), record(&[1], ROOT, SECTOR, true)].concat();
        let mut next = FILES;
        for (name, bytes) in [(&b"ICON0.PNG;1"[..], icon), (&b"PARAM.SFO;1"[..], Some(sfo))] {
            let Some(bytes) = bytes else { continue };
            dir.extend(record(name, next, bytes.len(), false));
            for chunk in bytes.chunks(SECTOR) {
                sectors.push(chunk.to_vec());
            }
            next = sectors.len();
        }
        sectors[GAME] = dir;
    }
    if video {
        root.extend(record(b"UMD_VIDEO", VIDEO, SECTOR, true));
        sectors[VIDEO] = [record(&[0], VIDEO, SECTOR, true), record(&[1], ROOT, SECTOR, true)].concat();
    }
    sectors[ROOT] = root;

    let mut out = Vec::new();
    for mut sector in sectors {
        sector.resize(SECTOR, 0);
        out.extend(sector);
    }
    out
}

/// The image cut into blocks behind a block table, as CSO and ZSO files are. Every fifth block
/// is stored as it is, which both kinds allow.
fn packed(magic: &[u8; 4], iso: &[u8], pack: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let blocks: Vec<&[u8]> = iso.chunks(SECTOR).collect();
    let mut out = magic.to_vec();
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&(iso.len() as u64).to_le_bytes());
    out.extend_from_slice(&(SECTOR as u32).to_le_bytes());
    out.extend_from_slice(&[1, 0, 0, 0]);
    let mut table = Vec::new();
    let mut data = Vec::new();
    let data_at = 24 + (blocks.len() + 1) * 4;
    for (i, block) in blocks.iter().enumerate() {
        let at = (data_at + data.len()) as u32;
        if i % 5 == 0 {
            table.extend_from_slice(&(at | 0x8000_0000).to_le_bytes());
            data.extend_from_slice(block);
        } else {
            table.extend_from_slice(&at.to_le_bytes());
            data.extend(pack(block));
        }
    }
    table.extend_from_slice(&((data_at + data.len()) as u32).to_le_bytes());
    out.extend(table);
    out.extend(data);
    out
}

pub fn cso(iso: &[u8]) -> Vec<u8> {
    packed(b"CISO", iso, |block| {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(block).unwrap();
        encoder.finish().unwrap()
    })
}

pub fn zso(iso: &[u8]) -> Vec<u8> {
    // LZ4 without any copying: one run of literals.
    packed(b"ZISO", iso, |block| {
        let mut out = vec![0xf0];
        let mut rest = block.len() - 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
        out.extend_from_slice(block);
        out
    })
}

/// ARK-4's list of ISO games, PSP/SYSTEM/ISOCACHE.BIN (see isocache.rs): these entries first,
/// each `(path, image size, opnssmp_type, in use)`, and the rest of its 32 not in use. Every
/// other byte is made up and not zero, as what ARK-4 leaves in an entry is.
pub fn iso_cache(entries: &[(&str, u64, u32, bool)]) -> Vec<u8> {
    let mut out = 0xc01d_b15d_u32.wrapping_add(0x4_0011).to_le_bytes().to_vec();
    for slot in 0..32 {
        let mut entry: Vec<u8> = (0..284).map(|i| (i * 7 + slot * 13) as u8 | 1).collect();
        let (name, size, opnssmp, used) = entries.get(slot).copied().unwrap_or(("", 0, 0xdead_beef, false));
        entry[0..4].copy_from_slice(&u32::from(used).to_le_bytes());
        entry[8..12].copy_from_slice(&(size as u32).to_le_bytes());
        entry[16..20].copy_from_slice(&opnssmp.to_le_bytes());
        if !name.is_empty() {
            entry[20..148].fill(0);
            entry[20..20 + name.len()].copy_from_slice(name.as_bytes());
        }
        out.extend(entry);
    }
    out
}

/// A zip archive with these files (a name ending in `/` is a folder).
pub fn zip(path: &Path, files: &[(&str, &[u8])]) {
    let mut writer = ::zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = ::zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        if name.ends_with('/') {
            writer.add_directory(name.trim_end_matches('/'), options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
    }
    writer.finish().unwrap();
}

/// A 7z archive with these files (a name ending in `/` is a folder). With `solid` the files
/// are packed together as one stream, the way 7-Zip does it; folders and empty files come
/// first in the archive either way.
pub fn sevenz(path: &Path, files: &[(&str, &[u8])], solid: bool) {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
    let mut writer = ArchiveWriter::create(path).unwrap();
    let mut together: Vec<(ArchiveEntry, SourceReader<&[u8]>)> = Vec::new();
    for (name, bytes) in files {
        if name.ends_with('/') {
            writer.push_archive_entry::<&[u8]>(ArchiveEntry::new_directory(name.trim_end_matches('/')), None).unwrap();
        } else if bytes.is_empty() {
            writer.push_archive_entry::<&[u8]>(ArchiveEntry::new_file(name), None).unwrap();
        } else if solid {
            together.push((ArchiveEntry::new_file(name), SourceReader::new(*bytes)));
        } else {
            writer.push_archive_entry(ArchiveEntry::new_file(name), Some(*bytes)).unwrap();
        }
    }
    if !together.is_empty() {
        let (entries, readers) = together.into_iter().unzip();
        writer.push_archive_entries(entries, readers).unwrap();
    }
    writer.finish().unwrap();
}

/// A real picture of this size: a two-colour gradient, as a PNG.
pub fn picture(width: u32, height: u32, from: [u8; 3], to: [u8; 3]) -> Vec<u8> {
    let mut rows = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    for y in 0..height {
        rows.push(0);
        for x in 0..width {
            let part = (x + y) as f32 / (width + height) as f32;
            for channel in 0..3 {
                rows.push((from[channel] as f32 + (to[channel] as f32 - from[channel] as f32) * part) as u8);
            }
        }
    }
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(&rows).unwrap();
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = PNG[..8].to_vec();
    for (kind, data) in [(b"IHDR", header), (b"IDAT", packed.finish().unwrap()), (b"IEND", Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(&data);
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        out.extend_from_slice(&crc.sum().to_be_bytes());
    }
    out
}
