//! utils/copy_file.ts.
// File copy and hashing with byte progress, for the slow first-run steps (the 2 GB SD card copy,
// the P+ download check, the ISO check), so the Play button can show how far along they are.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js;
use crate::node_error::NodeError;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

/// Called with the bytes done so far and the total. `done` never decreases and ends at `total`.
///
/// An `Err` is the TypeScript callback throwing: it stops the copy (or the hashing) and is what
/// the call fails with. `E` is the caller's own error type; it only has to take a [`NodeError`]
/// (`NodeError` itself will do).
pub type ByteProgress<'a, E> = dyn FnMut(u64, u64) -> Result<(), E> + Send + 'a;

pub const COPY_CHUNK_SIZE: usize = 8 * 1024 * 1024;

/// `hashFileWithProgress`'s default chunk size.
pub const HASH_CHUNK_SIZE: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CopyResult {
    Cloned,
    Copied,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub struct CopyOptions<'a, E> {
    pub on_progress: Option<Box<ByteProgress<'a, E>>>,
    /// `COPY_CHUNK_SIZE` by default.
    pub chunk_size: usize,
    /// Flush the copy to disk every this many bytes, and at the end. Without it (0) a large copy runs
    /// at page-cache speed and the real disk write happens later in one long, silent `fsync` (6 s
    /// for the 2 GB SD card here); with it the progress follows the disk.
    pub sync_every: u64,
    /// The copy-on-write clone (`copyFile` with `COPYFILE_FICLONE_FORCE`). Injectable for tests. It
    /// fails where the file system cannot clone (NTFS, ext4, and always on Windows, where libuv does
    /// not implement it); the chunked copy is used then. `None`: [`force_clone`].
    #[allow(clippy::type_complexity)]
    pub clone: Option<Box<dyn FnOnce(&Path, &Path) -> BoxFuture<'a, Result<(), NodeError>> + Send + 'a>>,
    /// Run with the file's size when there is no clone, before the chunked copy writes anything: a check that throws
    /// stops the copy at once (the free-space check, which a clone does not need).
    #[allow(clippy::type_complexity)]
    pub before_copy: Option<Box<dyn FnOnce(u64) -> BoxFuture<'a, Result<(), E>> + Send + 'a>>,
}

impl<E> Default for CopyOptions<'_, E> {
    fn default() -> Self {
        Self { on_progress: None, chunk_size: COPY_CHUNK_SIZE, sync_every: 0, clone: None, before_copy: None }
    }
}

/// `fs.promises.copyFile(src, dst, fs.constants.COPYFILE_FICLONE_FORCE)`: a copy-on-write clone or an error.
pub async fn force_clone(src: &Path, dst: &Path) -> Result<(), NodeError> {
    let (src, dst) = (src.to_owned(), dst.to_owned());
    match tokio::task::spawn_blocking(move || force_clone_sync(&src, &dst)).await {
        Ok(result) => result,
        Err(err) => Err(NodeError::plain(err.to_string())),
    }
}

#[cfg(windows)]
fn force_clone_sync(src: &Path, dst: &Path) -> Result<(), NodeError> {
    // libuv: UV_FS_COPYFILE_FICLONE_FORCE is not implemented on Windows.
    Err(NodeError {
        code: "ENOSYS".into(),
        message: format!("ENOSYS: function not implemented, copyfile '{}' -> '{}'", src.display(), dst.display()),
        syscall: Some("copyfile".into()),
        path: Some(src.to_string_lossy().into_owned()),
        dest: Some(dst.to_string_lossy().into_owned()),
    })
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn force_clone_sync(src: &Path, dst: &Path) -> Result<(), NodeError> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    // libuv 1.46's uv__fs_copyfile (Node 20): open both, empty the destination, give it the
    // source's mode, clone (ioctl FICLONE), and remove the destination when that fails. Where the
    // system has no FICLONE (macOS) a forced clone fails with ENOSYS at that point, after the
    // destination was made or emptied, which is then removed: checked with the launcher's Electron
    // as Node on macOS 27 (APFS), where `copyFile(a, b, COPYFILE_FICLONE_FORCE)` throws "ENOSYS:
    // function not implemented, copyfile 'a' -> 'b'" and leaves no b, also when b was there.
    let fail = |err: &io::Error| NodeError::from_io_dest(err, "copyfile", src, dst);
    let input = std::fs::File::open(src).map_err(|err| fail(&err))?;
    let mode = input.metadata().map_err(|err| fail(&err))?.permissions().mode() & 0o777;
    let output =
        std::fs::OpenOptions::new().write(true).create(true).mode(mode).open(dst).map_err(|err| fail(&err))?;
    let cloned = (|| {
        output.set_len(0)?;
        output.set_permissions(std::fs::Permissions::from_mode(mode))?;
        clone_descriptor(&input, &output)
    })();
    if let Err(err) = cloned {
        drop(output);
        let _ = std::fs::remove_file(dst);
        return Err(fail(&err));
    }
    Ok(())
}

