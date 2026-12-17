//! The page's localStorage as earlier launcher versions left it in the profile, handed to the page
//! at its first start on that profile (`takeLegacyLocalStorage`).
//!
//! The page keeps its state (panes, tabs, what it has shown: keys such as `SIDEBAR`,
//! `OTHER_GAMES_ORDER`, `SPECTATE_SORT`) in the localStorage of `app://launcher`, the only storage
//! it uses (no cookies, IndexedDB, sessionStorage or caches). Earlier launcher versions ran the page
//! in Chromium, which kept it in `<userData>/Local Storage/leveldb`; the web view keeps it in its
//! own profile (WebView2: `<userData>/webview/EBWebView/Default/Local Storage/leveldb`), empty at
//! its first start. The page's API (src/main/preload.ts, built into the bridge) asks
//! `takeLegacyLocalStorage` once, at app://launcher, before any page script, and writes what it gets
//! into its localStorage if that is still empty. This answers it with:
//!
//! - once per web view profile: the `app://launcher` entries of the profile's Chromium LevelDB,
//!   read without opening it as a database (leveldb.rs: no lock, nothing written, so an earlier
//!   launcher version may still be running on it). Done when `<userData>/webview/` has the marker
//!   file [`MARKER`]. A player who deletes `webview/` gets those entries again.
//! - while the Settings' `rendererStorageMoved` is not set (a profile of a launcher version that
//!   served its page from file://): the `file://` page's entries, from the same LevelDB, with their
//!   log line, and the setting set afterwards. They are handed over only when there are no
//!   app://launcher entries: those would be what the player last saw.
//!
//! A read that fails, or takes more than 5 s, hands over `null`, logs a warning and still counts as
//! done (both markers are set), so a damaged profile never stops the launcher from starting. The
//! answer is given once per run: a later load of the page (or another window) gets `null`.

use ppo_common::fs_stat::PathStat as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

const LOG: ppo_core::Scope = ppo_core::Scope::new("app_scheme");

/// The file whose presence says this web view profile has had the Chromium profile's entries.
/// It lives in the web view's own folder, so a web view profile that is deleted is filled again.
/// (Its name is fixed: profiles have it.)
pub const MARKER: &str = "electron-local-storage-moved";

/// How long the read may take.
const READ_TIMEOUT: Duration = Duration::from_millis(5000);

/// Chromium's origin keys: what `app://launcher` and file:// pages are stored under.
const APP_ORIGIN: &str = "app://launcher";
const FILE_ORIGIN: &str = "file://";

/// What the next `takeLegacyLocalStorage` hands over, and what it marks as done.
#[derive(Debug, Clone, PartialEq)]
pub struct HandOver {
    /// `null` (nothing to give, or the read failed) or the `[key, value]` pairs.
    pub entries: Option<Vec<(String, String)>>,
    /// Write [`MARKER`] once handed over.
    pub mark_web_view: bool,
    /// Set `rendererStorageMoved` once handed over.
    pub mark_setting: bool,
}

static PENDING: Mutex<Option<HandOver>> = Mutex::new(None);

/// The read's log lines, written when the page takes the entries, so that they come after the URL
/// scheme's line and before the page's first line in main.log, and the page's console gets them
/// too (the log's `ipc` transport): the read itself ends before the window exists.
static PENDING_LINES: Mutex<Vec<(log::Level, String)>> = Mutex::new(Vec::new());

fn log_line(level: log::Level, text: String) {
    match level {
        log::Level::Warn => LOG.warn(text),
        log::Level::Debug => LOG.debug(text),
        _ => LOG.info(text),
    }
}

/// The localStorage folder of the profile's Chromium storage.
pub fn chromium_storage_dir(user_data: &Path) -> PathBuf {
    user_data.join("Local Storage").join("leveldb")
}

fn marker_path(user_data: &Path) -> PathBuf {
    user_data.join("webview").join(MARKER)
}

