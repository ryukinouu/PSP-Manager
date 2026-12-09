//! What the user drops on the window, as a tree of files: a file, a folder with everything in
//! it, or the inside of a zip or 7z archive. The rest of the app does not care which.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::sevenz;

/// Where a file's bytes come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Src {
    File(PathBuf),
    /// One file of a zip archive, by its number in the archive.
    Zip { archive: PathBuf, index: usize },
    /// One file of a 7z archive, by its number in the archive.
    SevenZ { archive: PathBuf, index: usize },
}

/// Why an archive cannot be looked into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Its files (or their names too) are locked with a password.
    Password,
    /// It is packed in a way this app cannot unpack; the method's name.
    Method(String),
    /// It is not an archive, or a damaged one.
    Damaged,
}

/// A file or folder of what was dropped.
#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// A file's bytes.
    pub src: Option<Src>,
    /// On this computer, if it is a real file or folder (not something inside an archive).
    pub path: Option<PathBuf>,
    pub children: Vec<Node>,
}

/// More files than anyone drops on purpose; a folder with more is refused.
const MAX_FILES: usize = 50_000;

fn too_many() -> io::Error {
    io::Error::other("There are too many files in there to add at once.")
}

impl Node {
    fn new_folder(name: String, path: Option<PathBuf>) -> Node {
        Node { name, folder: true, size: 0, src: None, path, children: Vec::new() }
    }

    /// A file or a folder on this computer, with all that is in it.
    pub fn from_path(path: &Path) -> io::Result<Node> {
        let mut budget = MAX_FILES;
        Self::walk(path, &mut budget)
    }

    fn walk(path: &Path, budget: &mut usize) -> io::Result<Node> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
        let meta = std::fs::metadata(path)?;
        if !meta.is_dir() {
            *budget = budget.checked_sub(1).ok_or_else(too_many)?;
            return Ok(Node { name, folder: false, size: meta.len(), src: Some(Src::File(path.into())), path: Some(path.into()), children: Vec::new() });
        }
        let mut node = Node::new_folder(name, Some(path.into()));
        let mut entries: Vec<PathBuf> = std::fs::read_dir(path)?.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for entry in entries {
            // A file that cannot be read (in use, no permission) is left out, not fatal.
            match Self::walk(&entry, budget) {
                Ok(child) => node.children.push(child),
                Err(e) if e.kind() == io::ErrorKind::Other => return Err(e),
                Err(_) => {}
            }
        }
        Ok(node)
    }

    /// An empty folder named after an archive, for what is in the archive.
    fn for_archive(path: &Path) -> Node {
        Node::new_folder(path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), None)
    }

    /// Puts one entry of an archive into the tree, at the path it has in the archive. A path
    /// that would lead out of the folder the archive is unpacked into is left out.
    fn add_entry(&mut self, inside: &str, folder: bool, size: u64, src: Src) {
        let parts: Vec<&str> = inside.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".").collect();
        if parts.iter().any(|part| *part == ".." || part.contains(':')) {
            return;
        }
        let Some((last, folders)) = parts.split_last() else { return };
        let mut at = self;
        for part in folders {
            at = at.folder_named(part);
        }
        if folder {
            at.folder_named(last);
        } else {
            at.children.push(Node { name: last.to_string(), folder: false, size, src: Some(src), path: None, children: Vec::new() });
        }
    }

    /// The inside of a zip archive, as a folder named after the archive.
    pub fn from_zip(path: &Path) -> Result<Node, Problem> {
        let mut archive = File::open(path).ok().and_then(|file| zip::ZipArchive::new(file).ok()).ok_or(Problem::Damaged)?;
        if archive.len() > MAX_FILES {
            return Err(Problem::Damaged);
        }
        let mut root = Node::for_archive(path);
        for index in 0..archive.len() {
            // A file that needs a password cannot be opened; `by_index_raw` still tells of it.
            let entry = archive.by_index_raw(index).map_err(|_| Problem::Damaged)?;
            if entry.encrypted() {
                return Err(Problem::Password);
            }
            let Some(inside) = entry.enclosed_name() else { continue };
            root.add_entry(&inside.to_string_lossy(), entry.is_dir(), entry.size(), Src::Zip { archive: path.into(), index });
        }
        Ok(root)
    }

    /// The inside of a 7z archive, as a folder named after the archive.
    pub fn from_7z(path: &Path) -> Result<Node, Problem> {
        let entries = sevenz::list(path)?;
        if entries.len() > MAX_FILES {
            return Err(Problem::Damaged);
        }
        let mut root = Node::for_archive(path);
        for (index, entry) in entries.into_iter().enumerate() {
            root.add_entry(&entry.name, entry.folder, entry.size, Src::SevenZ { archive: path.into(), index });
        }
        Ok(root)
    }

    /// The inside of an archive, if `ext` is the extension of a kind this app opens.
    pub fn from_archive(path: &Path, ext: &str) -> Option<Result<Node, Problem>> {
        match ext {
            "zip" => Some(Node::from_zip(path)),
            "7z" => Some(Node::from_7z(path)),
            _ => None,
        }
    }

    fn folder_named(&mut self, name: &str) -> &mut Node {
        let at = match self.children.iter().position(|child| child.folder && child.name == name) {
            Some(at) => at,
            None => {
                self.children.push(Node::new_folder(name.to_string(), None));
                self.children.len() - 1
            }
        };
        &mut self.children[at]
    }

    /// A file directly in this folder, by name; capitals do not matter.
    pub fn file(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| !child.folder && child.name.eq_ignore_ascii_case(name))
    }

    /// Every file in this folder and below, with its path from here (`sub/name.ext`). For a
    /// file: itself, under its own name.
    pub fn files(&self) -> Vec<(String, &Node)> {
        fn gather<'a>(node: &'a Node, prefix: &str, out: &mut Vec<(String, &'a Node)>) {
            for child in &node.children {
                let path = if prefix.is_empty() { child.name.clone() } else { format!("{prefix}/{}", child.name) };
                if child.folder {
                    gather(child, &path, out);
                } else {
                    out.push((path, child));
                }
            }
        }
        let mut out = Vec::new();
        if self.folder {
            gather(self, "", &mut out);
        } else {
            out.push((self.name.clone(), self));
        }
        out
    }
}