/// libuv's `ioctl(dstfd, FICLONE, srcfd)`.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn clone_descriptor(input: &std::fs::File, output: &std::fs::File) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    const FICLONE: libc::c_ulong = 0x4004_9409;
    // SAFETY: both descriptors are open files owned by the caller.
    if unsafe { libc::ioctl(output.as_raw_fd(), FICLONE as _, input.as_raw_fd()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// libuv without FICLONE: `if (req->flags & UV_FS_COPYFILE_FICLONE_FORCE) err = UV_ENOSYS;`.
#[cfg(target_os = "macos")]
fn clone_descriptor(_input: &std::fs::File, _output: &std::fs::File) -> io::Result<()> {
    Err(io::Error::from_raw_os_error(libc::ENOSYS))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "android", target_os = "macos")))]
fn force_clone_sync(src: &Path, dst: &Path) -> Result<(), NodeError> {
    Err(NodeError::from_io_dest(&io::Error::from(io::ErrorKind::Unsupported), "copyfile", src, dst))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(err) => std::panic::resume_unwind(err.into_panic()),
    }
}

fn report<E>(on_progress: &mut Option<Box<ByteProgress<'_, E>>>, done: u64, total: u64) -> Result<(), E> {
    match on_progress {
        Some(on_progress) => on_progress(done, total),
        None => Ok(()),
    }
}

/// Copies `src` to `dst` (replacing it). A copy-on-write clone is tried first: it is instant on
/// ReFS, APFS, Btrfs and XFS. Otherwise the file is copied in chunks, reporting progress after each
/// one. On failure `dst` may be left partly written: callers copy to a temporary name and rename.
/// An exception thrown by `onProgress` stops the copy (and is rethrown).
pub async fn copy_file_with_progress<E: From<NodeError>>(
    src: impl AsRef<Path>,
    dst: impl AsRef<Path>,
    options: CopyOptions<'_, E>,
) -> Result<CopyResult, E> {
    copy_file_reading(src.as_ref(), dst.as_ref(), options, Arc::new(read_at)).await
}

type ReadAt = Arc<dyn Fn(&std::fs::File, &mut [u8], u64) -> io::Result<usize> + Send + Sync>;

async fn copy_file_reading<E: From<NodeError>>(
    src: &Path,
    dst: &Path,
    options: CopyOptions<'_, E>,
    read: ReadAt,
) -> Result<CopyResult, E> {
    let CopyOptions { mut on_progress, chunk_size, sync_every, clone, before_copy } = options;
    let stat = tokio::fs::metadata(src).await.map_err(|err| NodeError::from_io(&err, "stat", src))?;
    let size = stat.len();
    // The clone and its progress report are one `try` in the TypeScript: a report that throws
    // after a clone is swallowed like a failed clone, and the bytes are copied.
    let cloned = match clone {
        Some(clone) => clone(src, dst).await,
        None => force_clone(src, dst).await,
    };
    if cloned.is_ok() && report(&mut on_progress, size, size).is_ok() {
        return Ok(CopyResult::Cloned);
    }
    // Not supported here: copy the bytes.
    if let Some(before_copy) = before_copy {
        before_copy(size).await?;
    }
    chunked_copy(src, dst, &stat, chunk_size, &mut on_progress, sync_every, read).await?;
    Ok(CopyResult::Copied)
}

