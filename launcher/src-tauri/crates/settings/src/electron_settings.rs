//! The `electron-settings` package (4.0.4) as `settings_manager.ts` configures and calls it
//! (`fileName: "Settings"`, `prettify: true`; `getSync()`, `setSync(keyPath, value)`,
//! `set(keyPath, value)`), with the `write-file-atomic` (3.0.3) it saves through. Not a file of the
//! TypeScript: the Settings file is the player's, and both launchers must read and write it alike.
//!
//! * The file is `<userData>/Settings`: JSON, two spaces a level, no line end after the last brace.
//! * Every `set` reads the file, puts the one value in (lodash's `set`) and writes the whole file
//!   again: what the file holds and this version does not know stays in it, in its place.
//! * A file that is not there is made as `{}` (and the folder with it). A file that is not JSON is an
//!   error with `JSON.parse`'s message, from `getSync` and from every `set`: nothing overwrites it.
//! * A save writes `Settings.<number>` beside the file, flushes it to the disk and renames it over
//!   the file, with the file's permissions (a read-only Settings file cannot be saved).

use crate::js_json;
use crate::js_value::{JsObject, JsValue};
use crate::lodash;
use futures::future::BoxFuture;
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::node_path;
use ppo_ipc::IpcError;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// A thrown JavaScript error of the settings: a file system error of Node's (`code` "EPERM",
/// message "EPERM: operation not permitted, rename '...' -> '...'"), or `JSON.parse`'s `SyntaxError`
/// for a Settings file that is not JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    /// The error's `name`: "Error" or "SyntaxError".
    pub name: String,
    pub message: String,
    /// Node's `err.code`, or "" for an error without one.
    pub code: String,
}

impl SettingsError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { name: "Error".into(), message: message.into(), code: String::new() }
    }

    pub fn syntax(message: impl Into<String>) -> Self {
        Self { name: "SyntaxError".into(), message: message.into(), code: String::new() }
    }
}

impl fmt::Display for SettingsError {
    /// `String(err)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

impl std::error::Error for SettingsError {}

impl From<NodeError> for SettingsError {
    fn from(err: NodeError) -> Self {
        Self { name: "Error".into(), message: err.message, code: err.code }
    }
}

impl From<SettingsError> for IpcError {
    fn from(err: SettingsError) -> Self {
        IpcError::named(err.name, err.message)
    }
}

/// electron-settings, as far as the SettingsManager calls it. The launcher's is [`ElectronSettings`];
/// a test's can hold each save back as a busy disk does.
pub trait SettingsStore: Send + Sync + 'static {
    /// `electronSettings.getSync()`: everything stored.
    fn get_sync(&self) -> Result<JsValue, SettingsError>;
    /// `electronSettings.setSync(keyPath, value)`.
    fn set_sync(&self, key_path: &str, value: &JsValue) -> Result<(), SettingsError>;
    /// `electronSettings.set(keyPath, value)`. The manager runs these one at a time, on its own
    /// thread for saves: the future may block on the disk.
    fn set(&self, key_path: String, value: JsValue) -> BoxFuture<'static, Result<(), SettingsError>>;
}

/// The Settings file of a profile folder.
#[derive(Debug, Clone)]
pub struct ElectronSettings {
    /// `app.getPath("userData")`.
    dir: String,
}

/// `config.fileName`.
pub const FILE_NAME: &str = "Settings";
/// `config.numSpaces`, used since `prettify` is on.
const NUM_SPACES: usize = 2;

impl ElectronSettings {
    pub fn new(user_data: impl AsRef<Path>) -> Self {
        Self { dir: user_data.as_ref().to_string_lossy().into_owned() }
    }

    /// `electronSettings.file()`: the Settings file's path.
    pub fn file(&self) -> String {
        node_path::join(&[&self.dir, FILE_NAME])
    }

    /// `ensureSettingsFile` / `ensureSettingsFileSync`.
    fn ensure_settings_file(&self, sync: bool) -> Result<(), SettingsError> {
        let file = self.file();
        match fs::metadata(&file) {
            Ok(_) => Ok(()),
            Err(err) => {
                let err = NodeError::from_io(&err, "stat", &file);
                if err.code == "ENOENT" {
                    self.save_settings(&JsValue::Object(JsObject::new()), sync)
                } else {
                    Err(err.into())
                }
            }
        }
    }

