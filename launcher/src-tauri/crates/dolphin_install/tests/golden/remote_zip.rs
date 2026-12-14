//! remote_zip.json.gz (made by remote_zip.golden.ts from brawlback/remote_zip.ts): the same
//! archives read the same way must ask for the same ranges, report the same progress, leave the
//! same files and fail with the same texts.
//!
//! Two results are not the original's, and are checked for what PORT_NOTES.md says of them:
//! - an entry whose packed stream ends early never finishes in the original (`{ hang: true }`);
//!   here it is the error the large entry's way gives, and no `.part` file stays;
//! - a damaged Deflate64 stream's text has no words in brackets here.

use crate::support::{join, write, TempDir};
use crate::zip::{file_url, make_zip, source, Recorder, ZipSource};
use crate::{base64, golden_gz};
use ppo_dolphin_install::fetch::AbortController;
use ppo_dolphin_install::remote_zip::*;
use ppo_dolphin_install::sd_card::sha256;
use ppo_dolphin_install::{ErrorKind, InstallError};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The script's generator (mulberry32).
fn rng(seed: u32) -> impl FnMut() -> f64 {
    let mut a = seed;
    move || {
        a = a.wrapping_add(0x6d2b_79f5);
        let mut t = a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

/// The script's `data(blocks, seed)`.
fn data(blocks: usize, seed: u32) -> Vec<u8> {
    let mut random = rng(seed);
    let kinds: Vec<Vec<u8>> = (0..16).map(|_| (0..1500).map(|_| (random() * 256.0) as u8).collect()).collect();
    let mut out = Vec::with_capacity(blocks * 1500);
    for _ in 0..blocks {
        out.extend_from_slice(&kinds[(random() * 16.0) as usize]);
    }
    out
}

struct Run {
    scratch: TempDir,
    fetch: Recorder,
}

impl Run {
    /// The script's `plain`.
    fn plain(&self, text: &str) -> String {
        let dir = self.scratch.str();
        text.replace(&file_url(&dir), "<url>").replace(&dir, "<dir>").replace(&dir.replace('\\', "/"), "<dir>")
    }

    /// How a call ended, as the script's `outcome` writes it.
    fn outcome(&self, result: &Result<(), InstallError>) -> Value {
        match result {
            Ok(()) => json!({ "ok": true }),
            Err(err) => {
                let mut error = json!({ "name": if err.kind == ErrorKind::Abort { "AbortError" } else { "Error" }, "message": self.plain(&err.message) });
                if let Some(code) = &err.code {
                    error["code"] = json!(code);
                }
                json!({ "error": error })
            }
        }
    }

    fn requests(&self) -> Value {
        json!(self.fetch.requests())
    }
}

/// The script's `tree`.
fn tree(dir: &str) -> Value {
    fn walk(at: &std::path::Path, rel: &str, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(at) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() {
                walk(&entry.path(), &format!("{rel}{name}/"), out);
            } else {
                out.insert(format!("{rel}{name}"), sha256(&std::fs::read(entry.path()).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(std::path::Path::new(dir), "", &mut out);
    json!(out)
}

fn entry_json(entry: &ZipEntry) -> Value {
    json!({ "name": entry.name, "method": entry.method, "crc32": entry.crc32, "compressedSize": entry.compressed_size, "size": entry.size, "offset": entry.offset })
}

#[tokio::test]
async fn remote_zip_reads_archives_as_the_typescript_does() {
    let golden = golden_gz("remote_zip.json.gz");
    let packed = |name: &str| base64(golden["packed"][name].as_str().unwrap());
    let big_packed = packed("Top/a/big.txt");
    let with_packed = |name: &str, data: Vec<u8>, method: u16| ZipSource { packed: Some((packed(name), method)), ..source(name, data, false) };
    let files = vec![
        with_packed("Top/a/big.txt", data(60, 1), 8),
        source("Top/a/stored.bin", data(48, 2), true),
        source("Top/a/empty.txt", Vec::new(), true),
        source("Top/skipped.bin", data(1700, 3), true),
        with_packed("Top/b/small.json", br#"{"key":"project-plus"}"#.to_vec(), 8),
        with_packed("Top/b/deflate64.bin", data(45, 4), 9),
        ZipSource { packed: Some((b"bzip2".to_vec(), 12)), ..source("Top/b/method12.bin", b"bzip2".to_vec(), false) },
    ];
    let archive = make_zip(&files);
    assert_eq!(sha256(&archive), golden["archiveSha256"].as_str().unwrap(), "the archive made again is the script's");

    let run = Run { scratch: TempDir::new("golden-rz-"), fetch: Recorder::default() };
    let scratch = run.scratch.str();
    let zip_file = join(&[&scratch, "release.zip"]);
    write(&zip_file, &archive);
    let url = file_url(&zip_file);
    let out = join(&[&scratch, "out"]);
    let mut steps = golden["steps"].as_array().unwrap().iter();
    let mut next = |name: &str| -> &Value {
        let step = steps.next().unwrap_or_else(|| panic!("the golden file has no step {name}"));
        assert_eq!(step["step"], name);
        step
    };
    let open = |url: String| {
        let fetch = &run.fetch;
        async move { open_remote_zip(&url, OpenRemoteZip { fetch: Some(fetch), signal: None }).await }
    };

    // The archive's list.
    let step = next("open");
    let zip = open(url.clone()).await.unwrap();
    assert_eq!(run.plain(&zip.url), step["url"]);
    ppo_common::assert_json_eq!(json!(zip.size), step["size"]);
    ppo_common::assert_json_eq!(json!(zip.entries.iter().map(entry_json).collect::<Vec<_>>()), step["entries"]);
    ppo_common::assert_json_eq!(run.requests(), step["requests"]);

    let items = |zip: &RemoteZip, skip: &dyn Fn(&str) -> bool| -> Vec<ExtractItem> {
        zip.entries
            .iter()
            .filter(|entry| !skip(&entry.name))
            .map(|entry| {
                let mut parts = vec![out.as_str()];
                parts.extend(entry.name.split('/').skip(1));
                ExtractItem { entry: entry.clone(), file: join(&parts) }
            })
            .collect()
    };
    let extract = |step: &Value, wanted: Vec<ExtractItem>| {
        let (run, zip, out) = (&run, &zip, &out);
        let step = step.clone();
        async move {
            let name = step["step"].as_str().unwrap();
            run.fetch.clear();
            let mut progress: Vec<Value> = Vec::new();
            let mut on_progress = |current: u64, total: u64| progress.push(json!([current, total]));
            let result =
                extract_remote_entries(zip, &wanted, ExtractRemoteEntries { fetch: Some(&run.fetch), on_progress: Some(&mut on_progress), signal: None }).await;
            if !crate::windows_answer(&json!({ "name": name, "result": step["result"] })) {
                ppo_common::assert_json_eq!(run.outcome(&result), step["result"], "{name}");
            }
            ppo_common::assert_json_eq!(run.requests(), step["requests"], "{name}");
            ppo_common::assert_json_eq!(json!(progress), step["progress"], "{name}");
            ppo_common::assert_json_eq!(json!(download_bytes(&wanted)), step["total"], "{name}");
            ppo_common::assert_json_eq!(tree(out), step["tree"], "{name}");
        }
    };
    let wanted = items(&zip, &|name| name.ends_with("skipped.bin") || name.ends_with("method12.bin"));
    extract(next("extract"), wanted.clone()).await;
    write(&join(&[&out, "b", "small.json"]), r#"{"key":"project-minus"}"#);
    std::fs::remove_file(join(&[&out, "a", "big.txt"])).unwrap();
    extract(next("extract what is damaged or gone"), wanted.clone()).await;
    extract(next("extract nothing"), wanted.clone()).await;
    extract(next("extract an entry of a method that is not read"), items(&zip, &|name| !name.ends_with("method12.bin") && !name.ends_with("small.json"))).await;

    let large = |step: &Value| {
        let (run, zip, big_packed, scratch) = (&run, &zip, &big_packed, &scratch);
        let step = step.clone();
        async move {
            let what = step["step"].as_str().unwrap();
            let dir = join(&[scratch, "large"]);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let packed_file = join(&[&dir, "entry.packed"]);
            let before = &step["before"];
            if let Some(n) = before["packedBytes"].as_u64() {
                let twice = [big_packed.as_slice(), big_packed.as_slice()].concat();
                write(&packed_file, &twice[..n as usize]);
            } else if let Some(seed) = before["dataSeed"].as_u64() {
                write(&packed_file, &data(1, seed as u32)[..before["length"].as_u64().unwrap() as usize]);
            }
            run.fetch.clear();
            let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
            let seen = progress.clone();
            let mut on_progress = move |phase: LargePhase, current: u64, total: u64| seen.lock().unwrap().push(json!([phase.as_str(), current, total]));
            let entry = zip.entries.iter().find(|e| e.name == step["name"].as_str().unwrap()).unwrap();
            let controller = AbortController::new();
            if step["opts"]["abort"] == true {
                controller.abort();
            }
            let signal = controller.signal();
            let result = extract_large_entry(
                zip,
                entry,
                &join(&[&dir, "entry.bin"]),
                &packed_file,
                ExtractLargeEntry { fetch: Some(&run.fetch), signal: Some(&signal), on_progress: Some(&mut on_progress), verify_crc: step["opts"]["verifyCrc"] == true },
            )
            .await;
            if !crate::windows_answer(&json!({ "name": what, "result": step["result"] })) {
                ppo_common::assert_json_eq!(run.outcome(&result), step["result"], "{what}");
            }
            ppo_common::assert_json_eq!(run.requests(), step["requests"], "{what}");
            ppo_common::assert_json_eq!(json!(*progress.lock().unwrap()), step["progress"], "{what}");
            ppo_common::assert_json_eq!(tree(&dir), step["tree"], "{what}");
        }
    };
    for name in [
        "large: from nothing",
        "large: continued",
        "large: all packed bytes there",
        "large: more packed bytes than the entry has",
        "large: stored",
        "large: Deflate64",
        "large: packed bytes that do not unpack",
        "large: a method that is not read",
        "large: cancelled before",
        "large: empty",
    ] {
        large(next(name)).await;
    }

    // Archives that are damaged, each from the whole one with some bytes changed.
    for (index, name) in [
        "a byte of packed data changed",
        "a byte of stored data changed",
        "a packed stream that ends early",
        "a local header that is not one",
        "a Deflate64 stream that is damaged",
    ]
    .iter()
    .enumerate()
    {
        let step = next(&format!("damaged: {name}"));
        let mut bytes = archive.clone();
        for change in step["changed"].as_array().unwrap() {
            bytes[change[0].as_u64().unwrap() as usize] = change[1].as_u64().unwrap() as u8;
        }
        let file = join(&[&scratch, "damaged.zip"]);
        write(&file, &bytes);
        let damaged_zip = open(file_url(&file)).await.unwrap();
        let out_of = join(&[&scratch, &format!("damaged-{index}")]);
        let entry = damaged_zip.entries.iter().find(|e| e.name == step["entry"].as_str().unwrap()).unwrap().clone();
        let one = [ExtractItem { entry: entry.clone(), file: join(&[&out_of, "one.bin"]) }];
        let result = extract_remote_entries(&damaged_zip, &one, ExtractRemoteEntries { fetch: Some(&run.fetch), ..Default::default() }).await;
        let dir = join(&[&scratch, &format!("damaged-large-{index}")]);
        let large_result = extract_large_entry(
            &damaged_zip,
            &entry,
            &join(&[&dir, "entry.bin"]),
            &join(&[&dir, "entry.packed"]),
            ExtractLargeEntry { fetch: Some(&run.fetch), verify_crc: true, ..Default::default() },
        )
        .await;
        if step["result"]["hang"] == true {
            // The original never finishes; this port fails as the large entry's way does.
            ppo_common::assert_json_eq!(run.outcome(&result), step["largeResult"], "{name}");
            ppo_common::assert_json_eq!(tree(&out_of), json!({}), "{name}");
        } else if entry.method == 9 {
            for (result, golden) in [(&result, &step["result"]), (&large_result, &step["largeResult"])] {
                let message = &result.as_ref().unwrap_err().message;
                assert_eq!(message, "The packed data is damaged.", "{name}");
                assert!(golden["error"]["message"].as_str().unwrap().starts_with("The packed data is damaged ("), "{name}");
            }
            ppo_common::assert_json_eq!(tree(&out_of), step["tree"], "{name}");
        } else {
            if !crate::windows_answer(&json!({ "name": name, "result": step["result"] })) {
                ppo_common::assert_json_eq!(run.outcome(&result), step["result"], "{name}");
            }
            ppo_common::assert_json_eq!(tree(&out_of), step["tree"], "{name}");
        }
        if entry.method != 9 {
            ppo_common::assert_json_eq!(run.outcome(&large_result), step["largeResult"], "{name}");
        }
        ppo_common::assert_json_eq!(tree(&dir), step["largeTree"], "{name}");
    }

    // Files that are no archive.
    for name in ["not a zip", "shorter than an end record", "an end record with a directory past the file", "no file"] {
        let step = next(&format!("open: {name}"));
        let file = join(&[&scratch, "other.zip"]);
        let _ = std::fs::remove_file(&file);
        if let Some(bytes) = step["bytes"].as_str() {
            write(&file, base64(bytes));
        }
        run.fetch.clear();
        let result = open(file_url(&file)).await.map(|_| ());
        if !crate::windows_answer(&json!({ "name": name, "result": step["result"] })) {
            ppo_common::assert_json_eq!(run.outcome(&result), step["result"], "{name}");
        }
        ppo_common::assert_json_eq!(run.requests(), step["requests"], "{name}");
    }

    // Cancelled before it starts.
    let step = next("extract: cancelled before");
    let controller = AbortController::new();
    controller.abort();
    let signal = controller.signal();
    let cancelled = extract_remote_entries(&zip, &wanted, ExtractRemoteEntries { fetch: Some(&run.fetch), signal: Some(&signal), on_progress: None }).await;
    ppo_common::assert_json_eq!(run.outcome(&cancelled), step["result"]);
    assert!(steps.next().is_none(), "every step of the golden file was run");
}
