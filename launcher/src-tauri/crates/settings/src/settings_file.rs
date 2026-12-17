//! The Settings file, in the format of the `electron-settings` package (4.0.4, `fileName:
//! "Settings"`, `prettify: true`; `getSync()`, `setSync(keyPath, value)`, `set(keyPath, value)`),
//! saved as its `write-file-atomic` (3.0.3) saves. The file is the player's: installed launchers
//! update into this one and it reads and writes the file as they left it.
//!
//! * The file is `<userData>/Settings`: JSON, two spaces a level, no line end after the last brace.
//! * Every `set` reads the file, puts the one value in (lodash's `set`) and writes the whole file
//!   again: what the file holds and this version does not know stays in it, in its place.
//! * A file that is not there is made as `{}` (and the folder with it). A file that is not JSON is an
//!   error with `JSON.parse`'s message, from `getSync` and from every `set`: nothing overwrites it.
//! * A save writes `Settings.<number>` beside the file, flushes it to the disk and renames it over
//!   the file, with the file's permissions (a read-only Settings file cannot be saved). The number
//!   is a hash of the process id and a count. The save is ppo-common's `write_file_atomic`: its
//!   rename is libuv's `MoveFileExW` (`node_fs::rename_sync`) and the delete of its temporary file
//!   libuv's unlink (`node_fs::unlink_sync`: a temporary file an antivirus holds open is left
//!   delete-pending).

use crate::js_json;
use crate::js_value::{JsObject, JsValue};
use crate::lodash;
use futures::future::BoxFuture;
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::node_path;
use ppo_ipc::IpcError;
use std::fmt;
use std::fs;
use std::path::Path;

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

/// The Settings file's store, as far as the SettingsManager calls it. The launcher's is
/// [`SettingsFile`]; a test's can hold each save back as a busy disk does.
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
pub struct SettingsFile {
    /// `app.getPath("userData")`.
    dir: String,
}

/// `config.fileName`.
pub const FILE_NAME: &str = "Settings";
/// `config.numSpaces`, used since `prettify` is on.
const NUM_SPACES: usize = 2;

impl SettingsFile {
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
        match ppo_common::fs_stat::metadata(&file) {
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
        match ppo_common::fs_stat::metadata(&self.dir) {
            Ok(_) => Ok(()),
            Err(err) => {
                let err = NodeError::from_io(&err, "stat", &self.dir);
                if err.code == "ENOENT" {
                    ppo_common::fs_stat::create_dir_all(&self.dir).map_err(|err| NodeError::from_io(&err, "mkdir", &self.dir).into())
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
        // JSON.stringify throws for a BigInt and for an object that contains itself (a value the page
        // sent): nothing is written.
        if let Some(err) = ppo_common::js_payload::json_failure(obj) {
            return Err(SettingsError { name: err.name, message: err.message, code: String::new() });
        }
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

impl SettingsStore for SettingsFile {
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

/// write-file-atomic's `writeFile(filename, data)` (`sync` false) and `writeFile.sync(filename, data)`:
/// ppo-common's (`write_file_atomic`), whose rename and delete are libuv's. `None` is `undefined`: an
/// empty file.
pub fn write_file_atomic(filename: &str, data: Option<&str>, sync: bool) -> Result<(), NodeError> {
    ppo_common::write_file_atomic::write_file_atomic(filename, data.map(str::as_bytes), sync)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::scratch;

    fn text(store: &SettingsFile) -> String {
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
        let store = SettingsFile::new(&dir);
        assert_eq!(store.get_sync().unwrap(), JsValue::Object(JsObject::new()));
        assert_eq!(text(&store), "{}");
        assert_eq!(names(&dir), ["Settings"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_change_rewrites_the_whole_file_and_keeps_what_it_does_not_know() {
        let root = scratch("es-set");
        let store = SettingsFile::new(&root);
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
        let store = SettingsFile::new(&root);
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
        let store = SettingsFile::new(&root);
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
        let store = SettingsFile::new(&root);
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

        let _ = ppo_common::node_fs::unlink_sync(Path::new(&store.file()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_save_with_no_folder_to_make_fails_with_nodes_text() {
        let root = scratch("es-nofolder");
        // The profile folder's place is taken by a file.
        fs::write(root.join("file"), "x").unwrap();
        let store = SettingsFile::new(root.join("file").join("userData"));
        let err = store.get_sync().unwrap_err();
        assert_eq!(err.name, "Error");
        assert!(!err.code.is_empty(), "{err}");
        let _ = fs::remove_dir_all(root);
    }
}
