//! The TypeScript's answers (tests/golden/*.json, made by the *.golden.ts beside them) against this
//! crate's.

use ppo_social::chat_text::{clean_bytes, clean_text};
use ppo_social::crypto::*;
use serde_json::Value;

fn golden(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("{key} in {v}"))
}

fn hex(v: &Value, key: &str) -> Vec<u8> {
    from_hex(s(v, key), None).unwrap()
}

fn key(v: &Value, key: &str) -> [u8; 32] {
    hex(v, key).try_into().unwrap()
}

fn opt_hex(bytes: Option<Vec<u8>>) -> Value {
    bytes.map(|b| Value::String(to_hex(&b))).unwrap_or(Value::Null)
}

fn parsed(p: Option<Plaintext>) -> Value {
    match p {
        Some(p) => serde_json::json!({ "seq": p.seq.to_string(), "sig": to_hex(&p.sig), "text": to_hex(&p.text) }),
        None => Value::Null,
    }
}

#[test]
fn crypto_exchanges_are_the_typescripts_byte_for_byte() {
    let g = golden("crypto.json");
    let cases = g["exchanges"].as_array().unwrap();
    assert_eq!(cases.len(), 24);
    for c in cases {
        let sender_seed = key(c, "senderSeed");
        let recipient_seed = key(c, "recipientSeed");
        let sender_kx_secret = key(c, "senderKxSecret");
        let recipient_kx_secret = key(c, "recipientKxSecret");
        let (from, to, group) = (s(c, "from"), s(c, "to"), s(c, "group"));
        let seq: u64 = s(c, "seq").parse().unwrap();
        let text = hex(c, "text");
        let nonce: [u8; 24] = hex(c, "nonce").try_into().unwrap();

        // What this side makes is what the TypeScript made.
        let sender_id_key = identity_public(&sender_seed);
        assert_eq!(to_hex(&sender_id_key), s(c, "senderIdKey"));
        assert_eq!(to_hex(&identity_public(&recipient_seed)), s(c, "recipientIdKey"));
        let sender_kx = kx_public(&sender_kx_secret);
        let recipient_kx = kx_public(&recipient_kx_secret);
        assert_eq!(to_hex(&sender_kx), s(c, "senderKx"));
        assert_eq!(to_hex(&recipient_kx), s(c, "recipientKx"));
        assert_eq!(session_group(from), s(c, "sessionGroup"));
        let kx_sig = sign_kx(&sender_seed, &session_group(from), &sender_kx);
        assert_eq!(to_hex(&kx_sig), s(c, "kxSig"));
        let pair = pair_key(group, &sender_kx_secret, &recipient_kx).unwrap();
        assert_eq!(to_hex(&pair), s(c, "pairKey"));
        assert_eq!(pair_key(group, &recipient_kx_secret, &sender_kx), Some(pair));
        let sig = sign_message(&sender_seed, group, from, seq, &text);
        assert_eq!(to_hex(&sig), s(c, "sig"));
        let plaintext = encode_plaintext(seq, &sig, &text);
        assert_eq!(to_hex(&plaintext), s(c, "plaintext"));
        let ad = box_ad(group, from, to);
        assert_eq!(to_hex(&ad), s(c, "ad"));
        assert_eq!(to_hex(&seal(&pair, &nonce, &ad, &plaintext)), s(c, "box"));

        // What the TypeScript made opens and verifies here.
        let opened = open(&pair, &hex(c, "ad"), &hex(c, "box")).unwrap();
        assert_eq!(to_hex(&opened), s(c, "opened"));
        ppo_common::assert_json_eq!(parsed(parse_plaintext(&opened)), c["parsed"]);
        let p = parse_plaintext(&opened).unwrap();
        assert_eq!(verify_message(&hex(c, "senderIdKey"), group, from, p.seq, &p.text, &p.sig), c["verifies"]);
        assert_eq!(verify_kx(&hex(c, "senderIdKey"), s(c, "sessionGroup"), &hex(c, "senderKx"), &hex(c, "kxSig")), c["kxSigVerifies"]);
    }
}

