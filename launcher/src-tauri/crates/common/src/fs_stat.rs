//! A path's metadata, and the questions answered from it (is there something, a folder, a file), that
//! also work on the drives where std's answer is "invalid argument".
//!
//! On Windows std's `fs::metadata` and `fs::symlink_metadata` open the path with no access and ask
//! the handle with `GetFileInformationByHandle`. Some drives' file systems refuse that with
//! ERROR_INVALID_PARAMETER (87), which reads as Node's `EINVAL: invalid argument, lstat '...'`
//! (bug report #790 and a player on Discord, 2026-12-17, both with the launcher's data on an
//! external drive; the Electron launcher, which asked with libuv's own calls, worked there). The
//! files themselves open and read; only the question fails, and with it everything std builds on it:
//! `Path::exists`, `is_dir` and `is_file` answer false, and `fs::create_dir_all` fails on a folder
//! that is already there.
//!
//! Here, when std's answer is one of those refusals (87, ERROR_INVALID_FUNCTION or
//! ERROR_NOT_SUPPORTED, the ones CPython's `os.stat` also steps around), the answer is read from the
//! parent folder's listing instead (`FindFirstFileW`'s data, the same std gives a `DirEntry`'s
//! `metadata()`), so it is still a `fs::Metadata`. The first time a run does that, it says so in the
//! log. Elsewhere, and on every other error, this is std's answer unchanged.
//!
//! The workspace's clippy.toml refuses std's and tokio's versions of these calls outside this file.
#![allow(clippy::disallowed_methods)]

use std::fs;
use std::io;
use std::path::Path;

/// `fs::metadata`: links followed.
pub fn metadata(path: impl AsRef<Path>) -> io::Result<fs::Metadata> {
    let path = path.as_ref();
    match fs::metadata(path) {
        Err(err) if refused(&err) => from_listing(path, true, err),
        result => result,
    }
}

/// `fs::symlink_metadata`: a link's own.
pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<fs::Metadata> {
    let path = path.as_ref();
    match fs::symlink_metadata(path) {
        Err(err) if refused(&err) => from_listing(path, false, err),
        result => result,
    }
}

/// `tokio::fs::metadata`.
pub async fn metadata_async(path: impl AsRef<Path>) -> io::Result<fs::Metadata> {
    let path = path.as_ref().to_owned();
    blocking(move || metadata(&path)).await
}

/// `tokio::fs::symlink_metadata`.
pub async fn symlink_metadata_async(path: impl AsRef<Path>) -> io::Result<fs::Metadata> {
    let path = path.as_ref().to_owned();
    blocking(move || symlink_metadata(&path)).await
}

/// `Path::exists`: something is there (links followed).
pub fn exists(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match metadata(path) {
        Ok(_) => true,
        Err(err) if refused(&err) => attributes(path).is_some(),
        Err(_) => false,
    }
}

/// `Path::is_dir`.
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match metadata(path) {
        Ok(meta) => meta.is_dir(),
        Err(err) if refused(&err) => attributes(path).is_some_and(|attrs| attrs.is_dir),
        Err(_) => false,
    }
}

/// `Path::is_file`.
pub fn is_file(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match metadata(path) {
        Ok(meta) => meta.is_file(),
        Err(err) if refused(&err) => attributes(path).is_some_and(|attrs| !attrs.is_dir),
        Err(_) => false,
    }
}

/// `tokio::fs::try_exists` without the error: something is there (links followed).
pub async fn exists_async(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref().to_owned();
    blocking(move || Ok(exists(&path))).await.unwrap_or(false)
}

/// [`exists`], [`is_dir`] and [`is_file`] as a path's own methods, for `Path::exists` and the rest.
pub trait PathStat {
    fn fs_exists(&self) -> bool;
    fn fs_is_dir(&self) -> bool;
    fn fs_is_file(&self) -> bool;
}

impl PathStat for Path {
    fn fs_exists(&self) -> bool {
        exists(self)
    }
    fn fs_is_dir(&self) -> bool {
        is_dir(self)
    }
    fn fs_is_file(&self) -> bool {
        is_file(self)
    }
}

/// `fs::create_dir_all`, by std's steps, with a folder already there asked about through [`is_dir`].
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    match fs::create_dir(path) {
        Ok(()) => return Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(_) if is_dir(path) => return Ok(()),
        Err(err) => return Err(err),
    }
    match path.parent() {
        Some(parent) => create_dir_all(parent)?,
        None => return Err(io::Error::other("failed to create whole tree")),
    }
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(_) if is_dir(path) => Ok(()),
        Err(err) => Err(err),
    }
}

/// `tokio::fs::create_dir_all`.
pub async fn create_dir_all_async(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref().to_owned();
    blocking(move || create_dir_all(&path)).await
}

/// An open file's length (`File::metadata()?.len()`). When the handle's answer is refused, the
/// length is where a seek to the end lands (the file's position is put back).
pub fn file_len(file: &fs::File) -> io::Result<u64> {
    match file.metadata() {
        Ok(meta) => Ok(meta.len()),
        Err(err) if refused(&err) => len_by_seeking(file),
        Err(err) => Err(err),
    }
}

fn len_by_seeking(mut file: &fs::File) -> io::Result<u64> {
    use std::io::{Seek, SeekFrom};
    let at = file.stream_position()?;
    let end = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(at))?;
    Ok(end)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(f).await.unwrap_or_else(|err| Err(io::Error::other(err)))
}

/// Whether std's error is a file system refusing the question rather than an answer about the path.
pub(crate) fn refused(err: &io::Error) -> bool {
    cfg!(windows)
        && matches!(
            err.raw_os_error(),
            // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_INVALID_PARAMETER
            Some(1 | 50 | 87)
        )
}

