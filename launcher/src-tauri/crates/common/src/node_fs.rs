//! Node's `fs.promises.rm(p, { recursive: true, force: true })` and
//! `fs.promises.cp(from, to, { recursive: true, errorOnExist: true, force: false })`, as the
//! launcher's Node (20.19) does them: the same order of calls on the system, the same errors
//! ([`NodeError`]: code and text). Not a file of the TypeScript: what `utils/remove_tree.ts` and
//! `utils/move_tree.ts` call.
//!
//! Neither follows a link or a Windows junction into what it points to: a link is deleted, or
//! copied, as a link.

use crate::node_error::{code_of, NodeError};
use crate::node_path;
use std::fs;
use std::path::Path;

/// `fs.promises.rm(path, { recursive: true, force: true })`.
pub async fn rm_recursive_force(path: impl AsRef<Path>) -> Result<(), NodeError> {
    let path = path.as_ref().to_owned();
    match tokio::task::spawn_blocking(move || rm_recursive_force_sync(&path)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// `fs.rmSync(path, { recursive: true, force: true })`, by the steps of the promise version
/// (lib/internal/fs/rimraf.js): a missing path is not an error.
pub fn rm_recursive_force_sync(path: &Path) -> Result<(), NodeError> {
    match rimraf(path) {
        // The file is already gone.
        Err(err) if err.code == "ENOENT" => Ok(()),
        other => other,
    }
}

fn rimraf(path: &Path) -> Result<(), NodeError> {
    // SunOS lets the root user unlink directories. Use lstat here to make sure
    // it's not a directory.
    match fs::symlink_metadata(path) {
        Err(err) => {
            let code = code_of(&err);
            if code == "ENOENT" {
                return Ok(());
            }
            // Windows can EPERM on stat.
            if cfg!(windows) && code == "EPERM" {
                return fix_win_eperm(path, NodeError::from_io(&err, "lstat", path));
            }
        }
        Ok(stats) if stats.is_dir() => return rmdir(path, None),
        Ok(_) => {}
    }

    match unlink(path) {
        Ok(()) => Ok(()),
        Err(err) => match err.code.as_str() {
            "ENOENT" => Ok(()),
            "EISDIR" => rmdir(path, Some(err)),
            "EPERM" => {
                if cfg!(windows) {
                    fix_win_eperm(path, err)
                } else {
                    rmdir(path, Some(err))
                }
            }
            _ => Err(err),
        },
    }
}

fn fix_win_eperm(path: &Path, original: NodeError) -> Result<(), NodeError> {
    // chmod(path, 0o666): on Windows, the read-only attribute off.
    let chmod = fs::metadata(path).and_then(|meta| {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)
    });
    if let Err(err) = chmod {
        return if code_of(&err) == "ENOENT" { Ok(()) } else { Err(original) };
    }
    match fs::metadata(path) {
        Err(err) => {
            if code_of(&err) == "ENOENT" {
                Ok(())
            } else {
                Err(original)
            }
        }
        Ok(stats) if stats.is_dir() => rmdir(path, Some(original)),
        Ok(_) => unlink(path),
    }
}

fn rmdir(path: &Path, original: Option<NodeError>) -> Result<(), NodeError> {
    match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let code = code_of(&err);
            if matches!(code, "ENOTEMPTY" | "EEXIST" | "EPERM") {
                return rmchildren(path);
            }
            if code == "ENOTDIR" {
                return match original {
                    Some(original) => Err(original),
                    None => Ok(()),
                };
            }
            Err(NodeError::from_io(&err, "rmdir", path))
        }
    }
}

fn rmchildren(path: &Path) -> Result<(), NodeError> {
    let entries = fs::read_dir(path).map_err(|err| NodeError::from_io(&err, "scandir", path))?;
    // Node deletes the children side by side and answers with the first error; the others are
    // deleted all the same. Here one after the other, with the first error kept.
    let mut first_error: Option<NodeError> = None;
    for entry in entries {
        let result = match entry {
            Ok(entry) => rm_recursive_force_sync(&entry.path()),
            Err(err) => Err(NodeError::from_io(&err, "scandir", path)),
        };
        if let Err(err) = result {
            first_error.get_or_insert(err);
        }
    }
    if let Some(err) = first_error {
        return Err(err);
    }
    fs::remove_dir(path).map_err(|err| NodeError::from_io(&err, "rmdir", path))
}

