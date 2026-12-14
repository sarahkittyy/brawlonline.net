//! main/logs_archive.test.ts, case by case, and tests/golden/logs_archive.json (made from the
//! TypeScript by logs_archive.golden.ts).

mod common;

use common::Scratch;
use ppo_main::logs_archive::{
    dolphin_user_files, emissary_files, folder_files, local_fields, logs_archive_buffer, logs_archive_buffer_with, mac_crash_reports,
    redact_dolphin_ini, write_logs_archive, write_logs_archive_with, ArchiveFile, ArchiveSource, ZipEnv, MAX_ARCHIVED_FILE_BYTES,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

/// One entry of a zip, from its central directory, with its compressed data.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    name: String,
    made_by: u16,
    needed: u16,
    flags: u16,
    method: u16,
    time: u16,
    date: u16,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    extra: Vec<u8>,
    attributes: u32,
    offset: u32,
    local_flags: u16,
    compressed: Vec<u8>,
}

impl Entry {
    fn data(&self) -> Vec<u8> {
        let mut out = Vec::new();
        flate2::read::DeflateDecoder::new(&self.compressed[..]).read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), self.uncompressed_size as usize);
        assert_eq!(crc32fast::hash(&out), self.crc32);
        out
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn entries(zip: &[u8]) -> Vec<Entry> {
    let end = zip.len() - 22;
    assert_eq!(u32_at(zip, end), 0x0605_4b50);
    let count = u16_at(zip, end + 10) as usize;
    let mut at = u32_at(zip, end + 16) as usize;
    assert_eq!(at + u32_at(zip, end + 12) as usize, end);
    let mut out = Vec::new();
    for _ in 0..count {
        assert_eq!(u32_at(zip, at), 0x0201_4b50);
        let (name_len, extra_len) = (u16_at(zip, at + 28) as usize, u16_at(zip, at + 30) as usize);
        let offset = u32_at(zip, at + 42);
        let local = offset as usize;
        assert_eq!(u32_at(zip, local), 0x0403_4b50);
        let data = local + 30 + u16_at(zip, local + 26) as usize + u16_at(zip, local + 28) as usize;
        let compressed_size = u32_at(zip, at + 20);
        out.push(Entry {
            name: String::from_utf8(zip[at + 46..at + 46 + name_len].to_vec()).unwrap(),
            made_by: u16_at(zip, at + 4),
            needed: u16_at(zip, at + 6),
            flags: u16_at(zip, at + 8),
            method: u16_at(zip, at + 10),
            time: u16_at(zip, at + 12),
            date: u16_at(zip, at + 14),
            crc32: u32_at(zip, at + 16),
            compressed_size,
            uncompressed_size: u32_at(zip, at + 24),
            extra: zip[at + 46 + name_len..at + 46 + name_len + extra_len].to_vec(),
            attributes: u32_at(zip, at + 38),
            offset,
            local_flags: u16_at(zip, local + 6),
            compressed: zip[data..data + compressed_size as usize].to_vec(),
        });
        at += 46 + name_len + extra_len + u16_at(zip, at + 32) as usize;
    }
    assert_eq!(at, end);
    out
}

/// The original test's `readZip`: each entry's text by its name.
fn read_zip(path: &str) -> BTreeMap<String, String> {
    entries(&std::fs::read(path).unwrap()).iter().map(|e| (e.name.clone(), String::from_utf8(e.data()).unwrap())).collect()
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn at(path: String) -> ArchiveSource {
    ArchiveSource::Path(path)
}

fn file(name: &str, source: ArchiveSource) -> ArchiveFile {
    ArchiveFile { name: name.to_string(), source }
}

fn text(name: &str, text: &str) -> ArchiveFile {
    file(name, ArchiveSource::Text(text.to_string()))
}

fn names(files: &[ArchiveFile]) -> Vec<&str> {
    files.iter().map(|f| f.name.as_str()).collect()
}

/// `fs.utimes(path, seconds, seconds)` (a folder too).
fn set_time(path: &str, seconds: f64) {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS: a folder can be opened.
        options.write(true).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs_f64(seconds)).unwrap();
}

// logs archive

