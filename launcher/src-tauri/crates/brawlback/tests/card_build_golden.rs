//! tests/golden/card_build.json, recorded reference data: the card build over many cards.

use ppo_brawlback::card_build::{block_runs, build_card_from_local, BuildOptions, CardBlocks};
use ppo_dolphin_install::error::InstallResult;
use ppo_dolphin_install::fetch::{AbortController, Fetch, NodeFetch, Request, Response, WithLocalFiles};
use ppo_dolphin_install::BoxFuture;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn golden() -> Value {
    // An error names a path with the system's separator: the file made on this system.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(ppo_common::testing::platform_golden("card_build.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn nums(v: &Value) -> Vec<u64> {
    v.as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect()
}

#[test]
fn block_runs_as_recorded() {
    for case in golden()["runs"].as_array().unwrap() {
        let runs = block_runs(&nums(&case["indexes"]), case["blockBytes"].as_u64().unwrap());
        let runs: Vec<Value> = runs.iter().map(|r| json!({"first": r.first, "count": r.count})).collect();
        ppo_common::assert_json_eq!(Value::Array(runs), case["runs"], "{}", case["blockBytes"]);
    }
}

static NODE: NodeFetch = NodeFetch;

struct Recording(Arc<Mutex<Vec<String>>>);

impl Fetch for Recording {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        let range = request.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("range")).map_or(String::new(), |(_, v)| v.clone());
        self.0.lock().unwrap().push(range);
        Box::pin(async move { WithLocalFiles(&NODE).fetch(request).await })
    }
}

fn card_of(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|i| ((i * 31 + (i >> 8) * 7) & 0xff) as u8).collect()
}

fn fill(data: &mut [u8], indexes: &[u64], block: usize, value: u8) {
    for &index in indexes {
        let start = (index as usize * block).min(data.len());
        let end = data.len().min((index as usize + 1) * block);
        data[start..end].fill(value);
    }
}

async fn run(s: &Value, root: &Path) -> Value {
    let dir = root.join("case");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let block = s["blockBytes"].as_u64().unwrap() as usize;
    let bytes = s["bytes"].as_u64().unwrap() as usize;
    let hash_bytes = s["hashBytes"].as_u64().unwrap_or(8) as usize;
    let card = card_of(bytes);
    let release_file = dir.join("release.raw");
    let url = url::Url::from_file_path(&release_file).unwrap().to_string();
    let mut hashes = Vec::new();
    for piece in card.chunks(block) {
        hashes.extend_from_slice(&Sha256::digest(piece)[..hash_bytes]);
    }
    if let Some(extra) = s["hashesExtra"].as_i64() {
        if extra > 0 {
            hashes.extend(std::iter::repeat_n(0, extra as usize));
        } else {
            hashes.truncate((hashes.len() as i64 + extra) as usize);
        }
    }
    let sha256 = hex::encode(Sha256::digest(&card));
    let blocks = CardBlocks {
        sha256: Cow::Owned(sha256.clone()),
        bytes: bytes as u64,
        block_bytes: block as u64,
        hash_bytes,
        url: Cow::Owned(url.clone()),
        hashes: Cow::Owned(hashes),
    };
    let release = &s["release"];
    if !release["missing"].as_bool().unwrap_or(false) {
        let mut data = card.clone();
        if release["changed"].is_array() {
            fill(&mut data, &nums(&release["changed"]), block, 1);
        }
        if let Some(cut) = release["cut"].as_u64() {
            data.truncate(cut as usize);
        }
        std::fs::write(&release_file, data).unwrap();
    }
    let local = dir.join("local.raw");
    let out = dir.join("out.raw");
    if s["local"] != "missing" {
        let mut mine = card.clone();
        fill(&mut mine, &nums(&s["changed"]), block, 0xee);
        if s["local"] == "short" {
            mine.pop();
        }
        std::fs::write(&local, mine).unwrap();
    }
    let requests = Arc::new(Mutex::new(Vec::new()));
    let fetch = Recording(requests.clone());
    let copy = Mutex::new(Vec::<String>::new());
    let download = Mutex::new(Vec::<String>::new());
    let log = Mutex::new(Vec::<String>::new());
    let on_progress = |phase: &'static str, current: u64, total: u64| {
        if phase == "copy" { &copy } else { &download }.lock().unwrap().push(format!("{current}/{total}"));
    };
    let on_log = |m: &str| log.lock().unwrap().push(m.replace(&url, "<url>"));
    let abort = AbortController::new();
    if s["aborted"].as_bool().unwrap_or(false) {
        abort.abort();
    }
    let signal = abort.signal();
    let answer = build_card_from_local(
        &local,
        &out,
        &blocks,
        &fetch,
        BuildOptions { signal: Some(&signal), on_progress: Some(&on_progress), log: Some(&on_log) },
    )
    .await;
    let (answer, error) = match answer {
        Ok(Some(n)) => (json!(n), Value::Null),
        Ok(None) => (Value::Null, Value::Null),
        Err(err) => (json!("threw"), json!(err.message.replace(&dir.to_string_lossy().into_owned(), "<dir>"))),
    };
    let written = out.exists().then(|| hex::encode(Sha256::digest(std::fs::read(&out).unwrap())));
    let mut sorted = requests.lock().unwrap().clone();
    let count = sorted.len();
    sorted.sort();
    let download = download.into_inner().unwrap();
    json!({
        "name": s["name"],
        "answer": answer,
        "error": error,
        "requests": sorted,
        "requestCount": count,
        "copy": copy.into_inner().unwrap(),
        "downloadFirst": download.first(),
        "downloadLast": download.last(),
        "downloadCount": download.len(),
        "log": log.into_inner().unwrap(),
        "written": written,
        "isCard": written.as_deref() == Some(sha256.as_str()),
    })
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn builds_as_recorded() {
    let root = tempfile::Builder::new().prefix("bb-card-golden-").tempdir().unwrap();
    for case in golden()["builds"].as_array().unwrap() {
        let mut wanted = case.clone();
        let scenario = wanted.as_object_mut().unwrap().shift_remove("scenario").unwrap();
        let got = run(&scenario, root.path()).await;
        ppo_common::assert_json_eq!(got, wanted, "{}", case["name"]);
    }
}
