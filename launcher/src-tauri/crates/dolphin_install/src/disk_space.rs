//! Free-space checks before the set-up's big writes (the bundled Dolphin,
//! Project+'s 1.9 GB download and 2.1 GB of files from it, the patched SD card copy) and readable
//! errors when a disk fills up anyway (bug report #91). Messages: `ppo_common::disk_space`.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::BoxFuture;
use ppo_common::disk_space::{disk_space_message, DiskSpace};
use ppo_core::Platform;
use ppo_dolphin_base::node_path::{self, Flavor};

/// Kept free on top of what a step writes: Windows and other programs need room too.
pub const DISK_SPACE_MARGIN: f64 = 200.0 * 1024.0 * 1024.0;

/// Free bytes for this user on the disk of `dir`, or `None` when they cannot be read.
pub type FreeBytes<'a> = dyn Fn(&str) -> BoxFuture<'static, Option<f64>> + Send + Sync + 'a;

/// `new DiskSpaceError(message)`.
pub fn disk_space_error(message: impl Into<String>) -> InstallError {
    InstallError::of(ErrorKind::DiskSpace, message)
}

/// `fs.promises.statfs(dir)`: `bavail * bsize`, or the system's error.
fn statfs_free(dir: &str) -> std::io::Result<f64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceW;
        // libuv (uv_fs_statfs) asks GetDiskFreeSpaceW about the folder; for a path that is not a
        // folder (ERROR_DIRECTORY) it asks about its parent.
        let ask = |path: &str| -> std::io::Result<f64> {
            let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(std::iter::once(0)).collect();
            let (mut sectors_per_cluster, mut bytes_per_sector, mut free_clusters, mut total_clusters) = (0u32, 0u32, 0u32, 0u32);
            // SAFETY: `wide` is a NUL-terminated path and the four pointers are to local integers.
            let ok = unsafe {
                GetDiskFreeSpaceW(wide.as_ptr(), &mut sectors_per_cluster, &mut bytes_per_sector, &mut free_clusters, &mut total_clusters)
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(f64::from(free_clusters) * (f64::from(bytes_per_sector) * f64::from(sectors_per_cluster)))
        };
        match ask(dir) {
            // ERROR_DIRECTORY
            Err(err) if err.raw_os_error() == Some(267) => ask(&Flavor::Win32.dirname(dir)),
            other => other,
        }
    }
    #[cfg(unix)]
    {
        // Never run on this PC (Windows): libuv's uv_fs_statfs is statfs(2), f_bavail * f_bsize.
        let path = std::ffi::CString::new(dir).map_err(|_| std::io::Error::from_raw_os_error(libc::ENOENT))?;
        // SAFETY: `path` is NUL-terminated and `st` is a zeroed statfs the call fills.
        unsafe {
            let mut st: libc::statfs = std::mem::zeroed();
            if libc::statfs(path.as_ptr(), &mut st) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(st.f_bavail as f64 * st.f_bsize as f64)
        }
    }
}

/// How the disk of `dir` is formatted ("NTFS", "exFAT", "FAT32"), or `None` when unknown. Linux only knows "exfat".
pub fn disk_format(dir: &std::path::Path) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
        let path: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut root = vec![0u16; path.len().max(260) + 1];
        let mut name = [0u16; 64];
        // SAFETY: `path` and, once filled, `root` are NUL-terminated; both buffers are given with their lengths.
        let ok = unsafe {
            GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
                && GetVolumeInformationW(
                    root.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                ) != 0
        };
        let len = name.iter().position(|&c| c == 0)?;
        (ok && len > 0).then(|| String::from_utf16_lossy(&name[..len]))
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: `path` is NUL-terminated and `st` is a zeroed statfs the call fills.
        let st = unsafe {
            let mut st: libc::statfs = std::mem::zeroed();
            if libc::statfs(path.as_ptr(), &mut st) != 0 {
                return None;
            }
            st
        };
        #[cfg(target_os = "macos")]
        {
            let name: Vec<u8> = st.f_fstypename.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            Some(String::from_utf8_lossy(&name).into_owned())
        }
        #[cfg(not(target_os = "macos"))]
        {
            const EXFAT: u64 = 0x2011_BAB0;
            (st.f_type as u64 & 0xFFFF_FFFF == EXFAT).then(|| "exfat".to_owned())
        }
    }
}

/// Free bytes on the disk of `dir` (its nearest existing folder), or `None` when unknown.
pub async fn free_disk_bytes(dir: &str) -> Option<f64> {
    let mut at = node_path::resolve(&[dir]);
    loop {
        let asked = at.clone();
        let answer = tokio::task::spawn_blocking(move || statfs_free(&asked)).await.ok()?;
        match answer {
            Ok(free) => return Some(free),
            Err(err) => {
                let parent = node_path::dirname(&at);
                if ppo_common::node_error::code_of(&err) != "ENOENT" || parent == at {
                    return None;
                }
                at = parent;
            }
        }
    }
}

