//! cards.json.gz (made by cards.golden.ts from pack.ts and card_files.ts): the same blobs (the cards
//! built here with fat_image's builder, the rest from the file) through the same steps must give the
//! same answers or errors, progress calls, ranges fetched and card files.

use crate::common::{sha, TempDir};
use crate::{golden, Diffs};
use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};
use ppo_dolphin_games::abort::{Controller, Signal};
use ppo_dolphin_games::card_files::{
    assemble_from_files, file_piece_runs, list_download_bytes, local_pieces, parse_card_files, AssembleFromFiles, AssembleSource, CardFiles, FileRuns,
};
use ppo_dolphin_games::pack::{assemble_card, parse_index, plain_card_index, plan_runs, AssembleCard, PackIndex, PackProgress, ProgressPhase, RangeFetch};
use ppo_dolphin_games::types::StoreFile;
use ppo_dolphin_games::GamesError;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

type Blobs = HashMap<String, Vec<u8>>;

fn data_of(spec: &Value) -> Vec<u8> {
    if let Some(p) = spec.get("pattern") {
        pattern(p[0].as_u64().unwrap() as usize, p[1].as_u64().unwrap() as u32)
    } else {
        vec![0; spec["zeros"].as_u64().unwrap() as usize]
    }
}

fn nodes_of(tree: &Value) -> Vec<Node> {
    tree.as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let name = n["name"].as_str().unwrap();
            let node = if let Some(children) = n.get("children") { Node::dir(name, nodes_of(children)) } else { Node::file(name, data_of(&n["data"])) };
            if n.get("fragment").and_then(Value::as_bool) == Some(true) {
                node.fragment()
            } else {
                node
            }
        })
        .collect()
}