/// `fileHandle.read(buffer, 0, length, position)`.
fn read_at(file: &std::fs::File, buffer: &mut [u8], position: u64) -> io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        match file.seek_read(buffer, position) {
            // Reading at or past the end of a file is 0 bytes in Node, not an error.
            Err(err) if err.raw_os_error() == Some(38) => Ok(0),
            other => other,
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_at(buffer, position)
    }
}

/// `fileHandle.write(buffer, offset, length, position)`.
fn write_at(file: &std::fs::File, buffer: &[u8], position: u64) -> io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        file.seek_write(buffer, position)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.write_at(buffer, position)
    }
}

/// `fs.promises.open(dst, "w", mode)`: made or emptied, with the source's permission bits. On
/// Windows that is the read-only attribute, which libuv gives a new file whose mode has no write bit.
fn open_for_writing(dst: &Path, source: &std::fs::Metadata) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(source.permissions().mode() & 0o777);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
        if source.permissions().readonly() {
            options.attributes(FILE_ATTRIBUTE_READONLY);
        }
    }
    options.open(dst)
}

async fn chunked_copy<E: From<NodeError>>(
    src: &Path,
    dst: &Path,
    stat: &std::fs::Metadata,
    chunk_size: usize,
    on_progress: &mut Option<Box<ByteProgress<'_, E>>>,
    sync_every: u64,
    read: ReadAt,
) -> Result<(), E> {
    let total = stat.len();
    let input = {
        let path = src.to_owned();
        blocking(move || std::fs::File::open(&path)).await.map_err(|err| NodeError::from_io(&err, "open", src))?
    };
    let input = Arc::new(input);
    // The files are closed when the last use of them ends: a read still in flight keeps the input
    // open until it is done (never close the input while a read is still in flight).
    let output = {
        let (path, stat) = (dst.to_owned(), stat.clone());
        blocking(move || open_for_writing(&path, &stat)).await.map_err(|err| NodeError::from_io(&err, "open", dst))?
    };
    let output = Arc::new(output);

    let read_chunk = |mut buffer: Vec<u8>, position: u64| {
        let (input, read) = (input.clone(), read.clone());
        blocking(move || {
            let result = read(&input, &mut buffer, position);
            (result, buffer)
        })
    };

    let mut done: u64 = 0;
    let mut unsynced: u64 = 0;
    report(on_progress, 0, total)?;
    // The next chunk is read while the current one is written.
    let mut spare = Some(vec![0u8; chunk_size]);
    let mut pending = read_chunk(vec![0u8; chunk_size], 0).await;
    loop {
        let (result, buffer) = pending;
        let bytes_read = result.map_err(|err| NodeError::from_io_call(&err, "read"))?;
        if bytes_read == 0 {
            break;
        }
        let next = read_chunk(spare.take().expect("two buffers"), done + bytes_read as u64);
        let sync_now = sync_every > 0 && (unsynced + bytes_read as u64 >= sync_every || done + bytes_read as u64 >= total);
        let write = {
            let output = output.clone();
            let position = done;
            blocking(move || {
                let mut written = 0;
                while written < bytes_read {
                    match write_at(&output, &buffer[written..bytes_read], position + written as u64) {
                        Ok(n) => written += n,
                        Err(err) => return (Err(NodeError::from_io_call(&err, "write")), buffer),
                    }
                }
                if sync_now {
                    // Before reporting, so 100 % means the copy is on disk.
                    if let Err(err) = output.sync_data() {
                        return (Err(NodeError::from_io_call(&err, "fdatasync")), buffer);
                    }
                }
                (Ok(()), buffer)
            })
        };
        let (next, (written, buffer)) = tokio::join!(next, write);
        pending = next;
        spare = Some(buffer);
        written?;
        done += bytes_read as u64;
        unsynced += bytes_read as u64;
        if sync_now {
            unsynced = 0;
        }
        // A file that grew while it was copied: the total grows with it, so progress stays <= 100 %.
        report(on_progress, done, total.max(done))?;
    }
    if sync_every > 0 && unsynced > 0 {
        let output = output.clone();
        blocking(move || output.sync_data()).await.map_err(|err| NodeError::from_io_call(&err, "fdatasync"))?;
    }
    if done < total {
        // The reads ended early. If the file shrank, what was copied is all there is; if it is still
        // longer, the copy is short and missing the end (bug report #230: a P+ card whose last 60 MB,
        // where Fox's and Falco's folders are, did not read played Brawl's own Fox and Falco).
        let now = tokio::fs::metadata(src).await.map_err(|err| NodeError::from_io(&err, "stat", src))?.len();
        if now > done {
            return Err(NodeError::plain(format!(
                "Copying {} stopped after {done} of its {now} bytes",
                src.to_string_lossy()
            ))
            .into());
        }
        report(on_progress, done, done)?;
    }
    Ok(())
}