/// The first bytes of a file, at most `max`. Nothing if it cannot be read.
pub fn head(src: &Src, max: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    let read = match src {
        Src::File(path) => File::open(path).and_then(|file| file.take(max as u64).read_to_end(&mut bytes)),
        Src::Zip { archive, index } => File::open(archive).and_then(|file| {
            let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
            let entry = archive.by_index(*index).map_err(io::Error::other)?;
            // Kept in a variable so that the reader is gone before the archive it reads from.
            #[allow(clippy::let_and_return)]
            let read = entry.take(max as u64).read_to_end(&mut bytes);
            read
        }),
        Src::SevenZ { archive, index } => return sevenz::head(archive, *index, max),
    };
    if read.is_err() {
        bytes.clear();
    }
    bytes
}

/// The file's name without its last extension, and that extension in small letters.
pub fn split_name(name: &str) -> (&str, String) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext.to_ascii_lowercase()),
        _ => (name, String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{self, fixture};
    use crate::testkit::{put, scratch, sevenz, zip};

    #[test]
    fn a_folder_becomes_a_tree() {
        let dir = scratch("source-folder");
        put(&dir, "Album/01.mp3", b"one");
        put(&dir, "Album/art/cover.jpg", b"picture");
        let node = Node::from_path(&dir.join("Album")).unwrap();
        assert!(node.folder && node.name == "Album");
        let files: Vec<(String, u64)> = node.files().into_iter().map(|(path, file)| (path, file.size)).collect();
        assert_eq!(files, [("01.mp3".to_string(), 3), ("art/cover.jpg".to_string(), 7)]);
        assert!(node.file("01.MP3").is_some() && node.file("art").is_none());
        let file = Node::from_path(&dir.join("Album/01.mp3")).unwrap();
        assert_eq!(file.files().len(), 1);
        assert_eq!(head(file.src.as_ref().unwrap(), 2), b"on");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_archive_becomes_a_tree() {
        let dir = scratch("source-zip");
        let path = dir.join("Tool v2.zip");
        zip(&path, &[("Tool/", b""), ("Tool/EBOOT.PBP", b"\0PBP data"), ("Tool/data/a.bin", b"12345"), ("readme.txt", b"hi")]);
        let node = Node::from_zip(&path).unwrap();
        assert_eq!(node.name, "Tool v2");
        let files: Vec<String> = node.files().into_iter().map(|(path, _)| path).collect();
        assert_eq!(files, ["Tool/EBOOT.PBP", "Tool/data/a.bin", "readme.txt"]);
        let tool = &node.children[0];
        assert_eq!(head(tool.file("eboot.pbp").unwrap().src.as_ref().unwrap(), 4), b"\0PBP");
        assert!(Node::from_zip(&dir.join("missing.zip")).is_err());
        std::fs::write(dir.join("broken.zip"), b"not a zip").unwrap();
        assert!(Node::from_zip(&dir.join("broken.zip")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_7z_archive_becomes_a_tree() {
        let node = Node::from_7z(&fixture("7z/tool.7z")).unwrap();
        assert_eq!(node.name, "tool");
        let mut files: Vec<(String, u64)> = node.files().into_iter().map(|(path, file)| (path, file.size)).collect();
        files.sort();
        assert_eq!(files, [("Tool/EBOOT.PBP".to_string(), fixtures::tool().len() as u64), ("Tool/data/empty.txt".to_string(), 0), ("Tool/data/font.bin".to_string(), 3000)]);
        let tool = &node.children[0];
        assert!(tool.children.iter().any(|child| child.folder && child.name == "saves"), "an empty folder is kept");
        assert!(tool.path.is_none() && tool.file("EBOOT.PBP").unwrap().path.is_none());
        assert_eq!(head(tool.file("eboot.pbp").unwrap().src.as_ref().unwrap(), 4), b"\0PBP");

        // The same tree whichever kind of archive it is, by the archive's extension.
        let dir = scratch("source-7z");
        let entries: [(&str, &[u8]); 3] = [("Tool/EBOOT.PBP", b"\0PBP data"), ("Tool/data/a.bin", b"12345"), ("readme.txt", b"hi")];
        zip(&dir.join("a.zip"), &entries);
        sevenz(&dir.join("a.7z"), &entries, true);
        let tree = |name: &str, ext: &str| Node::from_archive(&dir.join(name), ext).unwrap().unwrap().files().into_iter().map(|(path, file)| (path, file.size)).collect::<Vec<_>>();
        assert_eq!(tree("a.zip", "zip"), tree("a.7z", "7z"));
        assert!(Node::from_archive(&dir.join("a.zip"), "rar").is_none());

        assert_eq!(Node::from_7z(&fixture("7z/password.7z")).err(), Some(Problem::Password));
        assert_eq!(Node::from_7z(&dir.join("missing.7z")).err(), Some(Problem::Damaged));
        assert_eq!(Node::from_7z(&dir.join("a.zip")).err(), Some(Problem::Damaged));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_split_at_the_last_dot() {
        assert_eq!(split_name("Game.Final.ISO"), ("Game.Final", "iso".to_string()));
        assert_eq!(split_name("README"), ("README", String::new()));
        assert_eq!(split_name(".hidden"), (".hidden", String::new()));
    }
}
