//! The few calls the app makes itself on Linux and macOS: the room on a volume and whether it is
//! FAT, the volumes that are mounted, reading a file past the system's cache, and showing
//! something in the desktop's file manager. The same names as in win.rs, so the rest of the app
//! calls `os::...` on every system.

use std::ffi::{CString, OsString};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::mounts;

/// What the file manager is called, as the window names it.
#[cfg(target_os = "macos")]
pub const FILE_MANAGER: &str = "Finder";
#[cfg(not(target_os = "macos"))]
pub const FILE_MANAGER: &str = "the file manager";

fn c_path(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

/// The size of the volume `path` is on and the room left on it, in bytes.
#[cfg(not(target_os = "macos"))]
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let path = c_path(path)?;
    // SAFETY: statvfs is plain data, for which all zeroes is a valid value.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path is a zero-terminated string and `stat` a statvfs, both living through
    // the call.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let unit = stat.f_frsize as u64;
    Some((stat.f_blocks as u64 * unit, stat.f_bavail as u64 * unit))
}

/// macOS keeps block counts in 64 bits only in `statfs`.
#[cfg(target_os = "macos")]
fn statfs(path: &Path) -> Option<libc::statfs> {
    let path = c_path(path)?;
    // SAFETY: statfs is plain data, for which all zeroes is a valid value.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path is a zero-terminated string and `stat` a statfs, both living through the
    // call.
    (unsafe { libc::statfs(path.as_ptr(), &mut stat) } == 0).then_some(stat)
}

#[cfg(target_os = "macos")]
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let stat = statfs(path)?;
    let unit = u64::from(stat.f_bsize);
    Some((stat.f_blocks * unit, stat.f_bavail * unit))
}

/// The file system's name in a statfs, such as `msdos` or `apfs`.
#[cfg(target_os = "macos")]
fn system_name(stat: &libc::statfs) -> String {
    let bytes: Vec<u8> = stat.f_fstypename.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Whether `path` is on a FAT volume (FAT32 or the older FAT16), which cannot hold a file of
/// 4 GB or more. exFAT can.
#[cfg(target_os = "macos")]
pub fn is_fat(path: &Path) -> bool {
    statfs(path).is_some_and(|stat| system_name(&stat) == "msdos")
}

#[cfg(not(target_os = "macos"))]
pub fn is_fat(path: &Path) -> bool {
    /// Linux's mark for FAT (`MSDOS_SUPER_MAGIC`), whichever driver (vfat, msdos) mounted it.
    const MSDOS_SUPER_MAGIC: i64 = 0x4d44;
    let Some(path) = c_path(path) else { return false };
    // SAFETY: statfs is plain data, for which all zeroes is a valid value.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path is a zero-terminated string and `stat` a statfs, both living through the
    // call.
    let ok = unsafe { libc::statfs(path.as_ptr(), &mut stat) } == 0;
    #[allow(clippy::unnecessary_cast)]
    let fat = ok && stat.f_type as i64 == MSDOS_SUPER_MAGIC;
    fat
}

/// The mounted volumes that may be memory sticks, from the mount table (the folders for them
/// looked into where there is none). Nothing here is asked anything yet.
#[cfg(not(target_os = "macos"))]
pub fn volumes() -> Vec<PathBuf> {
    let root = Path::new("/");
    match std::fs::read_to_string("/proc/self/mounts") {
        Ok(table) if !table.trim().is_empty() => mounts::from_table(root, &table),
        _ => {
            let user = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).ok();
            mounts::listed(root, user.as_deref())
        }
    }
}