/// Before the main window's page loads: reads the old entries unless every
/// move is done already, or a hand-over is still waiting to be taken.
pub async fn start(user_data: &Path, renderer_storage_moved: bool) {
    if PENDING.lock().unwrap().is_some() {
        return;
    }
    let web_view_moved = marker_path(user_data).fs_exists();
    if web_view_moved && renderer_storage_moved {
        return;
    }
    let dir = chromium_storage_dir(user_data);
    let read = tokio::time::timeout(READ_TIMEOUT, tokio::task::spawn_blocking(move || read_origins(&dir)));
    let origins = match read.await {
        Ok(Ok(Ok(origins))) => Ok(origins),
        Ok(Ok(Err(err))) => Err(format!("Error: {err}")),
        Ok(Err(err)) => Err(format!("Error: {err}")),
        Err(_) => Err(format!("Error: no answer in {} ms", READ_TIMEOUT.as_millis())),
    };
    let mut lines = Vec::new();
    let hand_over = decide(origins, web_view_moved, renderer_storage_moved, &mut |level, text| lines.push((level, text)));
    *PENDING_LINES.lock().unwrap() = lines;
    *PENDING.lock().unwrap() = Some(hand_over);
}

/// The entries of both origins, each in the database's key order.
pub struct Origins {
    pub app: Vec<(String, String)>,
    pub file: Vec<(String, String)>,
}

pub fn read_origins(dir: &Path) -> Result<Origins, crate::leveldb::Error> {
    let all = crate::leveldb::read_all(dir)?;
    Ok(Origins { app: origin_entries(&all, APP_ORIGIN), file: origin_entries(&all, FILE_ORIGIN) })
}

/// What to hand over, and the log lines of the decision, from what was read.
pub fn decide(
    origins: Result<Origins, String>,
    web_view_moved: bool,
    renderer_storage_moved: bool,
    log: &mut dyn FnMut(log::Level, String),
) -> HandOver {
    let mark_web_view = !web_view_moved;
    let mark_setting = !renderer_storage_moved;
    let origins = match origins {
        Ok(origins) => origins,
        Err(err) => {
            // A failed read hands over `null` and still counts as moved.
            if !renderer_storage_moved {
                log(log::Level::Warn, format!("Could not read the file:// page's localStorage: {err}"));
            } else {
                log(log::Level::Warn, format!("Could not read the profile's Chromium localStorage: {err}"));
            }
            return HandOver { entries: None, mark_web_view, mark_setting };
        }
    };
    let mut entries = None;
    if !web_view_moved {
        // At debug level, below every level main.log is written at (info in test mode and
        // development, else warn): on the console of a run from the checkout only.
        log(log::Level::Debug, format!("Moving {} localStorage entries from the profile's Chromium storage", origins.app.len()));
        entries = Some(origins.app);
    }
    if !renderer_storage_moved {
        log(log::Level::Info, format!("Moving {} localStorage entries from file:// to {}", origins.file.len(), crate::window::app_scheme_url("")));
        // Only into an empty app:// storage: app:// entries are what the player last saw.
        if entries.as_ref().is_none_or(|app| app.is_empty()) {
            entries = Some(origins.file);
        }
    }
    HandOver { entries, mark_web_view, mark_setting }
}

/// The preload's `takeLegacyLocalStorage` (a synchronous call): the entries once, then `null`.
pub fn take(user_data: &Path) -> Value {
    let Some(hand_over) = PENDING.lock().unwrap().take() else {
        return Value::Null;
    };
    for (level, text) in std::mem::take(&mut *PENDING_LINES.lock().unwrap()) {
        log_line(level, text);
    }
    let answer = match &hand_over.entries {
        Some(list) => Value::Array(list.iter().map(|(k, v)| Value::Array(vec![Value::String(k.clone()), Value::String(v.clone())])).collect()),
        None => Value::Null,
    };
    if hand_over.mark_web_view {
        let marker = marker_path(user_data);
        let written = marker.parent().map_or(Ok(()), ppo_common::fs_stat::create_dir_all).and_then(|()| std::fs::write(&marker, b""));
        if let Err(err) = written {
            LOG.warn(format!("Could not mark the localStorage as moved: {err}"));
        }
    }
    if hand_over.mark_setting {
        // `rendererStorageMoved` set, after the answer.
        if let Some((_, host)) = crate::window::app() {
            let host = host.clone();
            tauri::async_runtime::spawn(async move { host.update_setting("rendererStorageMoved", Value::Bool(true)).await });
        }
    }
    answer
}

