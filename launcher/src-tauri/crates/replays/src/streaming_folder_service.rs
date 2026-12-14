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

/// `console.warn(`Error reading directory ${folder}:`, err)`: to the console, not to the log.
fn warn(folder: &str, err: &NodeFsError) {
    eprintln!("Error reading directory {folder}: Error: {}", err.message);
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
