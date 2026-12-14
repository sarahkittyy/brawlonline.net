//! Dolphin's own replay folder, `<netplay User folder>/Replays`: where Dolphin saves a game when the
//! replay folder refuses the file (ReplayRecorder.cpp OwnReplayDir; bug report #96, Windows'
//! Controlled folder access or an antivirus guarding Documents). Its replays are listed once there
//! are any, as an extra folder.
//!
//! Port of launcher/src/replays/own_replay_folder.ts. The folders are read on the calling thread
//! (an async caller uses `spawn_blocking`).

use ppo_common::node_path;

const EXTENSION: &str = ".brep";

pub fn own_replay_folder(netplay_user_folder: &str) -> String {
    node_path::join(&[netplay_user_folder, "Replays"])
}

fn same_path_or_inside(folder: &str, parent: &str) -> bool {
    let norm = |p: &str| {
        let resolved = node_path::resolve(&[p]);
        if cfg!(windows) {
            resolved.to_lowercase()
        } else {
            resolved
        }
    };
    let relative = node_path::relative(&norm(parent), &norm(folder));
    relative.is_empty() || (!relative.starts_with("..") && !node_path::is_absolute(&relative))
}

/// What a folder's entry is to `readdir(folder, { withFileTypes: true })`, without following a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Directory,
    Other,
}

#[cfg(windows)]
pub(crate) fn kind_of(entry: &std::fs::DirEntry) -> Kind {
    use std::os::windows::fs::MetadataExt;
    // libuv (fs__scandir): a device, then anything with a reparse point (a link), then a folder,
    // then a file. On Windows an entry's metadata is what the folder's listing gave.
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_DEVICE: u32 = 0x40;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let Ok(metadata) = entry.metadata() else {
        return Kind::Other;
    };
    let attributes = metadata.file_attributes();
    if attributes & (FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        Kind::Other
    } else if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        Kind::Directory
    } else {
        Kind::File
    }
}

#[cfg(not(windows))]
pub(crate) fn kind_of(entry: &std::fs::DirEntry) -> Kind {
    match entry.file_type() {
        Ok(kind) if kind.is_file() => Kind::File,
        Ok(kind) if kind.is_dir() => Kind::Directory,
        _ => Kind::Other,
    }
}

/// `readdir(folder, { withFileTypes: true }).catch(() => [])`: a folder that can't be read, or
/// whose listing fails part way, has no entries.
pub(crate) fn entries_of(folder: &str) -> Vec<(String, Kind)> {
    let Ok(listing) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in listing {
        let Ok(entry) = entry else {
            return Vec::new();
        };
        entries.push((entry.file_name().to_string_lossy().into_owned(), kind_of(&entry)));
    }
    ppo_common::node_fs::sort_as_readdir(&mut entries, |e| &e.0);
    entries
}

/// `name.toLowerCase().endsWith(".brep")` (no other letter's lower case is one of these).
pub(crate) fn is_replay_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= EXTENSION.len() && bytes[bytes.len() - EXTENSION.len()..].eq_ignore_ascii_case(EXTENSION.as_bytes())
}

/// A replay in the folder or one level down (the monthly folders).
fn holds_replays(folder: &str) -> bool {
    let entries = entries_of(folder);
    if entries.iter().any(|(name, kind)| *kind == Kind::File && is_replay_name(name)) {
        return true;
    }
    for (name, _) in entries.iter().filter(|(_, kind)| *kind == Kind::Directory) {
        let inner = entries_of(&node_path::join(&[folder, name]));
        if inner.iter().any(|(name, kind)| *kind == Kind::File && is_replay_name(name)) {
            return true;
        }
    }
    false
}

/// The extra folders with Dolphin's own one added, or `None` when nothing changes.
pub fn with_own_replay_folder(netplay_user_folder: &str, root_slp_path: &str, extra_slp_paths: &[String]) -> Option<Vec<String>> {
    let folder = own_replay_folder(netplay_user_folder);
    let listed = std::iter::once(root_slp_path).chain(extra_slp_paths.iter().map(String::as_str));
    for listed in listed {
        if same_path_or_inside(&folder, listed) {
            return None;
        }
    }
    if !holds_replays(&folder) {
        return None;
    }
    let mut out = extra_slp_paths.to_vec();
    out.push(folder);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_name_ends_with_the_extension_in_any_case() {
        assert!(is_replay_name("game.brep"));
        assert!(is_replay_name("GAME.BREP"));
        assert!(is_replay_name(".brep"));
        assert!(!is_replay_name("brep"));
        assert!(!is_replay_name("game.brep.txt"));
        assert!(!is_replay_name("é"));
    }
}