    /// `ensureSettingsDir` / `ensureSettingsDirSync`.
    fn ensure_settings_dir(&self, sync: bool) -> Result<(), SettingsError> {
        match fs::metadata(&self.dir) {
            Ok(_) => Ok(()),
            Err(err) => {
                let err = NodeError::from_io(&err, "stat", &self.dir);
                if err.code == "ENOENT" {
                    fs::create_dir_all(&self.dir).map_err(|err| NodeError::from_io(&err, "mkdir", &self.dir).into())
                } else if sync {
                    // (ensureSettingsDirSync only looks for ENOENT: another failure is left to the write.)
                    Ok(())
                } else {
                    Err(err.into())
                }
            }
        }
    }

    /// `loadSettings` / `loadSettingsSync`.
    fn load_settings(&self, sync: bool) -> Result<JsValue, SettingsError> {
        self.ensure_settings_file(sync)?;
        let file = self.file();
        let bytes = fs::read(&file).map_err(|err| NodeError::from_io(&err, "open", &file))?;
        // (Read as "utf-8": bytes that are not become U+FFFD, a byte order mark stays.)
        js_json::parse(&String::from_utf8_lossy(&bytes)).map_err(SettingsError::syntax)
    }

    /// `saveSettings` / `saveSettingsSync`.
    fn save_settings(&self, obj: &JsValue, sync: bool) -> Result<(), SettingsError> {
        let data = js_json::stringify_pretty(obj, NUM_SPACES);
        self.ensure_settings_dir(sync)?;
        write_file_atomic(&self.file(), data.as_deref(), sync)?;
        Ok(())
    }

    fn set_value(&self, key_path: &str, value: &JsValue, sync: bool) -> Result<(), SettingsError> {
        let mut obj = self.load_settings(sync)?;
        lodash::set(&mut obj, key_path, value.clone());
        self.save_settings(&obj, sync)
    }
}

impl SettingsStore for ElectronSettings {
    fn get_sync(&self) -> Result<JsValue, SettingsError> {
        self.load_settings(true)
    }

    fn set_sync(&self, key_path: &str, value: &JsValue) -> Result<(), SettingsError> {
        self.set_value(key_path, value, true)
    }

    fn set(&self, key_path: String, value: JsValue) -> BoxFuture<'static, Result<(), SettingsError>> {
        let this = self.clone();
        Box::pin(async move { this.set_value(&key_path, &value, false) })
    }
}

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

/// `getTmpname(filename)`: the file's name with a number after a dot. (The original's number is a
/// hash of its own script's path, the process id and a count; this one is of the process id and a count.)
fn tmp_name(filename: &str) -> String {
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
    extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: getuid has no arguments and cannot fail.
    unsafe { getuid() == 0 }
}

#[cfg(not(unix))]
fn is_root() -> bool {
    // (`!process.getuid` on Windows.)
    false
}

