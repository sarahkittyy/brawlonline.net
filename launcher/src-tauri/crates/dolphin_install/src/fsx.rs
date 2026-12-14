//! Node's `fs.promises` calls as this crate's files make them, each failing with Node's error
//! (`ENOENT: no such file or directory, scandir 'C:\x'`: the code, the syscall's name and the
//! path) so that `err.code` branches and messages in log lines are the original's.

use crate::error::{InstallError, InstallResult};
use ppo_common::node_fs;
use std::fs::Metadata;
use std::path::Path;

/// `fs.promises.readdir(dir)`: the names, in the order the system lists them.
pub(crate) async fn readdir(dir: &str) -> InstallResult<Vec<String>> {
    Ok(readdir_types(dir).await?.into_iter().map(|entry| entry.name).collect())
}

/// A `fs.Dirent`: its name and what it is itself (a link is neither a file nor a folder).
#[derive(Debug, Clone)]
pub(crate) struct Dirent {
    pub name: String,
    pub is_file: bool,
    pub is_directory: bool,
}

/// `fs.promises.readdir(dir, { withFileTypes: true })`.
pub(crate) async fn readdir_types(dir: &str) -> InstallResult<Vec<Dirent>> {
    let mut reader = tokio::fs::read_dir(dir).await.map_err(|err| InstallError::io(&err, "scandir", dir))?;
    let mut out = Vec::new();
    loop {
        match reader.next_entry().await {
            Ok(Some(entry)) => {
                let kind = entry.file_type().await.ok();
                out.push(Dirent {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    is_file: kind.is_some_and(|k| k.is_file()),
                    is_directory: kind.is_some_and(|k| k.is_dir()),
                });
            }
            Ok(None) => return Ok(out),
            Err(err) => return Err(InstallError::io(&err, "scandir", dir)),
        }
    }
}

/// `fs.promises.stat(p)`.
pub(crate) async fn stat(p: &str) -> InstallResult<Metadata> {
    tokio::fs::metadata(p).await.map_err(|err| InstallError::io(&err, "stat", p))
}

/// `fs.promises.lstat(p)`.
pub(crate) async fn lstat(p: &str) -> InstallResult<Metadata> {
    tokio::fs::symlink_metadata(p).await.map_err(|err| InstallError::io(&err, "lstat", p))
}

/// `fs.promises.access(p).then(() => true, () => false)` (also fs-extra's `pathExists`).
pub(crate) async fn exists(p: &str) -> bool {
    tokio::fs::metadata(p).await.is_ok()
}

/// `fs.promises.mkdir(dir, { recursive: true })`.
pub(crate) async fn mkdir_p(dir: &str) -> InstallResult<()> {
    tokio::fs::create_dir_all(dir).await.map_err(|err| InstallError::io(&err, "mkdir", dir))
}

/// `fs.promises.rm(p, { recursive: true, force: true })`.
pub(crate) async fn rm_rf(p: &str) -> InstallResult<()> {
    Ok(node_fs::rm_recursive_force(p).await?)
}

/// `fs.promises.rm(p, { force: true })`: a missing file is fine, a folder is Node's ERR_FS_EISDIR.
pub(crate) async fn rm_force(p: &str) -> InstallResult<()> {
    match rm(p).await {
        Err(err) if err.code() == "ENOENT" => Ok(()),
        other => other,
    }
}

/// `fs.promises.rm(p)`.
pub(crate) async fn rm(p: &str) -> InstallResult<()> {
    let meta = tokio::fs::symlink_metadata(p).await.map_err(|err| InstallError::io(&err, "lstat", p))?;
    if meta.is_dir() {
        return Err(InstallError::new(format!("Path is a directory: rm returned EISDIR (is a directory) {p}"))
            .with_code("ERR_FS_EISDIR")
            .with_path(p));
    }
    match tokio::fs::remove_file(p).await {
        Ok(()) => Ok(()),
        // (gone between the two calls: Node's rimraf ignores ENOENT)
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(InstallError::io(&err, "unlink", p)),
    }
}