#[test]
fn removes_only_the_analytics_id_from_dolphin_ini() {
    let ini = "[Core]\r\nID = keep\r\n[Analytics]\r\nEnabled = False\r\nID = be3ed531\r\n[NetPlay]\r\nID = keep\r\n";
    assert_eq!(
        redact_dolphin_ini(ini),
        "[Core]\r\nID = keep\r\n[Analytics]\r\nEnabled = False\r\nID = (removed)\r\n[NetPlay]\r\nID = keep\r\n"
    );
}

#[tokio::test]
async fn zips_a_dolphin_user_folders_logs_and_configs_without_secrets() {
    let dir = Scratch::new("logs-archive-");
    let user = dir.path("User");
    dir.write("User/Logs/dolphin.log", b"this run\n");
    dir.write("User/Logs/dolphin.prev.log", b"last run\n");
    dir.write("User/Config/Dolphin.ini", b"[Analytics]\nID = abc\n");
    dir.write("User/Config/GFX.ini", b"[Settings]\n");
    dir.write("User/Config/RetroAchievements.ini", b"[Achievements]\nApiToken = secret\n");
    dir.write("User/Online/user.json", br#"{"playKey":"secret"}"#);
    dir.write("launcher/main.log", b"launcher\n");

    let zip_path = dir.path("logs.zip");
    let mut files = vec![text("system.txt", "Launcher: 1.0\n")];
    files.extend(folder_files(&dir.path("launcher"), "launcher"));
    files.extend(folder_files(&dir.path("missing"), "missing"));
    files.extend(dolphin_user_files(&user, "netplay-dolphin"));
    write_logs_archive(&zip_path, files, MAX_ARCHIVED_FILE_BYTES).await.unwrap();

    assert_eq!(
        read_zip(&zip_path),
        map(&[
            ("system.txt", "Launcher: 1.0\n"),
            ("launcher/main.log", "launcher\n"),
            ("netplay-dolphin/Logs/dolphin.log", "this run\n"),
            ("netplay-dolphin/Logs/dolphin.prev.log", "last run\n"),
            ("netplay-dolphin/Config/Dolphin.ini", "[Analytics]\nID = (removed)\n"),
            ("netplay-dolphin/Config/GFX.ini", "[Settings]\n"),
        ])
    );
    assert!(!std::path::Path::new(&format!("{zip_path}.partial")).exists());
}

#[tokio::test]
async fn keeps_the_end_of_a_big_file_and_skips_files_that_are_gone() {
    let dir = Scratch::new("logs-archive-");
    let big = dir.write("big.log", b"old old old\nnew lines\n");
    let zip_path = dir.path("logs.zip");
    write_logs_archive(
        &zip_path,
        vec![file("big.log", at(big)), file("empty.log", at(dir.write("empty.log", b""))), file("gone.log", at(dir.path("gone.log")))],
        10,
    )
    .await
    .unwrap();
    assert_eq!(read_zip(&zip_path), map(&[("big.log", "new lines\n"), ("empty.log", "")]));
}

#[tokio::test]
async fn makes_the_same_zip_in_memory_for_a_bug_report() {
    let dir = Scratch::new("logs-archive-");
    let big = dir.write("big.log", b"old old old\nnew lines\n");
    let zip = logs_archive_buffer(vec![text("system.txt", "Launcher: 1.0\n"), file("big.log", at(big))], 10).await.unwrap();
    let zip_path = dir.write("memory.zip", &zip);
    assert_eq!(read_zip(&zip_path), map(&[("system.txt", "Launcher: 1.0\n"), ("big.log", "new lines\n")]));
}

#[test]
fn has_emissaryrecomps_last_runs_and_its_cores_dumps_whole() {
    let dir = Scratch::new("logs-archive-");
    let user_data = dir.path("emissary-recomp/UserData");
    let netplay = dir.path("User");
    for i in 1..=4 {
        dir.write(&format!("emissary-recomp/UserData/Logs/brawl_{i}_pid{i}/console.log"), format!("run {i}\n").as_bytes());
        set_time(&dir.path(&format!("emissary-recomp/UserData/Logs/brawl_{i}_pid{i}")), f64::from(1_000_000 + i));
        let dump = if i == 4 { "x".repeat(50) } else { format!("dump {i}") };
        set_time(&dir.write(&format!("User/Logs/recomp-{i}.dmp"), dump.as_bytes()), f64::from(1_000_000 + i));
    }
    dir.write("emissary-recomp/UserData/Config.toml", b"[audio]\nmuted = true\n");
    dir.write("User/Logs/dolphin.log", b"dolphin\n");

    let files = emissary_files(&user_data, &netplay, "emissary-recomp", 20);
    let mut sorted = names(&files);
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "emissary-recomp/Config.toml",
            // The newest three runs; the newest dump is too big to go in whole.
            "emissary-recomp/Logs/brawl_2_pid2/console.log",
            "emissary-recomp/Logs/brawl_3_pid3/console.log",
            "emissary-recomp/Logs/brawl_4_pid4/console.log",
            "emissary-recomp/dumps/recomp-2.dmp",
            "emissary-recomp/dumps/recomp-3.dmp",
        ]
    );
    // Not again (cut to its end) with the netplay Dolphin's logs.
    assert_eq!(names(&dolphin_user_files(&netplay, "netplay-dolphin")), ["netplay-dolphin/Logs/dolphin.log"]);
    assert_eq!(emissary_files(&dir.path("none"), &dir.path("none"), "x", 20), []);
}