#[test]
fn crypto_takes_and_refuses_what_the_typescript_does() {
    let g = golden("crypto.json");
    let cases = g["verifyCases"].as_array().unwrap();
    assert!(cases.len() > 70);
    for c in cases {
        let ok = verify_kx(&hex(c, "idKey"), s(c, "group"), &hex(c, "kx"), &hex(c, "sig"));
        ppo_common::assert_json_eq!(Value::Bool(ok), c["ok"], "{}", c["name"]);
    }
    for c in g["idKeys"].as_array().unwrap() {
        ppo_common::assert_json_eq!(Value::Bool(is_valid_identity_key(&hex(c, "key"))), c["valid"], "{}", c["key"]);
    }
    for c in g["pairKeys"].as_array().unwrap() {
        let pair = pair_key(s(c, "group"), &key(c, "secret"), &hex(c, "theirKx"));
        ppo_common::assert_json_eq!(opt_hex(pair.map(|k| k.to_vec())), c["key"], "{}", c["theirKx"]);
    }
    for c in g["opens"].as_array().unwrap() {
        ppo_common::assert_json_eq!(opt_hex(open(&key(c, "key"), &hex(c, "ad"), &hex(c, "box"))), c["opened"], "{}", c["box"]);
    }
    for c in g["plaintexts"].as_array().unwrap() {
        ppo_common::assert_json_eq!(parsed(parse_plaintext(&hex(c, "plaintext"))), c["parsed"]);
    }
    for c in g["fromHexes"].as_array().unwrap() {
        let bytes = c["bytes"].as_u64().map(|n| n as usize);
        ppo_common::assert_json_eq!(opt_hex(from_hex_value(Some(&c["s"]), bytes)), c["out"], "{c}");
    }
    for c in g["groups"].as_array().unwrap() {
        assert_eq!(dm_group(s(c, "a"), s(c, "b")), s(c, "dm"));
        assert_eq!(session_group(s(c, "a")), s(c, "session"));
    }
}

fn text_of(cps: &Value) -> String {
    cps.as_array().unwrap().iter().map(|u| char::from_u32(u.as_u64().unwrap() as u32).unwrap()).collect()
}

fn cps_of(out: Option<String>) -> Value {
    match out {
        Some(s) => Value::Array(s.chars().map(|c| Value::from(c as u32)).collect()),
        None => Value::Null,
    }
}

#[test]
fn chat_text_cleans_as_the_typescript_does() {
    let g = golden("chat_text.json");
    let texts = g["texts"].as_array().unwrap();
    assert!(texts.len() > 1700);
    for c in texts {
        let max = c["max"].as_u64().unwrap() as usize;
        ppo_common::assert_json_eq!(cps_of(clean_text(&text_of(&c["cps"]), max)), c["out"], "{}", c["cps"]);
    }
    let bytes = g["bytes"].as_array().unwrap();
    assert!(bytes.len() > 700);
    for c in bytes {
        let max = c["max"].as_u64().unwrap() as usize;
        ppo_common::assert_json_eq!(cps_of(clean_bytes(&hex(c, "bytes"), max)), c["out"], "{}", c["bytes"]);
    }
}

// ---------------------------------------------------------------- files

use ppo_social::chat_history::{parse_proof, parse_stored_line, ChatHistory, ChatHistoryOptions};
use ppo_social::shared_files::{hidden_file_contents, load_identity_seed, read_hidden_file, write_hidden, HIDDEN_FILE, IDENTITY_FILE};
use ppo_social::types::{ChatLine, ChatProof};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

fn temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{prefix}{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tree(dir: &Path, rel: &str, out: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(dir.join(rel)).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let p = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        if entry.file_type().unwrap().is_dir() {
            tree(dir, &p, out);
        } else {
            out.insert(p, std::fs::read_to_string(entry.path()).unwrap());
        }
    }
}

