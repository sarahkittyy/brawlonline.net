//! Node's `fs.promises.rm(p, { recursive: true, force: true })` and
//! `fs.promises.cp(from, to, { recursive: true, errorOnExist: true, force: false })`, as the
//! Node 20.19 does them: the same order of calls on the system, the same errors ([`NodeError`]: code
//! and text). `remove_tree` and `move_tree` call them.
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
    match crate::fs_stat::symlink_metadata(path) {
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
    let chmod = crate::fs_stat::metadata(path).and_then(|meta| {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)
    });
    if let Err(err) = chmod {
        return if code_of(&err) == "ENOENT" { Ok(()) } else { Err(original) };
    }
    match crate::fs_stat::metadata(path) {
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
        let meta = crate::fs_stat::symlink_metadata(path).map_err(|err| NodeError::from_io(&err, "unlink", path))?;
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

/// The options of [`rm`]: `fs.rm`'s, with Node's defaults (`recursive: false, force: false,
/// maxRetries: 0, retryDelay: 100`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmOptions {
    pub recursive: bool,
    pub force: bool,
    pub max_retries: u32,
    /// In milliseconds; the n-th retry waits `n * retry_delay`.
    pub retry_delay: u32,
}

impl Default for RmOptions {
    fn default() -> Self {
        Self { recursive: false, force: false, max_retries: 0, retry_delay: 100 }
    }
}

