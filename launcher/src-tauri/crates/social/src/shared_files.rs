//! The chat files the launcher shares with the game: the ignore list and the identity key.
//!
//! The two chat files the launcher shares with the game, in Dolphin's online folder
//! (`<User>/Online/`, docs/chat-protocol.md §1 and §6):
//!
//! - `chat-identity.key`: the install's Ed25519 seed, 64 hex digits and a newline. Whoever needs it
//!   first makes it, with an exclusive create, and the other reads it; one identity key per install
//!   means a report about a DM verifies against the same key as one about in-game chat.
//! - `chat-hidden.json`: `{"hidden": [uid, …]}`, the ignored players (at most 500). "Ignore user" in
//!   the launcher ignores in the game and the other way round: both write it atomically (a temporary
//!   file renamed over it) and both re-read it when it changes.

use crate::crypto::{from_hex, to_hex};
use crate::js::json_stringify_pretty;
use ppo_common::node_error::{self, NodeError};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

pub const IDENTITY_FILE: &str = "chat-identity.key";
pub const HIDDEN_FILE: &str = "chat-hidden.json";
pub const MAX_HIDDEN: usize = 500;
const MAX_HIDDEN_FILE_BYTES: u64 = 64 * 1024;

/// `/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/`
pub fn is_uid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => matches!(c, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// `isUid` of a value that may not be a string: the uid when it is one.
pub fn uid_of(v: Option<&Value>) -> Option<&str> {
    v?.as_str().filter(|s| is_uid(s))
}

fn parse_seed(text: &str) -> Option<[u8; 32]> {
    let hex = text.trim_end_matches(['\r', '\n', ' ']);
    from_hex(hex, Some(32))?.try_into().ok()
}

/// A file's text as Node's `readFile(file, "utf8")` gives it: bytes that are not UTF-8 become U+FFFD.
pub(crate) fn read_utf8(file: &Path) -> io::Result<String> {
    Ok(String::from_utf8_lossy(&fs::read(file)?).into_owned())
}

/// Writes a new file (or over one) that only the player may read: `writeFile(file, contents, { mode: 0o600 })`.
fn write_private(file: &Path, contents: &str, exclusive: bool) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    if exclusive {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file)?.write_all(contents.as_bytes())
}

/// `writeFile(file, contents, { mode: 0o600 })` with Node's error: `open` names the file,
/// `write` does not.
pub fn write_private_node(file: &Path, contents: &str) -> Result<(), NodeError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut opened = options.open(file).map_err(|err| NodeError::from_io(&err, "open", file))?;
    opened.write_all(contents.as_bytes()).map_err(|err| NodeError::from_io_call(&err, "write"))
}

/// `${file}.launcher.${process.pid}.tmp`
fn tmp_beside(file: &Path) -> std::path::PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(format!(".launcher.{}.tmp", std::process::id()));
    name.into()
}

/// The identity seed, made if there is none. A file that can't be parsed is kept aside as `.bad`
/// (as Dolphin does) and a new key made.
pub fn load_identity_seed(online_dir: &Path) -> io::Result<[u8; 32]> {
    ppo_common::fs_stat::create_dir_all(online_dir)?;
    let file = online_dir.join(IDENTITY_FILE);
    for _attempt in 0..2 {
        let read = (|| -> io::Result<Option<[u8; 32]>> {
            let st = ppo_common::fs_stat::metadata(&file)?;
            if st.len() <= 256 {
                if let Some(seed) = parse_seed(&read_utf8(&file)?) {
                    return Ok(Some(seed));
                }
            }
            let mut bad = file.as_os_str().to_owned();
            bad.push(".bad");
            rename(&file, Path::new(&bad))?;
            Ok(None)
        })();
        match read {
            Ok(Some(seed)) => return Ok(seed),
            Ok(None) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let seed = crate::crypto::random_secret();
        if create_exclusively(&file, &format!("{}\n", to_hex(&seed)))? {
            return Ok(seed);
        }
        // The game made it meanwhile: read its key.
    }
    Err(io::Error::other(format!("Cannot read or make {}", file.display())))
}

/// Puts `contents` at `file` only if there is no file there, never showing a half-written one (the
/// game may read it at any moment): written to a temporary file, then hard-linked into place, which
/// fails if the file exists. Where hard links don't work, an exclusive create. False if the file
/// exists.
fn create_exclusively(file: &Path, contents: &str) -> io::Result<bool> {
    let tmp = tmp_beside(file);
    write_private(&tmp, contents, false)?;
    let made = match fs::hard_link(&tmp, file) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(_) => match write_private(file, contents, true) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(err) => Err(err),
        },
    };
    let _ = ppo_common::node_fs::unlink_sync(&tmp);
    made
}

