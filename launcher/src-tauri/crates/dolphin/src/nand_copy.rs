//! The snapshot maker's copy of the NAND (manager.ts `_makeDolphinSnapshot`):
//! `fs.promises.cp(nand, <User>/Wii, { recursive: true, filter })` as Node 20's lib/internal/fs/cp
//! does it, with the manager's filter (folders, and files under 64 MiB by `statSync`, which follows
//! links; a path whose stat fails is left out).
//!
//! A link (a junction too: libuv's `lstat` takes it for one) is made again as a link: `readlink`,
//! resolved against its folder when relative, and `symlink` of that, a folder link when what it
//! reaches is a folder. On Windows that needs the symbolic-link right (Developer Mode or an
//! administrator); without it the copy fails with `EPERM: operation not permitted, symlink ...` and
//! the maker of that build is not started, as in the original.
//!
//! Only the copy into a folder that is not there is ported: the manager deletes the maker's User
//! folder before, so nothing is ever at the destination (where `cp`'s `force` would replace it).

use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use std::fs;
use std::path::Path;

/// `statSync(src).isDirectory() || statSync(src).size < 64 * 1024 * 1024`, false when it throws.
fn filter(src: &Path) -> bool {
    fs::metadata(src).is_ok_and(|m| m.is_dir() || m.len() < 64 * 1024 * 1024)
}

/// The copy, off the runtime's threads.
pub async fn copy_nand(src: &str, dest: &str) -> Result<(), NodeError> {
    let (src, dest) = (src.to_owned(), dest.to_owned());
    match tokio::task::spawn_blocking(move || copy_nand_sync(Path::new(&src), Path::new(&dest))).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// `cpFn`: the filter, the stats, the parent folder made, then the copy.
pub fn copy_nand_sync(src: &Path, dest: &Path) -> Result<(), NodeError> {
    if !filter(src) {
        return Ok(());
    }
    lstat(src)?;
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() && fs::metadata(parent).is_err() {
            ppo_dolphin_base::node_fs::mkdir_recursive_sync(&parent.to_string_lossy())
                .map_err(|err| NodeError::with_code(err.code.unwrap_or(""), err.message))?;
        }
    }
    copy_item(src, dest)
}

fn lstat(path: &Path) -> Result<fs::Metadata, NodeError> {
    fs::symlink_metadata(path).map_err(|err| NodeError::from_io(&err, "lstat", path))
}

/// `getStatsForCopy` with nothing at `dest`.
fn copy_item(src: &Path, dest: &Path) -> Result<(), NodeError> {
    let src_stat = lstat(src)?;
    let file_type = src_stat.file_type();
    if file_type.is_symlink() {
        return on_link(src, dest);
    }
    if file_type.is_dir() {
        // mkDirAndCopy: the folder, its entries, then its mode.
        fs::create_dir(dest).map_err(|err| NodeError::from_io(&err, "mkdir", dest))?;
        let mut entries = Vec::new();
        for entry in fs::read_dir(src).map_err(|err| NodeError::from_io(&err, "opendir", src))? {
            entries.push(entry.map_err(|err| NodeError::from_io(&err, "opendir", src))?.file_name());
        }
        for name in entries {
            let (src_item, dest_item) = (src.join(&name), dest.join(&name));
            // checkPaths: the filter first.
            if !filter(&src_item) {
                continue;
            }
            lstat(&src_item)?;
            copy_item(&src_item, &dest_item)?;
        }
        return set_dest_mode(dest, &src_stat);
    }
    // _copyFile: copyFile, then the mode.
    fs::copy(src, dest).map_err(|err| NodeError::from_io_dest(&err, "copyfile", src, dest))?;
    set_dest_mode(dest, &src_stat)
}

/// `chmod(dest, srcStat.mode)`: on Windows libuv's chmod sets or clears the read-only attribute by
/// the write bit, which libuv's stat gives a file or folder without that attribute.
fn set_dest_mode(dest: &Path, src_stat: &fs::Metadata) -> Result<(), NodeError> {
    let mut permissions = fs::metadata(dest).map_err(|err| NodeError::from_io(&err, "chmod", dest))?.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(src_stat.permissions().mode());
    }
    #[cfg(not(unix))]
    permissions.set_readonly(src_stat.permissions().readonly());
    fs::set_permissions(dest, permissions).map_err(|err| NodeError::from_io(&err, "chmod", dest))
}

