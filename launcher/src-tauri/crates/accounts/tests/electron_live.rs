//! The stored sessions beside the launcher's real Electron (its `safeStorage`), on Windows:
//! Electron runs tests/golden/safe_storage.probe.js with its profile in the build's scratch
//! folder, and this crate's [`SafeStorage`] works on the same folder. Skipped (with a line on
//! stderr) where the launcher's Electron is not installed.

#![cfg(windows)]

use ppo_accounts::safe_storage::SafeStorage;
use ppo_accounts::session_store::{Cipher, SessionStore};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP_NAME: &str = "Brawl Online-dev";

/// One Electron at a time.
static ONE: Mutex<()> = Mutex::new(());

fn electron() -> Option<PathBuf> {
    let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../node_modules/electron/dist/electron.exe");
    if !exe.is_file() {
        eprintln!("skipped: no Electron at {}", exe.display());
        return None;
    }
    Some(exe)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-accounts-electron").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// A profile folder (`userData`) of this scratch.
    fn profile(&self, name: &str) -> PathBuf {
        let dir = self.0.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the probe in `profile` and gives what it wrote.
fn probe(electron: &Path, profile: &Path, mode: &str) -> Value {
    let out = profile.with_extension(format!("{mode}.json"));
    let _ = std::fs::remove_file(&out);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/safe_storage.probe.js");
    let mut child = Command::new(electron)
        .arg(&script)
        .arg(profile)
        .arg(mode)
        .arg(&out)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Electron starts");
    let began = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if began.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("Electron did not end in 60 s ({mode} in {})", profile.display());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    serde_json::from_slice(&std::fs::read(&out).expect("the probe wrote its answer")).unwrap()
}

fn store(profile: &Path) -> (SafeStorage, SessionStore) {
    let storage = SafeStorage::for_app(APP_NAME, profile);
    let sessions = SessionStore::new(profile.join("sessions.json"), Some(Arc::new(storage.clone())));
    (storage, sessions)
}

fn local_state(profile: &Path) -> Option<String> {
    std::fs::read_to_string(profile.join("Local State")).ok()
}

fn texts(out: &Value) -> Vec<String> {
    out["texts"].as_array().unwrap().iter().map(|text| text.as_str().unwrap().to_owned()).collect()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

fn unbase64(text: &str) -> Vec<u8> {
    // (the session store's own reading of a stored token)
    let file = format!(r#"{{"version":1,"sessions":{{"x":"enc:{text}"}}}}"#);
    struct Raw(Mutex<Vec<u8>>);
    impl Cipher for Raw {
        fn is_encryption_available(&self) -> bool {
            true
        }
        fn encrypt_string(&self, _: &str) -> Result<Vec<u8>, String> {
            Err(String::new())
        }
        fn decrypt_string(&self, encrypted: &[u8]) -> Result<String, String> {
            *self.0.lock().unwrap() = encrypted.to_vec();
            Ok(String::new())
        }
    }
    let dir = Scratch::new("unbase64");
    let path = dir.0.join("s.json");
    std::fs::write(&path, file).unwrap();
    let raw = Arc::new(Raw(Mutex::new(Vec::new())));
    let sessions = SessionStore::new(&path, Some(raw.clone()));
    runtime().block_on(sessions.get("x"));
    let bytes = raw.0.lock().unwrap().clone();
    bytes
}

#[test]
fn each_reads_the_sessions_the_other_stored_in_electrons_profile() {
    let Some(electron) = electron() else { return };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("electron-first");
    let profile = scratch.profile("userData");

    // Electron makes the profile's key and stores eight sessions.
    let wrote = probe(&electron, &profile, "write");
    assert_eq!(wrote["available"], true);
    assert_eq!(wrote["availableBeforeReady"]["value"], false);
    let key_file = local_state(&profile).expect("Electron wrote Local State");
    let texts = texts(&wrote);
    assert_eq!(texts.len(), 8);

    // This reads them, and leaves the key's file as it is.
    let (storage, sessions) = store(&profile);
    assert!(storage.is_encryption_available());
    let rt = runtime();
    for (i, text) in texts.iter().enumerate() {
        assert_eq!(rt.block_on(sessions.get(&format!("uid-{i}"))).as_deref(), Some(text.as_str()), "uid-{i}");
    }
    assert_eq!(local_state(&profile).as_deref(), Some(key_file.as_str()));

    // What safeStorage says to bytes that are not its own, said the same here.
    let own = unbase64(wrote["encrypted"][0].as_str().unwrap());
    let said = |bytes: &[u8]| match storage.decrypt_string(bytes) {
        Ok(text) => serde_json::json!({ "value": text }),
        Err(message) => serde_json::json!({ "error": format!("Error: {message}") }),
    };
    let errors = &wrote["errors"];
    let mut changed = own.clone();
    *changed.last_mut().unwrap() ^= 1;
    ppo_common::assert_json_eq!(said(&[]), errors["decryptEmpty"]);
    ppo_common::assert_json_eq!(said(b"tok-1"), errors["decryptNoPrefix"]);
    ppo_common::assert_json_eq!(said(&[b"v11", &own[3..]].concat()), errors["decryptV11"]);
    ppo_common::assert_json_eq!(said(&changed), errors["decryptChanged"]);
    ppo_common::assert_json_eq!(said(&own[..own.len() - 1]), errors["decryptCut"]);
    ppo_common::assert_json_eq!(said(&own[..15]), errors["decryptNonceOnly"]);
    ppo_common::assert_json_eq!(said(&own[..31]), errors["decryptNonceAndTagOfNothing"]);
    assert_eq!(errors["decryptNoPrefix"]["error"], "Error: Error while decrypting the ciphertext provided to safeStorage.decryptString. Ciphertext does not appear to be encrypted.");
    assert_eq!(errors["decryptChanged"]["error"], "Error: Error while decrypting the ciphertext provided to safeStorage.decryptString.");
    // The session store's own message for a token that is no text is Electron's.
    assert_eq!(errors["encryptUndefined"]["error"], "TypeError: Error processing argument at index 0, conversion failure from undefined");
    assert_eq!(errors["encryptNull"]["error"], "TypeError: Error processing argument at index 0, conversion failure from null");
    assert_eq!(errors["encryptNumber"]["error"], "TypeError: Error processing argument at index 0, conversion failure from ");
    let no_text = |token: ppo_accounts::Js| rt.block_on(sessions.set_js("no-text", &token)).unwrap_err();
    assert_eq!(format!("TypeError: {}", no_text(ppo_accounts::Js::UNDEFINED)), errors["encryptUndefined"]["error"].as_str().unwrap());
    assert_eq!(format!("TypeError: {}", no_text(ppo_accounts::Js::null())), errors["encryptNull"]["error"].as_str().unwrap());
    assert_eq!(format!("TypeError: {}", no_text(ppo_accounts::Js::of(5))), errors["encryptNumber"]["error"].as_str().unwrap());

    // This stores eight more beside them; Electron reads all sixteen.
    for (i, text) in texts.iter().enumerate() {
        rt.block_on(sessions.set(&format!("rust-{i}"), text)).unwrap();
    }
    let file = std::fs::read_to_string(profile.join("sessions.json")).unwrap();
    assert!(!file.contains("q7Jd0mYw3vX1kZ8sB5nR2tL9cF4hG6pA_-"));
    let read = probe(&electron, &profile, "read");
    assert_eq!(read["available"], true);
    assert_eq!(read["sessions"].as_object().unwrap().len(), 16);
    for (i, text) in texts.iter().enumerate() {
        assert_eq!(read["sessions"][format!("uid-{i}")], text.as_str(), "uid-{i}");
        assert_eq!(read["sessions"][format!("rust-{i}")], text.as_str(), "rust-{i}");
    }
    assert_eq!(local_state(&profile).as_deref(), Some(key_file.as_str()));
}

#[test]
fn electron_reads_the_sessions_of_a_profile_this_made_first_and_keeps_its_key() {
    let Some(electron) = electron() else { return };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("rust-first");
    let profile = scratch.0.join("userData");
    assert!(!profile.exists());

    // A new profile: this makes the key, in the file and form Chromium keeps it in.
    let (storage, sessions) = store(&profile);
    assert!(storage.is_encryption_available());
    let key_file = local_state(&profile).expect("Local State is written");
    let (head, tail) = (r#"{"os_crypt":{"audit_enabled":true,"encrypted_key":""#, r#""}}"#);
    assert!(key_file.starts_with(head) && key_file.ends_with(tail), "{key_file}");
    let stored = unbase64(&key_file[head.len()..key_file.len() - tail.len()]);
    assert_eq!(&stored[..5], b"DPAPI");
    // CryptProtectData's blob: flags CRYPTPROTECT_AUDIT, described as "Chromium".
    let blob = &stored[5..];
    assert_eq!(&blob[..4], &[1, 0, 0, 0]);
    assert_eq!(&blob[40..44], &[0x10, 0, 0, 0]);
    assert_eq!(&blob[44..48], &[18, 0, 0, 0]);
    let description: Vec<u8> = "Chromium\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(&blob[48..66], &description[..]);

    let rt = runtime();
    let texts = ["tok-1", "", "a", "0123456789abcdef", "héllo ネコ \u{1f600}", &"x".repeat(1000)];
    for (i, text) in texts.iter().enumerate() {
        rt.block_on(sessions.set(&format!("rust-{i}"), text)).unwrap();
    }

    // Electron, started in it afterwards, reads them and leaves the key as it is.
    let read = probe(&electron, &profile, "read");
    assert_eq!(read["available"], true);
    for (i, text) in texts.iter().enumerate() {
        assert_eq!(read["sessions"][format!("rust-{i}")], *text, "rust-{i}");
    }
    assert_eq!(local_state(&profile).as_deref(), Some(key_file.as_str()));

    // What Electron stores there next is under the same key: a new start of this reads it.
    let wrote = probe(&electron, &profile, "write");
    assert_eq!(local_state(&profile).as_deref(), Some(key_file.as_str()));
    let (_, sessions) = store(&profile);
    for (i, text) in self::texts(&wrote).iter().enumerate() {
        assert_eq!(rt.block_on(sessions.get(&format!("uid-{i}"))).as_deref(), Some(text.as_str()), "uid-{i}");
    }
}

/// `Local State` with the key's text replaced: "<the key>" when it is `key`, "<another key>" else.
fn shape(profile: &Path, key: &str) -> String {
    let Some(text) = local_state(profile) else {
        return "(no file)".to_owned();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return text;
    };
    match value["os_crypt"]["encrypted_key"].as_str() {
        Some(now) if now == key => text.replace(now, "<the key>"),
        Some(now) if now.len() > 100 => text.replace(now, "<another key>"),
        _ => text,
    }
}

#[test]
fn a_local_state_of_any_kind_is_treated_as_electron_treats_it() {
    let Some(electron) = electron() else { return };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("local-state");
    let rt = runtime();

    // A key of this Windows user, and a token under it.
    let made = scratch.profile("made");
    let (storage, _) = store(&made);
    let token = storage.encrypt_string("tok-1").unwrap();
    let file = local_state(&made).unwrap();
    let key = serde_json::from_str::<Value>(&file).unwrap()["os_crypt"]["encrypted_key"].as_str().unwrap().to_owned();
    let garbage = ppo_ipc::js::base64_encode(b"DPAPInot a blob of the data protection API at all");
    let not_dpapi = ppo_ipc::js::base64_encode(b"a key of some other kind");

    let cases: Vec<(&str, Option<String>)> = vec![
        ("no file", None),
        ("the key", Some(file.clone())),
        ("the key without audit_enabled", Some(format!(r#"{{"os_crypt":{{"encrypted_key":"{key}"}}}}"#))),
        ("the key with audit_enabled false", Some(format!(r#"{{"os_crypt":{{"audit_enabled":false,"encrypted_key":"{key}"}}}}"#))),
        ("a key the API does not open", Some(format!(r#"{{"os_crypt":{{"audit_enabled":true,"encrypted_key":"{garbage}"}}}}"#))),
        ("a key of another kind", Some(format!(r#"{{"os_crypt":{{"audit_enabled":true,"encrypted_key":"{not_dpapi}"}}}}"#))),
        ("a key that is no base64", Some(r#"{"os_crypt":{"audit_enabled":true,"encrypted_key":"***"}}"#.to_owned())),
        ("an empty key", Some(r#"{"os_crypt":{"audit_enabled":true,"encrypted_key":""}}"#.to_owned())),
        ("a key that is a number", Some(r#"{"os_crypt":{"audit_enabled":true,"encrypted_key":5}}"#.to_owned())),
        ("os_crypt that is no object", Some(r#"{"os_crypt":"x"}"#.to_owned())),
        ("other settings and no key", Some(r#"{"zeta":{"b":1,"a":[1,2,{"y":null,"x":"<é>"}]},"alpha":true}"#.to_owned())),
        ("other settings beside the key", Some(format!(r#"{{"zeta":1.5,"os_crypt":{{"encrypted_key":"{key}","audit_enabled":true,"more":"kept"}},"alpha":"a"}}"#))),
        ("an empty object", Some("{}".to_owned())),
        ("a list", Some("[1,2]".to_owned())),
        ("not JSON", Some("{ this is not JSON".to_owned())),
        ("an empty file", Some(String::new())),
    ];
    let mut differ = Vec::new();
    for (i, (name, state)) in cases.iter().enumerate() {
        let (theirs, ours) = (scratch.profile(&format!("electron-{i}")), scratch.profile(&format!("rust-{i}")));
        for profile in [&theirs, &ours] {
            if let Some(state) = state {
                std::fs::write(profile.join("Local State"), state).unwrap();
            }
            std::fs::write(profile.join("sessions.json"), format!(
                r#"{{"version":1,"sessions":{{"t":"enc:{}"}}}}"#,
                ppo_ipc::js::base64_encode(&token)
            )).unwrap();
        }
        let read = probe(&electron, &theirs, "read");
        let (storage, sessions) = store(&ours);
        // Whether there is encryption, whether the token under the first key is still read, and the files left.
        let electron_says = (
            read["available"] == true,
            read["sessions"]["t"].as_str().map(str::to_owned),
            shape(&theirs, &key),
            theirs.join("Local State.bad").exists(),
        );
        let rust_says = (
            storage.is_encryption_available(),
            rt.block_on(sessions.get("t")),
            shape(&ours, &key),
            ours.join("Local State.bad").exists(),
        );
        if electron_says != rust_says {
            differ.push(format!("{name}:\n  Electron {electron_says:?}\n  Rust     {rust_says:?}"));
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}
