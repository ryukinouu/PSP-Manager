//! The few Windows calls the app makes itself: what kind of drive a letter is, a volume's name
//! and file system, the room on it, and the colours of the window's frame.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW};

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Drive kinds, as `GetDriveTypeW` names them.
pub const DRIVE_NO_ROOT_DIR: u32 = 1;
pub const DRIVE_REMOTE: u32 = 4;
pub const DRIVE_CDROM: u32 = 5;

/// What kind of drive `root` (such as `D:\`) is.
pub fn drive_type(root: &Path) -> u32 {
    // SAFETY: the path is a zero-terminated string that lives through the call.
    unsafe { GetDriveTypeW(wide(root).as_ptr()) }
}

/// A volume's name and its file system (`FAT32`, `NTFS`, ...). `root` is the volume's root.
pub fn volume(root: &Path) -> Option<(String, String)> {
    let mut label = [0u16; 262];
    let mut system = [0u16; 262];
    // SAFETY: both buffers are as long as stated; the pointers left null are optional outputs.
    let ok = unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            null_mut(),
            null_mut(),
            null_mut(),
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    (ok != 0).then(|| (text(&label), text(&system)))
}

/// The size of the volume `path` is on and the room left on it, in bytes.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the outputs are two u64 that live through the call; the third is optional.
    let ok = unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut free, &mut total, null_mut()) };
    (ok != 0).then_some((total, free))
}

/// `0xRRGGBB` as the `0x00BBGGRR` Windows wants.
fn colorref(rgb: u32) -> u32 {
    ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff)
}

/// Colours a window's title bar, its title text and its border (each `0xRRGGBB`). Windows 11
/// does this; older versions refuse the call and keep their own colours.
pub fn tint_frame(hwnd: isize, caption: u32, text: u32, border: u32) {
    for (attribute, rgb) in [(DWMWA_CAPTION_COLOR, caption), (DWMWA_TEXT_COLOR, text), (DWMWA_BORDER_COLOR, border)] {
        let value = colorref(rgb);
        // SAFETY: the attribute is a COLORREF, read from `value` (4 bytes) during the call. A
        // window that is gone, or a Windows that does not know the attribute, is an error code,
        // which is ignored.
        unsafe {
            DwmSetWindowAttribute(hwnd as HWND, attribute as u32, (&raw const value).cast(), 4);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn colours_become_colorrefs() {
        assert_eq!(super::colorref(0x07080c), 0x000c0807);
        assert_eq!(super::colorref(0xff0000), 0x000000ff);
    }

    #[test]
    fn the_system_drive_has_room_and_a_file_system() {
        let root = std::path::Path::new("C:\\");
        let (total, free) = super::space(root).unwrap();
        assert!(total > 0 && free <= total);
        assert!(!super::volume(root).unwrap().1.is_empty());
        assert_ne!(super::drive_type(root), super::DRIVE_NO_ROOT_DIR);
    }
}
