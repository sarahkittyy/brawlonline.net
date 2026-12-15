//! accounts/session_store.ts.

use crate::types::Js;
use ppo_common::node_error::NodeError;
use ppo_core::Scope;
use ppo_social::js::json_stringify_pretty;
use ppo_social::shared_files;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("accounts/sessions");

/// Encrypts/decrypts at rest. In the app this is Electron's `safeStorage`
/// ([`crate::safe_storage::SafeStorage`]). An `Err` is the thrown error's message.
pub trait Cipher: Send + Sync {
    fn is_encryption_available(&self) -> bool;
    fn encrypt_string(&self, plain: &str) -> Result<Vec<u8>, String>;
    fn decrypt_string(&self, encrypted: &[u8]) -> Result<String, String>;
}

/// Stores one opaque session token per account, the way Firebase persisted its refresh tokens for
/// Slippi's multi-account login. Tokens are encrypted with the OS keychain (Electron safeStorage)
/// when it is available.
///
/// The file: `{ "version": 1, "sessions": { "<uid>": "<token>" } }`, each token prefixed `enc:`
/// (base64 of the OS-encrypted bytes) or `plain:`.
pub struct SessionStore {
    file_path: PathBuf,
    cipher: Option<Arc<dyn Cipher>>,
    cache: Mutex<Option<Map<String, Value>>>,
}

impl SessionStore {
    pub fn new(file_path: impl Into<PathBuf>, cipher: Option<Arc<dyn Cipher>>) -> Self {
        Self { file_path: file_path.into(), cipher, cache: Mutex::new(None) }
    }

    pub fn default_path(user_data_dir: &Path) -> PathBuf {
        user_data_dir.join("sessions.json")
    }

    /// Reads the file now, synchronously (it is tiny), at start before the app is ready (only
    /// decrypting a token needs it). An async read's callback runs only once Electron's message loop
    /// does, after the window's creation: the first request after ready waited ~80 ms for its token.
    pub fn load_sync(&self) {
        let mut cache = self.cache.lock().unwrap();
        if cache.is_none() {
            *cache = Some(read_session_file(&self.file_path));
        }
    }

    /// The account's token, or `None` (`undefined`) without one that can be read. A token that is
    /// "" is not one to the callers (`if (!token)`).
    pub async fn get(&self, uid: &str) -> Option<String> {
        loaded().await;
        let stored = self.load(|sessions| sessions.get(uid).cloned());
        // if (!stored) return undefined
        let stored = stored.filter(|stored| Js::of(stored.clone()).truthy())?;
        match self.decode(&stored) {
            Ok(token) => Some(token),
            Err(err) => {
                LOG.warn(format!("Could not decrypt the stored session for {uid}; it will need a new login {err}"));
                None
            }
        }
    }

    pub async fn set(&self, uid: &str, token: &str) -> Result<(), String> {
        self.set_js(uid, &Js::from(token)).await
    }

    /// `set(uid, token)` with a token as an answer of the server's had it, which may be no text.
    pub async fn set_js(&self, uid: &str, token: &Js) -> Result<(), String> {
        loaded().await;
        self.load(|_| ());
        let encoded = self.encode(token)?;
        js_set(self.cache.lock().unwrap().as_mut().expect("loaded"), uid, Value::String(encoded));
        self.save().await
    }

    pub async fn delete(&self, uid: &str) -> Result<(), String> {
        loaded().await;
        // (shift_remove: the other accounts keep their order)
        match self.load(|sessions| sessions.shift_remove(uid).is_some()) {
            true => self.save().await,
            false => Ok(()),
        }
    }

    fn encode(&self, token: &Js) -> Result<String, String> {
        if let Some(cipher) = self.cipher.as_ref().filter(|cipher| cipher.is_encryption_available()) {
            let Some(token) = token.as_str() else {
                // What Electron says to a value that is no text (seen with the launcher's
                // Electron: it names undefined and null, and nothing for a number or an object).
                let named = match &token.0 {
                    None => "undefined",
                    Some(Value::Null) => "null",
                    Some(_) => "",
                };
                return Err(format!("Error processing argument at index 0, conversion failure from {named}"));
            };
            return Ok(format!("enc:{}", ppo_ipc::js::base64_encode(&cipher.encrypt_string(token)?)));
        }
        Ok(format!("plain:{}", token.to_js_string()))
    }

