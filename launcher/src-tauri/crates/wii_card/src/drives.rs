//! The cards in this PC, to pick one from: a folder picked by hand can be one inside the card, where a Wii doesn't look.

use crate::card;
use serde::Serialize;
use std::path::PathBuf;

/// A card, or a USB drive: no system tells the two apart for every reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// Its root.
    pub folder: PathBuf,
    /// As the system's file manager names it.
    pub name: String,
    /// How much fits on it.
    pub bytes: u64,
    /// How it is formatted, when a Wii can't read that.
    pub wrong_format: Option<String>,
}

/// The cards in this PC now, by name. An empty card reader is none.
pub fn cards() -> Vec<Drive> {
    let mut out: Vec<Drive> = mounted()
        .into_iter()
        .map(|(folder, name, bytes)| Drive { wrong_format: card::wrong_format(&folder), folder, name, bytes })
        .collect();
    out.sort_by(|a, b| a.folder.cmp(&b.folder));
    out
}

/// Every removable drive with something in it.
#[cfg(windows)]
fn mounted() -> Vec<(PathBuf, String, u64)> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    use windows_sys::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
    const DRIVE_REMOVABLE: u32 = 2;
    // (Without this an empty card reader can make Windows ask for a disk in a box of its own.)
    let mut before = 0;
    // SAFETY: `before` is a local integer.
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut before) };
    // SAFETY: no arguments.
    let letters = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for letter in (b'A'..=b'Z').filter(|l| letters & (1 << (l - b'A')) != 0).map(char::from) {
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
        let mut label = [0u16; 64];
        let mut bytes = 0u64;
        // SAFETY: `wide` is NUL-terminated, `label` is given with its length, `bytes` is a local integer, and what is
        // not asked for is null.
        let there = unsafe {
            GetDriveTypeW(wide.as_ptr()) == DRIVE_REMOVABLE
                && GetVolumeInformationW(
                    wide.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                ) != 0
                && GetDiskFreeSpaceExW(wide.as_ptr(), std::ptr::null_mut(), &mut bytes, std::ptr::null_mut()) != 0
        };
        if there {
            let label = String::from_utf16_lossy(&label[..label.iter().position(|&c| c == 0).unwrap_or(0)]);
            let name = if label.is_empty() { format!("{letter}:") } else { format!("{label} ({letter}:)") };
            out.push((PathBuf::from(root), name, bytes));
        }
    }
    // SAFETY: puts back what it was.
    unsafe { SetThreadErrorMode(before, std::ptr::null_mut()) };
    out
}

/// What is mounted and formatted as cards are: the system's own disks never are.
#[cfg(unix)]
fn mounted() -> Vec<(PathBuf, String, u64)> {
    fn bytes(folder: &std::path::Path) -> u64 {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else { return 0 };
        // SAFETY: `path` is NUL-terminated and `st` is a zeroed statfs the call fills.
        unsafe {
            let mut st: libc::statfs = std::mem::zeroed();
            if libc::statfs(path.as_ptr(), &mut st) != 0 {
                return 0;
            }
            st.f_blocks as u64 * st.f_bsize as u64
        }
    }
    card_folders()
        .into_iter()
        .map(|folder| {
            let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let bytes = bytes(&folder);
            (folder, name, bytes)
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn card_folders() -> Vec<PathBuf> {
    let formatted = |folder: &PathBuf| {
        ppo_dolphin_install::disk_space::disk_format(folder).is_some_and(|f| ["msdos", "exfat"].contains(&f.to_ascii_lowercase().as_str()))
    };
    std::fs::read_dir("/Volumes").into_iter().flatten().flatten().map(|e| e.path()).filter(formatted).collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn card_folders() -> Vec<PathBuf> {
    from_mounts(&std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

/// The folders of /proc/mounts that desktops (and people) mount cards at. Elsewhere are the system's own, as /boot/efi.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn from_mounts(mounts: &str) -> Vec<PathBuf> {
    let folder = |line: &str| {
        let mut words = line.split(' ').skip(1);
        let (folder, format) = (words.next()?, words.next()?);
        let card = ["vfat", "msdos", "exfat"].contains(&format) && ["/run/media/", "/media/", "/mnt/"].iter().any(|at| folder.starts_with(at));
        // (Spaces, tabs and backslashes are written as octal.)
        card.then(|| PathBuf::from(folder.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\")))
    };
    mounts.lines().filter_map(folder).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_are_told_from_the_systems_disks() {
        let mounts = "/dev/nvme0n1p2 / ext4 rw 0 0\n/dev/nvme0n1p1 /boot/efi vfat rw 0 0\n/dev/sdb1 /run/media/ann/SD\\040CARD vfat rw 0 0\n\
                      /dev/sdc1 /media/ann/BIG exfat rw 0 0\n/dev/sdd1 /mnt/data ext4 rw 0 0\nbroken\n";
        assert_eq!(from_mounts(mounts), [PathBuf::from("/run/media/ann/SD CARD"), PathBuf::from("/media/ann/BIG")]);
    }

    #[test]
    fn a_card_listed_is_made_at_its_root() {
        // (Whatever is in this PC: often nothing.)
        for drive in cards() {
            assert!(!drive.name.is_empty() && drive.folder.is_absolute(), "{drive:?}");
            #[cfg(windows)]
            assert_eq!(card::root_in(&drive.folder), drive.folder);
        }
    }
}