/// The path's entry in its parent folder's listing, as `fs::Metadata`. `follow`: a link's entry is
/// not what it points to, so then `err` stands. Not listed: the path is not there (NotFound). No
/// parent to list (a drive's root), or a listing that fails: `err`.
pub(crate) fn from_listing(path: &Path, follow: bool, err: io::Error) -> io::Result<fs::Metadata> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(err);
    };
    let parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
    let Ok(entries) = fs::read_dir(parent) else {
        return Err(err);
    };
    log_first_use(path, &err);
    let folded_name = name.to_string_lossy().to_lowercase();
    let mut folded = None;
    for entry in entries.flatten() {
        let entry_name = entry.file_name();
        if entry_name == name {
            folded = Some(entry);
            break;
        }
        if folded.is_none() && entry_name.to_string_lossy().to_lowercase() == folded_name {
            folded = Some(entry);
        }
    }
    let Some(entry) = folded else {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    };
    let meta = entry.metadata()?;
    if follow && meta.file_type().is_symlink() {
        return Err(err);
    }
    Ok(meta)
}

pub(crate) fn log_first_use(path: &Path, err: &io::Error) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Ordering::Relaxed) {
        ppo_core::log::Scope::new("fs").warn(format!(
            "The file system refused to describe {} ({err}): reading it from its folder's listing instead (said once a run)",
            path.display()
        ));
    }
}

struct Attributes {
    is_dir: bool,
}

/// `GetFileAttributesW`: asked by name, for a path [`from_listing`] cannot list (a drive's root).
#[cfg(windows)]
fn attributes(path: &Path) -> Option<Attributes> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, INVALID_FILE_ATTRIBUTES};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated UTF-16 path that lives across the call.
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    (attrs != INVALID_FILE_ATTRIBUTES).then_some(Attributes { is_dir: attrs & FILE_ATTRIBUTE_DIRECTORY != 0 })
}

#[cfg(not(windows))]
fn attributes(_path: &Path) -> Option<Attributes> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal() -> io::Error {
        io::Error::from_raw_os_error(if cfg!(windows) { 87 } else { 22 })
    }

    #[test]
    fn the_listing_describes_a_file_and_a_folder_as_std_does() {
        let root = crate::test_support::temp_dir("fs-stat-listing");
        let file = root.join("dolphin.json");
        fs::write(&file, b"{\"version\":\"0.2.49\"}").unwrap();
        let folder = root.join("User");
        fs::create_dir(&folder).unwrap();

        let listed = from_listing(&file, true, refusal()).unwrap();
        let std_meta = fs::metadata(&file).unwrap();
        assert!(listed.is_file());
        assert_eq!(listed.len(), std_meta.len());
        assert_eq!(listed.modified().unwrap(), std_meta.modified().unwrap());
        assert!(from_listing(&folder, false, refusal()).unwrap().is_dir());
        // Trailing separators and `.` are the same path.
        assert!(from_listing(&root.join("User").join("."), true, refusal()).unwrap().is_dir());

        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_listing_matches_a_name_in_any_case_on_windows() {
        let root = crate::test_support::temp_dir("fs-stat-case");
        fs::write(root.join("Dolphin.exe"), b"x").unwrap();
        assert!(from_listing(&root.join("dolphin.EXE"), true, refusal()).unwrap().is_file());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_path_the_listing_lacks_is_not_found_and_one_it_cannot_list_keeps_the_error() {
        let root = crate::test_support::temp_dir("fs-stat-missing");
        let missing = from_listing(&root.join("gone.json"), true, refusal()).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        let unlisted = from_listing(&root.join("no-folder").join("gone.json"), true, refusal()).unwrap_err();
        assert_eq!(unlisted.raw_os_error(), refusal().raw_os_error());
        let drive_root = if cfg!(windows) { Path::new("C:\\") } else { Path::new("/") };
        assert_eq!(from_listing(drive_root, true, refusal()).unwrap_err().raw_os_error(), refusal().raw_os_error());
        assert_eq!(from_listing(&root.join(".."), true, refusal()).unwrap_err().raw_os_error(), refusal().raw_os_error());
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn the_calls_answer_as_std_where_std_answers() {
        let root = crate::test_support::temp_dir("fs-stat-std");
        let deep = root.join("a").join("b");
        create_dir_all(&deep).unwrap();
        create_dir_all(&deep).unwrap();
        create_dir_all_async(root.join("c")).await.unwrap();
        fs::write(root.join("f"), b"xy").unwrap();
        assert!(is_dir(&deep) && !is_file(&deep) && exists(&deep));
        assert!(is_file(root.join("f")) && !is_dir(root.join("f")));
        assert!(!exists(root.join("nope")) && !exists_async(root.join("nope")).await);
        assert!(exists_async(root.join("c")).await);
        assert_eq!(metadata_async(root.join("f")).await.unwrap().len(), 2);
        assert_eq!(symlink_metadata(root.join("f")).unwrap().len(), 2);
        assert_eq!(symlink_metadata_async(root.join("nope")).await.unwrap_err().kind(), io::ErrorKind::NotFound);
        let mut file = fs::File::open(root.join("f")).unwrap();
        assert_eq!(file_len(&file).unwrap(), 2);
        // The refused handle's way: the length, and the position kept.
        use std::io::Read;
        let mut first = [0u8; 1];
        file.read_exact(&mut first).unwrap();
        assert_eq!(len_by_seeking(&file).unwrap(), 2);
        file.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"y");
        drop(file);
        // A file where a folder is asked for.
        assert!(create_dir_all(root.join("f").join("x")).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
