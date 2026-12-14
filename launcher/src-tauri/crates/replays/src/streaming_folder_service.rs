//! (launcher/src/replays/streaming_folder_service.ts)
//!
//! A folder's subfolders and replay files, read entry by entry. The original's generators are
//! iterators here (each `next` is a `yield`), and what it awaited is read on the caller's thread:
//! a caller on the async runtime runs these on a blocking thread.

use std::cmp::Ordering;

use icu_collator::{Collator, CollatorOptions, Numeric, Strength};
use serde::Serialize;

use ppo_common::node_error::NodeError as NodeFsError;
use ppo_common::node_path;
use crate::own_replay_folder::{kind_of, Kind};
use crate::replay_format::is_replay_file_name;
use crate::types::FolderResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderScanProgress {
    pub scanned: usize,
    pub found_folders: usize,
    pub folders: Vec<FolderResult>,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileScanProgress {
    pub scanned: usize,
    pub slp_files: Vec<String>,
    pub complete: bool,
}

/// `fs.promises.opendir(folder)` and its entries, each with what `dirent.isDirectory()` and
/// `isFile()` say of it (a link is neither).
pub(crate) struct Dir {
    folder: String,
    entries: std::fs::ReadDir,
}

impl Dir {
    pub(crate) fn open(folder: &str) -> Result<Dir, NodeFsError> {
        match std::fs::read_dir(folder) {
            Ok(entries) => Ok(Dir { folder: folder.to_string(), entries }),
            Err(err) => Err(NodeFsError::from_io(&err, "opendir", folder)),
        }
    }
}

impl Iterator for Dir {
    type Item = Result<(String, Kind), NodeFsError>;

    fn next(&mut self) -> Option<Self::Item> {
        Some(match self.entries.next()? {
            Ok(entry) => Ok((entry.file_name().to_string_lossy().into_owned(), kind_of(&entry))),
            Err(err) => Err(NodeFsError::from_io(&err, "scandir", &self.folder)),
        })
    }
}

/// `fs.readdir(folder, { withFileTypes: true })`.
pub(crate) fn read_dir(folder: &str) -> Result<Vec<(String, Kind)>, NodeFsError> {
    let entries = std::fs::read_dir(folder).map_err(|err| NodeFsError::from_io(&err, "scandir", folder))?;
    let mut list = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| NodeFsError::from_io(&err, "scandir", folder))?;
        list.push((entry.file_name().to_string_lossy().into_owned(), kind_of(&entry)));
    }
    ppo_common::node_fs::sort_as_readdir(&mut list, |e| &e.0);
    Ok(list)
}