/// `fs.rename`: on Windows as libuv does it (the file is replaced; a file that is open elsewhere or
/// read-only refuses), which is not how Rust's own rename asks.
#[cfg(windows)]
fn rename(from: &str, to: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 1;
    let wide = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both are NUL-terminated UTF-16 strings that live across the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn rename(from: &str, to: &str) -> std::io::Result<()> {
    fs::rename(from, to)
}

/// `fs.unlink(tmpfile)` with its failure ignored. (libuv deletes a read-only file on Windows.)
fn unlink_quietly(path: &str) {
    #[cfg(windows)]
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    let _ = fs::remove_file(path);
}

/// write-file-atomic's `writeFile(filename, data)` (`sync` false) and `writeFile.sync(filename, data)`:
/// `data` is written to a new file beside `filename`, flushed, given the file's owner and
/// permissions, and renamed over it. `None` is `undefined`: an empty file.
pub fn write_file_atomic(filename: &str, data: Option<&str>, sync: bool) -> Result<(), NodeError> {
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

fn write_and_rename(truename: &str, tmpfile: &str, data: Option<&str>, stats: Option<&fs::Metadata>) -> Result<(), NodeError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        options.mode(stats.map_or(0o666, |s| s.mode()));
    }
    let mut file = options.open(tmpfile).map_err(|err| NodeError::from_io(&err, "open", tmpfile))?;
    if let Some(data) = data {
        file.write_all(data.as_bytes()).map_err(|err| NodeError::from_io_call(&err, "write"))?;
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

    rename(tmpfile, truename).map_err(|err| NodeError::from_io_dest(&err, "rename", tmpfile, truename))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::scratch;

    fn text(store: &ElectronSettings) -> String {
        fs::read_to_string(store.file()).unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_profile_without_settings_gets_an_empty_file_and_its_folder() {
        let root = scratch("es-new");
        let dir = root.join("deep").join("userData");
        let store = ElectronSettings::new(&dir);
        assert_eq!(store.get_sync().unwrap(), JsValue::Object(JsObject::new()));
        assert_eq!(text(&store), "{}");
        assert_eq!(names(&dir), ["Settings"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_change_rewrites_the_whole_file_and_keeps_what_it_does_not_know() {
        let root = scratch("es-set");
        let store = ElectronSettings::new(&root);
        fs::write(store.file(), "{\"later\":{\"b\":1,\"a\":[1,2]},\n\n\"settings\":{\"potatoMode\":false,\"unknown\":\"kept\"}}").unwrap();
        store.set_sync("settings.potatoMode", &JsValue::Bool(true)).unwrap();
        futures::executor::block_on(store.set("settings.isoPath".into(), JsValue::String("D:\\Brawl.iso".into()))).unwrap();
        futures::executor::block_on(store.set("lastRunVersion".into(), JsValue::String("0.2.48".into()))).unwrap();
        assert_eq!(
            text(&store),
            "{\n  \"later\": {\n    \"b\": 1,\n    \"a\": [\n      1,\n      2\n    ]\n  },\n  \"settings\": {\n    \"potatoMode\": true,\n    \"unknown\": \"kept\",\n    \"isoPath\": \"D:\\\\Brawl.iso\"\n  },\n  \"lastRunVersion\": \"0.2.48\"\n}"
        );
        // No temporary file is left beside it.
        assert_eq!(names(&root), ["Settings"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_that_is_not_json_is_an_error_and_is_left_alone() {
        let root = scratch("es-bad");
        let store = ElectronSettings::new(&root);
        fs::write(store.file(), "{\"settings\": {").unwrap();
        let err = store.get_sync().unwrap_err();
        assert_eq!(err.to_string(), "SyntaxError: Expected property name or '}' in JSON at position 14 (line 1 column 15)");
        let err = futures::executor::block_on(store.set("settings.potatoMode".into(), JsValue::Bool(true))).unwrap_err();
        assert_eq!(err.name, "SyntaxError");
        assert_eq!(IpcError::from(err).js_string(), "SyntaxError: Expected property name or '}' in JSON at position 14 (line 1 column 15)");
        assert_eq!(text(&store), "{\"settings\": {");
        // An empty file too.
        fs::write(store.file(), "").unwrap();
        assert_eq!(store.set_sync("a", &JsValue::Null).unwrap_err().message, "Unexpected end of JSON input");
        assert_eq!(text(&store), "");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_that_holds_no_object_is_written_back_as_it_was_read() {
        let root = scratch("es-number");
        let store = ElectronSettings::new(&root);
        fs::write(store.file(), " 5 ").unwrap();
        store.set_sync("settings.potatoMode", &JsValue::Bool(true)).unwrap();
        assert_eq!(text(&store), "5");
        fs::write(store.file(), "[1,2]").unwrap();
        store.set_sync("settings.potatoMode", &JsValue::Bool(true)).unwrap();
        assert_eq!(text(&store), "[\n  1,\n  2\n]");
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn a_read_only_settings_file_refuses_the_save_as_node_says_it() {
        let root = scratch("es-readonly");
        let store = ElectronSettings::new(&root);
        fs::write(store.file(), "{}").unwrap();
        let mut permissions = fs::metadata(store.file()).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(store.file(), permissions).unwrap();

        let err = store.set_sync("a", &JsValue::Null).unwrap_err();
        assert_eq!(err.code, "EPERM");
        let file = store.file();
        assert!(err.message.starts_with(&format!("EPERM: operation not permitted, rename '{file}.")), "{}", err.message);
        assert!(err.message.ends_with(&format!("' -> '{file}'")), "{}", err.message);
        assert_eq!(text(&store), "{}");
        assert_eq!(names(&root), ["Settings"]);

        unlink_quietly(&store.file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_save_with_no_folder_to_make_fails_with_nodes_text() {
        let root = scratch("es-nofolder");
        // The profile folder's place is taken by a file.
        fs::write(root.join("file"), "x").unwrap();
        let store = ElectronSettings::new(root.join("file").join("userData"));
        let err = store.get_sync().unwrap_err();
        assert_eq!(err.name, "Error");
        assert!(!err.code.is_empty(), "{err}");
        let _ = fs::remove_dir_all(root);
    }
}