/// The launcher's own copy of the list as the account had it the last time the two were in step
/// (docs/design/friends.md, "The ignore list"): what changed in the game's file since then is
/// what the game changed. One per account.
pub fn synced_hidden_file(uid: &str) -> String {
    format!("chat-hidden-synced-{uid}.json")
}

/// The uids of a list, each once, in the order they first come (`[...new Set(list.filter(isUid))]`).
pub(crate) fn unique_uids<'a>(list: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for uid in list {
        if is_uid(uid) && !out.iter().any(|u| u == uid) {
            out.push(uid.to_owned());
        }
    }
    out
}

/// An ignore list file; `None` when there is none, empty when it can't be read.
pub fn read_hidden_file(online_dir: &Path, name: &str) -> Option<Vec<String>> {
    let file = online_dir.join(name);
    let read = (|| -> io::Result<Vec<String>> {
        let st = ppo_common::fs_stat::metadata(&file)?;
        if st.len() > MAX_HIDDEN_FILE_BYTES {
            return Ok(Vec::new());
        }
        let Ok(root) = serde_json::from_str::<Value>(&read_utf8(&file)?) else {
            return Ok(Vec::new());
        };
        let Some(list) = root.get("hidden").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let mut uids = unique_uids(list.iter().filter_map(Value::as_str));
        uids.truncate(MAX_HIDDEN);
        Ok(uids)
    })();
    match read {
        Ok(list) => Some(list),
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        Err(_) => Some(Vec::new()),
    }
}

/// The ignore list; empty when there is no file or it can't be read.
pub fn read_hidden(online_dir: &Path) -> Vec<String> {
    read_hidden_file(online_dir, HIDDEN_FILE).unwrap_or_default()
}

/// The errors Node names EPERM, EACCES and EBUSY (libuv's reading of the system's).
fn is_busy(err: &io::Error) -> bool {
    let Some(code) = err.raw_os_error() else {
        return false;
    };
    if cfg!(windows) {
        // ERROR_ACCESS_DENIED, ERROR_PRIVILEGE_NOT_HELD (EPERM); ERROR_NOACCESS, ERROR_ELEVATION_REQUIRED,
        // ERROR_CANT_ACCESS_FILE (EACCES); ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION, ERROR_PIPE_BUSY (EBUSY).
        matches!(code, 5 | 1314 | 998 | 740 | 1920 | 32 | 33 | 231)
    } else {
        // EPERM, EACCES, EBUSY
        matches!(code, 1 | 13 | 16)
    }
}

/// What `write_hidden` puts in the file for `uids`.
pub fn hidden_file_contents(uids: &[String]) -> String {
    let mut list = unique_uids(uids.iter().map(String::as_str));
    let from = list.len().saturating_sub(MAX_HIDDEN);
    let mut list = list.split_off(from);
    list.sort();
    json_stringify_pretty(&json!({ "hidden": list }), 2)
}

/// `mkdir(dir, { recursive: true })` of fs/promises, with Node's error: the folders that are not
/// there are made from the top down; a call that fails names the folder it was making (Node's
/// MKDirpAsync), and a file in the way of a folder above is ENOTDIR.
pub fn mkdir_recursive(dir: &Path) -> Result<(), NodeError> {
    let error = |code: &str, path: &Path| NodeError {
        code: code.to_owned(),
        message: format!("{code}: {}, mkdir '{}'", node_error::description(code), path.to_string_lossy()),
        syscall: Some("mkdir".to_owned()),
        path: Some(path.to_string_lossy().into_owned()),
        dest: None,
    };
    let mut paths = vec![dir.to_path_buf()];
    while let Some(next) = paths.pop() {
        let Err(err) = fs::create_dir(&next) else { continue };
        let code = node_error::code_of_call(&err, "mkdir");
        match code {
            "EACCES" | "ENOSPC" | "ENOTDIR" | "EPERM" => return Err(NodeError::from_io(&err, "mkdir", &next)),
            "ENOENT" => match next.parent().filter(|parent| !parent.as_os_str().is_empty() && *parent != next) {
                Some(parent) => {
                    let parent = parent.to_path_buf();
                    paths.push(next);
                    paths.push(parent);
                }
                None => return Err(error("EEXIST", &next)),
            },
            _ => match ppo_common::fs_stat::metadata(&next) {
                Ok(st) if !st.is_dir() => {
                    return Err(error(if code == "EEXIST" && !paths.is_empty() { "ENOTDIR" } else { "EEXIST" }, &next))
                }
                Ok(_) => {}
                Err(err) => return Err(NodeError::from_io(&err, "mkdir", &next)),
            },
        }
    }
    Ok(())
}