#[test]
fn has_macoss_newest_recent_crash_reports_of_our_programs_only() {
    let dir = Scratch::new("logs-archive-");
    let now = 2_000_000_000_000.0;
    let reports = dir.path("DiagnosticReports");
    let add = |name: &str, age_days: f64| {
        let file = dir.write(&format!("DiagnosticReports/{name}"), name.as_bytes());
        set_time(&file, (now - age_days * 24.0 * 60.0 * 60.0 * 1000.0) / 1000.0);
    };
    add("Dolphin-2026-11-26-203505.ips", 0.0);
    add("Dolphin-2026-11-25-101010.ips", 1.0);
    add("dolphin-tool-2026-11-24-101010.ips", 2.0);
    add("Brawl Online Helper (Renderer)-2026-11-23-101010.ips", 3.0);
    add("Dolphin-2026-11-01-101010.ips", 20.0);
    add("Safari-2026-11-26-101010.ips", 0.0);
    add("DolphinFoo.txt", 0.0);

    let files = mac_crash_reports(&reports, "crash-reports", now);
    assert_eq!(
        names(&files),
        [
            "crash-reports/Dolphin-2026-11-26-203505.ips",
            "crash-reports/Dolphin-2026-11-25-101010.ips",
            "crash-reports/dolphin-tool-2026-11-24-101010.ips",
        ]
    );
    assert_eq!(mac_crash_reports(&dir.path("none"), "x", now), []);
}

// The golden file.

#[test]
fn golden_dolphin_ini_without_the_analytics_id() {
    let golden = common::golden("logs_archive");
    let cases = golden["redact"].as_array().unwrap();
    assert!(cases.len() > 300);
    for case in cases {
        assert_eq!(redact_dolphin_ini(case[0].as_str().unwrap()), case[1].as_str().unwrap(), "{:?}", case[0]);
    }
}

/// The golden script's `build`: the files with their times, then the folders, then the folders' times.
fn build(dir: &Scratch, files: &Value, dirs: &Value) {
    for f in files.as_array().unwrap() {
        let path = dir.write(f["rel"].as_str().unwrap(), f["text"].as_str().unwrap().as_bytes());
        set_time(&path, f["mtime"].as_f64().unwrap());
    }
    for d in dirs.as_array().into_iter().flatten() {
        std::fs::create_dir_all(dir.path(d["rel"].as_str().unwrap())).unwrap();
    }
    for d in dirs.as_array().into_iter().flatten() {
        set_time(&dir.path(d["rel"].as_str().unwrap()), d["mtime"].as_f64().unwrap());
    }
}

/// The golden script's `shown`.
/// The listed files ordered by name, for systems whose listing order the golden file does not hold.
#[cfg_attr(windows, allow(dead_code))]
fn by_name(mut files: Value) -> Value {
    files.as_array_mut().unwrap().sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    files
}