fn chat_line(v: &Value) -> ChatLine {
    ChatLine {
        id: s(v, "id").into(),
        own: v["own"].as_bool().unwrap(),
        text: s(v, "text").into(),
        at: v["at"].as_f64().unwrap(),
        proof: v.get("proof").map(|p| ChatProof {
            seq: s(p, "seq").into(),
            sig: s(p, "sig").into(),
            raw: p.get("raw").map(|r| r.as_str().unwrap().to_owned()),
        }),
    }
}

fn history_of(dir: &Path, g: &Value) -> ChatHistory {
    let clock = Arc::new(AtomicU64::new(g["clock"].as_u64().unwrap()));
    ChatHistory::new(
        dir,
        ChatHistoryOptions {
            chunk_bytes: g["opts"]["chunkBytes"].as_u64(),
            max_bytes: g["opts"]["maxBytes"].as_u64(),
            max_chunks: g["opts"]["maxChunks"].as_u64().map(|n| n as usize),
            now: Some(Arc::new(move || clock.fetch_add(1, Ordering::SeqCst) as f64)),
        },
    )
}

#[tokio::test]
async fn the_history_writes_the_files_the_typescript_writes() {
    let g = &golden("files.json")["history"];
    let dir = temp_dir("golden-history-");
    let h = history_of(&dir, g);
    for step in g["steps"].as_array().unwrap() {
        if let Some(who) = step.get("append") {
            h.append(who[0].as_str().unwrap(), who[1].as_str().unwrap(), &chat_line(&step["line"]));
        } else {
            let who = &step["setPlayer"];
            h.set_player(who[0].as_str().unwrap(), who[1].as_str().unwrap(), &step["player"]);
        }
    }
    h.flush().await;
    let mut files = BTreeMap::new();
    tree(&dir, "", &mut files);
    let theirs: BTreeMap<String, String> =
        g["files"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect();
    assert!(theirs.len() >= 10);
    assert_eq!(files, theirs);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn the_history_reads_the_typescripts_files_as_it_does() {
    let g = &golden("files.json")["history"];
    let dir = temp_dir("golden-history-");
    // Each file a millisecond newer than the one before, in the order they are written: the history
    // orders conversations by their files' times, and files written within one tick of a coarse
    // clock (Linux) would all have the same time.
    let start = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    for (i, (rel, content)) in g["files"].as_object().unwrap().iter().enumerate() {
        let file = dir.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, content.as_str().unwrap()).unwrap();
        let written = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
        written.set_modified(start + std::time::Duration::from_millis(i as u64)).unwrap();
    }
    let h = history_of(&dir, g);
    let pages = g["pages"].as_array().unwrap();
    assert!(pages.len() > 40);
    for c in pages {
        let exclude: HashSet<String> = c["exclude"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().to_owned()).collect();
        let limit = c["limit"].as_u64().map(|n| n as usize);
        let page = h.page(s(c, "me"), s(c, "them"), c["before"].as_str(), move || exclude, limit).await;
        ppo_common::assert_json_eq!(serde_json::to_value(&page).unwrap(), c["page"], "{} {} {}", c["them"], c["before"], c["limit"]);
    }
    for c in g["conversations"].as_array().unwrap() {
        let list = h.conversations(s(c, "me"), c["limit"].as_u64().map(|n| n as usize)).await;
        let list: Vec<Value> = list
            .into_iter()
            .map(|c| serde_json::json!({ "uid": c.uid, "player": c.player.unwrap_or(Value::Null), "last": c.last }))
            .collect();
        ppo_common::assert_json_eq!(Value::Array(list), c["list"], "{}", c["me"]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stored_lines_and_proofs_parse_as_the_typescripts() {
    let g = golden("files.json");
    for c in g["stored"].as_array().unwrap() {
        let line = parse_stored_line(s(c, "raw")).map(|l| serde_json::to_value(l).unwrap()).unwrap_or(Value::Null);
        ppo_common::assert_json_eq!(line, c["line"], "{}", c["raw"]);
    }
    for c in g["proofs"].as_array().unwrap() {
        let args = c["args"].as_array().unwrap();
        let proof = parse_proof(args.first(), args.get(1), args.get(2)).map(|p| serde_json::to_value(p).unwrap()).unwrap_or(Value::Null);
        ppo_common::assert_json_eq!(proof, c["proof"], "{}", c["args"]);
    }
}

#[tokio::test]
async fn the_ignore_lists_are_the_typescripts_files() {
    let g = &golden("files.json")["hidden"];
    let dir = temp_dir("golden-hidden-");
    for c in g["writes"].as_array().unwrap() {
        let uids: Vec<String> = c["uids"].as_array().unwrap().iter().map(|u| u.as_str().unwrap().to_owned()).collect();
        assert_eq!(hidden_file_contents(&uids), s(c, "file"));
        write_hidden(&dir, &uids, HIDDEN_FILE).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(HIDDEN_FILE)).unwrap(), s(c, "file"));
        ppo_common::assert_json_eq!(serde_json::to_value(read_hidden_file(&dir, HIDDEN_FILE)).unwrap(), c["read"]);
    }
    // Nothing else is left in the folder (the temporary file is gone).
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    for c in g["reads"].as_array().unwrap() {
        let name = if c["content"].is_null() { "none.json" } else { "list.json" };
        if let Some(content) = c["content"].as_str() {
            std::fs::write(dir.join(name), content).unwrap();
        }
        ppo_common::assert_json_eq!(serde_json::to_value(read_hidden_file(&dir, name)).unwrap(), c["read"], "{}", c["content"]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_identity_key_file_is_read_as_the_typescript_reads_it() {
    let g = golden("files.json");
    for c in g["identity"].as_array().unwrap() {
        let dir = temp_dir("golden-identity-");
        std::fs::write(dir.join(IDENTITY_FILE), s(c, "content")).unwrap();
        let seed = to_hex(&load_identity_seed(&dir).unwrap());
        let bad = std::fs::read_to_string(dir.join(format!("{IDENTITY_FILE}.bad"))).ok();
        let now = std::fs::read_to_string(dir.join(IDENTITY_FILE)).unwrap();
        ppo_common::assert_json_eq!(Value::Bool(bad.is_none()), c["kept"], "{}", c["content"]);
        if bad.is_none() {
            assert_eq!(seed, s(c, "seed"));
        }
        ppo_common::assert_json_eq!(bad.map(Value::String).unwrap_or(Value::Null), c["bad"]);
        ppo_common::assert_json_eq!(Value::Bool(now == format!("{seed}\n")), c["written"], "{}", c["content"]);
        // Only the key (and the old file) are left: the temporary file is gone.
        assert!(std::fs::read_dir(&dir).unwrap().count() <= 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn feed_lists_change_as_the_typescripts_do() {
    use ppo_social::feeds::{apply_feed_event, diff_feed, room_list_of};
    use ppo_social::js::json_stringify;
    let g = golden("feeds.json");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 360);
    let mut changed = 0;
    let mut diffs = 0;
    for c in cases {
        assert!(c.get("error").is_none(), "{c}");
        let copy: Option<serde_json::Map<String, Value>> = c["copy"].as_str().map(|text| serde_json::from_str(text).unwrap());
        let ev: Value = serde_json::from_str(s(c, "ev")).unwrap();
        let next = apply_feed_event(copy.as_ref(), &ev);
        let after = next.as_ref().map(|next| json_stringify(&Value::Object(next.clone())));
        assert_eq!(after.as_deref(), c["after"].as_str(), "the list after {} on {}", c["ev"], c["copy"]);
        let rooms = next.as_ref().map(|next| json_stringify(&Value::Object(room_list_of(next))));
        assert_eq!(rooms.as_deref(), c["rooms"].as_str(), "the room list of {}", c["after"]);
        // What the launcher sends its page for that change.
        let diff = match (&copy, &next) {
            (Some(copy), Some(next)) => diff_feed(copy, next).map(|d| json_stringify(&Value::Object(d))),
            _ => None,
        };
        assert_eq!(diff.as_deref(), c["diff"].as_str(), "the changes from {} to {}", c["copy"], c["after"]);
        diffs += diff.is_some() as usize;
        changed += next.is_some() as usize;
    }
    assert_eq!(changed, 299);
    assert_eq!(diffs, 296);
}