fn base64(text: &str) -> Vec<u8> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0u32);
    for v in text.bytes().filter_map(value) {
        bits = (bits << 6) | v;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

/// The blobs, in the order they were made (each made of the ones before it).
fn blobs_of(specs: &serde_json::Map<String, Value>) -> Blobs {
    let mut blobs: Blobs = HashMap::new();
    for (name, spec) in specs {
        let bytes = if let Some(b) = spec.get("base") {
            if let Some(fat) = b.get("fat") {
                build_fat(&BuildFat { fat: fat["fat"].as_u64().unwrap() as u8, partitioned: fat["partitioned"].as_bool().unwrap(), tree: nodes_of(&fat["tree"]) })
            } else {
                b.as_array().unwrap().iter().flat_map(data_of).collect()
            }
        } else {
            let mut out = Vec::new();
            for s in spec["segments"].as_array().unwrap() {
                if let Some(r) = s.get("ref") {
                    let src = &blobs[r.as_str().unwrap()];
                    let at = s["at"].as_u64().unwrap() as usize;
                    out.extend_from_slice(&src[at..at + s["len"].as_u64().unwrap() as usize]);
                } else if let Some(z) = s.get("zeros") {
                    out.resize(out.len() + z.as_u64().unwrap() as usize, 0);
                } else {
                    out.extend(base64(s["b64"].as_str().unwrap()));
                }
            }
            out
        };
        assert_eq!(bytes.len() as u64, spec["size"].as_u64().unwrap(), "{name}: size");
        assert_eq!(sha(&bytes), spec["sha256"].as_str().unwrap(), "{name}: bytes");
        blobs.insert(name.clone(), bytes);
    }
    blobs
}

/// Every number as a double, as JavaScript has them (so 5 and 5.0, and u64 past 2^53, compare).
fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn index_answer(i: &PackIndex) -> Value {
    json!({ "cardBytes": i.card_bytes, "chunks": i.chunks, "hashes": sha(&i.hashes), "lengths": i.lengths, "offsets": i.offsets.iter().map(|o| *o as f64).collect::<Vec<_>>() })
}

fn files_answer(l: &CardFiles) -> Value {
    json!({
        "cardBytes": l.card_bytes,
        "packs": l.packs,
        "pieces": l.pieces.iter().map(|p| json!({
            "hash": hex(&p.hash), "bytes": p.bytes, "pack": p.pack, "stored": p.stored,
            "packedLength": p.packed_length, "packOffset": p.pack_offset,
            "places": p.places.iter().map(|runs| runs.iter().map(|(o, n)| json!([o, n])).collect::<Vec<_>>()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

type Calls = Arc<Mutex<Vec<(String, i64, i64)>>>;

/// The script's stand-in: files by URL; the n-th call (from 1) sends a byte less, throws, or aborts.
fn stand_in(blobs: &Blobs, files: HashMap<String, String>, step: &Value, abort: Controller) -> (RangeFetch, Calls) {
    let files: HashMap<String, Vec<u8>> = files.into_iter().map(|(u, b)| (u, blobs[&b].clone())).collect();
    let calls: Calls = Arc::default();
    let n_of = |key: &str| step.get(key).and_then(Value::as_u64).map(|n| n as usize);
    let (short, fail, abort_at) = (n_of("short"), n_of("fail"), n_of("abortAt"));
    let c = calls.clone();
    let fetch: RangeFetch = Arc::new(move |url: String, first: i64, last: i64, signal: Option<Signal>| {
        let n = {
            let mut c = c.lock().unwrap();
            c.push((url.clone(), first, last));
            c.len()
        };
        let file = files.get(&url).cloned();
        let abort = abort.clone();
        Box::pin(async move {
            if Some(n) == fail {
                return Err(GamesError::error(format!("refused {url}")));
            }
            if Some(n) == abort_at {
                abort.abort(None);
            }
            if let Some(s) = &signal {
                s.throw_if_aborted()?;
            }
            let Some(file) = file.filter(|f| last < f.len() as i64) else {
                return Err(GamesError::error(format!("no {url} {first}-{last}")));
            };
            let end = if Some(n) == short { last } else { last + 1 };
            Ok(file[first as usize..end as usize].to_vec())
        })
    });
    (fetch, calls)
}

fn sorted_calls(calls: &Calls) -> Value {
    let mut c = calls.lock().unwrap().clone();
    c.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    json!(c.into_iter().map(|(u, f, l)| json!([u, f, l])).collect::<Vec<_>>())
}

fn progress_told(calls: &[PackProgress]) -> Value {
    let check: Vec<Value> = calls.iter().filter(|c| c.phase == ProgressPhase::Check).map(|c| json!([c.done, c.total])).collect();
    let download: Vec<&PackProgress> = calls.iter().filter(|c| c.phase == ProgressPhase::Download).collect();
    let p = |c: &PackProgress| json!({ "phase": "download", "done": c.done, "total": c.total });
    json!({
        "check": check,
        "download": if download.is_empty() { Value::Null } else { json!([download.len(), p(download[0]), p(download[download.len() - 1])]) },
    })
}

fn file_told(file: &str) -> Value {
    match std::fs::read(file) {
        Ok(data) => json!({ "size": data.len(), "sha256": sha(&data) }),
        Err(_) => Value::Null,
    }
}

struct Run<'a> {
    blobs: &'a Blobs,
    diffs: Diffs,
    dir: TempDir,
    counter: usize,
}

impl Run<'_> {
    fn check(&mut self, name: &str, got: Value, want: &Value) {
        self.diffs.check(name, "", &norm(got).to_string(), &norm(want.clone()).to_string());
    }

    fn scratch(&mut self) -> String {
        self.counter += 1;
        let dir = self.dir.path(&format!("s{}", self.counter));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The card file before a step and the local cards (`<dir>/local-<i>.raw`, missing for null).
    fn prepare(&mut self, step: &Value) -> (String, String, Vec<String>) {
        let dir = self.scratch();
        let file = format!("{dir}\\card.raw");
        if let Some(start) = step.get("start").and_then(Value::as_str) {
            let mut data = self.blobs[start].clone();
            if let Some(cut) = step.get("startCut").and_then(Value::as_u64) {
                data.truncate(cut as usize);
            }
            if let Some(extra) = step.get("startExtra").and_then(Value::as_u64) {
                data.extend(pattern(extra as usize, 99));
            }
            std::fs::write(&file, data).unwrap();
        }
        let mut local = Vec::new();
        for (i, l) in step.get("local").and_then(Value::as_array).cloned().unwrap_or_default().iter().enumerate() {
            let p = format!("{dir}\\local-{i}.raw");
            if let Some(name) = l.as_str() {
                std::fs::write(&p, &self.blobs[name]).unwrap();
            }
            local.push(p);
        }
        if step.get("localSelf").and_then(Value::as_bool) == Some(true) {
            local.push(format!("{dir}\\.\\card.raw"));
        }
        (dir, file, local)
    }

    fn told(&self, result: Result<Value, GamesError>, calls: &Calls, progress: &[PackProgress], file: &str) -> Value {
        match result {
            Ok(answer) => json!({ "answer": answer, "progress": progress_told(progress), "fetched": sorted_calls(calls), "file": file_told(file) }),
            Err(err) => json!({ "error": err.js_string(), "progress": Value::Null, "fetched": !calls.lock().unwrap().is_empty(), "file": Value::Null }),
        }
    }

    async fn step(&mut self, step: &Value) {
        let op = step["op"].as_str().unwrap();
        let blobs = self.blobs;
        let name = format!("{op} {}", step.get("name").or(step.get("blob")).map(|v| v.to_string()).unwrap_or_default());
        let pick = |keys: &[&str]| -> Value { Value::Object(keys.iter().filter_map(|k| step.get(*k).map(|v| ((*k).to_owned(), v.clone()))).collect()) };
        match op {
            "parseIndex" => {
                let got = match parse_index(&blobs[step["blob"].as_str().unwrap()]) {
                    Ok(i) => json!({ "index": index_answer(&i), "plain": index_answer(&plain_card_index(&i)) }),
                    Err(err) => json!({ "error": err.js_string() }),
                };
                self.check(&name, got, &pick(&["index", "plain", "error"]));
            }
            "planRuns" => {
                let mut index = parse_index(&blobs[step["blob"].as_str().unwrap()]).unwrap();
                if step["plain"].as_bool().unwrap() {
                    index = plain_card_index(&index);
                }
                let wanted: Vec<usize> = step["wanted"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
                let runs: Vec<Value> = plan_runs(&index, &wanted)
                    .iter()
                    .map(|r| {
                        json!({ "first": r.first, "last": r.last, "pieces": r.pieces.iter().map(|p| json!({
                            "offset": p.offset, "length": p.length, "stored": p.stored, "targets": p.targets,
                        })).collect::<Vec<_>>() })
                    })
                    .collect();
                self.check(&format!("{name} {} {}", step["plain"], wanted.len()), json!(runs), &step["runs"]);
            }
            "assembleCard" => {
                let (_dir, file, local) = self.prepare(step);
                let abort = Controller::new();
                if step.get("abortBefore").and_then(Value::as_bool) == Some(true) {
                    abort.abort(None);
                }
                let parts_json = step["parts"].as_array().unwrap();
                let files = parts_json.iter().map(|p| (p["url"].as_str().unwrap().to_owned(), p["blob"].as_str().unwrap().to_owned())).collect();
                let (fetch, calls) = stand_in(blobs, files, step, abort.clone());
                let parts: Vec<StoreFile> = parts_json.iter().map(|p| StoreFile { url: p["url"].as_str().unwrap().to_owned(), bytes: p["bytes"].as_u64().unwrap() }).collect();
                let progress: Arc<Mutex<Vec<PackProgress>>> = Arc::default();
                let p = progress.clone();
                let on = move |x: PackProgress| p.lock().unwrap().push(x);
                let signal = abort.signal();
                let result = async {
                    let index = parse_index(&blobs[step["index"].as_str().unwrap()])?;
                    let index = if step.get("plain").and_then(Value::as_bool) == Some(true) { plain_card_index(&index) } else { index };
                    let r = assemble_card(AssembleCard { file: &file, index: &index, parts: &parts, fetch_range: &fetch, signal: Some(&signal), on_progress: Some(&on), local: &local }).await?;
                    Ok(json!({ "fetchedBytes": r.fetched_bytes, "keptChunks": r.kept_chunks, "writtenChunks": r.written_chunks, "copiedChunks": r.copied_chunks }))
                }
                .await;
                let got = self.told(result, &calls, &progress.lock().unwrap(), &file);
                self.check(&name, got, &pick(&["answer", "error", "progress", "fetched", "file"]));
            }
            "parseCardFiles" => {
                let got = match parse_card_files(&blobs[step["blob"].as_str().unwrap()]) {
                    Ok(l) => json!({ "list": files_answer(&l), "downloadBytes": list_download_bytes(&l) }),
                    Err(err) => json!({ "error": err.js_string() }),
                };
                self.check(&name, got, &pick(&["list", "downloadBytes", "error"]));
            }
            "filePieceRuns" => {
                let files: Vec<FileRuns> = step["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| FileRuns {
                        size: f["size"].as_u64().unwrap(),
                        runs: f["runs"].as_array().unwrap().iter().map(|r| (r[0].as_u64().unwrap(), r[1].as_u64().unwrap())).collect(),
                    })
                    .collect();
                let got: Vec<Value> = file_piece_runs(&files).iter().map(|runs| json!(runs.iter().map(|(o, n)| json!([o, n])).collect::<Vec<_>>())).collect();
                self.check(&name, json!(got), &step["answer"]);
            }
            "localPieces" => {
                let dir = self.scratch();
                let file = format!("{dir}\\local.raw");
                if let Some(b) = step["blob"].as_str() {
                    std::fs::write(&file, &blobs[b]).unwrap();
                }
                let reads: Arc<Mutex<Vec<u64>>> = Arc::default();
                let r = reads.clone();
                let on_read = move |n: u64| r.lock().unwrap().push(n);
                let abort = Controller::new();
                let aborted = step.get("aborted").and_then(Value::as_bool) == Some(true);
                if aborted {
                    abort.abort(None);
                }
                let signal = abort.signal();
                let got = match local_pieces(&file, Some(&signal), if aborted { None } else { Some(&on_read) }).await {
                    Ok(map) => {
                        // (A Map whose order nothing reads: compared by key.)
                        let mut entries: Vec<(String, Value)> = map.into_iter().map(|(k, runs)| (k, json!(runs.iter().map(|(o, n)| json!([o, n])).collect::<Vec<_>>()))).collect();
                        entries.sort_by(|a, b| a.0.cmp(&b.0));
                        json!({ "answer": entries.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(), "reads": *reads.lock().unwrap() })
                    }
                    Err(err) => json!({ "error": err.js_string(), "reads": *reads.lock().unwrap() }),
                };
                let mut want = pick(&["answer", "error", "reads"]);
                if let Some(Value::Array(a)) = want.get_mut("answer") {
                    a.sort_by(|x, y| x[0].as_str().cmp(&y[0].as_str()));
                }
                self.check(&name, got, &want);
            }
            "assembleFromFiles" => {
                let (_dir, file, local) = self.prepare(step);
                let abort = Controller::new();
                if step.get("abortBefore").and_then(Value::as_bool) == Some(true) {
                    abort.abort(None);
                }
                let (files, from): (HashMap<String, String>, Option<AssembleSource>) = match &step["from"] {
                    Value::Null => (HashMap::new(), None),
                    f if f["kind"] == "plain" => {
                        let url = f["url"].as_str().unwrap().to_owned();
                        (HashMap::from([(url.clone(), f["blob"].as_str().unwrap().to_owned())]), Some(AssembleSource::Plain(url)))
                    }
                    f => {
                        let packs = f["packs"].as_array().unwrap();
                        (
                            packs.iter().map(|p| (p["url"].as_str().unwrap().to_owned(), p["blob"].as_str().unwrap().to_owned())).collect(),
                            Some(AssembleSource::Packs(packs.iter().map(|p| StoreFile { url: p["url"].as_str().unwrap().to_owned(), bytes: p["bytes"].as_u64().unwrap() }).collect())),
                        )
                    }
                };
                let (fetch, calls) = stand_in(blobs, files, step, abort.clone());
                let progress: Arc<Mutex<Vec<PackProgress>>> = Arc::default();
                let p = progress.clone();
                let on = move |x: PackProgress| p.lock().unwrap().push(x);
                let signal = abort.signal();
                let result = async {
                    let list = parse_card_files(&blobs[step["list"].as_str().unwrap()])?;
                    let r = assemble_from_files(AssembleFromFiles { file: &file, list: &list, local: &local, from: from.as_ref(), fetch_range: &fetch, signal: Some(&signal), on_progress: Some(&on) }).await?;
                    Ok(json!({ "fetchedBytes": r.fetched_bytes, "copiedBytes": r.copied_bytes, "keptBytes": r.kept_bytes, "missing": r.missing, "checkMs": "N", "downloadMs": "N" }))
                }
                .await;
                let got = self.told(result, &calls, &progress.lock().unwrap(), &file);
                self.check(&name, got, &pick(&["answer", "error", "progress", "fetched", "file"]));
            }
            other => panic!("no step {other}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn packs_and_card_lists_as_pack_ts_and_card_files_ts() {
    let g = golden("cards.json.gz");
    let blobs = blobs_of(g["blobs"].as_object().unwrap());
    let steps = g["steps"].as_array().unwrap();
    let mut run = Run { blobs: &blobs, diffs: Diffs::default(), dir: TempDir::new("cards-golden-"), counter: 0 };
    for step in steps {
        run.step(step).await;
    }
    run.diffs.finish(steps.len());
}