/// A folder's files are listed in the order the launcher's Node lists them (`fs.readdir`): on macOS
/// and Linux sorted by the names' bytes (libuv's scandir), on Windows as the system gives them.
/// Skipped where the launcher's Electron is not installed.
#[test]
fn a_folders_files_come_in_nodes_readdir_order() {
    let dir = Scratch::new("logs-archive-order-");
    let names = ["recomp-7.dmp", "Recomp-9.dmp", "a b.txt", "Zed.log", "\u{e9}t\u{e9}.log", "_x.log", "10.log", "9.log", "dolphin.prev.log"];
    for name in names {
        dir.write(&format!("Logs/{name}"), b"x");
    }
    let script = "process.stdout.write(JSON.stringify(require('fs').readdirSync(process.argv[1])))";
    let Some(output) = common::node_eval(script, &[&dir.path("Logs")]) else { return };
    let node: Vec<String> = serde_json::from_str(&output).unwrap();
    let ours: Vec<String> = folder_files(&dir.path("Logs"), "logs").into_iter().map(|f| f.name["logs/".len()..].to_string()).collect();
    assert_eq!(ours, node);
    assert_eq!(ours.len(), names.len());
}

fn shown(dir: &Scratch, files: &[ArchiveFile]) -> Value {
    let root = dir.0.to_string_lossy().into_owned();
    files
        .iter()
        .map(|f| match &f.source {
            ArchiveSource::Text(text) => serde_json::json!({ "name": f.name, "text": text }),
            ArchiveSource::Path(path) => serde_json::json!({ "name": f.name, "path": path.replace(&root, "%DIR%").replace('\\', "/") }),
        })
        .collect()
}

fn from_shown(dir: &Scratch, files: &Value) -> Vec<ArchiveFile> {
    let root = dir.0.to_string_lossy().into_owned();
    files
        .as_array()
        .unwrap()
        .iter()
        .map(|f| ArchiveFile {
            name: f["name"].as_str().unwrap().to_string(),
            source: match f["text"].as_str() {
                Some(text) => ArchiveSource::Text(text.to_string()),
                None => ArchiveSource::Path(ppo_dolphin_base::node_path::normalize(&f["path"].as_str().unwrap().replace("%DIR%", &root))),
            },
        })
        .collect()
}

#[test]
fn golden_files_of_seeded_folders() {
    let golden = common::golden("logs_archive");
    let worlds = golden["worlds"].as_array().unwrap();
    assert_eq!(worlds.len(), 24);
    let mut listed = 0;
    for world in worlds {
        let dir = Scratch::new("logs-archive-golden-");
        build(&dir, &world["files"], &world["dirs"]);
        for call in world["calls"].as_array().unwrap() {
            let arg = |i: usize| call["args"][i].as_str().unwrap();
            let files = match call["fn"].as_str().unwrap() {
                "folderFiles" => folder_files(&dir.path(arg(0)), arg(1)),
                "dolphinUserFiles" => dolphin_user_files(&dir.path(arg(0)), arg(1)),
                "emissaryFiles" => emissary_files(&dir.path(arg(0)), &dir.path(arg(1)), arg(2), call["args"][3].as_u64().unwrap()),
                _ => mac_crash_reports(&dir.path(arg(0)), arg(1), call["args"][2].as_f64().unwrap()),
            };
            listed += files.len();
            if cfg!(windows) {
                ppo_common::assert_json_eq!(shown(&dir, &files), call["result"], "{call}");
            } else {
                // Windows' answer in the order: the golden file lists a folder as Windows does, where
                // Node on macOS and Linux sorts the names by their bytes (proved against Node by
                // a_folders_files_come_in_nodes_readdir_order). The files themselves are compared.
                ppo_common::assert_json_eq!(by_name(shown(&dir, &files)), by_name(call["result"].clone()), "{call}");
            }
        }
    }
    assert!(listed > 500);
}