/// `fs.promises.rmdir(dir)`.
pub(crate) async fn rmdir(dir: &str) -> InstallResult<()> {
    tokio::fs::remove_dir(dir).await.map_err(|err| InstallError::io(&err, "rmdir", dir))
}

/// `fs.promises.rename(from, to)`.
pub(crate) async fn rename(from: &str, to: &str) -> InstallResult<()> {
    Ok(ppo_common::move_tree::rename(Path::new(from), Path::new(to)).await?)
}

/// `fs.promises.copyFile(from, to)`.
pub(crate) async fn copy_file(from: &str, to: &str) -> InstallResult<()> {
    tokio::fs::copy(from, to).await.map(|_| ()).map_err(|err| InstallError::io_dest(&err, "copyfile", from, to))
}

/// `fs.promises.readFile(file)`.
pub(crate) async fn read_file(file: &str) -> InstallResult<Vec<u8>> {
    match tokio::fs::read(file).await {
        Ok(data) => Ok(data),
        Err(err) => {
            // A folder opens in Node and fails at the read.
            if tokio::fs::metadata(file).await.is_ok_and(|meta| meta.is_dir()) {
                return Err(InstallError::new("EISDIR: illegal operation on a directory, read").with_code("EISDIR"));
            }
            Err(InstallError::io(&err, "open", file))
        }
    }
}

/// `fs.promises.readFile(file, "utf8")`: bytes that are not UTF-8 become U+FFFD, and a byte
/// order mark stays (JSON.parse then refuses the text, as in the original).
pub(crate) async fn read_text(file: &str) -> InstallResult<String> {
    Ok(String::from_utf8_lossy(&read_file(file).await?).into_owned())
}

/// `fs.promises.writeFile(file, data)`.
pub(crate) async fn write_file(file: &str, data: &[u8]) -> InstallResult<()> {
    tokio::fs::write(file, data).await.map_err(|err| InstallError::io(&err, "open", file))
}

/// `handle = open(file, "w"); handle.writeFile(data); handle.sync(); handle.close()`.
pub(crate) async fn write_file_synced(file: &str, data: &[u8]) -> InstallResult<()> {
    use tokio::io::AsyncWriteExt;
    let mut handle = tokio::fs::File::create(file).await.map_err(|err| InstallError::io(&err, "open", file))?;
    handle.write_all(data).await.map_err(|err| InstallError::io_call(&err, "write"))?;
    handle.sync_all().await.map_err(|err| InstallError::io_call(&err, "fsync"))?;
    Ok(())
}

/// `JSON.parse(await fs.promises.readFile(file, "utf8"))`, `None` when either throws.
pub(crate) async fn read_json(file: &str) -> Option<serde_json::Value> {
    ppo_settings::js_json::parse(&read_text(file).await.ok()?).ok().map(|v| v.to_plain())
}

/// `JSON.stringify(value, null, 2)`.
pub(crate) fn json_pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).expect("a JSON value")
}

/// Runs file work that blocks (the FAT reader and writer are synchronous) off the async threads.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> InstallResult<T> + Send + 'static) -> InstallResult<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(err) => Err(InstallError::new(err.to_string())),
    }
}

/// `createHash("sha256").update(data).digest("hex")`.
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// A JavaScript number as JSON.stringify writes it: a whole number without ".0".
pub(crate) fn js_number(n: f64) -> serde_json::Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 {
        serde_json::Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(serde_json::Value::Null, serde_json::Value::Number)
    }
}

/// `stats.mtimeMs`: Node's `sec * 1e3 + nsec / 1e6` of the modification time.
pub(crate) fn mtime_ms(meta: &Metadata) -> f64 {
    match meta.modified() {
        Ok(time) => match time.duration_since(std::time::UNIX_EPOCH) {
            Ok(since) => since.as_secs() as f64 * 1e3 + f64::from(since.subsec_nanos()) / 1e6,
            Err(before) => {
                let before = before.duration();
                -(before.as_secs() as f64 * 1e3 + f64::from(before.subsec_nanos()) / 1e6)
            }
        },
        Err(_) => 0.0,
    }
}

