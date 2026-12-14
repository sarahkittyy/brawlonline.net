//! `fs.rename` as libuv does it: on Windows `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`. Rust's
//! own `fs::rename` asks Windows another way (POSIX rename semantics), and a folder renamed onto a
//! folder that has files fails with another error there (ENOTEMPTY, where Node says EPERM).
//! (ppo-settings' `electron_settings.rs` has the same; ppo-common's `move_tree::rename` does not.)

use ppo_common::node_error::NodeError;

#[cfg(windows)]
fn raw_rename(from: &str, to: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 1;
    let wide = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both are NUL-terminated UTF-16 strings that live across the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn raw_rename(from: &str, to: &str) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// `fs.renameSync(from, to)` with Node's error.
pub fn rename_sync(from: &str, to: &str) -> Result<(), NodeError> {
    raw_rename(from, to).map_err(|e| NodeError::from_io_dest(&e, "rename", from, to))
}