/// The console of the main process (stdout and stderr), not the log. A write that fails (the
/// stream is closed) is dropped, as main.ts's stream error listener has it.
static CONSOLE_KEPT: std::sync::Mutex<Option<Vec<(&'static str, String)>>> = std::sync::Mutex::new(None);

/// `console.log(text)` (`stdout`) or `console.warn(text)` (`stderr`): the text and a line end.
pub(crate) fn console_write(stream: &'static str, text: String) {
    use std::io::Write;
    if let Some(kept) = CONSOLE_KEPT.lock().unwrap().as_mut() {
        kept.push((stream, text));
        return;
    }
    let _ = match stream {
        "stdout" => std::io::stdout().write_all(text.as_bytes()),
        _ => std::io::stderr().write_all(text.as_bytes()),
    };
}

/// For the tests: from now on what goes to the console is kept (`true`) or written (`false`); the
/// answer is what was kept until now.
#[doc(hidden)]
pub fn keep_console(keep: bool) -> Vec<(&'static str, String)> {
    let mut kept = CONSOLE_KEPT.lock().unwrap();
    let before = kept.take().unwrap_or_default();
    *kept = keep.then(Vec::new);
    before
}

/// util.inspect of a text: in single quotes, else double quotes when it has a single one, else
/// backquotes when it has both (and no `${`); a backslash, the quote and control characters
/// escaped.
fn inspect_string(text: &str) -> String {
    let quote = if !text.contains('\'') {
        '\''
    } else if !text.contains('"') {
        '"'
    } else if !text.contains('`') && !text.contains("${") {
        '`'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (0x7f..=0x9f).contains(&(c as u32)) => out.push_str(&format!("\\x{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// A Node error's `errno`: libuv's number for its code (Windows: uv/errno.h's own numbers; elsewhere
/// the system's errno, negative).
fn errno_of(code: &str) -> i32 {
    #[cfg(windows)]
    const TABLE: &[(&str, i32)] = &[
        ("E2BIG", -4093), ("EACCES", -4092), ("EAGAIN", -4088), ("EBADF", -4083), ("EBUSY", -4082),
        ("EEXIST", -4075), ("EFAULT", -4074), ("EINTR", -4072), ("EINVAL", -4071), ("EIO", -4070),
        ("EISDIR", -4068), ("ELOOP", -4067), ("EMFILE", -4066), ("ENAMETOOLONG", -4064), ("ENFILE", -4061),
        ("ENODEV", -4059), ("ENOENT", -4058), ("ENOMEM", -4057), ("ENOSPC", -4055), ("ENOSYS", -4054),
        ("ENOTDIR", -4052), ("ENOTEMPTY", -4051), ("ENOTSUP", -4049), ("EPERM", -4048), ("EROFS", -4043),
        ("ETIMEDOUT", -4039), ("EXDEV", -4037), ("ENXIO", -4033), ("UNKNOWN", -4094),
    ];
    #[cfg(target_os = "macos")]
    const TABLE: &[(&str, i32)] = &[
        ("EPERM", -1), ("ENOENT", -2), ("EIO", -5), ("EBADF", -9), ("ENOMEM", -12), ("EACCES", -13),
        ("EBUSY", -16), ("EEXIST", -17), ("ENOTDIR", -20), ("EISDIR", -21), ("EINVAL", -22), ("ENFILE", -23),
        ("EMFILE", -24), ("ENOSPC", -28), ("EROFS", -30), ("ELOOP", -62), ("ENAMETOOLONG", -63), ("ENOTEMPTY", -66),
    ];
    #[cfg(not(any(windows, target_os = "macos")))]
    const TABLE: &[(&str, i32)] = &[
        ("EPERM", -1), ("ENOENT", -2), ("EIO", -5), ("EBADF", -9), ("ENOMEM", -12), ("EACCES", -13),
        ("EBUSY", -16), ("EEXIST", -17), ("ENOTDIR", -20), ("EISDIR", -21), ("EINVAL", -22), ("ENFILE", -23),
        ("EMFILE", -24), ("ENOSPC", -28), ("EROFS", -30), ("ENAMETOOLONG", -36), ("ENOTEMPTY", -39), ("ELOOP", -40),
    ];
    TABLE.iter().find(|(name, _)| *name == code).map_or(-4094, |(_, errno)| *errno)
}

/// `util.format(`Error reading directory ${folder}:`, err)` of a Node fs error (an Error without
/// frames: `[Error: message]` and its own fields).
fn warn_text(folder: &str, err: &NodeFsError) -> String {
    let mut fields = vec![format!("errno: {}", errno_of(&err.code)), format!("code: {}", inspect_string(&err.code))];
    if let Some(syscall) = &err.syscall {
        fields.push(format!("syscall: {}", inspect_string(syscall)));
    }
    if let Some(path) = &err.path {
        fields.push(format!("path: {}", inspect_string(path)));
    }
    if let Some(dest) = &err.dest {
        fields.push(format!("dest: {}", inspect_string(dest)));
    }
    format!("Error reading directory {folder}: [Error: {}] {{\n  {}\n}}\n", err.message, fields.join(",\n  "))
}

/// `console.warn(`Error reading directory ${folder}:`, err)`: to the console, not to the log.
fn warn(folder: &str, err: &NodeFsError) {
    console_write("stderr", warn_text(folder, err));
}

fn folder_result(folder: &str, name: String) -> FolderResult {
    FolderResult { full_path: node_path::join(&[folder, &name]), name, subdirectories: Vec::new(), collapsed: None }
}

/// Streams subdirectories of a folder in chunks to avoid blocking the main thread.
///
/// This yields progress updates that can be sent to the renderer to keep the UI responsive.
///
/// - `folder`: The folder path to scan
/// - `chunk_size`: How many folders to discover before yielding progress (the original's default: 50)
/// - `locale`: the launcher's locale ([`sort_folders`])
///
/// Yields progress updates with discovered folders
pub fn stream_sub_folders_chunked(folder: &str, chunk_size: usize, locale: &str) -> impl Iterator<Item = FolderScanProgress> {
    let mut scanned = 0;
    let mut found_folders = 0;
    let mut folders: Vec<FolderResult> = Vec::new();
    let folder = folder.to_string();
    let locale = locale.to_string();
    let mut dir: Option<Dir> = None;
    let mut state = 0; // 0: not opened, 1: reading, 2: the final yield is next, 3: done
    std::iter::from_fn(move || loop {
        match state {
            0 => match Dir::open(&folder) {
                Ok(opened) => {
                    dir = Some(opened);
                    state = 1;
                }
                Err(err) => {
                    warn(&folder, &err);
                    state = 2;
                }
            },
            1 => match dir.as_mut().and_then(Iterator::next) {
                Some(Ok((name, kind))) => {
                    scanned += 1;

                    if kind == Kind::Directory {
                        found_folders += 1;
                        folders.push(folder_result(&folder, name));

                        // Yield progress every N folders found (not every entry)
                        if chunk_size != 0 && found_folders % chunk_size == 0 {
                            return Some(FolderScanProgress {
                                scanned,
                                found_folders,
                                folders: sort_folders(folders.clone(), &locale),
                                complete: false,
                            });
                        }
                    }
                }
                Some(Err(err)) => {
                    warn(&folder, &err);
                    state = 2;
                }
                None => state = 2,
            },
            2 => {
                // Final yield with complete sorted results
                state = 3;
                return Some(FolderScanProgress {
                    scanned,
                    found_folders,
                    folders: sort_folders(std::mem::take(&mut folders), &locale),
                    complete: true,
                });
            }
            _ => return None,
        }
    })
}

/// Lists all subdirectories in a folder.
///
/// - `folder`: The folder path to scan
/// - `locale`: the launcher's locale ([`sort_folders`])
///
/// Returns the subdirectory results, sorted by name
pub fn list_sub_folders_async(folder: &str, locale: &str) -> Vec<FolderResult> {
    let mut folders: Vec<FolderResult> = Vec::new();

    let listed = Dir::open(folder).and_then(|dir| {
        for entry in dir {
            let (name, kind) = entry?;
            if kind == Kind::Directory {
                folders.push(folder_result(folder, name));
            }
        }
        Ok(())
    });
    if let Err(err) = listed {
        warn(folder, &err);
        return Vec::new();
    }

    sort_folders(folders, locale)
}

/// Streams replay files (see replay_format.rs) from a folder for database sync.
///
/// - `folder`: The folder path to scan for .slp files
/// - `chunk_size`: How many entries to scan before yielding progress (the original's default: 200)
///
/// Yields progress updates with discovered .slp filenames
pub fn stream_slp_files(folder: &str, chunk_size: usize) -> impl Iterator<Item = FileScanProgress> {
    let mut scanned = 0;
    let mut slp_files: Vec<String> = Vec::new();
    let folder = folder.to_string();
    let mut dir: Option<Dir> = None;
    let mut state = 0; // as in stream_sub_folders_chunked
    std::iter::from_fn(move || loop {
        match state {
            0 => match Dir::open(&folder) {
                Ok(opened) => {
                    dir = Some(opened);
                    state = 1;
                }
                Err(err) => {
                    warn(&folder, &err);
                    state = 2;
                }
            },
            1 => match dir.as_mut().and_then(Iterator::next) {
                Some(Ok((name, kind))) => {
                    scanned += 1;

                    if kind == Kind::File && is_replay_file_name(&name) {
                        slp_files.push(name);
                    }

                    // Yield progress every N entries scanned
                    if chunk_size != 0 && scanned % chunk_size == 0 {
                        return Some(FileScanProgress { scanned, slp_files: slp_files.clone(), complete: false });
                    }
                }
                Some(Err(err)) => {
                    warn(&folder, &err);
                    state = 2;
                }
                None => state = 2,
            },
            2 => {
                // Final yield with all discovered files
                state = 3;
                return Some(FileScanProgress { scanned, slp_files: std::mem::take(&mut slp_files), complete: true });
            }
            _ => return None,
        }
    })
}

/// `Intl.Collator(locale, { numeric: true, sensitivity: "base" })`: letters by their base letter
/// (no case, no accents), runs of digits by their number, in the locale's alphabet.
fn collator(locale: &str) -> Option<Collator> {
    let mut locale: icu_locid::Locale = locale.parse().unwrap_or_default();
    // Traditional Chinese (zh-TW, zh-HK, zh-Hant): ICU 74 orders by stroke with Han before the
    // other scripts (CLDR's zh-Hant collation). ICU4X 1.4 gives zh-Hant the stroke order without
    // putting Han first, and its zh-u-co-stroke has both: that is asked for instead.
    if locale.id.language.as_str() == "zh" && locale.extensions.unicode.keywords.is_empty() {
        let mut maximized = locale.clone();
        icu_locid_transform::LocaleExpander::new_extended().maximize(&mut maximized);
        if maximized.id.script.is_some_and(|script| script.as_str() == "Hant") {
            locale = "zh-u-co-stroke".parse().unwrap_or(locale);
        }
    }
    let mut options = CollatorOptions::new();
    options.strength = Some(Strength::Primary);
    options.numeric = Some(Numeric::On);
    Collator::try_new(&(&locale).into(), options).or_else(|_| Collator::try_new(&Default::default(), options)).ok()
}

/// `a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" })`, where `undefined` is
/// the launcher's locale (Electron's main process has the app's locale as V8's default).
pub fn compare_names(a: &str, b: &str, locale: &str) -> Ordering {
    match collator(locale) {
        Some(collator) => collator.compare(a, b),
        None => a.cmp(b),
    }
}

/// Helper to sort folders by name with natural/numeric sorting
pub fn sort_folders(mut folders: Vec<FolderResult>, locale: &str) -> Vec<FolderResult> {
    match collator(locale) {
        Some(collator) => folders.sort_by(|a, b| collator.compare(&a.name, &b.name)),
        None => folders.sort_by(|a, b| a.name.cmp(&b.name)),
    }
    folders
}