/// `stats.size` as libuv gives it: a folder's is 0 on Windows (Rust's can be another number).
pub(crate) fn node_size(meta: &Metadata) -> f64 {
    if cfg!(windows) && meta.is_dir() {
        0.0
    } else {
        meta.len() as f64
    }
}

/// `fs.promises.readlink(p)`: the link's target as written.
pub(crate) async fn readlink(p: &str) -> InstallResult<String> {
    match tokio::fs::read_link(p).await {
        Ok(target) => {
            let target = target.to_string_lossy().into_owned();
            // libuv hands a link's target out without the namespace prefix Rust leaves on it.
            if cfg!(windows) {
                if let Some(rest) = target.strip_prefix(r"\\?\UNC\") {
                    return Ok(format!(r"\\{rest}"));
                }
                if let Some(rest) = target.strip_prefix(r"\\?\") {
                    return Ok(rest.to_owned());
                }
            }
            Ok(target)
        }
        Err(err) => Err(InstallError::io(&err, "readlink", p)),
    }
}

/// How `fs.promises.symlink(target, p, type)` makes the link on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkKind {
    /// No type: Node looks at what `target` is (from the link's folder) and makes a folder link
    /// for a folder, else a file link.
    Auto,
    /// "junction": the target made absolute.
    Junction,
}

/// `fs.promises.symlink(target, p[, "junction"])`.
pub(crate) async fn symlink(target: &str, p: &str, kind: LinkKind) -> InstallResult<()> {
    let (target_owned, p_owned) = (target.to_owned(), p.to_owned());
    let made = tokio::task::spawn_blocking(move || make_link(&target_owned, &p_owned, kind))
        .await
        .unwrap_or_else(|err| Err(std::io::Error::other(err.to_string())));
    made.map_err(|err| InstallError::io_dest(&err, "symlink", target, p))
}

#[cfg(windows)]
fn make_link(target: &str, p: &str, kind: LinkKind) -> std::io::Result<()> {
    use ppo_dolphin_base::node_path;
    match kind {
        LinkKind::Auto => {
            // (Node's fs.symlink: stat of the target resolved from the link's folder.)
            let resolved = node_path::resolve(&[&node_path::dirname(p), target]);
            // ("Windows symlinks don't tolerate forward slashes.")
            let target = if node_path::is_absolute(target) { target.to_owned() } else { target.replace('/', "\\") };
            if std::fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
                std::os::windows::fs::symlink_dir(target, p)
            } else {
                std::os::windows::fs::symlink_file(target, p)
            }
        }
        LinkKind::Junction => crate::junction::create(&node_path::resolve(&[target]), p),
    }
}

#[cfg(not(windows))]
fn make_link(target: &str, p: &str, _kind: LinkKind) -> std::io::Result<()> {
    // (A junction is a plain symbolic link outside Windows.)
    std::os::unix::fs::symlink(target, p)
}

/// `fs.promises.chmod(to, st.mode & 0o777)` with `st` the source's `lstat`: on Windows libuv's
/// mode only carries the read-only flag (0o444 or 0o666) and its chmod only sets that flag.
pub(crate) async fn chmod_like(to: &str, from_meta: &Metadata) -> InstallResult<()> {
    #[cfg(unix)]
    let perms = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::Permissions::from_mode(from_meta.permissions().mode() & 0o777)
    };
    #[cfg(not(unix))]
    let perms = from_meta.permissions();
    tokio::fs::set_permissions(to, perms).await.map_err(|err| InstallError::io(&err, "chmod", to))
}