/// [`free_disk_bytes`] without a task, for the launcher's start.
pub fn free_disk_bytes_now(dir: &str) -> Option<f64> {
    let mut at = node_path::resolve(&[dir]);
    loop {
        match statfs_free(&at) {
            Ok(free) => return Some(free),
            Err(err) => {
                let parent = node_path::dirname(&at);
                if ppo_common::node_error::code_of(&err) != "ENOENT" || parent == at {
                    return None;
                }
                at = parent;
            }
        }
    }
}

/// [`free_disk_bytes`] as a [`FreeBytes`].
pub fn free_disk_bytes_boxed(dir: &str) -> BoxFuture<'static, Option<f64>> {
    let dir = dir.to_owned();
    Box::pin(async move { free_disk_bytes(&dir).await })
}

/// The `freeBytes` to use: the caller's, else [`free_disk_bytes`].
pub(crate) async fn free_bytes_of(free_bytes: Option<&FreeBytes<'_>>, dir: &str) -> Option<f64> {
    match free_bytes {
        Some(free_bytes) => free_bytes(dir).await,
        None => free_disk_bytes(dir).await,
    }
}

/// How the message names the disk of `dir`: its drive ("C:") on Windows, else the folder's disk.
pub fn disk_place(dir: &str, platform: Platform) -> String {
    disk_place_from(dir, platform, &node_path_cwd(), &drive_cwd)
}

fn node_path_cwd() -> String {
    ppo_common::node_path::process_cwd()
}

fn drive_cwd(device: &str) -> Option<String> {
    std::env::var(format!("={device}")).ok().filter(|v| !v.is_empty())
}

/// [`disk_place`] with the current folder as a parameter (`path.win32.resolve` reads it for a
/// path that is not absolute).
pub fn disk_place_from(dir: &str, platform: Platform, cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
    if platform == Platform::Windows {
        // path.win32.parse(path.win32.resolve(dir)).root without its trailing separators: a
        // resolved path's root is "X:\", "\\server\share\" or "\".
        let resolved = Flavor::Win32.resolve_from(&[dir], cwd, drive_cwd);
        let bytes = resolved.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return resolved[..2].to_ascii_uppercase();
        }
    }
    format!("the disk of {dir}")
}

/// Whether `err` is the disk running full (ENOSPC; Windows' disk-full errors map to it).
pub fn is_disk_full(err: &InstallError) -> bool {
    if err.is_disk_space_error() {
        return true;
    }
    err.code() == "ENOSPC" || has_enospc_word(&err.message)
}

/// `/\bENOSPC\b/.test(message)`.
fn has_enospc_word(message: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    message.match_indices("ENOSPC").any(|(at, word)| {
        let before = message[..at].chars().next_back();
        let after = message[at + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// Fails with a DiskSpaceError when the disk of `dir` has less than `need_bytes` (plus the margin) free.
/// Nothing is checked when the free space cannot be read: the write then fails or not by itself.
pub async fn ensure_free_space(dir: &str, need_bytes: f64, what: &str, free_bytes: Option<&FreeBytes<'_>>) -> InstallResult<()> {
    if need_bytes <= 0.0 {
        return Ok(());
    }
    let free = free_bytes_of(free_bytes, dir).await;
    let need = need_bytes + DISK_SPACE_MARGIN;
    match free {
        Some(free) if free < need => Err(disk_space_error(disk_space_message(DiskSpace {
            what,
            place: &disk_place(dir, Platform::current()),
            need_bytes: Some(need),
            free_bytes: Some(free),
        }))),
        _ => Ok(()),
    }
}

/// `err` as the player should read it: a disk-full error (from a write under `dir`, or the error's
/// own path) becomes a DiskSpaceError naming the drive and its free space, `need_bytes` (plus the
/// margin) when known. Other errors are returned as they are.
pub async fn as_disk_space_error(
    err: InstallError,
    dir: &str,
    what: &str,
    need_bytes: Option<f64>,
    free_bytes: Option<&FreeBytes<'_>>,
) -> InstallError {
    if err.is_disk_space_error() || !is_disk_full(&err) {
        return err;
    }
    let at = err.path.clone().unwrap_or_else(|| dir.to_owned());
    let free = free_bytes_of(free_bytes, &node_path::dirname(&at)).await;
    disk_space_error(disk_space_message(DiskSpace {
        what,
        place: &disk_place(&at, Platform::current()),
        need_bytes: need_bytes.map(|need| need + DISK_SPACE_MARGIN),
        free_bytes: free,
    }))
}