    fn decode(&self, stored: &Value) -> Result<String, String> {
        let Some(stored) = stored.as_str() else {
            return Err("TypeError: stored.startsWith is not a function".to_owned());
        };
        if let Some(encrypted) = stored.strip_prefix("enc:") {
            let Some(cipher) = &self.cipher else {
                return Err("Error: no cipher".to_owned());
            };
            return cipher.decrypt_string(&base64_decode(encrypted)).map_err(|message| format!("Error: {message}"));
        }
        if let Some(token) = stored.strip_prefix("plain:") {
            return Ok(token.to_owned());
        }
        Err("Error: unknown session encoding".to_owned())
    }

    /// Reads the file if it has not been read, then gives the sessions to `f`.
    fn load<T>(&self, f: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
        let mut cache = self.cache.lock().unwrap();
        f(cache.get_or_insert_with(|| read_session_file(&self.file_path)))
    }

    /// `_save`: `mkdir(dir, { recursive: true })`, `writeFile(tmp, JSON.stringify(...), { mode: 0o600 })`,
    /// `rename(tmp, file)`, each a step of its own on a worker thread (Node's thread pool), with
    /// Node's error texts. The text is made from the sessions as they are once the folder is made
    /// (the original's `JSON.stringify` runs after `await mkdir`), so it holds what other calls
    /// changed meanwhile. Saves are not kept apart, as in the original: two at once share the one
    /// `.tmp` file, and when the first rename has taken it the second fails (ENOENT, `rename`).
    async fn save(&self) -> Result<(), String> {
        let dir = match self.file_path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        };
        blocking(move || shared_files::mkdir_recursive(&dir)).await?;
        let text = file_text(self.cache.lock().unwrap().as_ref().expect("loaded"));
        let mut tmp = self.file_path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let path = tmp.clone();
        blocking(move || shared_files::write_private_node(&path, &text)).await?;
        let file = self.file_path.clone();
        blocking(move || shared_files::rename(&tmp, &file).map_err(|err| NodeError::from_io_dest(&err, "rename", &tmp, &file))).await
    }
}

/// The wait of `await this._load()`, with which get, set and delete begin in the original even when the
/// file has been read (`_load` is an async function: its answer comes on the microtask queue). The caller
/// gives way once here and is taken up again at once, behind what was already ready to run (not after
/// I/O). accounts_manager.ts' prefetchAtStart counts on it: `me` waits here while `publicUser`'s request
/// is started.
async fn loaded() {
    let mut waited = false;
    std::future::poll_fn(|cx| {
        if std::mem::replace(&mut waited, true) {
            return std::task::Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    })
    .await
}

/// One file system call on tokio's blocking pool; an error is Node's message.
async fn blocking(call: impl FnOnce() -> Result<(), NodeError> + Send + 'static) -> Result<(), String> {
    match tokio::task::spawn_blocking(call).await {
        Ok(result) => result.map_err(|err| err.message),
        Err(err) => Err(err.to_string()),
    }
}

/// `JSON.stringify({ version: 1, sessions }, null, 2)`.
fn file_text(sessions: &Map<String, Value>) -> String {
    let mut data = Map::new();
    data.insert("version".to_owned(), Value::from(1));
    data.insert("sessions".to_owned(), Value::Object(sessions.clone()));
    json_stringify_pretty(&Value::Object(data), 2)
}

fn read_session_file(path: &Path) -> Map<String, Value> {
    match std::fs::read(path) {
        Ok(bytes) => parse_session_file(&String::from_utf8_lossy(&bytes)),
        Err(_) => Map::new(),
    }
}

/// `parsed && parsed.version === 1 && parsed.sessions ? { ...parsed.sessions } : {}`, or `{}` for
/// what is not JSON.
fn parse_session_file(text: &str) -> Map<String, Value> {
    let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(text) else {
        return Map::new();
    };
    if parsed.get("version").and_then(Value::as_f64) != Some(1.0) {
        return Map::new();
    }
    let mut out = Map::new();
    match parsed.get("sessions") {
        Some(Value::Object(sessions)) => {
            for (uid, stored) in sessions {
                js_set(&mut out, uid, stored.clone());
            }
        }
        // (a list's items by their index, a text's letters by theirs)
        Some(Value::Array(items)) => {
            for (i, item) in items.iter().enumerate() {
                out.insert(i.to_string(), item.clone());
            }
        }
        Some(Value::String(text)) => {
            for (i, unit) in text.encode_utf16().enumerate() {
                out.insert(i.to_string(), Value::String(String::from_utf16_lossy(&[unit])));
            }
        }
        _ => {}
    }
    out
}

/// A key that JavaScript lists before the others, in the order of its number: "0" to "4294967294".
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<u32>().ok().filter(|n| *n != u32::MAX)
}