/// `readlink` as libuv answers it: the link's target, without the `\\?\` (`\??\`) of an absolute
/// target (`\\?\UNC\` is `\\`).
fn readlink(src: &Path) -> Result<String, NodeError> {
    let target = fs::read_link(src).map_err(|err| NodeError::from_io(&err, "readlink", src))?;
    let text = target.to_string_lossy().into_owned();
    if cfg!(windows) {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return Ok(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            let b = rest.as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                return Ok(rest.to_owned());
            }
        }
    }
    Ok(text)
}

/// `onLink` with nothing at `dest`: `symlink(resolvedSrc, dest)`.
fn on_link(src: &Path, dest: &Path) -> Result<(), NodeError> {
    let mut resolved = readlink(src)?;
    let src_text = src.to_string_lossy();
    if !node_path::is_absolute(&resolved) {
        resolved = node_path::resolve(&[&node_path::dirname(&src_text), &resolved]);
    }
    symlink(&resolved, dest)
}

/// `fs.promises.symlink(target, path)` without a type: on Windows the type is what the target
/// (resolved against the link's folder) is, a folder or else a file, and an absolute target is
/// written in its `\\?\` form (preprocessSymlinkDestination); libuv's CreateSymbolicLinkW asks for
/// an unprivileged link first.
#[cfg(windows)]
fn symlink(target: &str, dest: &Path) -> Result<(), NodeError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateSymbolicLinkW, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE, SYMBOLIC_LINK_FLAG_DIRECTORY,
    };
    const ERROR_INVALID_PARAMETER: i32 = 87;
    let dest_text = dest.to_string_lossy();
    let absolute_target = node_path::resolve(&[&dest_text, "..", target]);
    let dir = fs::metadata(&absolute_target).is_ok_and(|m| m.is_dir());
    let target = if node_path::is_absolute(target) { to_namespaced_path(target) } else { target.replace('/', "\\") };
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (wide_target, wide_dest) = (wide(std::ffi::OsStr::new(&target)), wide(dest.as_os_str()));
    let flags = if dir { SYMBOLIC_LINK_FLAG_DIRECTORY } else { 0 };
    // SAFETY: both are NUL-terminated UTF-16 strings that live across the calls.
    let mut made = unsafe { CreateSymbolicLinkW(wide_dest.as_ptr(), wide_target.as_ptr(), flags | SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE) };
    let mut err = std::io::Error::last_os_error();
    if !made && err.raw_os_error() == Some(ERROR_INVALID_PARAMETER) {
        // SAFETY: as above.
        made = unsafe { CreateSymbolicLinkW(wide_dest.as_ptr(), wide_target.as_ptr(), flags) };
        err = std::io::Error::last_os_error();
    }
    if !made {
        // fs.symlink's binding call is given the processed target and the link's namespaced path,
        // and its error names those.
        return Err(NodeError::from_io_dest(&err, "symlink", &target, to_namespaced_path(&dest_text)));
    }
    Ok(())
}

/// Node's `path.win32.toNamespacedPath`: a drive path resolved, as `\\?\C:\...`; a UNC path as
/// `\\?\UNC\...`; anything else as it is.
#[cfg(windows)]
fn to_namespaced_path(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let resolved = node_path::resolve(&[path]);
    let b = resolved.as_bytes();
    if resolved.encode_utf16().count() <= 2 {
        return path.to_owned();
    }
    if b[0] == b'\\' {
        if b[1] == b'\\' && b[2] != b'?' && b[2] != b'.' {
            return format!(r"\\?\UNC\{}", &resolved[2..]);
        }
    } else if b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        return format!(r"\\?\{resolved}");
    }
    path.to_owned()
}

#[cfg(not(windows))]
fn symlink(target: &str, dest: &Path) -> Result<(), NodeError> {
    std::os::unix::fs::symlink(target, dest).map_err(|err| NodeError::from_io_dest(&err, "symlink", target, dest))
}