enum Hasher {
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
}

impl Hasher {
    fn update(&mut self, data: &[u8]) {
        use sha2::Digest;
        match self {
            Hasher::Md5(h) => h.update(data),
            Hasher::Sha1(h) => h.update(data),
            Hasher::Sha256(h) => h.update(data),
        }
    }

    fn hex(self) -> String {
        use sha2::Digest;
        let bytes: Vec<u8> = match self {
            Hasher::Md5(h) => h.finalize().to_vec(),
            Hasher::Sha1(h) => h.finalize().to_vec(),
            Hasher::Sha256(h) => h.finalize().to_vec(),
        };
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Hashes a file (`md5`, `sha256`, …) and reports the bytes read.
///
/// `algorithm` is one of the three the launcher asks for: "md5", "sha1", "sha256". `chunk_size`
/// is [`HASH_CHUNK_SIZE`] in the TypeScript's default.
pub async fn hash_file_with_progress<E: From<NodeError>>(
    file: impl AsRef<Path>,
    algorithm: &str,
    mut on_progress: Option<Box<ByteProgress<'_, E>>>,
    chunk_size: usize,
) -> Result<String, E> {
    use sha2::Digest;
    let file = file.as_ref();
    let mut hash = match algorithm {
        "md5" => Hasher::Md5(md5::Md5::new()),
        "sha1" => Hasher::Sha1(sha1::Sha1::new()),
        "sha256" => Hasher::Sha256(sha2::Sha256::new()),
        _ => return Err(NodeError::plain("Digest method not supported").into()),
    };
    let size = tokio::fs::metadata(file).await.map_err(|err| NodeError::from_io(&err, "stat", file))?.len();
    let mut done: u64 = 0;
    report(&mut on_progress, 0, size)?;
    let input = {
        let path = file.to_owned();
        blocking(move || std::fs::File::open(&path)).await.map_err(|err| NodeError::from_io(&err, "open", file))?
    };
    let input = Arc::new(input);
    let mut buffer = vec![0u8; chunk_size];
    loop {
        let input = input.clone();
        let position = done;
        let (result, returned_hash, returned_buffer) = blocking(move || {
            let result = read_at(&input, &mut buffer, position);
            if let Ok(n) = result {
                hash.update(&buffer[..n]);
            }
            (result, hash, buffer)
        })
        .await;
        hash = returned_hash;
        buffer = returned_buffer;
        let n = result.map_err(|err| NodeError::from_io_call(&err, "read"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        report(&mut on_progress, done, size.max(done))?;
    }
    if done < size {
        report(&mut on_progress, done, done)?;
    }
    Ok(hash.hex())
}

/// Wraps a progress callback so it fires at most every `intervalMs`, plus always at 0 and at the
/// end (`done === total`), so a fast step does not flood the IPC channel and a UI never misses
/// the last value.
///
/// The TypeScript's defaults: `interval_ms` 100 and `now` [`js::date_now`]
/// ([`throttle_progress_default`]).
pub fn throttle_progress<'a, E>(
    mut on_progress: impl FnMut(u64, u64) -> Result<(), E> + Send + 'a,
    interval_ms: f64,
    mut now: impl FnMut() -> f64 + Send + 'a,
) -> impl FnMut(u64, u64) -> Result<(), E> + Send + 'a {
    let mut last = f64::NEG_INFINITY;
    move |done, total| {
        let t = now();
        if done == 0 || done >= total || t - last >= interval_ms {
            last = t;
            return on_progress(done, total);
        }
        Ok(())
    }
}

/// `throttleProgress(onProgress)`: at most every 100 ms by the system's clock.
pub fn throttle_progress_default<'a, E>(
    on_progress: impl FnMut(u64, u64) -> Result<(), E> + Send + 'a,
) -> impl FnMut(u64, u64) -> Result<(), E> + Send + 'a {
    throttle_progress(on_progress, 100.0, js::date_now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    struct Scratch {
        root: PathBuf,
        n: AtomicU32,
    }

    impl Scratch {
        fn new() -> Self {
            Self { root: crate::test_support::temp_dir("copy-file"), n: AtomicU32::new(0) }
        }

        fn source(&self, size: usize, seed: u32) -> (PathBuf, Vec<u8>) {
            let file = self.root.join(format!("src-{}.bin", self.n.fetch_add(1, Ordering::Relaxed)));
            let content = data(size, seed);
            std::fs::write(&file, &content).unwrap();
            (file, content)
        }

        fn dest(&self) -> PathBuf {
            self.root.join(format!("dst-{}.bin", self.n.fetch_add(1, Ordering::Relaxed)))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = crate::node_fs::rm_recursive_force_sync(&self.root);
        }
    }

    fn data(size: usize, seed: u32) -> Vec<u8> {
        let mut b = vec![0u8; size];
        let mut x = seed;
        for byte in b.iter_mut() {
            // `(x * 1103515245 + 12345) >>> 0` on JavaScript's doubles: the product is rounded to
            // 53 bits before its low 32 are taken, so this is not a 32-bit wrapping multiply.
            x = ((f64::from(x) * 1103515245.0 + 12345.0) % 4294967296.0) as u32;
            *byte = (x >> 24) as u8;
        }
        b
    }

    type Calls = Arc<Mutex<Vec<(u64, u64)>>>;

    fn recording(calls: &Calls) -> Option<Box<ByteProgress<'static, NodeError>>> {
        let calls = calls.clone();
        Some(Box::new(move |d, t| {
            calls.lock().unwrap().push((d, t));
            Ok(())
        }))
    }