/// `fs.promises.rm(path, options)` (and `fs.rm`'s callback, the same steps) of the launcher's Node
/// (20.19, libuv 1.46): validateRmOptions' `lstat` (a missing path is ENOENT unless `force`, a
/// folder without `recursive` is ERR_FS_EISDIR), then lib/internal/fs/rimraf.js's `rimraf` (the
/// whole delete tried again `max_retries` times on EBUSY, EMFILE, ENFILE, ENOTEMPTY and EPERM, the
/// n-th time after `n * retry_delay` ms; a child of a folder with its own retries).
///
/// Unlike [`rm_recursive_force`] (Rust's `remove_file`, which on Windows 10 and later deletes with
/// POSIX semantics and frees the name at once), every call is libuv's: on Windows `unlink` opens
/// the path for DELETE, shared for everything, takes away a read-only attribute and sets the plain
/// delete flag (FileDispositionInformation, no POSIX semantics, libuv 1.46's `fs__unlink`). A file
/// another program holds open with FILE_SHARE_DELETE is then delete-pending: its name stays until
/// that program closes it, its folder is not empty, and the `lstat` of it fails with EPERM, the
/// error the delete of its folder ends with. Held without FILE_SHARE_DELETE, the unlink is EBUSY.
/// `rmdir` is `_wrmdir`, `chmod` `_wchmod`, `stat` and `lstat` libuv's opens for attributes.
///
/// The paths in errors are Node's: the path made absolute (`toNamespacedPath`, whose `\\?\` Node
/// takes out of a system error's text), ERR_FS_EISDIR's with the `\\?\`. A folder's children are
/// deleted one after another, where Node starts them all at once: the files left are the same; of
/// two children that fail, the error is the first one's here, the first to finish there.
pub async fn rm(path: impl AsRef<Path>, options: RmOptions) -> Result<(), NodeError> {
    let path = path.as_ref().to_owned();
    match tokio::task::spawn_blocking(move || libuv_delete::rm(&path, options)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// [`rm`] (the steps of `fs.promises.rm`, not `fs.rmSync`'s) on the calling thread, for a caller
/// that runs its file calls on a blocking thread of its own.
pub fn rm_blocking(path: &Path, options: RmOptions) -> Result<(), NodeError> {
    libuv_delete::rm(path, options)
}

/// `fs.promises.unlink(path)` as libuv 1.46 does it (see [`rm`]): a folder that is no link is
/// EPERM, a link or junction is removed itself, a read-only file is deleted, a file another
/// program holds open with FILE_SHARE_DELETE is left delete-pending.
pub async fn unlink_path(path: impl AsRef<Path>) -> Result<(), NodeError> {
    let path = path.as_ref().to_owned();
    match tokio::task::spawn_blocking(move || libuv_delete::unlink_one(&path)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// `fs.promises.rmdir(path)` (without `recursive`) as libuv 1.46 does it: `_wrmdir`.
pub async fn rmdir_path(path: impl AsRef<Path>) -> Result<(), NodeError> {
    let path = path.as_ref().to_owned();
    match tokio::task::spawn_blocking(move || libuv_delete::rmdir_one(&path)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// `fs.rmSync(path, options)` of the launcher's Node (20.19: JavaScript, not the later C++ one):
/// validateRmOptionsSync (its `lstat` only when not both `recursive` and `force`; a missing path
/// is ENOENT unless `force`; a folder without `recursive` is ERR_FS_EISDIR), then
/// lib/internal/fs/rimraf.js's `rimrafSync`, whose steps differ from the promise version's: an
/// unlink and a folder's last rmdir are tried `max_retries + 1` times (waiting `i * retry_delay`
/// ms when that is above 0), the first child that fails stops the folder's delete, and an EPERM
/// from a folder's children sends the folder once more through `fixWinEPERMSync` on Windows.
/// Every call is libuv's, as [`rm`]'s.
pub fn rm_sync(path: &Path, options: RmOptions) -> Result<(), NodeError> {
    libuv_delete::rm_sync(path, options)
}

/// `fs.unlinkSync(path)`: the call of [`unlink_path`] on the calling thread.
pub fn unlink_sync(path: &Path) -> Result<(), NodeError> {
    libuv_delete::unlink_one(path)
}

/// `fs.rmdirSync(path)` (without `recursive`): the call of [`rmdir_path`] on the calling thread.
pub fn rmdir_sync(path: &Path) -> Result<(), NodeError> {
    libuv_delete::rmdir_one(path)
}

/// `fs.constants.COPYFILE_EXCL`: [`copy_file`] fails with EEXIST when the target is there.
pub const COPYFILE_EXCL: u32 = 1;
/// `fs.constants.COPYFILE_FICLONE`: a clone where the system can, a copy otherwise.
pub const COPYFILE_FICLONE: u32 = 2;
/// `fs.constants.COPYFILE_FICLONE_FORCE`: a clone or ENOSYS (always on Windows).
pub const COPYFILE_FICLONE_FORCE: u32 = 4;

/// `fs.promises.copyFile(src, dest, mode)` as libuv 1.46 does it. On Windows that is
/// `CopyFileW(src, dest, mode & COPYFILE_EXCL)`; when it fails with EBUSY and both names are one
/// file (the same volume and file index), the copy is a success. Rust's `fs::copy` (CopyFileExW)
/// fails there. The error is Node's: `copyfile`, both paths as Node shows them (absolute).
pub async fn copy_file(src: impl AsRef<Path>, dest: impl AsRef<Path>, mode: u32) -> Result<(), NodeError> {
    let (src, dest) = (src.as_ref().to_owned(), dest.as_ref().to_owned());
    match tokio::task::spawn_blocking(move || copy_file_sync(&src, &dest, mode)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

/// `fs.copyFileSync(src, dest, mode)`, as [`copy_file`].
pub fn copy_file_sync(src: &Path, dest: &Path, mode: u32) -> Result<(), NodeError> {
    let (from, to) = (namespaced(src), namespaced(dest));
    let (shown_from, shown_to) = (libuv_delete::shown_path(&from), libuv_delete::shown_path(&to));
    if cfg!(windows) && mode & COPYFILE_FICLONE_FORCE != 0 {
        // libuv: UV_FS_COPYFILE_FICLONE_FORCE is not implemented on Windows.
        return Err(NodeError {
            code: "ENOSYS".into(),
            message: format!("ENOSYS: function not implemented, copyfile '{shown_from}' -> '{shown_to}'"),
            syscall: Some("copyfile".into()),
            path: Some(shown_from),
            dest: Some(shown_to),
        });
    }
    libuv_copy::copy_file(&from, &to, mode)
        .map_err(|err| NodeError::from_io_dest(&err, "copyfile", Path::new(&shown_from), Path::new(&shown_to)))
}

/// [`copy_file_sync`]'s system calls.
mod libuv_copy {
    use super::COPYFILE_EXCL;
    #[cfg(not(windows))]
    use super::COPYFILE_FICLONE_FORCE;
    use std::io;

    #[cfg(windows)]
    pub(super) fn copy_file(from: &str, to: &str, mode: u32) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::CopyFileW;
        let wide = |p: &str| std::ffi::OsStr::new(p).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let (wide_from, wide_to) = (wide(from), wide(to));
        let fail_if_exists = i32::from(mode & COPYFILE_EXCL != 0);
        // SAFETY: both are NUL-terminated UTF-16 strings that live across the call.
        if unsafe { CopyFileW(wide_from.as_ptr(), wide_to.as_ptr(), fail_if_exists) } != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if crate::node_error::code_of(&err) != "EBUSY" {
            return Err(err);
        }
        // If error UV_EBUSY check if src and dst file are the same.
        match (file_id(from), file_id(to)) {
            (Some(a), Some(b)) if a == b => Ok(()),
            _ => Err(err),
        }
    }

    /// libuv's `fs__stat_impl_from_path(path, 0)`: the volume and the file index, links followed.
    #[cfg(windows)]
    fn file_id(path: &str) -> Option<(u32, u32, u32)> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated UTF-16 path that lives across the call.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        // SAFETY: zeroed plain data, filled by the call.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a handle CreateFileW gave and a buffer that outlives the call; closed once.
        let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
        unsafe { CloseHandle(handle) };
        (ok != 0).then_some((info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
    }

    /// libuv's `uv__fs_copyfile` on Unix: the source opened, the target opened for writing (made,
    /// with O_EXCL for COPYFILE_EXCL), given the source's mode, then the bytes.
    #[cfg(not(windows))]
    pub(super) fn copy_file(from: &str, to: &str, mode: u32) -> io::Result<()> {
        if mode & COPYFILE_FICLONE_FORCE != 0 {
            return Err(io::Error::from_raw_os_error(libc::ENOTSUP));
        }
        if mode & COPYFILE_EXCL == 0 {
            return std::fs::copy(from, to).map(|_| ());
        }
        let mut source = std::fs::File::open(from)?;
        let permissions = source.metadata()?.permissions();
        let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
        target.set_permissions(permissions)?;
        io::copy(&mut source, &mut target).map(|_| ())
    }
}

/// [`rm`], [`unlink_path`] and [`rmdir_path`]: the steps of rimraf.js over libuv's calls.
mod libuv_delete {
    use super::{namespaced, RmOptions};
    use crate::node_error::NodeError;
    use std::io;
    use std::path::Path;

    /// How Node shows a path it handed to libuv in its `\\?\` form.
    pub(super) fn shown_path(os: &str) -> String {
        shown(os)
    }

    /// A path as Node hands it to libuv (`os`: `toNamespacedPath`) and as its errors show it.
    struct NodePath {
        os: String,
        shown: String,
    }

    impl NodePath {
        fn of(path: &Path) -> Self {
            let os = namespaced(path);
            Self { shown: shown(&os), os }
        }

        fn child(&self, name: &str) -> Self {
            let sep = if cfg!(windows) { "\\" } else { "/" };
            let os = format!("{}{sep}{name}", self.os);
            Self { shown: shown(&os), os }
        }

        fn error(&self, err: &io::Error, syscall: &str) -> NodeError {
            NodeError::from_io(err, syscall, Path::new(&self.shown))
        }
    }

    /// Node's `StringFromPath`: a system error names `\\?\UNC\x` as `\\x` and `\\?\x` as `x`.
    fn shown(os: &str) -> String {
        if !cfg!(windows) {
            return os.to_owned();
        }
        if let Some(rest) = os.strip_prefix("\\\\?\\UNC\\") {
            return format!("\\\\{rest}");
        }
        os.strip_prefix("\\\\?\\").unwrap_or(os).to_owned()
    }

    const RETRY_CODES: [&str; 5] = ["EBUSY", "EMFILE", "ENFILE", "ENOTEMPTY", "EPERM"];
    const NOT_EMPTY_CODES: [&str; 3] = ["ENOTEMPTY", "EEXIST", "EPERM"];

    pub(super) fn rm(path: &Path, options: RmOptions) -> Result<(), NodeError> {
        let p = NodePath::of(path);
        // validateRmOptions
        match sys::lstat_is_dir(&p.os) {
            Err(err) => {
                let err = p.error(&err, "lstat");
                if !(options.force && err.code == "ENOENT") {
                    return Err(err);
                }
            }
            Ok(true) if !options.recursive => {
                return Err(NodeError {
                    code: "ERR_FS_EISDIR".into(),
                    message: format!("Path is a directory: rm returned EISDIR (is a directory) {}", p.os),
                    syscall: Some("rm".into()),
                    path: Some(p.os.clone()),
                    dest: None,
                });
            }
            Ok(_) => {}
        }
        rimraf(&p, options)
    }

    /// rmSync's ERR_FS_EISDIR: validateRmOptionsSync runs before `toNamespacedPath`, so the path
    /// is the one given.
    fn eisdir(given: &str) -> NodeError {
        NodeError {
            code: "ERR_FS_EISDIR".into(),
            message: format!("Path is a directory: rm returned EISDIR (is a directory) {given}"),
            syscall: Some("rm".into()),
            path: Some(given.to_owned()),
            dest: None,
        }
    }

    /// `statSync(p, { throwIfNoEntry: false })`'s "no entry": undefined, not an error.
    fn no_entry(err: &NodeError) -> bool {
        err.code == "ENOENT" || err.code == "ENOTDIR"
    }

    pub(super) fn rm_sync(path: &Path, options: RmOptions) -> Result<(), NodeError> {
        let p = NodePath::of(path);
        // validateRmOptionsSync
        if !options.force || !options.recursive {
            match sys::lstat_is_dir(&p.os) {
                Err(err) => {
                    let err = p.error(&err, "lstat");
                    if !(options.force && no_entry(&err)) {
                        return Err(err);
                    }
                }
                Ok(true) if !options.recursive => return Err(eisdir(&path.to_string_lossy())),
                Ok(_) => {}
            }
        }
        rimraf_sync(&p, options)
    }

    fn rimraf_sync(p: &NodePath, options: RmOptions) -> Result<(), NodeError> {
        let mut is_dir = false;
        match sys::lstat_is_dir(&p.os) {
            Err(err) => {
                let err = p.error(&err, "lstat");
                if err.code == "ENOENT" {
                    return Ok(());
                }
                // Windows can EPERM on stat.
                if cfg!(windows) && err.code == "EPERM" {
                    fix_win_eperm_sync(p, options, err)?;
                }
            }
            Ok(dir) => is_dir = dir,
        }
        // SunOS lets the root user unlink directories.
        let tried = if is_dir { rmdir_sync(p, options, None) } else { unlink_sync(p, options) };
        match tried {
            Ok(()) => Ok(()),
            Err(err) => match err.code.as_str() {
                "ENOENT" => Ok(()),
                "EPERM" if cfg!(windows) => fix_win_eperm_sync(p, options, err),
                "EPERM" => rmdir_sync(p, options, Some(err)),
                "EISDIR" => rmdir_sync(p, options, Some(err)),
                _ => Err(err),
            },
        }
    }

    fn retry_sleep(i: u32, options: RmOptions) {
        let delay = u64::from(i) * u64::from(options.retry_delay);
        std::thread::sleep(std::time::Duration::from_millis(delay));
    }

    fn unlink_sync(p: &NodePath, options: RmOptions) -> Result<(), NodeError> {
        let tries = options.max_retries.saturating_add(1);
        let mut i = 1;
        loop {
            match sys::unlink(&p.os) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    let err = p.error(&err, "unlink");
                    // Only sleep if this is not the last try, and the delay is greater than zero,
                    // and an error was encountered that warrants a retry.
                    if RETRY_CODES.contains(&err.code.as_str()) && i < tries && options.retry_delay > 0 {
                        retry_sleep(i, options);
                    } else if err.code == "ENOENT" {
                        // The file is already gone.
                        return Ok(());
                    } else if i >= tries {
                        return Err(err);
                    }
                }
            }
            i += 1;
        }
    }

    fn rmdir_sync(p: &NodePath, options: RmOptions, original: Option<NodeError>) -> Result<(), NodeError> {
        let err = match sys::rmdir(&p.os) {
            Ok(()) => return Ok(()),
            Err(err) => p.error(&err, "rmdir"),
        };
        if err.code == "ENOENT" {
            return Ok(());
        }
        if err.code == "ENOTDIR" {
            return Err(original.unwrap_or(err));
        }
        if NOT_EMPTY_CODES.contains(&err.code.as_str()) {
            // Removing failed. Try removing all children and then retrying the original removal.
            let names = sys::readdir(&p.os).map_err(|err| p.error(&err, "scandir"))?;
            for name in names {
                rimraf_sync(&p.child(&name), options)?;
            }
            let tries = options.max_retries.saturating_add(1);
            let mut i = 1;
            loop {
                match sys::rmdir(&p.os) {
                    Ok(()) => return Ok(()),
                    Err(again) => {
                        let again = p.error(&again, "rmdir");
                        if RETRY_CODES.contains(&again.code.as_str()) && i < tries && options.retry_delay > 0 {
                            retry_sleep(i, options);
                        } else if again.code == "ENOENT" {
                            return Ok(());
                        } else if i >= tries {
                            return Err(again);
                        }
                    }
                }
                i += 1;
            }
        }
        Err(original.unwrap_or(err))
    }

    fn fix_win_eperm_sync(p: &NodePath, options: RmOptions, original: NodeError) -> Result<(), NodeError> {
        if let Err(err) = sys::chmod_writable(&p.os) {
            return if p.error(&err, "chmod").code == "ENOENT" { Ok(()) } else { Err(original) };
        }
        match sys::stat_is_dir(&p.os) {
            Err(err) => {
                if no_entry(&p.error(&err, "stat")) {
                    Ok(())
                } else {
                    Err(original)
                }
            }
            Ok(true) => rmdir_sync(p, options, Some(original)),
            Ok(false) => unlink_sync(p, options),
        }
    }

    pub(super) fn unlink_one(path: &Path) -> Result<(), NodeError> {
        let p = NodePath::of(path);
        sys::unlink(&p.os).map_err(|err| p.error(&err, "unlink"))
    }

    pub(super) fn rmdir_one(path: &Path) -> Result<(), NodeError> {
        let p = NodePath::of(path);
        sys::rmdir(&p.os).map_err(|err| p.error(&err, "rmdir"))
    }

    fn rimraf(p: &NodePath, options: RmOptions) -> Result<(), NodeError> {
        let mut retries: u32 = 0;
        loop {
            match rimraf_once(p, options) {
                Err(err) if RETRY_CODES.contains(&err.code.as_str()) && retries < options.max_retries => {
                    retries += 1;
                    let delay = u64::from(retries) * u64::from(options.retry_delay);
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                // The file is already gone.
                Err(err) if err.code == "ENOENT" => return Ok(()),
                other => return other,
            }
        }
    }

    fn rimraf_once(p: &NodePath, options: RmOptions) -> Result<(), NodeError> {
        // SunOS lets the root user unlink directories. Use lstat here to make sure
        // it's not a directory.
        match sys::lstat_is_dir(&p.os) {
            Err(err) => {
                let err = p.error(&err, "lstat");
                if err.code == "ENOENT" {
                    return Ok(());
                }
                // Windows can EPERM on stat.
                if cfg!(windows) && err.code == "EPERM" {
                    return fix_win_eperm(p, options, err);
                }
            }
            Ok(true) => return rmdir(p, options, None),
            Ok(false) => {}
        }
        match sys::unlink(&p.os) {
            Ok(()) => Ok(()),
            Err(err) => {
                let err = p.error(&err, "unlink");
                match err.code.as_str() {
                    "ENOENT" => Ok(()),
                    "EISDIR" => rmdir(p, options, Some(err)),
                    "EPERM" if cfg!(windows) => fix_win_eperm(p, options, err),
                    "EPERM" => rmdir(p, options, Some(err)),
                    _ => Err(err),
                }
            }
        }
    }

    fn fix_win_eperm(p: &NodePath, options: RmOptions, original: NodeError) -> Result<(), NodeError> {
        if let Err(err) = sys::chmod_writable(&p.os) {
            return if p.error(&err, "chmod").code == "ENOENT" { Ok(()) } else { Err(original) };
        }
        match sys::stat_is_dir(&p.os) {
            Err(err) => {
                if p.error(&err, "stat").code == "ENOENT" {
                    Ok(())
                } else {
                    Err(original)
                }
            }
            Ok(true) => rmdir(p, options, Some(original)),
            Ok(false) => sys::unlink(&p.os).map_err(|err| p.error(&err, "unlink")),
        }
    }

    fn rmdir(p: &NodePath, options: RmOptions, original: Option<NodeError>) -> Result<(), NodeError> {
        match sys::rmdir(&p.os) {
            Ok(()) => Ok(()),
            Err(err) => {
                let err = p.error(&err, "rmdir");
                if NOT_EMPTY_CODES.contains(&err.code.as_str()) {
                    return rmchildren(p, options);
                }
                if err.code == "ENOTDIR" {
                    // callback(originalErr): none when the lstat said it was a folder.
                    return match original {
                        Some(original) => Err(original),
                        None => Ok(()),
                    };
                }
                Err(err)
            }
        }
    }

    fn rmchildren(p: &NodePath, options: RmOptions) -> Result<(), NodeError> {
        let names = sys::readdir(&p.os).map_err(|err| p.error(&err, "scandir"))?;
        let mut first_error: Option<NodeError> = None;
        for name in names {
            if let Err(err) = rimraf(&p.child(&name), options) {
                first_error.get_or_insert(err);
            }
        }
        if let Some(err) = first_error {
            return Err(err);
        }
        sys::rmdir(&p.os).map_err(|err| p.error(&err, "rmdir"))
    }

    #[cfg(windows)]
    pub(super) mod sys {
        use std::io;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{
            CloseHandle, SetLastError, ERROR_ACCESS_DENIED, ERROR_SYMLINK_NOT_SUPPORTED, HANDLE, INVALID_HANDLE_VALUE,
        };
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FileAttributeTagInfo, FileBasicInfo, FileDispositionInfo, GetFileAttributesExW, GetFileAttributesW,
            GetFileExInfoStandard, GetFileInformationByHandle, GetFileInformationByHandleEx, RemoveDirectoryW, SetFileAttributesW,
            BY_HANDLE_FILE_INFORMATION, INVALID_FILE_ATTRIBUTES,
            SetFileInformationByHandle, DELETE, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO, FILE_DISPOSITION_INFO,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, OPEN_EXISTING, WIN32_FILE_ATTRIBUTE_DATA,
        };
        use windows_sys::Win32::System::IO::DeviceIoControl;

        const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
        const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
        const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
        const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;
        const MAXIMUM_REPARSE_DATA_BUFFER_SIZE: usize = 16 * 1024;

        fn wide(path: &str) -> Vec<u16> {
            std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect()
        }

        struct Handle(HANDLE);

        impl Drop for Handle {
            fn drop(&mut self) {
                // SAFETY: a handle CreateFileW gave, closed once.
                unsafe { CloseHandle(self.0) };
            }
        }

        fn open(path: &str, access: u32, flags: u32) -> io::Result<Handle> {
            let wide = wide(path);
            // SAFETY: a NUL-terminated UTF-16 path that lives across the call.
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    access,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    flags,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Handle(handle))
        }

        /// The handle's attributes. Some drives' file systems refuse FileAttributeTagInfo with
        /// ERROR_INVALID_PARAMETER (bug report #803, the launcher's data on an external drive: every
        /// delete there failed with "EINVAL: invalid argument, lstat '...'", where the Electron
        /// launcher's libuv, which never asks that, worked). On a refusal (87, 1 or 50, as
        /// `fs_stat`'s) the answer is GetFileInformationByHandle's (libuv 1.46's `fs__unlink` asks
        /// that), then FileBasicInfo's, then the path's by name; the first refusal is logged once a
        /// run, with `fs_stat`'s.
        fn attributes(handle: &Handle, path: &str) -> io::Result<u32> {
            let mut info = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
            // SAFETY: the buffer is the size given and outlives the call.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    handle.0,
                    FileAttributeTagInfo,
                    (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
                    std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
                )
            };
            if ok != 0 && !refusing(1) {
                return Ok(info.FileAttributes);
            }
            let err = if ok == 0 { io::Error::last_os_error() } else { io::Error::from_raw_os_error(87) };
            if !crate::fs_stat::refused(&err) {
                return Err(err);
            }
            crate::fs_stat::log_first_use(std::path::Path::new(path), &err);
            // SAFETY: zeroed plain data, filled by the call.
            let mut by_handle: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: the handle is open and the buffer outlives the call.
            if !refusing(2) && unsafe { GetFileInformationByHandle(handle.0, &mut by_handle) } != 0 {
                return Ok(by_handle.dwFileAttributes);
            }
            // SAFETY: zeroed plain data, filled by the call.
            let mut basic: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
            // SAFETY: the buffer is the size given and outlives the call.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    handle.0,
                    FileBasicInfo,
                    (&mut basic as *mut FILE_BASIC_INFO).cast(),
                    std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                )
            };
            if ok != 0 && !refusing(2) {
                return Ok(basic.FileAttributes);
            }
            path_attributes(path).map_err(|_| err)
        }

        /// Tests play a refusing file system: 1 refuses FileAttributeTagInfo, 2 every question
        /// asked of the handle, 3 the open for a stat too.
        #[cfg(test)]
        pub(in super::super) mod refuse {
            thread_local! {
                pub static LEVEL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
            }
        }

        fn refusing(level: u8) -> bool {
            #[cfg(test)]
            return refuse::LEVEL.with(|at| at.get() >= level);
            #[cfg(not(test))]
            {
                let _ = level;
                false
            }
        }

        /// `GetFileAttributesW`: the path's attributes asked by name.
        fn path_attributes(path: &str) -> io::Result<u32> {
            let wide = wide(path);
            // SAFETY: a NUL-terminated UTF-16 path that lives across the call.
            let attributes = unsafe { GetFileAttributesW(wide.as_ptr()) };
            if attributes == INVALID_FILE_ATTRIBUTES {
                return Err(io::Error::last_os_error());
            }
            Ok(attributes)
        }

        /// [`open`] for a stat: when the file system refuses even that open, the path's attributes
        /// by name answer (`Err`), or their error (a missing path is ENOENT).
        fn open_for_stat(path: &str, flags: u32) -> Result<Handle, io::Result<u32>> {
            let opened = if refusing(3) { Err(io::Error::from_raw_os_error(87)) } else { open(path, FILE_READ_ATTRIBUTES, flags) };
            match opened {
                Ok(handle) => Ok(handle),
                Err(err) if crate::fs_stat::refused(&err) => {
                    crate::fs_stat::log_first_use(std::path::Path::new(path), &err);
                    Err(path_attributes(path))
                }
                Err(err) => Err(Err(err)),
            }
        }

        /// libuv's `fs__readlink_handle` as a check: the reparse point is a link libuv reads (a
        /// symbolic link, a junction to `\??\<drive>:` or an app execution alias with a target),
        /// or the error it sets.
        fn readable_link(handle: &Handle) -> io::Result<()> {
            let mut buffer = vec![0u8; MAXIMUM_REPARSE_DATA_BUFFER_SIZE];
            let mut bytes = 0u32;
            // SAFETY: the out buffer is the size given and outlives the call.
            let ok = unsafe {
                DeviceIoControl(
                    handle.0,
                    FSCTL_GET_REPARSE_POINT,
                    std::ptr::null(),
                    0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut bytes,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let u16_at = |at: usize| u16::from_le_bytes([buffer[at], buffer[at + 1]]);
            let u32_at = |at: usize| u32::from_le_bytes([buffer[at], buffer[at + 1], buffer[at + 2], buffer[at + 3]]);
            let not_supported = || {
                // SAFETY: plain call.
                unsafe { SetLastError(ERROR_SYMLINK_NOT_SUPPORTED) };
                Err(io::Error::from_raw_os_error(ERROR_SYMLINK_NOT_SUPPORTED as i32))
            };
            let drive_letter = |chars: &[u16]| {
                chars.len() >= 6
                    && chars[..4] == [b'\\' as u16, b'?' as u16, b'?' as u16, b'\\' as u16]
                    && char::from_u32(u32::from(chars[4])).is_some_and(|c| c.is_ascii_alphabetic())
                    && chars[5] == u16::from(b':')
                    && (chars.len() == 6 || chars[6] == u16::from(b'\\'))
            };
            match u32_at(0) {
                IO_REPARSE_TAG_SYMLINK => Ok(()),
                IO_REPARSE_TAG_MOUNT_POINT => {
                    // MountPointReparseBuffer: SubstituteNameOffset, SubstituteNameLength, then
                    // the names from byte 16.
                    let (offset, length) = (usize::from(u16_at(8)), usize::from(u16_at(10)));
                    let start = 16 + offset;
                    let end = (start + length).min(buffer.len());
                    let chars: Vec<u16> = buffer[start.min(end)..end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    if drive_letter(&chars) {
                        Ok(())
                    } else {
                        not_supported()
                    }
                }
                IO_REPARSE_TAG_APPEXECLINK => {
                    // AppExecLinkReparseBuffer: StringCount, then the strings from byte 12.
                    if u32_at(8) < 3 {
                        return not_supported();
                    }
                    let chars: Vec<u16> = buffer[12..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    let mut strings = chars.split(|&c| c == 0);
                    for _ in 0..2 {
                        if strings.next().map_or(true, <[u16]>::is_empty) {
                            return not_supported();
                        }
                    }
                    let target = strings.next().unwrap_or(&[]);
                    let absolute = target.len() >= 3
                        && char::from_u32(u32::from(target[0])).is_some_and(|c| c.is_ascii_alphabetic())
                        && target[1] == u16::from(b':')
                        && target[2] == u16::from(b'\\');
                    if absolute {
                        Ok(())
                    } else {
                        not_supported()
                    }
                }
                _ => not_supported(),
            }
        }

        /// `fs.lstat(p)`'s `isDirectory()`: libuv's `fs__stat_impl` with `do_lstat`. A reparse
        /// point libuv reads as a link is a link; one it does not is stat'ed again, followed.
        pub(super) fn lstat_is_dir(path: &str) -> io::Result<bool> {
            let handle = match open_for_stat(path, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT) {
                Ok(handle) => handle,
                // By name: a reparse point (a link or junction) is not a folder here.
                Err(attributes) => {
                    let attributes = attributes?;
                    return Ok(attributes & FILE_ATTRIBUTE_DIRECTORY != 0 && attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0);
                }
            };
            let attributes = attributes(&handle, path)?;
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return match readable_link(&handle) {
                    Ok(()) => Ok(false),
                    Err(err)
                        if err.raw_os_error() == Some(ERROR_SYMLINK_NOT_SUPPORTED as i32)
                            || err.raw_os_error() == Some(4390) =>
                    {
                        // ERROR_SYMLINK_NOT_SUPPORTED, ERROR_NOT_A_REPARSE_POINT: "Try again."
                        drop(handle);
                        stat_is_dir(path)
                    }
                    Err(err) => Err(err),
                };
            }
            Ok(attributes & FILE_ATTRIBUTE_DIRECTORY != 0)
        }

        /// `fs.stat(p)`'s `isDirectory()`: libuv's open for attributes, following links.
        pub(super) fn stat_is_dir(path: &str) -> io::Result<bool> {
            let attributes = match open_for_stat(path, FILE_FLAG_BACKUP_SEMANTICS) {
                Ok(handle) => attributes(&handle, path)?,
                Err(attributes) => attributes?,
            };
            Ok(attributes & FILE_ATTRIBUTE_DIRECTORY != 0)
        }

        /// libuv 1.46's `fs__unlink`.
        pub(super) fn unlink(path: &str) -> io::Result<()> {
            let handle = open(
                path,
                FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | DELETE,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            )?;
            let attributes = attributes(&handle, path)?;
            if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                // Do not allow deletion of directories, unless it is a symlink. When the
                // path refers to a non-symlink directory, report EPERM as mandated by
                // POSIX.1.
                if attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                    return Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32));
                }
                // Read the reparse point and check if it is a valid symlink. If not, don't
                // unlink.
                if let Err(err) = readable_link(&handle) {
                    if err.raw_os_error() == Some(ERROR_SYMLINK_NOT_SUPPORTED as i32) {
                        return Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32));
                    }
                    return Err(err);
                }
            }
            if attributes & FILE_ATTRIBUTE_READONLY != 0 {
                // Remove read-only attribute
                let basic = FILE_BASIC_INFO {
                    CreationTime: 0,
                    LastAccessTime: 0,
                    LastWriteTime: 0,
                    ChangeTime: 0,
                    FileAttributes: (attributes & !FILE_ATTRIBUTE_READONLY) | FILE_ATTRIBUTE_ARCHIVE,
                };
                // SAFETY: the buffer is the size given and outlives the call.
                let ok = unsafe {
                    SetFileInformationByHandle(
                        handle.0,
                        FileBasicInfo,
                        (&basic as *const FILE_BASIC_INFO).cast(),
                        std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                    )
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            // Try to set the delete flag (not POSIX semantics: a file another handle has open
            // keeps its name until that handle is closed).
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: the buffer is the size given and outlives the call.
            let ok = unsafe {
                SetFileInformationByHandle(
                    handle.0,
                    FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// `_wrmdir`.
        pub(super) fn rmdir(path: &str) -> io::Result<()> {
            let wide = wide(path);
            // SAFETY: a NUL-terminated UTF-16 path that lives across the call.
            if unsafe { RemoveDirectoryW(wide.as_ptr()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// `_wchmod(p, 0o666)`: the read-only attribute off.
        pub(super) fn chmod_writable(path: &str) -> io::Result<()> {
            let wide = wide(path);
            // SAFETY: zeroed plain data, filled by the call.
            let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
            // SAFETY: the path and the buffer outlive the call.
            if unsafe { GetFileAttributesExW(wide.as_ptr(), GetFileExInfoStandard, (&mut data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: as above.
            if unsafe { SetFileAttributesW(wide.as_ptr(), data.dwFileAttributes & !FILE_ATTRIBUTE_READONLY) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// libuv's scandir: the names in the system's order.
        pub(super) fn readdir(path: &str) -> io::Result<Vec<String>> {
            std::fs::read_dir(path)?
                .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
                .collect()
        }
    }

    #[cfg(not(windows))]
    mod sys {
        use std::fs;
        use std::io;

        pub(super) fn lstat_is_dir(path: &str) -> io::Result<bool> {
            Ok(fs::symlink_metadata(path)?.is_dir())
        }

        pub(super) fn stat_is_dir(path: &str) -> io::Result<bool> {
            Ok(fs::metadata(path)?.is_dir())
        }

        pub(super) fn unlink(path: &str) -> io::Result<()> {
            fs::remove_file(path)
        }

        pub(super) fn rmdir(path: &str) -> io::Result<()> {
            fs::remove_dir(path)
        }

        pub(super) fn chmod_writable(path: &str) -> io::Result<()> {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o666))
        }

        pub(super) fn readdir(path: &str) -> io::Result<Vec<String>> {
            let mut names: Vec<String> =
                fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned())).collect::<io::Result<_>>()?;
            names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            Ok(names)
        }
    }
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
        if !parent.as_os_str().is_empty() && crate::fs_stat::metadata(parent).is_err() {
            crate::fs_stat::create_dir_all(parent).map_err(|err| NodeError::from_io(&err, "mkdir", parent))?;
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
    crate::fs_stat::symlink_metadata(path).map_err(|err| NodeError::from_io(&err, "lstat", path))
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
    let dest_stat = match crate::fs_stat::symlink_metadata(dest) {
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
    let made = if crate::fs_stat::metadata(&resolved_src).map(|meta| meta.is_dir()).unwrap_or(false) {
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

    /// Bug report #803: on a drive whose file system refuses FileAttributeTagInfo (or every
    /// question asked of a handle, or the open for a stat), `fs.promises.rm` still deletes a file
    /// (the read-only one too) and a tree, says ENOENT of a missing path, and a folder without
    /// `recursive` is still ERR_FS_EISDIR.
    #[cfg(windows)]
    #[test]
    fn rm_works_on_a_file_system_that_refuses_the_attribute_question() {
        for level in 1..=3u8 {
            libuv_delete::sys::refuse::LEVEL.with(|at| at.set(level));
            let root = temp_dir("node-fs-refused");
            let file = root.join("dolphin.json");
            fs::write(&file, b"{}").unwrap();
            rm_blocking(&file, RmOptions { force: true, ..Default::default() }).unwrap();
            assert!(!file.exists(), "level {level}");
            rm_blocking(&file, RmOptions { force: true, ..Default::default() }).unwrap();
            assert_eq!(rm_blocking(&file, RmOptions::default()).unwrap_err().code, "ENOENT", "level {level}");

            let cache = root.join("User").join("Cache");
            fs::create_dir_all(cache.join("Shaders")).unwrap();
            let read_only = cache.join("Shaders").join("a.cache");
            fs::write(&read_only, b"x").unwrap();
            let mut permissions = fs::metadata(&read_only).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&read_only, permissions).unwrap();
            assert_eq!(rm_blocking(&cache, RmOptions { force: true, ..Default::default() }).unwrap_err().code, "ERR_FS_EISDIR");
            rm_blocking(&cache, RmOptions { recursive: true, force: true, ..Default::default() }).unwrap();
            assert!(!cache.exists(), "level {level}");
            libuv_delete::sys::refuse::LEVEL.with(|at| at.set(0));
            fs::remove_dir_all(&root).unwrap();
        }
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