/// `fs.unlink(path)`. On Windows as libuv does it: a link to a folder (a junction too) is removed
/// as the link it is, a real folder is EPERM, and a read-only file is deleted.
fn unlink(path: &Path) -> Result<(), NodeError> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        let meta = fs::symlink_metadata(path).map_err(|err| NodeError::from_io(&err, "unlink", path))?;
        let attributes = meta.file_attributes();
        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                // Do not allow deletion of directories, unless it is a symlink.
                return Err(NodeError::from_io(&std::io::Error::from_raw_os_error(5), "unlink", path));
            }
            return fs::remove_dir(path).map_err(|err| NodeError::from_io(&err, "unlink", path));
        }
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) => {
                if attributes & FILE_ATTRIBUTE_READONLY != 0 && code_of(&err) == "EPERM" {
                    // Remove read-only attribute, then delete.
                    let mut permissions = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    if fs::set_permissions(path, permissions).is_ok() {
                        return fs::remove_file(path).map_err(|err| NodeError::from_io(&err, "unlink", path));
                    }
                }
                Err(NodeError::from_io(&err, "unlink", path))
            }
        }
    }
    #[cfg(not(windows))]
    {
        fs::remove_file(path).map_err(|err| NodeError::from_io(&err, "unlink", path))
    }
}

