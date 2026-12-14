//! The `write-file-atomic` package (3.0.3, what electron-settings 4.0.4 saves through) as the
//! launcher's Node runs it: `writeFile(filename, data)` and `writeFile.sync(filename, data)` with no
//! options. Not a file of the TypeScript.
//!
//! The data goes to `<file>.<number>` beside the file, is flushed to the disk (`fsync`), given the
//! file's owner and mode, and renamed over it with Node's `fs.rename` ([`node_fs::rename_sync`]:
//! libuv's `MoveFileExW`, which a read-only target, a target another program has open and a folder
//! in the target's place refuse with EPERM). The asynchronous one then always deletes the temporary
//! file (`fs.unlink`, its failure ignored: after a rename it is not there); the synchronous one
//! only when a step failed. Both deletes are libuv's ([`node_fs::unlink_sync`]). The package has no
//! retry of its own, and the `fs` it calls is Node's own (graceful-fs, which fs-extra loads, patches
//! only `close` globally).
//!
//! The temporary file's number differs: the original's is MurmurHash3 of its own script's path,
//! the process id, the thread id and a count; this one hashes the process id and a count.

use crate::node_error::NodeError;
use crate::node_fs;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// `fs.realpath(filename)`, or the name itself where that fails (a file that is not there yet).
fn real_name(filename: &str) -> String {
    match fs::canonicalize(filename) {
        Ok(real) => {
            let real = real.to_string_lossy().into_owned();
            // Windows gives the path in its `\\?\` form, which Node does not show.
            match real.strip_prefix(r"\\?\") {
                Some(rest) if rest.starts_with("UNC\\") => format!(r"\\{}", &rest[4..]),
                Some(rest) => rest.to_owned(),
                None => real,
            }
        }
        Err(_) => filename.to_owned(),
    }
}

static INVOCATIONS: AtomicU32 = AtomicU32::new(0);

/// `getTmpname(filename)`: the file's name with a number after a dot.
pub fn tmp_name(filename: &str) -> String {
    let count = INVOCATIONS.fetch_add(1, Ordering::Relaxed) + 1;
    let mut hash: u32 = 0x811C_9DC5;
    for byte in std::process::id().to_le_bytes().into_iter().chain(count.to_le_bytes()) {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    format!("{filename}.{hash}")
}

/// write-file-atomic's `isChownErrOk`.
fn is_chown_err_ok(err: &NodeError) -> bool {
    if err.code == "ENOSYS" {
        return true;
    }
    !is_root() && (err.code == "EINVAL" || err.code == "EPERM")
}

#[cfg(unix)]
fn is_root() -> bool {
    // SAFETY: getuid has no arguments and cannot fail.
    unsafe { libc::getuid() == 0 }
}

#[cfg(not(unix))]
fn is_root() -> bool {
    // (`!process.getuid` on Windows.)
    false
}

/// `fs.unlink(tmpfile)` with its failure ignored.
fn unlink_quietly(path: &str) {
    let _ = node_fs::unlink_sync(Path::new(path));
}

/// write-file-atomic's `writeFile(filename, data)` (`sync` false) and `writeFile.sync(filename,
/// data)`: `data` is written to a new file beside `filename`, flushed, given the file's owner and
/// permissions, and renamed over it. `None` is `undefined`: an empty file. The error is Node's
/// (`EPERM: operation not permitted, rename '<file>.<n>' -> '<file>'`).
pub fn write_file_atomic(filename: &str, data: Option<&[u8]>, sync: bool) -> Result<(), NodeError> {
    let truename = real_name(filename);
    let tmpfile = tmp_name(&truename);
    // Either mode or chown is not explicitly set: default behavior is to copy it from original file.
    let stats = fs::metadata(&truename).ok();
    let result = write_and_rename(&truename, &tmpfile, data, stats.as_ref());
    // (The asynchronous one always tries to delete the temporary file; after the rename it is not there.)
    if result.is_err() || !sync {
        unlink_quietly(&tmpfile);
    }
    result
}

fn write_and_rename(truename: &str, tmpfile: &str, data: Option<&[u8]>, stats: Option<&fs::Metadata>) -> Result<(), NodeError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        options.mode(stats.map_or(0o666, |s| s.mode()));
    }
    let mut file = options.open(tmpfile).map_err(|err| NodeError::from_io(&err, "open", tmpfile))?;
    if let Some(data) = data {
        file.write_all(data).map_err(|err| NodeError::from_io_call(&err, "write"))?;
    }
    file.sync_all().map_err(|err| NodeError::from_io_call(&err, "fsync"))?;
    drop(file);

    if let Some(stats) = stats {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if let Err(err) = std::os::unix::fs::chown(tmpfile, Some(stats.uid()), Some(stats.gid())) {
                let err = NodeError::from_io(&err, "chown", tmpfile);
                if !is_chown_err_ok(&err) {
                    return Err(err);
                }
            }
            if let Err(err) = fs::set_permissions(tmpfile, fs::Permissions::from_mode(stats.mode())) {
                let err = NodeError::from_io(&err, "chmod", tmpfile);
                if !is_chown_err_ok(&err) {
                    return Err(err);
                }
            }
        }
        #[cfg(not(unix))]
        {
            // `fs.chmod(tmpfile, stats.mode)`: on Windows the mode is the read-only attribute.
            let chmod = fs::metadata(tmpfile).and_then(|meta| {
                let mut permissions = meta.permissions();
                permissions.set_readonly(stats.permissions().readonly());
                fs::set_permissions(tmpfile, permissions)
            });
            if let Err(err) = chmod {
                let err = NodeError::from_io(&err, "chmod", tmpfile);
                if !is_chown_err_ok(&err) {
                    return Err(err);
                }
            }
        }
    }

    node_fs::rename_sync(Path::new(tmpfile), Path::new(truename))
}