/// The volumes in /Volumes that are on this Mac or plugged into it: network shares, which are
/// mounted there too, are left out, as is the start-up disk.
#[cfg(target_os = "macos")]
pub fn volumes() -> Vec<PathBuf> {
    let mut list: *mut libc::statfs = std::ptr::null_mut();
    // SAFETY: getmntinfo points `list` at an array of `count` statfs that the system owns; with
    // MNT_NOWAIT it answers from what it knows and asks no volume, so a share that is gone
    // cannot hold it up.
    let count = unsafe { libc::getmntinfo(&mut list, libc::MNT_NOWAIT) };
    if count <= 0 || list.is_null() {
        return mounts::volumes(Path::new("/"));
    }
    // SAFETY: as above; the array is read before anything else could change it.
    let all = unsafe { std::slice::from_raw_parts(list, count as usize) };
    let mut found: Vec<PathBuf> = all
        .iter()
        .filter(|stat| stat.f_flags & libc::MNT_LOCAL as u32 != 0)
        .filter_map(|stat| {
            let bytes: Vec<u8> = stat.f_mntonname.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            let place = String::from_utf8_lossy(&bytes).into_owned();
            mounts::in_volumes(&place).then(|| PathBuf::from(place))
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// A file opened so that each read goes to the drive, past what Linux keeps of it in memory
/// (`O_DIRECT`). Such a read has to start at a block's edge, be whole blocks long and go into
/// memory that starts at a block's edge: check.rs reads whole MiB into memory aligned to 4 KiB.
/// Some file systems refuse `O_DIRECT` (tmpfs, many FUSE ones such as exfat-fuse): there the file
/// is read the ordinary way, and before each read the system is told to drop what it keeps of
/// that part of the file (`POSIX_FADV_DONTNEED`), so the read goes to the drive all the same.
#[cfg(not(target_os = "macos"))]
pub struct Uncached {
    file: File,
    path: PathBuf,
    direct: bool,
}

#[cfg(not(target_os = "macos"))]
impl Uncached {
    pub fn open(path: &Path) -> io::Result<Uncached> {
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECT).open(path) {
            Ok(file) => Ok(Uncached { file, path: path.to_path_buf(), direct: true }),
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) => Ok(Uncached { file: File::open(path)?, path: path.to_path_buf(), direct: false }),
            Err(e) => Err(e),
        }
    }

    /// Reads at `offset` into `buf`. Fewer bytes than asked for only at the file's end.
    pub fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if self.direct {
            match self.file.read_at(buf, offset) {
                // A file system that takes the flag when the file is opened but not for reading.
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {
                    self.file = File::open(&self.path)?;
                    self.direct = false;
                }
                read => return read,
            }
        }
        // SAFETY: the descriptor is the open file's, which lives through the call; the call only
        // advises the system and changes no memory of ours.
        unsafe {
            libc::posix_fadvise(self.file.as_raw_fd(), offset as libc::off_t, buf.len() as libc::off_t, libc::POSIX_FADV_DONTNEED);
        }
        self.file.read_at(buf, offset)
    }
}

/// A file opened so that each read goes to the drive, past what macOS keeps of it in memory
/// (`F_NOCACHE`).
#[cfg(target_os = "macos")]
pub struct Uncached(File);

#[cfg(target_os = "macos")]
impl Uncached {
    pub fn open(path: &Path) -> io::Result<Uncached> {
        let file = File::open(path)?;
        // SAFETY: the descriptor is the open file's, which lives through the call; F_NOCACHE takes
        // a number and changes no memory of ours.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Uncached(file))
    }

    /// Reads at `offset` into `buf`. Fewer bytes than asked for only at the file's end.
    pub fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_at(buf, offset)
    }
}

