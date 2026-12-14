//! `fs.symlink(target, path, "junction")` on Windows: libuv's `fs__create_junction` (a folder
//! made at `path` with a mount point reparse point to the absolute `target`).

#![cfg(windows)]

use std::io;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, RemoveDirectoryW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
const LONG_PATH_PREFIX: &str = r"\\?\";
const JUNCTION_PREFIX: &str = r"\??\";

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// The target's characters with runs of slashes made one backslash (libuv's copy loop).
fn normalized(target: &str) -> Vec<u16> {
    let body = target.strip_prefix(LONG_PATH_PREFIX).unwrap_or(target);
    let mut out = Vec::new();
    let mut add_slash = false;
    for unit in body.encode_utf16() {
        if unit == u16::from(b'\\') || unit == u16::from(b'/') {
            add_slash = true;
            continue;
        }
        if add_slash {
            out.push(u16::from(b'\\'));
            add_slash = false;
        }
        out.push(unit);
    }
    out
}

/// The REPARSE_DATA_BUFFER libuv writes: the substitute name `\??\<target>\`, then the print
/// name `<target>` (`C:` becomes `C:\`).
fn reparse_buffer(target: &str) -> Vec<u8> {
    let body = normalized(target);
    let mut substitute: Vec<u16> = JUNCTION_PREFIX.encode_utf16().collect();
    substitute.extend(&body);
    substitute.push(u16::from(b'\\'));
    let mut print = body;
    if print.len() == 2 {
        print.push(u16::from(b'\\'));
    }
    let mut path_buffer: Vec<u16> = Vec::new();
    path_buffer.extend(&substitute);
    path_buffer.push(0);
    let print_offset = path_buffer.len() * 2;
    path_buffer.extend(&print);
    path_buffer.push(0);
    let path_bytes = path_buffer.len() * 2;
    // ReparseTag, ReparseDataLength, Reserved; then the mount point's four name fields.
    let data_length = 8 + path_bytes;
    let mut out = Vec::with_capacity(8 + data_length);
    out.extend(IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    out.extend((data_length as u16).to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(((substitute.len() * 2) as u16).to_le_bytes());
    out.extend((print_offset as u16).to_le_bytes());
    out.extend(((print.len() * 2) as u16).to_le_bytes());
    for unit in path_buffer {
        out.extend(unit.to_le_bytes());
    }
    out
}

/// Makes the junction `path` to the absolute folder `target`.
pub(crate) fn create(target: &str, path: &str) -> io::Result<()> {
    let buffer = reparse_buffer(target);
    let path_w = wide(path);
    // SAFETY: plain Win32 calls on buffers that live for the calls.
    unsafe {
        if CreateDirectoryW(path_w.as_ptr(), std::ptr::null()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let handle = CreateFileW(
            path_w.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            let err = io::Error::last_os_error();
            RemoveDirectoryW(path_w.as_ptr());
            return Err(err);
        }
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            handle,
            FSCTL_SET_REPARSE_POINT,
            buffer.as_ptr().cast(),
            buffer.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        );
        let err = io::Error::last_os_error();
        CloseHandle(handle);
        if ok == 0 {
            RemoveDirectoryW(path_w.as_ptr());
            return Err(err);
        }
    }
    Ok(())
}
