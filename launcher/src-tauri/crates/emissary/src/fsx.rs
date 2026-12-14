//! Node's `fs` calls as this folder's TypeScript makes them, where Rust's own differ: a junction
//! (`fs.symlink(target, path, "junction")`), `fs.unlink` of a link to a folder, `stat.mtimeMs`,
//! `exists` (a stat that succeeds). Errors are Node's (`NodeError`: code, syscall, path).

use ppo_common::node_error::NodeError;
use std::path::Path;

/// `stat.mtimeMs`: libuv's seconds and nanoseconds as Node adds them (`sec * 1e3 + nsec / 1e6`).
pub fn mtime_ms(meta: &std::fs::Metadata) -> f64 {
    let Ok(modified) = meta.modified() else {
        return 0.0;
    };
    match modified.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as f64 * 1e3 + f64::from(d.subsec_nanos()) / 1e6,
        Err(e) => {
            // Before 1970: negative seconds, positive nanoseconds (libuv's timespec).
            let d = e.duration();
            let (mut sec, mut nsec) = (-(d.as_secs() as i64), -(i64::from(d.subsec_nanos())));
            if nsec < 0 {
                sec -= 1;
                nsec += 1_000_000_000;
            }
            sec as f64 * 1e3 + nsec as f64 / 1e6
        }
    }
}

/// `fs.promises.stat(p).then(() => true, () => false)`.
pub async fn exists(p: impl AsRef<Path>) -> bool {
    tokio::fs::metadata(p).await.is_ok()
}

/// `fs.promises.lstat(p)` that is a symbolic link (a junction is one to Node on Windows).
pub async fn is_symlink(p: impl AsRef<Path>) -> bool {
    tokio::fs::symlink_metadata(p).await.is_ok_and(|m| m.file_type().is_symlink())
}

/// `fs.promises.unlink(p)` of a link (to a file or a folder: libuv removes a folder's link too).
pub async fn unlink(p: &str) -> Result<(), NodeError> {
    match tokio::fs::remove_file(p).await {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(windows)]
            if tokio::fs::symlink_metadata(p).await.is_ok_and(|m| m.file_type().is_symlink()) {
                return tokio::fs::remove_dir(p).await.map_err(|e| NodeError::from_io(&e, "unlink", p));
            }
            Err(NodeError::from_io(&err, "unlink", p))
        }
    }
}

/// `fs.promises.symlink(target, path, "junction")`: a junction on Windows (to the absolute target),
/// a symbolic link elsewhere (the type is Windows' only).
pub async fn symlink_junction(target: &str, path: &str) -> Result<(), NodeError> {
    #[cfg(windows)]
    {
        let absolute = ppo_common::node_path::resolve(&[target]);
        let (t, p) = (absolute.clone(), path.to_owned());
        let made = tokio::task::spawn_blocking(move || junction::create(&t, &p)).await.expect("the junction's thread");
        made.map_err(|e| NodeError::from_io_dest(&e, "symlink", &absolute, path))
    }
    #[cfg(unix)]
    {
        tokio::fs::symlink(target, path).await.map_err(|e| NodeError::from_io_dest(&e, "symlink", target, path))
    }
}

/// `fs.promises.symlink(target, path)` of a link read with `readlink` (a macOS bundle's links).
pub async fn symlink(target: &Path, path: &Path) -> Result<(), NodeError> {
    #[cfg(unix)]
    {
        tokio::fs::symlink(target, path).await.map_err(|e| NodeError::from_io_dest(&e, "symlink", target, path))
    }
    #[cfg(windows)]
    {
        // Node's default type on Windows: a folder link when the target is a folder, else a file link.
        let is_dir = tokio::fs::metadata(path.parent().unwrap_or(Path::new(".")).join(target)).await.is_ok_and(|m| m.is_dir());
        let made = if is_dir { tokio::fs::symlink_dir(target, path).await } else { tokio::fs::symlink_file(target, path).await };
        made.map_err(|e| NodeError::from_io_dest(&e, "symlink", target, path))
    }
}

#[cfg(windows)]
mod junction {
    //! libuv's `fs__create_junction`: a folder made at `path` with a mount point reparse point to
    //! the absolute `target`. (The same as ppo-dolphin-install's private `junction.rs`.)

    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, CreateFileW, RemoveDirectoryW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    /// The target with runs of slashes made one backslash (libuv's copy loop).
    fn normalized(target: &str) -> Vec<u16> {
        let body = target.strip_prefix(r"\\?\").unwrap_or(target);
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

    fn reparse_buffer(target: &str) -> Vec<u8> {
        let body = normalized(target);
        let mut substitute: Vec<u16> = r"\??\".encode_utf16().collect();
        substitute.extend(&body);
        substitute.push(u16::from(b'\\'));
        let mut print = body;
        if print.len() == 2 {
            print.push(u16::from(b'\\'));
        }
        let mut path_buffer: Vec<u16> = substitute.clone();
        path_buffer.push(0);
        let print_offset = path_buffer.len() * 2;
        path_buffer.extend(&print);
        path_buffer.push(0);
        let data_length = 8 + path_buffer.len() * 2;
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

    pub fn create(target: &str, path: &str) -> io::Result<()> {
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
}