/// `fs.promises.utimes(to, st.atime, st.mtime)`: a Stats Date is whole milliseconds
/// (`Math.round` of `atimeMs` and `mtimeMs`), and that is what the file gets.
pub(crate) async fn utimes_like(to: &str, from_meta: &Metadata) -> InstallResult<()> {
    fn whole_ms(time: std::io::Result<std::time::SystemTime>) -> Option<std::time::SystemTime> {
        let ms = ppo_common::js::math_round(time_ms(time.ok()?));
        let epoch = std::time::UNIX_EPOCH;
        if ms >= 0.0 {
            epoch.checked_add(std::time::Duration::from_millis(ms as u64))
        } else {
            epoch.checked_sub(std::time::Duration::from_millis((-ms) as u64))
        }
    }
    let (atime, mtime) = (whole_ms(from_meta.accessed()), whole_ms(from_meta.modified()));
    let to_owned = to.to_owned();
    let done = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        // (libuv opens with FILE_WRITE_ATTRIBUTES only: a read-only file's times are set too.)
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::access_mode(&mut options, 0x100);
        #[cfg(not(windows))]
        options.read(true);
        let file = options.open(&to_owned)?;
        let mut times = std::fs::FileTimes::new();
        if let Some(atime) = atime {
            times = times.set_accessed(atime);
        }
        if let Some(mtime) = mtime {
            times = times.set_modified(mtime);
        }
        file.set_times(times)
    })
    .await
    .unwrap_or_else(|err| Err(std::io::Error::other(err.to_string())));
    done.map_err(|err| InstallError::io(&err, "utime", to))
}

/// Node's `sec * 1e3 + nsec / 1e6` of a time.
pub(crate) fn time_ms(time: std::time::SystemTime) -> f64 {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_secs() as f64 * 1e3 + f64::from(since.subsec_nanos()) / 1e6,
        Err(before) => {
            let before = before.duration();
            -(before.as_secs() as f64 * 1e3 + f64::from(before.subsec_nanos()) / 1e6)
        }
    }
}

/// A tree copied over another: folders made where missing (then given the source's mode), files
/// replaced (unlinked, copied, given the source's mode), links made again.
/// - `absolute_links: true`: `fs.promises.cp(src, dest, { recursive: true, force: true })` (Node
///   20's lib/internal/fs/cp), which makes a relative link's target absolute.
/// - `absolute_links: false`: fs-extra's `copy(src, dest)`, which keeps a link's target as written
///   (what a macOS .app bundle's signature needs).
///
/// Their refusals (`src` and `dest` the same, a folder over a file, `dest` inside `src`) are not
/// written here.
pub(crate) fn copy_tree<'a>(src: &'a str, dest: &'a str, absolute_links: bool) -> crate::BoxFuture<'a, InstallResult<()>> {
    use ppo_dolphin_base::node_path;
    Box::pin(async move {
        let src_stat = lstat(src).await?;
        let dest_stat = tokio::fs::symlink_metadata(dest).await.ok();
        if src_stat.is_dir() {
            if dest_stat.is_none() {
                tokio::fs::create_dir(dest).await.map_err(|err| InstallError::io(&err, "mkdir", dest))?;
                for name in readdir(src).await? {
                    copy_tree(&node_path::join(&[src, &name]), &node_path::join(&[dest, &name]), absolute_links).await?;
                }
                return chmod_like(dest, &src_stat).await;
            }
            for name in readdir(src).await? {
                copy_tree(&node_path::join(&[src, &name]), &node_path::join(&[dest, &name]), absolute_links).await?;
            }
            Ok(())
        } else if src_stat.is_symlink() {
            let mut target = readlink(src).await?;
            if absolute_links && !node_path::is_absolute(&target) {
                target = node_path::resolve(&[&node_path::dirname(src), &target]);
            }
            if dest_stat.is_some() {
                rm(dest).await?;
            }
            symlink(&target, dest, LinkKind::Auto).await
        } else {
            if dest_stat.is_some() {
                rm(dest).await?;
            }
            copy_file(src, dest).await?;
            chmod_like(dest, &src_stat).await
        }
    })
}

/// `fs.promises.chmod(p, mode)`: on Windows libuv only sets or clears the read-only flag (by the
/// owner's write bit).
pub(crate) async fn chmod_mode(p: &str, mode: u32) -> InstallResult<()> {
    let mut perms = tokio::fs::metadata(p).await.map_err(|err| InstallError::io(&err, "chmod", p))?.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(mode);
    }
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(mode & 0o200 == 0);
    tokio::fs::set_permissions(p, perms).await.map_err(|err| InstallError::io(&err, "chmod", p))
}