fn unbase64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for byte in text.bytes().filter(|b| *b != b'=') {
        bits = (bits << 6) | ALPHABET.iter().position(|a| *a == byte).unwrap() as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

/// The golden script's stopped clock and its time zone; `deflate`: the compressor.
fn golden_env(zips: &Value, deflate: Option<Arc<dyn Fn(usize, &[u8]) -> Vec<u8> + Send + Sync>>) -> ZipEnv {
    let now = zips["now"].as_f64().unwrap();
    let local: Vec<(f64, [i64; 6])> = zips["local"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| (pair[0].as_f64().unwrap(), std::array::from_fn(|i| pair[1][i].as_i64().unwrap())))
        .collect();
    ZipEnv {
        now_ms: Arc::new(move || now),
        local: Arc::new(move |ms| local.iter().find(|(at, _)| *at == ms).unwrap_or_else(|| panic!("a time the script has not: {ms}")).1),
        deflate,
    }
}

#[test]
fn golden_zips() {
    let golden = common::golden("logs_archive");
    let zips = &golden["zips"];
    let dir = Scratch::new("logs-archive-golden-");
    build(&dir, &zips["files"], &serde_json::json!([{ "rel": "folder", "mtime": 1_700_000_000 }]));
    let sets = zips["sets"].as_array().unwrap();
    assert_eq!(sets.len(), 6);
    let mut compared = 0;
    for set in sets {
        assert_eq!(set["sameOnDisk"], true);
        assert_eq!(set["partialLeft"], false);
        let expected = unbase64(set["zip"].as_str().unwrap());
        let expected_entries = entries(&expected);
        let files = from_shown(&dir, &set["files"]);
        let max = set["max"].as_u64().unwrap();

        // With each entry's data compressed to the bytes zlib gave the script: the same file, byte for byte.
        let compressed: Vec<Vec<u8>> = expected_entries.iter().map(|e| e.compressed.clone()).collect();
        let datas: Vec<Vec<u8>> = expected_entries.iter().map(Entry::data).collect();
        let checked = datas.clone();
        let env = golden_env(
            zips,
            Some(Arc::new(move |index, data| {
                assert_eq!(data, &checked[index][..], "entry {index}'s data");
                compressed[index].clone()
            })),
        );
        let ours = logs_archive_buffer_with(&files, max, &env).unwrap();
        if let Some(at) = ours.iter().zip(&expected).position(|(a, b)| a != b) {
            let from = at.saturating_sub(48);
            panic!("the zips differ at byte {at} of {} and {}:\n{:02x?}\n{:02x?}", ours.len(), expected.len(), &ours[from..(at + 16).min(ours.len())], &expected[from..(at + 16).min(expected.len())]);
        }
        assert_eq!(ours.len(), expected.len());
        let dest = dir.path("out.zip");
        write_logs_archive_with(&dest, &files, max, &env).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), expected);
        assert!(!std::path::Path::new(&format!("{dest}.partial")).exists());

        // With this crate's compressor: the same entries with the same fields and data.
        let ours = entries(&logs_archive_buffer_with(&files, max, &golden_env(zips, None)).unwrap());
        assert_eq!(ours.len(), expected_entries.len());
        for ((ours, theirs), data) in ours.iter().zip(&expected_entries).zip(&datas) {
            assert_eq!(&ours.data(), data, "{}", theirs.name);
            let same_but_for_compression =
                Entry { compressed_size: theirs.compressed_size, offset: theirs.offset, compressed: theirs.compressed.clone(), ..ours.clone() };
            assert_eq!(&same_but_for_compression, theirs);
            compared += 1;
        }
    }
    assert!(compared >= 16);

    for case in zips["errors"].as_array().unwrap() {
        let dest = dir.path("bad.zip");
        let result = write_logs_archive_with(&dest, &from_shown(&dir, &case["files"]), 100, &golden_env(zips, None));
        assert_eq!(result.as_ref().err().map(|e| e.message.as_str()), case["message"].as_str(), "{case}");
        let left: Vec<String> = ["bad.zip", "bad.zip.partial"].iter().filter(|n| dir.0.join(n).exists()).map(|n| n.to_string()).collect();
        ppo_common::assert_json_eq!(serde_json::json!(left), case["left"], "{case}");
        let _ = std::fs::remove_file(&dest);
    }
}

#[test]
fn a_times_local_fields_are_what_node_gives() {
    let times = [1765432101234.0, 1700000001000.0, 1750000000750.0, 1000000000.0, 4400000000000.0, 1711846800000.0, 1729990800000.0, 946684799999.0];
    let script = "process.stdout.write(JSON.stringify(process.argv.slice(1).map(Number).map((ms) => { const d = new Date(ms); \
                  return [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()]; })))";
    let args: Vec<String> = times.iter().map(|t| t.to_string()).collect();
    let Some(output) = common::node_eval(script, &args.iter().map(String::as_str).collect::<Vec<_>>()) else { return };
    let node: Vec<[i64; 6]> = serde_json::from_str(&output).unwrap();
    for (ms, expected) in times.iter().zip(node) {
        assert_eq!(local_fields(*ms), expected, "{ms}");
    }
}