/// `fs.rename` as libuv does it: on Windows `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` (Rust's
/// own rename replaces an empty folder, which libuv refuses).
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
        let wide = |p: &Path| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (from, to) = (wide(from), wide(to));
        // SAFETY: both names are NUL-terminated wide strings that live through the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

/// Writes the ignore list (or another list file: `name`) atomically. A failure is Node's error
/// (`mkdir`, `open` or `write` of the temporary file, `rename`).
pub async fn write_hidden(online_dir: &Path, uids: &[String], name: &str) -> Result<(), NodeError> {
    mkdir_recursive(online_dir)?;
    let file = online_dir.join(name);
    let tmp = tmp_beside(&file);
    let write = async {
        write_private_node(&tmp, &hidden_file_contents(uids))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        // On Windows a rename fails while the game has the file open for reading: try again.
        let mut attempt = 0;
        loop {
            match rename(&tmp, &file) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    if attempt >= 9 || !is_busy(&err) {
                        return Err(NodeError::from_io_dest(&err, "rename", &tmp, &file));
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
            attempt += 1;
        }
    };
    let result: Result<(), NodeError> = write.await;
    if result.is_err() {
        let _ = ppo_common::node_fs::unlink_sync(&tmp);
    }
    result
}

/// The file's modification time and size, to notice the game's changes ("0" when missing).
pub fn hidden_stamp(online_dir: &Path) -> String {
    match ppo_common::fs_stat::metadata(online_dir.join(HIDDEN_FILE)) {
        Ok(st) => {
            let modified = st.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            format!("{modified}:{}", st.len())
        }
        Err(_) => "0".into(),
    }
}

#[cfg(test)]
mod tests {
    //! The shared chat files.
    use super::*;

    const BOB: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const CAROL: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

    pub(crate) fn temp_dir(prefix: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn makes_the_identity_key_once_and_reads_the_games() {
        let dir = temp_dir("chatfiles-");
        let a = load_identity_seed(&dir).unwrap();
        assert_eq!(to_hex(&load_identity_seed(&dir).unwrap()), to_hex(&a));
        assert_eq!(fs::read_to_string(dir.join(IDENTITY_FILE)).unwrap(), format!("{}\n", to_hex(&a)));
        fs::write(dir.join(IDENTITY_FILE), format!("{}\r\n", "AB".repeat(32))).unwrap();
        assert_eq!(to_hex(&load_identity_seed(&dir).unwrap()), "ab".repeat(32));
        fs::write(dir.join(IDENTITY_FILE), "garbage").unwrap();
        let fresh = load_identity_seed(&dir).unwrap();
        assert_eq!(fresh.len(), 32);
        assert_eq!(fs::read_to_string(dir.join(format!("{IDENTITY_FILE}.bad"))).unwrap(), "garbage");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn reads_and_writes_the_ignore_list() {
        let dir = temp_dir("chatfiles-");
        assert_eq!(read_hidden(&dir), Vec::<String>::new());
        let list: Vec<String> = [CAROL, BOB, "junk", BOB].iter().map(|s| s.to_string()).collect();
        write_hidden(&dir, &list, HIDDEN_FILE).await.unwrap();
        assert_eq!(read_hidden(&dir), vec![BOB, CAROL]);
        // The file as `JSON.stringify({ hidden: list }, null, 2)` writes it, its key order included.
        ppo_common::testing::assert_json_text(&fs::read_to_string(dir.join(HIDDEN_FILE)).unwrap(), 2, &json!({ "hidden": [BOB, CAROL] }), "chat-hidden.json");
        fs::write(dir.join(HIDDEN_FILE), json!({ "hidden": [BOB, 5, "x"] }).to_string()).unwrap();
        assert_eq!(read_hidden(&dir), vec![BOB]);
        fs::write(dir.join(HIDDEN_FILE), "{").unwrap();
        assert_eq!(read_hidden(&dir), Vec::<String>::new());
        fs::remove_dir_all(&dir).unwrap();
    }
}
