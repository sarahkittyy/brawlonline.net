//! os_crypt_win.cc: the key of a profile on Windows.
//!
//! The key is 32 random bytes, kept in `<userData>/Local State` as
//! `{"os_crypt":{"audit_enabled":true,"encrypted_key":"<base64 of "DPAPI" + CryptProtectData's blob>"}}`:
//! only the Windows user who made it can read it. [`WindowsOsCrypt::init`] is `OSCryptImpl::Init`:
//! it reads the key, and makes and stores one when the profile has none, so that whichever of
//! Electron and this starts first in a profile, the other reads the same key afterwards. (The
//! launcher's WebView2 keeps its own data, with its own `Local State`, in `<userData>/webview`.)
//!
//! Electron keeps `Local State` in memory and writes it when it changes and as it quits: an
//! Electron that is running on the same profile, and started before the file had a key, writes
//! its own key over this one. The key has to be made (this has to run) before such an Electron
//! starts.

use super::os_crypt::win::{self, KEY_LENGTH, NONCE_LENGTH};
use super::OsCrypt;
use ppo_core::Scope;
use serde_json::{Map, Value};
use std::path::Path;

const LOG: Scope = Scope::new("accounts/safeStorage");

const LOCAL_STATE: &str = "Local State";
/// kDPAPIKeyPrefix: what the stored key starts with, before the DPAPI blob.
const DPAPI_KEY_PREFIX: &[u8] = b"DPAPI";

pub struct WindowsOsCrypt {
    key: Option<[u8; KEY_LENGTH]>,
}

impl WindowsOsCrypt {
    /// `OSCryptImpl::Init(local_state)` with the profile's `Local State`:
    ///
    /// - a key that is there and this user's is used; when the file does not say
    ///   `audit_enabled`, the key is protected again and stored with it;
    /// - no key, or one DPAPI does not open (another user's, another PC's): a new key is made
    ///   and stored (what the old one encrypted is then unreadable, as under Electron);
    /// - a key that is no text, no base64 or does not start with "DPAPI": no encryption, the file
    ///   is left;
    /// - a file that is not JSON is moved to `Local State.bad` and a new one written;
    /// - a file whose JSON is no object, or whose `os_crypt` is no object, is left as it is: the
    ///   new key is used and not stored (the next start makes another).
    ///
    /// What else the file holds is kept; it is written as Chromium writes it (keys in order).
    /// Each of these is what the launcher's Electron does with the same file
    /// (tests/electron_live.rs).
    pub fn init(user_data: &Path) -> Self {
        let path = user_data.join(LOCAL_STATE);
        let Some(mut prefs) = read_local_state(&path) else {
            // (a file Chromium does not write over)
            return Self { key: new_key() };
        };
        let os_crypt = prefs.get("os_crypt").and_then(Value::as_object);
        let stored = os_crypt.and_then(|os_crypt| os_crypt.get("encrypted_key")).cloned();
        let audit_enabled = os_crypt.and_then(|os_crypt| os_crypt.get("audit_enabled")).and_then(Value::as_bool) == Some(true);
        if let Some(stored) = stored {
            let blob = stored.as_str().and_then(base64_strict).and_then(|bytes| bytes.strip_prefix(DPAPI_KEY_PREFIX).map(<[u8]>::to_vec));
            let Some(blob) = blob else {
                LOG.warn("The profile's encryption key is not one this version reads; sessions are stored without encryption");
                return Self { key: None };
            };
            if let Some(key) = dpapi::unprotect(&blob) {
                if !audit_enabled {
                    if let Some(protected) = dpapi::protect(&key) {
                        store_key(&mut prefs, &protected);
                        write_local_state(&path, &prefs);
                    }
                }
                // (Chromium takes a key of any length and then fails to encrypt with it)
                return Self { key: <[u8; KEY_LENGTH]>::try_from(key.as_slice()).ok() };
            }
        }
        // No key, or DPAPI does not open it: a new one.
        let Some(key) = new_key() else {
            return Self { key: None };
        };
        let Some(protected) = dpapi::protect(&key) else {
            return Self { key: None };
        };
        if store_key(&mut prefs, &protected) {
            write_local_state(&path, &prefs);
        }
        Self { key: Some(key) }
    }

    /// With a key that is given (tests).
    pub fn with_key(key: [u8; KEY_LENGTH]) -> Self {
        Self { key: Some(key) }
    }
}

impl OsCrypt for WindowsOsCrypt {
    fn is_encryption_available(&self) -> bool {
        self.key.is_some()
    }