/// `object[key] = value`, with the keys in the order a JavaScript object keeps them: whole numbers
/// first, smallest first, then the others as they were added.
fn js_set(object: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(slot) = object.get_mut(key) {
        *slot = value;
        return;
    }
    let Some(index) = array_index(key) else {
        object.insert(key.to_owned(), value);
        return;
    };
    let at = object.keys().position(|other| array_index(other).is_none_or(|other| other > index)).unwrap_or(object.len());
    object.shift_insert(at, key.to_owned(), value);
}

/// `Buffer.from(text, "base64")`: what is not of the alphabet (base64's or base64url's) is skipped,
/// and the text ends at its first `=`.
pub fn base64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut bits = 0u32;
    let mut count = 0;
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        bits = bits << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_only_a_file_of_version_1() {
        ppo_common::assert_json_eq!(Value::Object(parse_session_file(r#"{"version":1,"sessions":{"b":"plain:x","a":"enc:eA=="}}"#)), json!({ "b": "plain:x", "a": "enc:eA==" }));
        assert!(parse_session_file(r#"{"version":2,"sessions":{"b":"plain:x"}}"#).is_empty());
        assert!(parse_session_file(r#"{"version":"1","sessions":{"b":"plain:x"}}"#).is_empty());
        assert!(parse_session_file(r#"{"version":1}"#).is_empty());
        assert!(parse_session_file(r#"{"version":1,"sessions":null}"#).is_empty());
        assert!(parse_session_file("null").is_empty());
        assert!(parse_session_file("").is_empty());
        assert!(parse_session_file("\u{feff}{\"version\":1,\"sessions\":{\"b\":\"plain:x\"}}").is_empty());
        ppo_common::assert_json_eq!(Value::Object(parse_session_file(r#"{"version":1.0,"sessions":["plain:a"]}"#)), json!({ "0": "plain:a" }));
    }

    #[test]
    fn keeps_the_accounts_in_javascripts_order() {
        let mut sessions = parse_session_file(r#"{"version":1,"sessions":{"uid-b":"1","10":"2","uid-a":"3","9":"4","07":"5"}}"#);
        js_set(&mut sessions, "8", json!("6"));
        js_set(&mut sessions, "uid-c", json!("7"));
        js_set(&mut sessions, "uid-a", json!("8"));
        let keys: Vec<&str> = sessions.keys().map(String::as_str).collect();
        assert_eq!(keys, ["8", "9", "10", "uid-b", "uid-a", "07", "uid-c"]);
        assert_eq!(file_text(&parse_session_file(r#"{"version":1,"sessions":{"u":"plain:t"}}"#)), "{\n  \"version\": 1,\n  \"sessions\": {\n    \"u\": \"plain:t\"\n  }\n}");
        assert_eq!(file_text(&Map::new()), "{\n  \"version\": 1,\n  \"sessions\": {}\n}");
    }

    #[test]
    fn reads_base64_as_node_does() {
        assert_eq!(base64_decode("dG9rLTE="), b"tok-1");
        assert_eq!(base64_decode("dG9rLTE"), b"tok-1");
        assert_eq!(base64_decode("dG9r LTE=\n"), b"tok-1");
        assert_eq!(base64_decode("_-8="), [0xff, 0xef]);
        assert_eq!(base64_decode("/+8=junk"), [0xff, 0xef]);
        assert_eq!(base64_decode(""), b"");
        assert_eq!(base64_decode("d"), b"");
    }
}