/// `fs.promises.rename(from, to)` as libuv does it. On Windows that is
/// `MoveFileExW(from, to, MOVEFILE_REPLACE_EXISTING)`: Rust's own `fs::rename` asks Windows for
/// POSIX rename semantics, which replace a file another handle has open and a read-only file, and
/// fail on a folder in the target's place with another error, where Node's rename fails with EPERM.
pub async fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<(), NodeError> {
    let from = from.as_ref().to_owned();
    let to = to.as_ref().to_owned();
    match tokio::task::spawn_blocking(move || rename_sync(&from, &to)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// `fs.renameSync(from, to)`, as [`rename`].
pub fn rename_sync(from: &Path, to: &Path) -> Result<(), NodeError> {
    #[cfg(windows)]
    let renamed = {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
        let wide = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let (wide_from, wide_to) = (wide(from), wide(to));
        // SAFETY: both are NUL-terminated UTF-16 strings that live across the call.
        if unsafe { MoveFileExW(wide_from.as_ptr(), wide_to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    #[cfg(not(windows))]
    let renamed = fs::rename(from, to);
    renamed.map_err(|err| NodeError::from_io_dest(&err, "rename", from, to))
}

/// `fs.promises.cp(src, dest, { recursive: true, errorOnExist: true, force: false })`.
pub async fn cp_recursive(src: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<(), NodeError> {
    let src = src.as_ref().to_owned();
    let dest = dest.as_ref().to_owned();
    match tokio::task::spawn_blocking(move || cp_recursive_sync(&src, &dest)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// The same, on the calling thread (lib/internal/fs/cp/cp.js): a folder is copied with everything
/// in it, a file that is already at the destination is an error (ERR_FS_CP_EEXIST) and is left as
/// it is, a link is made again as a link.
pub fn cp_recursive_sync(src: &Path, dest: &Path) -> Result<(), NodeError> {
    let dest_stat = check_paths(src, dest)?;
    // checkParentDir
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() && fs::metadata(parent).is_err() {
            fs::create_dir_all(parent).map_err(|err| NodeError::from_io(&err, "mkdir", parent))?;
        }
    }
    get_stats_for_copy(dest_stat, src, dest)
}

/// Node's text for a path in a `cp` error: on Windows the `\\?\` form of the full path.
fn namespaced(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !cfg!(windows) {
        return text.into_owned();
    }
    let resolved = node_path::resolve(&[&text]);
    if resolved.encode_utf16().count() <= 2 {
        return text.into_owned();
    }
    if let Some(rest) = resolved.strip_prefix("\\\\") {
        // Possible UNC root
        if !rest.starts_with('?') && !rest.starts_with('.') {
            return format!("\\\\?\\UNC\\{rest}");
        }
    } else if node_path::win32::is_absolute(&resolved) && resolved.as_bytes().get(1) == Some(&b':') {
        return format!("\\\\?\\{resolved}");
    }
    text.into_owned()
}

fn cp_error(code: &str, prefix: &str, errno_code: &str, message: String, path: String) -> NodeError {
    NodeError {
        code: code.to_owned(),
        message: format!("{prefix}: cp returned {errno_code} ({message}) {path}"),
        syscall: Some("cp".into()),
        path: Some(path),
        dest: None,
    }
}

fn lstat(path: &Path) -> Result<fs::Metadata, NodeError> {
    fs::symlink_metadata(path).map_err(|err| NodeError::from_io(&err, "lstat", path))
}

#[cfg(unix)]
fn are_identical(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.ino() == b.ino() && a.dev() == b.dev()
}

#[cfg(not(unix))]
fn are_identical(_a: &fs::Metadata, _b: &fs::Metadata) -> bool {
    false
}

fn check_paths(src: &Path, dest: &Path) -> Result<Option<fs::Metadata>, NodeError> {
    let src_stat = lstat(src)?;
    let dest_stat = match fs::symlink_metadata(dest) {
        Ok(stat) => Some(stat),
        Err(err) if code_of(&err) == "ENOENT" => None,
        Err(err) => return Err(NodeError::from_io(&err, "lstat", dest)),
    };
    if let Some(dest_stat) = &dest_stat {
        let same = are_identical(&src_stat, dest_stat)
            || (cfg!(windows)
                && node_path::resolve(&[&src.to_string_lossy()]).to_lowercase()
                    == node_path::resolve(&[&dest.to_string_lossy()]).to_lowercase());
        if same {
            return Err(cp_error(
                "ERR_FS_CP_EINVAL",
                "Invalid src or dest",
                "EINVAL",
                "src and dest cannot be the same".into(),
                namespaced(dest),
            ));
        }
        if src_stat.is_dir() && !dest_stat.is_dir() {
            return Err(cp_error(
                "ERR_FS_CP_DIR_TO_NON_DIR",
                "Cannot overwrite non-directory with directory",
                "EISDIR",
                format!("cannot overwrite non-directory {} with directory {}", namespaced(dest), namespaced(src)),
                namespaced(dest),
            ));
        }
        if !src_stat.is_dir() && dest_stat.is_dir() {
            return Err(cp_error(
                "ERR_FS_CP_NON_DIR_TO_DIR",
                "Cannot overwrite directory with non-directory",
                "ENOTDIR",
                format!("cannot overwrite directory {} with non-directory {}", namespaced(dest), namespaced(src)),
                namespaced(dest),
            ));
        }
    }
    if src_stat.is_dir() && is_src_subdir(src, dest) {
        return Err(cp_error(
            "ERR_FS_CP_EINVAL",
            "Invalid src or dest",
            "EINVAL",
            format!("cannot copy {} to a subdirectory of self {}", namespaced(src), namespaced(dest)),
            namespaced(dest),
        ));
    }
    Ok(dest_stat)
}

// Return true if dest is a subdir of src, otherwise false.
// It only checks the path strings.
fn is_src_subdir(src: &Path, dest: &Path) -> bool {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let src = node_path::resolve(&[&src.to_string_lossy()]);
    let dest = node_path::resolve(&[&dest.to_string_lossy()]);
    let src_parts: Vec<&str> = src.split(sep).filter(|part| !part.is_empty()).collect();
    let dest_parts: Vec<&str> = dest.split(sep).filter(|part| !part.is_empty()).collect();
    src_parts.iter().enumerate().all(|(i, part)| dest_parts.get(i) == Some(part))
}

fn get_stats_for_copy(dest_stat: Option<fs::Metadata>, src: &Path, dest: &Path) -> Result<(), NodeError> {
    let src_stat = lstat(src)?;
    let file_type = src_stat.file_type();
    if file_type.is_dir() {
        return on_dir(&src_stat, dest_stat, src, dest);
    }
    if file_type.is_symlink() {
        return on_link(dest_stat, src, dest);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if file_type.is_socket() {
            let path = namespaced(dest);
            return Err(cp_error(
                "ERR_FS_CP_SOCKET",
                "Cannot copy a socket file",
                "EINVAL",
                format!("cannot copy a socket file: {path}"),
                path,
            ));
        }
        if file_type.is_fifo() {
            let path = namespaced(dest);
            return Err(cp_error(
                "ERR_FS_CP_FIFO_PIPE",
                "Cannot copy a FIFO pipe",
                "EINVAL",
                format!("cannot copy a FIFO pipe: {path}"),
                path,
            ));
        }
    }
    on_file(dest_stat, src, dest)
}

fn on_file(dest_stat: Option<fs::Metadata>, src: &Path, dest: &Path) -> Result<(), NodeError> {
    if dest_stat.is_some() {
        // force: false, errorOnExist: true
        let path = namespaced(dest);
        return Err(cp_error(
            "ERR_FS_CP_EEXIST",
            "Target already exists",
            "EEXIST",
            format!("{path} already exists"),
            path,
        ));
    }
    // copyFile, which carries the file's mode with it.
    fs::copy(src, dest).map(|_| ()).map_err(|err| NodeError::from_io_dest(&err, "copyfile", src, dest))
}

fn on_dir(src_stat: &fs::Metadata, dest_stat: Option<fs::Metadata>, src: &Path, dest: &Path) -> Result<(), NodeError> {
    if dest_stat.is_some() {
        return copy_dir(src, dest);
    }
    // mkDirAndCopy
    fs::create_dir(dest).map_err(|err| NodeError::from_io(&err, "mkdir", dest))?;
    copy_dir(src, dest)?;
    // setDestMode
    #[cfg(unix)]
    fs::set_permissions(dest, src_stat.permissions()).map_err(|err| NodeError::from_io(&err, "chmod", dest))?;
    #[cfg(not(unix))]
    let _ = src_stat;
    Ok(())
}

fn copy_dir(src: &Path, dest: &Path) -> Result<(), NodeError> {
    let entries = fs::read_dir(src).map_err(|err| NodeError::from_io(&err, "opendir", src))?;
    for entry in entries {
        let entry = entry.map_err(|err| NodeError::from_io(&err, "scandir", src))?;
        let src_item = entry.path();
        let dest_item = dest.join(entry.file_name());
        let dest_stat = check_paths(&src_item, &dest_item)?;
        get_stats_for_copy(dest_stat, &src_item, &dest_item)?;
    }
    Ok(())
}

fn on_link(dest_stat: Option<fs::Metadata>, src: &Path, dest: &Path) -> Result<(), NodeError> {
    let mut resolved_src = fs::read_link(src).map_err(|err| NodeError::from_io(&err, "readlink", src))?;
    if !resolved_src.is_absolute() {
        if let Some(parent) = src.parent() {
            resolved_src = parent.join(resolved_src);
        }
    }
    if dest_stat.is_some() {
        // An existing link at the destination is replaced by Node (unlink, then symlink).
        unlink(dest)?;
    }
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&resolved_src, dest);
    #[cfg(windows)]
    let made = if fs::metadata(&resolved_src).map(|meta| meta.is_dir()).unwrap_or(false) {
        std::os::windows::fs::symlink_dir(&resolved_src, dest)
    } else {
        std::os::windows::fs::symlink_file(&resolved_src, dest)
    };
    made.map_err(|err| NodeError::from_io_dest(&err, "symlink", &resolved_src, dest))
}

/// Puts a folder's entries, as `read_dir` gave them, in the order `fs.readdir` lists them. On macOS
/// and Linux libuv's scandir sorts the names by their bytes (strcmp), where `read_dir` (and
/// `fs.opendir`) give the file system's order; on Windows libuv keeps the system's order, as
/// `read_dir` does, and nothing is moved.
pub fn sort_as_readdir<T>(entries: &mut [T], name: impl Fn(&T) -> &str) {
    if cfg!(unix) {
        entries.sort_by(|a, b| name(a).as_bytes().cmp(name(b).as_bytes()));
    }
}

/// A file's time as Node's `Stats` has it in milliseconds (`mtimeMs`, `birthtimeMs`): seconds and
/// nanoseconds made one double.
pub fn time_ms(time: std::time::SystemTime) -> f64 {
    let (seconds, nanos) = match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as f64, d.subsec_nanos() as f64),
        // Before 1970: whole seconds down, the rest up, as a timespec has it.
        Err(e) => {
            let d = e.duration();
            if d.subsec_nanos() == 0 {
                (-(d.as_secs() as f64), 0.0)
            } else {
                (-(d.as_secs() as f64) - 1.0, 1e9 - d.subsec_nanos() as f64)
            }
        }
    };
    seconds * 1e3 + nanos / 1e6
}


/// `stats.mtimeMs` (main's `node_stat::mtime_ms`).
pub fn mtime_ms(metadata: &std::fs::Metadata) -> f64 {
    metadata.modified().map(time_ms).unwrap_or(0.0)
}

/// `stats.mtime.getTime()`: `new Date(mtimeMs + 0.5)`, whose time value is cut to whole milliseconds
/// (Node's `dateFromMs`).
pub fn mtime_date_ms(metadata: &std::fs::Metadata) -> f64 {
    (mtime_ms(metadata) + 0.5).trunc()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_is_nodes_double() {
        use std::time::{Duration, UNIX_EPOCH};
        // 2026-12-13T10:00:00.1234567Z as a Windows file time has it.
        let time = UNIX_EPOCH + Duration::new(1_797_156_000, 123_456_700);
        assert_eq!(time_ms(time), 1_797_156_000.0 * 1000.0 + 123_456_700.0 / 1e6);
        assert_eq!(time_ms(UNIX_EPOCH), 0.0);
        assert_eq!(time_ms(UNIX_EPOCH - Duration::new(1, 250_000_000)), -2.0 * 1000.0 + 750.0);
    }

    use super::*;
    use crate::test_support::temp_dir;

    #[test]
    fn rm_deletes_a_tree_with_a_read_only_file_and_is_quiet_about_a_missing_path() {
        let root = temp_dir("node-fs-rm");
        let tree = root.join("ro");
        fs::create_dir_all(tree.join("sub")).unwrap();
        let file = tree.join("sub").join("r é.bin");
        fs::write(&file, b"x").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();
        rm_recursive_force_sync(&tree).unwrap();
        assert!(!tree.exists());
        rm_recursive_force_sync(&root.join("never")).unwrap();
        // A single file.
        fs::write(root.join("one.bin"), b"x").unwrap();
        rm_recursive_force_sync(&root.join("one.bin")).unwrap();
        assert!(!root.join("one.bin").exists());
        fs::remove_dir(&root).unwrap();
    }

    /// A junction (or a link) in the tree is removed; what it points to is not touched.
    #[test]
    fn rm_does_not_follow_a_link_out_of_the_tree() {
        let root = temp_dir("node-fs-link");
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.bin"), b"keep").unwrap();
        let tree = root.join("tree");
        fs::create_dir_all(tree.join("sub")).unwrap();
        let link = tree.join("sub").join("link");
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(link.join("keep.bin").exists());
        rm_recursive_force_sync(&tree).unwrap();
        assert!(!tree.exists());
        assert_eq!(fs::read(outside.join("keep.bin")).unwrap(), b"keep");
        fs::remove_dir_all(&root).unwrap();
    }

    /// The codes and texts the launcher's Node gave for the same failures (Windows 11).
    #[cfg(windows)]
    #[test]
    fn a_held_file_fails_as_in_node() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = temp_dir("node-fs-held");
        let tree = root.join("held");
        fs::create_dir_all(tree.join("sub")).unwrap();
        let file = tree.join("sub").join("h.bin");
        fs::write(&file, b"x").unwrap();
        fs::write(tree.join("sub").join("other.bin"), b"x").unwrap();
        let holder = fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&file).unwrap();
        let err = rm_recursive_force_sync(&tree).unwrap_err();
        assert_eq!(err.code, "EBUSY");
        assert_eq!(err.message, format!("EBUSY: resource busy or locked, unlink '{}'", file.display()));
        // What could be deleted was deleted.
        assert!(!tree.join("sub").join("other.bin").exists());
        let err = fs::rename(&tree, root.join("held2")).unwrap_err();
        let err = NodeError::from_io_dest(&err, "rename", &tree, root.join("held2"));
        assert_eq!(
            err.message,
            format!(
                "EPERM: operation not permitted, rename '{}' -> '{}'",
                tree.display(),
                root.join("held2").display()
            )
        );
        drop(holder);
        rm_recursive_force_sync(&tree).unwrap();
        assert!(!tree.exists());
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn cp_copies_a_tree_and_refuses_a_file_that_is_already_there() {
        let root = temp_dir("node-fs-cp");
        let src = root.join("d");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("sub").join("f.bin"), b"x").unwrap();
        fs::write(src.join("top é.bin"), b"top").unwrap();
        // The destination's missing parents are made.
        let dest = root.join("new").join("deep").join("copy");
        cp_recursive_sync(&src, &dest).unwrap();
        assert_eq!(fs::read(dest.join("sub").join("f.bin")).unwrap(), b"x");
        assert_eq!(fs::read(dest.join("top é.bin")).unwrap(), b"top");
        assert!(src.join("sub").join("f.bin").exists());

        // An existing folder is filled; an existing file is an error and keeps its content.
        let partly = root.join("cpdst");
        fs::create_dir_all(partly.join("sub")).unwrap();
        fs::write(partly.join("sub").join("f.bin"), b"old").unwrap();
        let err = cp_recursive_sync(&src, &partly).unwrap_err();
        assert_eq!(err.code, "ERR_FS_CP_EEXIST");
        let there = namespaced(&partly.join("sub").join("f.bin"));
        assert_eq!(err.message, format!("Target already exists: cp returned EEXIST ({there} already exists) {there}"));
        if cfg!(windows) {
            assert!(there.starts_with("\\\\?\\"), "{there}");
        }
        assert_eq!(fs::read(partly.join("sub").join("f.bin")).unwrap(), b"old");

        let err = cp_recursive_sync(&root.join("nope"), &root.join("cp2")).unwrap_err();
        assert_eq!(err.code, "ENOENT");
        assert_eq!(
            err.message,
            format!("ENOENT: no such file or directory, lstat '{}'", root.join("nope").display())
        );
        assert!(!root.join("cp2").exists());

        fs::write(root.join("file.bin"), b"x").unwrap();
        let err = cp_recursive_sync(&src, &root.join("file.bin")).unwrap_err();
        assert_eq!(err.code, "ERR_FS_CP_DIR_TO_NON_DIR");
        assert_eq!(
            err.message,
            format!(
                "Cannot overwrite non-directory with directory: cp returned EISDIR (cannot overwrite non-directory {0} with directory {1}) {0}",
                namespaced(&root.join("file.bin")),
                namespaced(&src)
            )
        );

        let inside = src.join("sub").join("in");
        let err = cp_recursive_sync(&src, &inside).unwrap_err();
        assert_eq!(err.code, "ERR_FS_CP_EINVAL");
        assert_eq!(
            err.message,
            format!(
                "Invalid src or dest: cp returned EINVAL (cannot copy {} to a subdirectory of self {1}) {1}",
                namespaced(&src),
                namespaced(&inside)
            )
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