/// Chromium's localStorage layout (components/services/storage/dom_storage/local_storage_impl.cc):
/// `_<origin>\0<key>` holds a value, keys and values each a one-byte format then the text
/// (0 = UTF-16LE, 1 = Latin-1). `META:`, `METAACCESS:` and `VERSION` hold no entries.
fn origin_entries(all: &std::collections::BTreeMap<Vec<u8>, Vec<u8>>, origin: &str) -> Vec<(String, String)> {
    let mut prefix = Vec::with_capacity(origin.len() + 2);
    prefix.push(b'_');
    prefix.extend_from_slice(origin.as_bytes());
    prefix.push(0);
    all.range(prefix.clone()..)
        .take_while(|(key, _)| key.starts_with(&prefix))
        .filter_map(|(key, value)| Some((decode(&key[prefix.len()..])?, decode(value)?)))
        .collect()
}

/// A stored key or value as text. `None` for bytes Chromium would not read as one (it drops those).
pub fn decode(bytes: &[u8]) -> Option<String> {
    let (&format, text) = bytes.split_first()?;
    match format {
        0 => {
            if text.len() % 2 != 0 {
                return None;
            }
            let units: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&units))
        }
        1 => Some(text.iter().map(|&b| char::from(b)).collect()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy_local_storage").join(name)
    }

    /// expected.json: what the page read back from that storage in Chromium, per origin, as
    /// `Object.entries` pairs (recorded with the fixture).
    fn expected(name: &str) -> BTreeMap<String, BTreeMap<String, String>> {
        let text = std::fs::read_to_string(fixture(name).join("expected.json")).unwrap();
        let value: BTreeMap<String, Vec<(String, String)>> = serde_json::from_str(&text).unwrap();
        value.into_iter().map(|(origin, pairs)| (origin, pairs.into_iter().collect())).collect()
    }

    fn check_fixture(name: &str) {
        let want = expected(name);
        let got = read_origins(&fixture(name).join("leveldb")).unwrap();
        let app: BTreeMap<_, _> = got.app.iter().cloned().collect();
        let file: BTreeMap<_, _> = got.file.iter().cloned().collect();
        assert_eq!(app.len(), got.app.len(), "a key twice");
        assert_eq!(app, want[APP_ORIGIN], "{name}: app://launcher");
        assert_eq!(file, want[FILE_ORIGIN], "{name}: file://");
    }

    #[test]
    fn a_profile_ended_cleanly_reads_as_the_page_read_it() {
        check_fixture("clean");
    }

    #[test]
    fn a_profile_ended_without_a_quit_reads_as_the_page_read_it() {
        check_fixture("crashed");
    }

    #[test]
    fn a_profile_whose_only_run_ended_without_a_quit_reads_from_its_log() {
        assert!(!fixture("crashed_first").join("leveldb").read_dir().unwrap().any(|f| f.unwrap().file_name().to_string_lossy().ends_with(".ldb")));
        check_fixture("crashed_first");
    }

    #[test]
    fn the_fixtures_hold_every_kind_of_text() {
        let want = expected("clean");
        let app = &want[APP_ORIGIN];
        assert_eq!(app[""], "the empty key");
        assert_eq!(app["empty"], "");
        assert_eq!(app["nul"], "a\u{0}b");
        assert_eq!(app["ключ"], "значение");
        assert!(app["long"].len() > 65536);
        assert!(app["longWide"].encode_utf16().count() > 32768);
        assert!(app["json"].contains('🎉'));
        assert!(!app.contains_key("toRemove1"));
        assert_eq!(app["toOverwrite"], "new value 🎉");
        assert!(!want[FILE_ORIGIN].contains_key("language"));
        // The second run's changes of the first run's table are in the log.
        let names: Vec<String> = fixture("clean").join("leveldb").read_dir().unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().any(|n| n.ends_with(".ldb")) && names.iter().any(|n| n.ends_with(".log")), "{names:?}");
        // The table holds the first run's 70,001-character "long" and more in fewer bytes: its
        // blocks are snappy-compressed.
        assert!(std::fs::metadata(fixture("clean").join("leveldb/000003.ldb")).unwrap().len() < 70_000);
    }

    /// A copy of a fixture's folder, in the system's temp folder, removed when dropped.
    struct Copy(PathBuf);
    impl Drop for Copy {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn copy_of(name: &str, tag: &str) -> Copy {
        let dest = std::env::temp_dir().join(format!("ppo-legacy-storage-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).unwrap();
        for item in fixture(name).join("leveldb").read_dir().unwrap() {
            let item = item.unwrap();
            std::fs::copy(item.path(), dest.join(item.file_name())).unwrap();
        }
        Copy(dest)
    }

    #[test]
    fn a_log_cut_anywhere_reads_without_failing_and_keeps_whole_batches() {
        // The process was ended in the middle of a write: the log ends torn. Each cut reads, and
        // gives either the table's values or the whole of a batch, never part of one.
        let copy = copy_of("crashed", "torn");
        let log = copy.0.join("000004.log");
        let whole = std::fs::read(&log).unwrap();
        let full = read_origins(&copy.0).unwrap().app;
        std::fs::write(&log, b"").unwrap();
        let table_only = read_origins(&copy.0).unwrap().app;
        assert_ne!(full, table_only);
        let old: BTreeMap<_, _> = table_only.iter().cloned().collect();
        let new: BTreeMap<_, _> = full.iter().cloned().collect();
        for cut in (0..whole.len()).step_by(997).chain([whole.len() - 1, 7, 6]) {
            std::fs::write(&log, &whole[..cut]).unwrap();
            let got = read_origins(&copy.0).unwrap().app;
            // Never a value that is neither the old nor the new one.
            for (k, v) in &got {
                assert!(old.get(k) == Some(v) || new.get(k) == Some(v), "cut {cut}: {k}");
            }
        }
    }

    #[test]
    fn a_damaged_log_record_is_skipped() {
        let copy = copy_of("crashed_first", "damaged");
        let log = copy.0.join("000003.log");
        let mut bytes = std::fs::read(&log).unwrap();
        let last = bytes.len() - 3;
        bytes[last] ^= 0xff;
        std::fs::write(&log, &bytes).unwrap();
        // Reads; the damaged record (the last batch) is not taken.
        let got = read_origins(&copy.0).unwrap();
        let whole = expected("crashed_first");
        let app: BTreeMap<_, _> = got.app.into_iter().collect();
        assert_ne!(app, whole[APP_ORIGIN]);
    }

    #[test]
    fn a_table_listed_by_the_manifest_that_is_missing_is_an_error() {
        let copy = copy_of("clean", "missing");
        std::fs::remove_file(copy.0.join("000003.ldb")).unwrap();
        assert!(read_origins(&copy.0).is_err());
    }

    #[test]
    fn a_damaged_table_is_an_error() {
        let copy = copy_of("clean", "badtable");
        let table = copy.0.join("000003.ldb");
        let mut bytes = std::fs::read(&table).unwrap();
        bytes[100] ^= 0xff;
        std::fs::write(&table, &bytes).unwrap();
        assert!(read_origins(&copy.0).is_err());
    }

    #[test]
    fn logs_older_than_the_manifests_log_number_are_not_read() {
        // A leftover log (leveldb deletes it after the table is written; a crash can leave it).
        let copy = copy_of("clean", "oldlog");
        std::fs::copy(fixture("crashed_first").join("leveldb/000003.log"), copy.0.join("000002.log")).unwrap();
        let got: BTreeMap<_, _> = read_origins(&copy.0).unwrap().app.into_iter().collect();
        assert_eq!(got, expected("clean")[APP_ORIGIN]);
    }

    #[test]
    fn keys_and_values_decode_from_both_formats() {
        assert_eq!(decode(&[1, b'a', 0xe9, 0xff]).as_deref(), Some("aéÿ"));
        assert_eq!(decode(&[0, 0x3c, 0xd8, 0x89, 0xdf]).as_deref(), Some("🎉"));
        // A lone surrogate (JavaScript allows it; Rust text does not) becomes U+FFFD.
        assert_eq!(decode(&[0, 0x00, 0xd8, 0x41, 0x00]).as_deref(), Some("\u{fffd}A"));
        assert_eq!(decode(&[1]).as_deref(), Some(""));
        assert_eq!(decode(&[0, 0x41]), None);
        assert_eq!(decode(&[2, 0x41]), None);
        assert_eq!(decode(&[]), None);
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn run(origins: Result<Origins, String>, web_view_moved: bool, moved: bool) -> (HandOver, Vec<String>) {
        let mut lines = Vec::new();
        let h = decide(origins, web_view_moved, moved, &mut |level, text| lines.push(format!("{level} {text}")));
        (h, lines)
    }

    #[test]
    fn the_first_start_hands_over_the_chromium_profiles_entries() {
        let (h, lines) = run(Ok(Origins { app: pairs(&[("SIDEBAR", "x")]), file: pairs(&[("old", "y")]) }), false, true);
        assert_eq!(h, HandOver { entries: Some(pairs(&[("SIDEBAR", "x")])), mark_web_view: true, mark_setting: false });
        assert_eq!(lines, ["DEBUG Moving 1 localStorage entries from the profile's Chromium storage"]);
        // A Chromium profile with no entries: an empty list, and the move is done.
        let (h, _) = run(Ok(Origins { app: vec![], file: vec![] }), false, true);
        assert_eq!(h.entries, Some(vec![]));
    }

    #[test]
    fn a_profile_from_before_app_scheme_hands_over_the_file_pages_entries() {
        let (h, lines) = run(Ok(Origins { app: vec![], file: pairs(&[("language", "fr")]) }), false, false);
        assert_eq!(h, HandOver { entries: Some(pairs(&[("language", "fr")])), mark_web_view: true, mark_setting: true });
        assert_eq!(
            lines,
            [
                "DEBUG Moving 0 localStorage entries from the profile's Chromium storage",
                "INFO Moving 1 localStorage entries from file:// to app://launcher/"
            ]
        );
        // The app:// storage has entries: the player last saw those, not file://'s.
        let (h, _) = run(Ok(Origins { app: pairs(&[("a", "1")]), file: pairs(&[("language", "fr")]) }), false, false);
        assert_eq!(h.entries, Some(pairs(&[("a", "1")])));
        // The web view had its move: only file://'s (the preload writes them if its storage is empty).
        let (h, lines) = run(Ok(Origins { app: pairs(&[("a", "1")]), file: pairs(&[("language", "fr")]) }), true, false);
        assert_eq!(h, HandOver { entries: Some(pairs(&[("language", "fr")])), mark_web_view: false, mark_setting: true });
        assert_eq!(lines, ["INFO Moving 1 localStorage entries from file:// to app://launcher/"]);
    }

    #[test]
    fn a_failed_read_hands_over_null_and_counts_as_done() {
        let (h, lines) = run(Err("Error: no answer in 5000 ms".into()), false, false);
        assert_eq!(h, HandOver { entries: None, mark_web_view: true, mark_setting: true });
        assert_eq!(lines, ["WARN Could not read the file:// page's localStorage: Error: no answer in 5000 ms"]);
        let (h, lines) = run(Err("Error: block checksum mismatch".into()), false, true);
        assert_eq!(h, HandOver { entries: None, mark_web_view: true, mark_setting: false });
        assert_eq!(lines, ["WARN Could not read the profile's Chromium localStorage: Error: block checksum mismatch"]);
    }

    #[test]
    fn take_answers_once_and_writes_the_marker() {
        let root = std::env::temp_dir().join(format!("ppo-legacy-take-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        *PENDING.lock().unwrap() = Some(HandOver { entries: Some(pairs(&[("k", "v")])), mark_web_view: true, mark_setting: false });
        ppo_common::assert_json_eq!(take(&root), serde_json::json!([["k", "v"]]));
        assert!(root.join("webview").join(MARKER).is_file());
        ppo_common::assert_json_eq!(take(&root), Value::Null);
        // A start after the move with the setting set reads nothing and hands nothing.
        tauri::async_runtime::block_on(start(&root, true));
        assert!(PENDING.lock().unwrap().is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