    fn encrypt_string(&self, plaintext: &[u8]) -> Option<Vec<u8>> {
        let key = self.key.as_ref()?;
        let mut nonce = [0u8; NONCE_LENGTH];
        getrandom::fill(&mut nonce).ok()?;
        Some(win::encrypt(key, &nonce, plaintext))
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Option<Vec<u8>> {
        if !ciphertext.starts_with(super::os_crypt::V10) {
            // From before Chromium 80: the text itself under DPAPI.
            return dpapi::unprotect(ciphertext);
        }
        win::decrypt(self.key.as_ref()?, ciphertext)
    }
}

fn new_key() -> Option<[u8; KEY_LENGTH]> {
    let mut key = [0u8; KEY_LENGTH];
    getrandom::fill(&mut key).ok()?;
    Some(key)
}

/// `os_crypt.encrypted_key` and `os_crypt.audit_enabled`, as `EncryptAndStoreKey` sets them.
/// `false`: they cannot be set, since the file's `os_crypt` is something that is no object.
fn store_key(prefs: &mut Map<String, Value>, protected: &[u8]) -> bool {
    let with_header = [DPAPI_KEY_PREFIX, protected].concat();
    let os_crypt = prefs.entry("os_crypt").or_insert_with(|| Value::Object(Map::new()));
    let Some(os_crypt) = os_crypt.as_object_mut() else {
        return false;
    };
    os_crypt.insert("encrypted_key".to_owned(), Value::String(ppo_ipc::js::base64_encode(&with_header)));
    os_crypt.insert("audit_enabled".to_owned(), Value::Bool(true));
    true
}

/// The file's object; an empty one without a file. A file that is not JSON is moved to `Local
/// State.bad`, as Chromium's JsonPrefStore does. `None`: the file's JSON is no object, which
/// Chromium reads as nothing and does not write over.
fn read_local_state(path: &Path) -> Option<Map<String, Value>> {
    let Ok(bytes) = std::fs::read(path) else {
        return Some(Map::new());
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(prefs)) => Some(prefs),
        Ok(_) => None,
        Err(_) => {
            let mut bad = path.as_os_str().to_owned();
            bad.push(".bad");
            let _ = std::fs::rename(path, bad);
            Some(Map::new())
        }
    }
}

/// Written next to its place and renamed, as Chromium's ImportantFileWriter does. A failure is
/// logged and the key used all the same, as Chromium does (the next start then makes another).
fn write_local_state(path: &Path, prefs: &Map<String, Value>) {
    let mut text = String::new();
    write_chromium_json(&mut text, &Value::Object(prefs.clone()));
    let written = (|| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".ppo.tmp");
        std::fs::write(&tmp, text.as_bytes())?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(err) = written {
        LOG.warn(format!("Could not write the profile's encryption key: {err}"));
    }
}

/// base::JSONWriter as the pref store uses it: no spaces, an object's keys in order of their
/// bytes, `<` and the line separators escaped.
fn write_chromium_json(out: &mut String, value: &Value) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_chromium_string(out, key);
                out.push(':');
                write_chromium_json(out, &map[key]);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_chromium_json(out, item);
            }
            out.push(']');
        }
        Value::String(text) => write_chromium_string(out, text),
        other => out.push_str(&other.to_string()),
    }
}

fn write_chromium_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '<' => out.push_str("\\u003C"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// base::Base64Decode: the whole text is base64 with its padding, and nothing else.
fn base64_strict(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut acc: u32 = 0;
    for (i, &b) in bytes[..bytes.len() - padding].iter().enumerate() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        if i % 4 == 3 {
            out.extend_from_slice(&acc.to_be_bytes()[1..]);
            acc = 0;
        }
    }
    match padding {
        1 => out.extend_from_slice(&(acc << 6).to_be_bytes()[1..3]),
        2 => out.push((acc >> 4) as u8),
        _ => {}
    }
    Some(out)
}

/// The Windows data protection API, as os_crypt_win.cc calls it.
pub mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

    /// CRYPTPROTECT_AUDIT.
    const AUDIT: u32 = 0x10;

    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: on success the API gave `cbData` bytes at `pbData`, to be freed with LocalFree.
        unsafe {
            let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData.cast());
            bytes
        }
    }

    /// `EncryptStringWithDPAPI`: for this Windows user, described as "Chromium", audited.
    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let description: Vec<u16> = "Chromium\0".encode_utf16().collect();
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: `input` points at `data` for the call, which does not write to it; `out` is taken below.
        let ok = unsafe {
            CryptProtectData(&input, description.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), AUDIT, &mut out)
        };
        (ok != 0).then(|| take(out))
    }

    /// `DecryptStringWithDPAPI`.
    pub fn unprotect(blob: &[u8]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: blob.len() as u32, pbData: blob.as_ptr().cast_mut() };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: as in `protect`.
        let ok = unsafe {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut out)
        };
        (ok != 0).then(|| take(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_base64_as_chromium_does() {
        assert_eq!(base64_strict("RFBBUEk=").as_deref(), Some(&b"DPAPI"[..]));
        assert_eq!(base64_strict("RFBBUA==").as_deref(), Some(&b"DPAP"[..]));
        assert_eq!(base64_strict("RFBB").as_deref(), Some(&b"DPA"[..]));
        assert_eq!(base64_strict("").as_deref(), Some(&b""[..]));
        for bad in ["RFBBUEk", "RFBBUEk= ", "RFBB UEk=", "RFBBUEk-", "R===", "=RFB"] {
            assert_eq!(base64_strict(bad), None, "{bad}");
        }
    }

    #[test]
    fn writes_the_file_as_chromium_does() {
        let prefs: Value = serde_json::from_str(r#"{"z":1,"os_crypt":{"encrypted_key":"k","audit_enabled":true},"a":{"b":"<x>","A":[1.5,null]}}"#).unwrap();
        let mut text = String::new();
        write_chromium_json(&mut text, &prefs);
        assert_eq!(text, r#"{"a":{"A":[1.5,null],"b":"\u003Cx>"},"os_crypt":{"audit_enabled":true,"encrypted_key":"k"},"z":1}"#);
    }

    #[test]
    fn dpapi_opens_what_it_protected() {
        let blob = dpapi::protect(b"a key").unwrap();
        assert_eq!(dpapi::unprotect(&blob).as_deref(), Some(&b"a key"[..]));
        assert_eq!(dpapi::unprotect(b"not a blob"), None);
    }
}