    type Clone = Box<dyn FnOnce(&Path, &Path) -> BoxFuture<'static, Result<(), NodeError>> + Send>;

    fn no_clone() -> Option<Clone> {
        Some(Box::new(|_, _| Box::pin(async { Err(NodeError::with_code("ENOTSUP", "cannot clone")) })))
    }

    /// Every value is >= the one before, never past the total, and the last one is the total.
    fn expect_monotonic_to_total(calls: &[(u64, u64)], total: u64) {
        assert!(!calls.is_empty());
        for (i, (done, t)) in calls.iter().enumerate() {
            assert_eq!(*t, total);
            assert!(done <= t);
            if i > 0 {
                assert!(*done >= calls[i - 1].0);
            }
        }
        assert_eq!(calls[calls.len() - 1], (total, total));
    }

    #[tokio::test]
    async fn copies_in_chunks_with_monotonic_progress_that_reaches_the_total() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(10 * 1000 + 7, 1);
        let out = scratch.dest();
        let calls = Calls::default();
        let how = copy_file_with_progress(
            &file,
            &out,
            CopyOptions { chunk_size: 1000, clone: no_clone(), on_progress: recording(&calls), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(how, CopyResult::Copied);
        assert_eq!(std::fs::read(&out).unwrap(), content);
        let calls = calls.lock().unwrap();
        assert_eq!(calls[0], (0, content.len() as u64));
        // 0, then one report per chunk: 10 full chunks and the 7-byte tail.
        assert_eq!(calls.len(), 12);
        expect_monotonic_to_total(&calls, content.len() as u64);
    }

    #[tokio::test]
    async fn uses_the_copy_on_write_clone_when_the_file_system_has_one_reporting_it_as_done_at_once() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(5000, 1);
        let out = scratch.dest();
        let cloned: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let calls = Calls::default();
        let seen = cloned.clone();
        let how = copy_file_with_progress(
            &file,
            &out,
            CopyOptions {
                chunk_size: 1000,
                clone: Some(Box::new(move |s, d| {
                    seen.lock().unwrap().push(s.to_owned());
                    let (s, d) = (s.to_owned(), d.to_owned());
                    Box::pin(async move {
                        std::fs::copy(s, d).unwrap();
                        Ok(())
                    })
                })),
                on_progress: recording(&calls),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(how, CopyResult::Cloned);
        assert_eq!(*cloned.lock().unwrap(), vec![file.clone()]);
        assert_eq!(*calls.lock().unwrap(), vec![(5000, 5000)]);
        assert_eq!(std::fs::read(&out).unwrap(), content);
    }

    #[tokio::test]
    async fn falls_back_to_the_chunked_copy_when_the_clone_fails_also_after_it_left_a_file_behind() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(3000, 1);
        let out = scratch.dest();
        let calls = Calls::default();
        let how = copy_file_with_progress(
            &file,
            &out,
            CopyOptions {
                chunk_size: 1024,
                clone: Some(Box::new(|_s, d| {
                    let d = d.to_owned();
                    Box::pin(async move {
                        std::fs::write(d, "half a clone, longer than nothing at all").unwrap();
                        Err(NodeError::with_code("EXDEV", "EXDEV"))
                    })
                })),
                on_progress: recording(&calls),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(how, CopyResult::Copied);
        assert_eq!(std::fs::read(&out).unwrap(), content);
        expect_monotonic_to_total(&calls.lock().unwrap(), 3000);
    }

    #[tokio::test]
    async fn works_with_the_platforms_own_clone_on_windows_no_clone_so_a_chunked_copy() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(200_000, 1);
        let out = scratch.dest();
        let calls = Calls::default();
        let how = copy_file_with_progress(
            &file,
            &out,
            CopyOptions { chunk_size: 64 * 1024, on_progress: recording(&calls), ..Default::default() },
        )
        .await
        .unwrap();
        if cfg!(windows) {
            assert_eq!(how, CopyResult::Copied);
        }
        assert_eq!(std::fs::read(&out).unwrap(), content);
        expect_monotonic_to_total(&calls.lock().unwrap(), content.len() as u64);
    }

    #[tokio::test]
    async fn flushes_to_disk_along_the_way_when_asked_with_the_same_result() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(10_000, 3);
        let out = scratch.dest();
        let calls = Calls::default();
        let how = copy_file_with_progress(
            &file,
            &out,
            CopyOptions {
                chunk_size: 1000,
                clone: no_clone(),
                sync_every: 3000,
                on_progress: recording(&calls),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(how, CopyResult::Copied);
        assert_eq!(std::fs::read(&out).unwrap(), content);
        expect_monotonic_to_total(&calls.lock().unwrap(), content.len() as u64);
    }

    #[tokio::test]
    async fn replaces_an_existing_destination_completely() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(1500, 1);
        let out = scratch.dest();
        std::fs::write(&out, data(9000, 7)).unwrap();
        copy_file_with_progress::<NodeError>(
            &file,
            &out,
            CopyOptions { chunk_size: 512, clone: no_clone(), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), content);
    }

    #[tokio::test]
    async fn copies_an_empty_file() {
        let scratch = Scratch::new();
        let (file, _) = scratch.source(0, 1);
        let out = scratch.dest();
        let calls = Calls::default();
        copy_file_with_progress(&file, &out, CopyOptions { clone: no_clone(), on_progress: recording(&calls), ..Default::default() })
            .await
            .unwrap();
        assert_eq!(std::fs::metadata(&out).unwrap().len(), 0);
        assert_eq!(*calls.lock().unwrap(), vec![(0, 0)]);
    }

    #[tokio::test]
    async fn stops_when_progress_throws_leaving_a_partial_file_that_is_not_held_open_and_an_untouched_source() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(10_000, 1);
        let out = scratch.dest();
        let mut calls = 0;
        let err = copy_file_with_progress(
            &file,
            &out,
            CopyOptions {
                chunk_size: 1000,
                clone: no_clone(),
                on_progress: Some(Box::new(move |_, _| {
                    calls += 1;
                    if calls == 4 {
                        return Err(NodeError::plain("cancelled"));
                    }
                    Ok(())
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err.message, "cancelled");
        let partial = std::fs::metadata(&out).unwrap().len();
        assert!(partial > 0);
        assert!(partial < content.len() as u64);
        assert_eq!(std::fs::read(&file).unwrap(), content);
        // Both handles were closed (Windows refuses to delete a file that is still open).
        std::fs::remove_file(&out).unwrap();
        std::fs::remove_file(&file).unwrap();
    }

    #[tokio::test]
    async fn keeps_what_was_there_of_a_file_that_shrank_while_it_was_copied() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(10_000, 1);
        let out = scratch.dest();
        let calls = Calls::default();
        let (seen, source) = (calls.clone(), file.clone());
        copy_file_with_progress::<NodeError>(
            &file,
            &out,
            CopyOptions {
                chunk_size: 1000,
                clone: no_clone(),
                on_progress: Some(Box::new(move |d, t| {
                    let mut seen = seen.lock().unwrap();
                    seen.push((d, t));
                    if seen.len() == 3 {
                        std::fs::OpenOptions::new().write(true).open(&source).unwrap().set_len(3500).unwrap();
                    }
                    Ok(())
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let size = std::fs::metadata(&out).unwrap().len();
        assert!(size < content.len() as u64);
        let calls = calls.lock().unwrap();
        assert_eq!(calls[calls.len() - 1], (size, size));
    }

    #[tokio::test]
    async fn fails_when_the_reads_end_before_the_end_of_a_file_that_is_still_whole_bug_report_230() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(10_000, 1);
        let out = scratch.dest();
        // Reads past 6000 bytes come back empty, as at the end of the file.
        let read: ReadAt = Arc::new(|f, b, pos| if pos >= 6000 { Ok(0) } else { read_at(f, b, pos) });
        let err = copy_file_reading::<NodeError>(
            &file,
            &out,
            CopyOptions { chunk_size: 1000, clone: no_clone(), ..Default::default() },
            read,
        )
        .await
        .unwrap_err();
        assert!(err.message.contains("stopped after 6000 of its 10000 bytes"), "{}", err.message);
        assert_eq!(err.message, format!("Copying {} stopped after 6000 of its 10000 bytes", file.display()));
        assert_eq!(std::fs::read(&file).unwrap(), content);
    }

    #[tokio::test]
    async fn fails_without_a_destination_when_the_source_is_missing() {
        let scratch = Scratch::new();
        let out = scratch.dest();
        let missing = scratch.root.join("nope.bin");
        let err = copy_file_with_progress::<NodeError>(&missing, &out, CopyOptions { clone: no_clone(), ..Default::default() })
            .await
            .unwrap_err();
        assert!(err.message.contains("ENOENT"));
        assert_eq!(err.message, format!("ENOENT: no such file or directory, stat '{}'", missing.display()));
        assert!(!out.exists());
    }

    /// Not in the TypeScript's tests: `beforeCopy` runs only when the bytes are copied, with the
    /// size, and its error stops the copy before the destination is made.
    #[tokio::test]
    async fn before_copy_runs_without_a_clone_and_can_stop_the_copy() {
        let scratch = Scratch::new();
        let (file, _) = scratch.source(4000, 1);
        let out = scratch.dest();
        let asked: Arc<Mutex<Vec<u64>>> = Arc::default();
        let seen = asked.clone();
        let err = copy_file_with_progress::<NodeError>(
            &file,
            &out,
            CopyOptions {
                clone: no_clone(),
                before_copy: Some(Box::new(move |bytes| {
                    seen.lock().unwrap().push(bytes);
                    Box::pin(async { Err(NodeError::plain("Not enough free space")) })
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err.message, "Not enough free space");
        assert_eq!(*asked.lock().unwrap(), vec![4000]);
        assert!(!out.exists());
    }

    #[tokio::test]
    async fn hashes_like_crypto_and_reports_the_bytes_read_up_to_the_size() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(100_003, 1);
        // The digests Node's crypto gives for these bytes (tests/golden/copy_file.json).
        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/copy_file.json")).unwrap();
        for algorithm in ["md5", "sha256", "sha1"] {
            let calls = Calls::default();
            let digest = hash_file_with_progress(&file, algorithm, recording(&calls), 10_000).await.unwrap();
            let expected = golden["hash"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["algorithm"] == algorithm && c["size"] == 100_003 && c["seed"] == 1)
                .unwrap();
            assert_eq!(digest, expected["digest"].as_str().unwrap());
            let calls = calls.lock().unwrap();
            assert_eq!(calls[0], (0, content.len() as u64));
            assert_eq!(calls.len(), 12);
            expect_monotonic_to_total(&calls, content.len() as u64);
        }
        let err = hash_file_with_progress::<NodeError>(&file, "crc32", None, HASH_CHUNK_SIZE).await.unwrap_err();
        assert_eq!(err.message, "Digest method not supported");
    }

    /// tests/golden/copy_file.json: Node's digests of the tests' pseudo-random bytes, at several sizes.
    #[tokio::test]
    async fn golden_copy_file() {
        let scratch = Scratch::new();
        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/copy_file.json")).unwrap();
        let cases = golden["hash"].as_array().unwrap();
        for case in cases {
            let size = case["size"].as_u64().unwrap() as usize;
            let (file, _) = scratch.source(size, case["seed"].as_u64().unwrap() as u32);
            let calls = Calls::default();
            let chunk = case["chunkSize"].as_u64().unwrap() as usize;
            let digest =
                hash_file_with_progress(&file, case["algorithm"].as_str().unwrap(), recording(&calls), chunk).await.unwrap();
            assert_eq!(digest, case["digest"].as_str().unwrap(), "{case}");
            let reported: Vec<serde_json::Value> =
                calls.lock().unwrap().iter().map(|(d, t)| serde_json::json!([d, t])).collect();
            crate::assert_json_eq!(serde_json::Value::Array(reported), case["progress"], "{case}");
        }
        assert!(cases.len() >= 30, "{} cases", cases.len());
        let throttled = golden["throttle"].as_array().unwrap();
        for case in throttled {
            let seen: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
            let (sink, times) = (seen.clone(), case["times"].as_array().unwrap().clone());
            let mut at = 0;
            let mut p = throttle_progress(
                move |d, t| {
                    sink.lock().unwrap().push((d, t));
                    Ok::<(), NodeError>(())
                },
                case["intervalMs"].as_f64().unwrap(),
                move || {
                    at += 1;
                    times[at - 1].as_f64().unwrap()
                },
            );
            for call in case["calls"].as_array().unwrap() {
                p(call[0].as_u64().unwrap(), call[1].as_u64().unwrap()).unwrap();
            }
            let passed: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|(d, t)| serde_json::json!([d, t])).collect();
            crate::assert_json_eq!(serde_json::Value::Array(passed), case["passed"], "{case}");
        }
        assert!(throttled.len() >= 20, "{} cases", throttled.len());
    }

    #[test]
    fn passes_the_first_and_last_values_and_at_most_one_per_interval_in_between() {
        let now = Arc::new(Mutex::new(0.0));
        let seen: Arc<Mutex<Vec<u64>>> = Arc::default();
        let (clock, sink) = (now.clone(), seen.clone());
        let mut p = throttle_progress(
            move |d, _| {
                sink.lock().unwrap().push(d);
                Ok::<(), NodeError>(())
            },
            100.0,
            move || *clock.lock().unwrap(),
        );
        p(0, 10).unwrap();
        for i in 1..10 {
            *now.lock().unwrap() += 30.0;
            p(i, 10).unwrap();
        }
        p(10, 10).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0], 0);
        assert_eq!(seen[seen.len() - 1], 10);
        assert_eq!(*seen, vec![0, 4, 8, 10]);
    }

    /// A read-only source gives a read-only copy (the mode goes with the file), as Node's does.
    #[tokio::test]
    async fn a_read_only_file_is_copied_read_only() {
        let scratch = Scratch::new();
        let (file, content) = scratch.source(2000, 5);
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).unwrap();
        let out = scratch.dest();
        copy_file_with_progress::<NodeError>(&file, &out, CopyOptions { chunk_size: 512, clone: no_clone(), ..Default::default() })
            .await
            .unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), content);
        assert!(std::fs::metadata(&out).unwrap().permissions().readonly());
    }
}