/// A command for a program of the system, without what an AppImage sets for its own programs:
/// when the app runs from one, `APPDIR` is where it is unpacked, and paths into it are put
/// before the system's in `LD_LIBRARY_PATH`, `XDG_DATA_DIRS`, `GTK_PATH` and the like, which
/// the file manager must not take over.
fn system_command(program: &str) -> Command {
    let mut command = Command::new(program);
    if let Some(appdir) = std::env::var("APPDIR").ok().filter(|dir| dir.len() > 1 && dir.starts_with('/')) {
        for (key, value) in outside_appdir(&appdir, std::env::vars_os()) {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// The variables of `vars` that hold paths into `appdir`, each with what is left without them
/// (`None` where nothing is).
fn outside_appdir(appdir: &str, vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(OsString, Option<String>)> {
    vars.filter(|(key, value)| key != "APPDIR" && value.to_string_lossy().contains(appdir))
        .map(|(key, value)| {
            let value = value.to_string_lossy();
            let kept: Vec<&str> = value.split(':').filter(|part| !part.is_empty() && !part.starts_with(appdir)).collect();
            (key, (!kept.is_empty()).then(|| kept.join(":")))
        })
        .collect()
}

/// Runs a program of the system and says whether it did what was asked.
#[cfg(not(target_os = "macos"))]
fn succeeds(command: &mut Command) -> bool {
    command.status().is_ok_and(|status| status.success())
}

/// `path` as a `file://` address, with everything but letters, digits, `/` and `-._~` written
/// as `%XX`.
pub fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Shows something in the file manager: a folder opened, a file selected in its folder.
#[cfg(target_os = "macos")]
pub fn reveal(path: &Path) -> Result<(), String> {
    let mut open = system_command("open");
    if !path.is_dir() {
        open.arg("-R");
    }
    match open.arg(path).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("Finder could not show it.".into()),
        Err(e) => Err(format!("Finder could not be opened: {e}")),
    }
}

/// Shows something in the file manager: a folder opened, a file selected in its folder. The
/// file managers of Linux desktops (Files, Dolphin, Nemo, Caja, Thunar...) take this through
/// the desktop's message bus (org.freedesktop.FileManager1); where none does, the folder is
/// opened with whatever opens folders (xdg-open).
#[cfg(not(target_os = "macos"))]
pub fn reveal(path: &Path) -> Result<(), String> {
    let folder = path.is_dir();
    let method = if folder { "ShowFolders" } else { "ShowItems" };
    let uri = file_uri(path);
    // dbus-send separates the items of an array with commas; file_uri has written those as %2C.
    let by_dbus_send = || {
        succeeds(
            system_command("dbus-send")
                .args(["--session", "--print-reply", "--reply-timeout=10000", "--dest=org.freedesktop.FileManager1", "--type=method_call"])
                .arg("/org/freedesktop/FileManager1")
                .arg(format!("org.freedesktop.FileManager1.{method}"))
                .arg(format!("array:string:{uri}"))
                .arg("string:"),
        )
    };
    // The same with GLib's tool; quotes in the address are %27 too.
    let by_gdbus = || {
        succeeds(
            system_command("gdbus")
                .args(["call", "--session", "--dest", "org.freedesktop.FileManager1", "--object-path", "/org/freedesktop/FileManager1", "--method"])
                .arg(format!("org.freedesktop.FileManager1.{method}"))
                .arg(format!("['{uri}']"))
                .arg(""),
        )
    };
    if by_dbus_send() || by_gdbus() {
        return Ok(());
    }
    let dir = if folder { path } else { path.parent().unwrap_or(path) };
    // xdg-open hands the folder to the file manager and returns at once.
    match system_command("xdg-open").arg(dir).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("No file manager could be opened for it.".into()),
        Err(e) => Err(format!("No file manager could be opened (xdg-open: {e}).")),
    }
}

/// Lets a file be written or deleted that is marked as not to be changed: gives its owner the
/// right to write it (and no one else more than they had).
pub fn unprotect(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = std::fs::metadata(path)?.permissions();
    let mode = permissions.mode();
    if mode & 0o200 == 0 {
        permissions.set_mode(mode | 0o200);
        std::fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

/// Before the window is made: settings for the web view of Linux (WebKitGTK) that keep its
/// window from staying blank. Each is set only if the user has not set it, so any can be
/// turned back on (`WEBKIT_DISABLE_DMABUF_RENDERER=0`).
///
/// - WebKitGTK draws through DMA-BUF buffers since 2.42. With NVIDIA's driver, in many virtual
///   machines and on some Wayland desktops that leaves the window blank or ends the app ("Error
///   71 (Protocol error) dispatching to Wayland display"). Drawing without them works on every
///   system and is plenty fast for this window, so it is off everywhere.
/// - With NVIDIA's own driver (it has /proc/driver/nvidia) the web view's compositing has also
///   been seen to leave the window blank, so that is off there too.
///
/// Nothing here picks X11 or Wayland: GTK takes the session's own (`GDK_BACKEND` chooses).
#[cfg(not(target_os = "macos"))]
pub fn prepare_web_view() {
    let nvidia = Path::new("/proc/driver/nvidia/version").exists();
    for (name, value, wanted) in [("WEBKIT_DISABLE_DMABUF_RENDERER", "1", true), ("WEBKIT_DISABLE_COMPOSITING_MODE", "1", nvidia)] {
        if wanted && std::env::var_os(name).is_none() {
            // Called first thing in main, before any other thread exists.
            std::env::set_var(name, value);
        }
    }
}

#[cfg(target_os = "macos")]
pub fn prepare_web_view() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{put, scratch};

    #[test]
    fn the_volume_of_the_temporary_folder_has_room() {
        let (total, free) = space(&std::env::temp_dir()).unwrap();
        assert!(total > 0 && free <= total);
        assert!(space(Path::new("/no/such/folder")).is_none());
        assert!(!is_fat(Path::new("/no/such/folder")));
    }

    #[test]
    fn addresses_of_files_are_escaped() {
        assert_eq!(file_uri(Path::new("/media/me/PSP/ISO/Lumen Drift (USA).iso")), "file:///media/me/PSP/ISO/Lumen%20Drift%20%28USA%29.iso");
        assert_eq!(file_uri(Path::new("/a,b/it's/café")), "file:///a%2Cb/it%27s/caf%C3%A9");
    }

    #[test]
    fn a_file_marked_not_to_be_changed_is_unmarked_for_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("unix-unprotect");
        let file = put(&dir, "song.mp3", b"la");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        unprotect(&file).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o644);
        unprotect(&file).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Where `O_DIRECT` is refused, a file is read the ordinary way after the system is told to
    /// drop what it keeps of it.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_file_system_without_o_direct_is_read_all_the_same() {
        let dir = scratch("unix-uncached");
        let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let path = put(&dir, "a.bin", &data);
        let mut file = Uncached { file: File::open(&path).unwrap(), path: path.clone(), direct: false };
        let mut buf = vec![0u8; 8192];
        assert_eq!(file.read_at(4096, &mut buf).unwrap(), data.len() - 4096);
        assert!(buf[..data.len() - 4096] == data[4096..]);
        assert_eq!(file.read_at(16384, &mut buf).unwrap(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn system_programs_do_not_get_the_appimages_paths() {
        let appdir = "/tmp/.mount_PSP-MaXy12";
        let vars = [
            ("APPDIR", appdir.to_string()),
            ("HOME", "/home/me".into()),
            ("LD_LIBRARY_PATH", format!("{appdir}/usr/lib:{appdir}/usr/lib/x86_64-linux-gnu")),
            ("XDG_DATA_DIRS", format!("{appdir}/usr/share:/usr/local/share:/usr/share")),
            ("GTK_PATH", format!("{appdir}/usr/lib/gtk-3.0")),
            ("PATH", format!("{appdir}/usr/bin:/usr/bin:/bin")),
        ];
        let changes = outside_appdir(appdir, vars.into_iter().map(|(key, value)| (OsString::from(key), OsString::from(value))));
        let changes: Vec<(&str, Option<&str>)> = changes.iter().map(|(key, value)| (key.to_str().unwrap(), value.as_deref())).collect();
        assert_eq!(
            changes,
            [("LD_LIBRARY_PATH", None), ("XDG_DATA_DIRS", Some("/usr/local/share:/usr/share")), ("GTK_PATH", None), ("PATH", Some("/usr/bin:/bin"))]
        );
    }
}
