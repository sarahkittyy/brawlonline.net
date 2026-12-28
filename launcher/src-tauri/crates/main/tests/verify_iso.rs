//! The disc image check's cases, and its recorded golden files.

mod common;

use common::{golden, node_eval, Scratch};
use futures::FutureExt;
use ppo_common::types::IsoValidity;
use ppo_dolphin_base::game_data::{read_game_data, ByteProgress, DiscPlatform, GameData, GameDataFn};
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::DolphinError;
use ppo_main::node_stat::{mtime_date_ms, mtime_ms};
use ppo_main::verify_iso::{
    check_iso_header, describe_header, judge_game_data, md5_to_validity, verify_iso, verify_iso_cached,
    verify_iso_cached_at, verify_iso_detailed,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn header(id: &str, revision: u8) -> Vec<u8> {
    let mut b = vec![0u8; 64];
    b[..id.len()].copy_from_slice(id.as_bytes());
    b[7] = revision;
    b
}

fn container(magic: &[u8]) -> Vec<u8> {
    let mut b = magic.to_vec();
    b.resize(magic.len() + 60, 0);
    b
}

fn base_data() -> GameData {
    GameData {
        game_id: "RSBE01".into(),
        revision: JsNumber(2.0),
        platform: DiscPlatform::Wii,
        data_offset: Some(JsNumber(0xf800000 as f64)),
        tmd_sha1: Some("4f952258cd18278be7f9f3fa66efed82c0342898".into()),
        h3_ok: true,
        used_block_errors: Some(JsNumber(0.0)),
        unused_block_errors: Some(JsNumber(8088.0)),
        game_data: Some("e6ae2404f96cff10be1c4dda8559001c3a7dfd34".into()),
    }
}

/// The test file's `gameData(over)`: reports the whole disc read and answers with `data`.
fn game_data(data: GameData) -> GameDataFn {
    Arc::new(move |_disc_path: String, on_progress: Option<ByteProgress>| {
        let data = data.clone();
        async move {
            if let Some(on_progress) = on_progress {
                on_progress(8511160320.0, 8511160320.0);
            }
            Ok(data)
        }
        .boxed()
    })
}

fn failing(message: &'static str, code: Option<&'static str>) -> GameDataFn {
    Arc::new(move |_disc_path: String, _on_progress: Option<ByteProgress>| {
        async move { Err(DolphinError { message: message.into(), code, name: None }) }.boxed()
    })
}

fn is_md5(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `/<before>MD5 [0-9a-f]{32}<after>$/`: what is left of `text` before the match.
fn before_md5<'a>(text: &'a str, after: &str) -> Option<&'a str> {
    let rest = text.strip_suffix(after)?;
    let at = rest.len().checked_sub(32)?;
    (rest.is_char_boundary(at) && is_md5(&rest[at..])).then(|| rest[..at].strip_suffix("MD5 ")).flatten()
}

#[test]
fn accepts_exactly_the_ntsc_u_brawl_rev_1_and_rev_2_md5s() {
    assert_eq!(md5_to_validity("d18726e6dfdc8bdbdad540b561051087"), IsoValidity::Valid);
    assert_eq!(md5_to_validity("52CE7160CED2505AD5E397477D0EA4FE"), IsoValidity::Valid);
    assert_eq!(md5_to_validity("00000000000000000000000000000000"), IsoValidity::Invalid);
}

#[tokio::test]
async fn rejects_other_games_and_revisions_from_the_header_without_hashing() {
    let dir = Scratch::new("ppo-iso-");
    let melee = dir.write("melee.iso", &header("GALE01", 2));
    assert!(!check_iso_header(&melee).await.unwrap());
    let rev0 = dir.write("rev0.iso", &header("RSBE01", 0));
    assert!(!check_iso_header(&rev0).await.unwrap());
    let rev2 = dir.write("rev2.iso", &header("RSBE01", 2));
    assert!(check_iso_header(&rev2).await.unwrap());
}

#[tokio::test]
async fn rejects_a_brawl_header_whose_contents_do_not_match_never_answering_unknown() {
    let dir = Scratch::new("ppo-iso-");
    let fake = dir.write("modded.iso", &header("RSBE01", 1));
    assert_eq!(verify_iso(&fake, None, None).await.unwrap(), IsoValidity::Invalid);
    let cache = dir.path("cache.json");
    let first = verify_iso_cached(&fake, &cache, None, None).await.unwrap();
    assert_eq!(first.valid, IsoValidity::Invalid);
    assert!(!first.cached);
    let again = verify_iso_cached(&fake, &cache, None, None).await.unwrap();
    assert_eq!(again.valid, IsoValidity::Invalid);
    assert!(again.cached);
    assert!(again.detail.contains(&first.detail));
}

#[tokio::test]
async fn says_why_an_image_was_rejected() {
    let dir = Scratch::new("ppo-iso-");
    let melee = dir.write("melee.iso", &header("GALE01", 2));
    let wrong_game = verify_iso_detailed(&melee, None, None).await.unwrap();
    assert_eq!(wrong_game.valid, IsoValidity::Invalid);
    assert_eq!(
        wrong_game.detail,
        "64 bytes, header [47 41 4c 45 30 31 00 02] (game ID \"GALE01\", revision 2) is not RSBE01 revision 1 or 2"
    );

    let fake = dir.write("modded.iso", &header("RSBE01", 1));
    let wrong_hash = verify_iso_detailed(&fake, None, None).await.unwrap();
    assert_eq!(wrong_hash.valid, IsoValidity::Invalid);
    // /^64 bytes, header \[52 53 42 45 30 31 00 01\] .* MD5 [0-9a-f]{32} is not an accepted image$/
    let before = before_md5(&wrong_hash.detail, " is not an accepted image").expect(&wrong_hash.detail);
    assert!(before.starts_with("64 bytes, header [52 53 42 45 30 31 00 01] ") && before.ends_with(' '), "{}", wrong_hash.detail);

    let empty = dir.write("empty.iso", &[]);
    assert_eq!(
        verify_iso_detailed(&empty, None, None).await.unwrap().detail,
        "0 bytes, header [] (game ID \"\") is not RSBE01 revision 1 or 2"
    );
}

#[tokio::test]
async fn accepts_any_image_of_an_accepted_disc_by_its_game_data_a_wbfs_a_scrubbed_iso() {
    let dir = Scratch::new("ppo-iso-");
    let wbfs = dir.write("RSBE01.wbfs", &container(b"WBFS"));
    let seen = Arc::new(Mutex::new(Vec::<f64>::new()));
    let on_progress: ByteProgress = {
        let seen = seen.clone();
        Arc::new(move |done, _total| seen.lock().unwrap().push(done))
    };
    let result = verify_iso_detailed(&wbfs, Some(on_progress), Some(game_data(base_data()))).await.unwrap();
    assert_eq!(result.valid, IsoValidity::Valid);
    assert_eq!(
        result.detail,
        "64 bytes, WBFS, game ID RSBE01, revision 2, game partition at 0xf800000, game data \
         e6ae2404f96cff10be1c4dda8559001c3a7dfd34, 8088 unused blocks scrubbed (NTSC-U Rev 2)"
    );
    assert_eq!(*seen.lock().unwrap(), vec![8511160320.0]);
    let scrubbed = dir.write("scrubbed.iso", &header("RSBE01", 1));
    let rev1 = verify_iso_detailed(
        &scrubbed,
        None,
        Some(game_data(GameData {
            revision: JsNumber(1.0),
            game_data: Some("0d79fc54ef81e223b65eb8d4b1854643fc677554".into()),
            ..base_data()
        })),
    )
    .await
    .unwrap();
    assert_eq!(rev1.valid, IsoValidity::Valid);
    // /^64 bytes, plain image, .* \(NTSC-U Rev 1\)$/
    assert!(rev1.detail.starts_with("64 bytes, plain image, ") && rev1.detail.ends_with(" (NTSC-U Rev 1)"), "{}", rev1.detail);
}

#[tokio::test]
async fn rejects_an_image_whose_game_data_is_damaged_modified_or_another_discs() {
    let dir = Scratch::new("ppo-iso-");
    let wbfs = dir.write("damaged.wbfs", &container(b"WBFS"));
    let damaged = verify_iso_detailed(
        &wbfs,
        None,
        Some(game_data(GameData { used_block_errors: Some(JsNumber(64.0)), game_data: None, ..base_data() })),
    )
    .await
    .unwrap();
    assert_eq!(damaged.valid, IsoValidity::Invalid);
    assert!(damaged.detail.contains("64 blocks of the game's data fail their hash check"));
    let pal = verify_iso_detailed(
        &wbfs,
        None,
        Some(game_data(GameData { game_id: "RSBP01".into(), game_data: Some("a".repeat(40)), ..base_data() })),
    )
    .await
    .unwrap();
    assert_eq!(pal.valid, IsoValidity::Invalid);
    // /game ID RSBP01, .*: not an accepted Brawl disc$/
    assert!(pal.detail.contains("game ID RSBP01, ") && pal.detail.ends_with(": not an accepted Brawl disc"), "{}", pal.detail);
}

#[tokio::test]
async fn checks_a_plain_images_md5_when_dolphintool_fails_and_needs_dolphintool_for_any_other_format() {
    let dir = Scratch::new("ppo-iso-");
    let fake = dir.write("modded.iso", &header("RSBE01", 1));
    let fail = || failing("DolphinTool.exe: spawn EPERM", None);
    let plain = verify_iso_detailed(&fake, None, Some(fail())).await.unwrap();
    assert_eq!(plain.valid, IsoValidity::Invalid);
    assert!(
        before_md5(
            &plain.detail,
            " is not an accepted image; DolphinTool failed (DolphinTool.exe: spawn EPERM), MD5 instead"
        )
        .is_some(),
        "{}",
        plain.detail
    );
    let rvz = dir.write("brawl.rvz", &container(b"RVZ\x01"));
    let err = verify_iso_detailed(&rvz, None, Some(fail())).await.unwrap_err();
    assert!(err.message.contains("spawn EPERM"));
    let without = verify_iso_detailed(&rvz, None, None).await.unwrap();
    assert_eq!(without.valid, IsoValidity::Invalid);
    assert_eq!(without.detail, "64 bytes, RVZ: DolphinTool is needed to read it");
}

fn stat_json(path: &str) -> (f64, f64) {
    let stat = std::fs::metadata(path).unwrap();
    (stat.len() as f64, mtime_ms(&stat))
}

#[tokio::test]
async fn checks_again_an_image_a_launcher_before_game_data_checks_rejected() {
    let dir = Scratch::new("ppo-iso-");
    let wbfs = dir.write("brawl.wbfs", &container(b"WBFS"));
    let (size, mtime) = stat_json(&wbfs);
    let cache = dir.path("cache.json");
    let mut old = serde_json::Map::new();
    old.insert(wbfs.clone(), json!({ "size": size, "mtimeMs": mtime, "valid": "INVALID", "detail": "old" }));
    std::fs::write(&cache, serde_json::to_string(&old).unwrap()).unwrap();
    let result = verify_iso_cached(&wbfs, &cache, None, Some(game_data(base_data()))).await.unwrap();
    assert!(!result.cached);
    assert_eq!(result.valid, IsoValidity::Valid);
    assert!(verify_iso_cached(&wbfs, &cache, None, Some(game_data(base_data()))).await.unwrap().cached);
}

#[tokio::test]
async fn checks_again_a_v2_rejection_not_a_v2_acceptance() {
    let dir = Scratch::new("ppo-iso-");
    let wbfs = dir.write("RSBE01.wbfs", &container(b"WBFS"));
    let rvz = dir.write("brawl.rvz", &container(b"RVZ\x01"));
    let cache = dir.path("cache.json");
    let entry = |p: &str, valid: &str| {
        let (size, mtime) = stat_json(p);
        json!({ "v": 2, "size": size, "mtimeMs": mtime, "valid": valid, "detail": "v2" })
    };
    let mut old = serde_json::Map::new();
    old.insert(wbfs.clone(), entry(&wbfs, "INVALID"));
    old.insert(rvz.clone(), entry(&rvz, "VALID"));
    std::fs::write(&cache, serde_json::to_string(&old).unwrap()).unwrap();
    let rechecked = verify_iso_cached(&wbfs, &cache, None, Some(game_data(base_data()))).await.unwrap();
    assert!(!rechecked.cached);
    assert_eq!(rechecked.valid, IsoValidity::Valid);
    let kept = verify_iso_cached(&rvz, &cache, None, Some(game_data(base_data()))).await.unwrap();
    assert!(kept.cached);
    assert_eq!(kept.valid, IsoValidity::Valid);
}

/// Bug report #975: DolphinTool accepted a plain image cut short (a download that stopped).
#[tokio::test]
async fn checks_again_an_accepted_plain_image_smaller_than_the_disc() {
    let dir = Scratch::new("ppo-iso-");
    let iso = dir.write("brawl.iso", &container(b"RSBE01\x00\x02"));
    let rvz = dir.write("brawl.rvz", &container(b"RVZ\x01"));
    let cache = dir.path("cache.json");
    let cut_short = || game_data(GameData { used_block_errors: Some(JsNumber(9.0)), game_data: None, ..base_data() });
    for v in [2, 3] {
        let entry = |p: &str, valid: &str, format: &str| {
            let (size, mtime) = stat_json(p);
            json!({ "v": v, "size": size, "mtimeMs": mtime, "valid": valid, "detail": format!("{size} bytes, {format}, game ID RSBE01") })
        };
        let mut old = serde_json::Map::new();
        old.insert(iso.clone(), entry(&iso, "VALID", "plain image"));
        old.insert(rvz.clone(), entry(&rvz, "VALID", "RVZ"));
        std::fs::write(&cache, serde_json::to_string(&old).unwrap()).unwrap();
        let rechecked = verify_iso_cached(&iso, &cache, None, Some(cut_short())).await.unwrap();
        assert!(!rechecked.cached);
        assert_eq!(rechecked.valid, IsoValidity::Invalid);
        assert!(verify_iso_cached(&iso, &cache, None, Some(cut_short())).await.unwrap().cached);
        assert!(verify_iso_cached(&rvz, &cache, None, Some(cut_short())).await.unwrap().cached);
    }
}

/// Bug report #1120: a dump of only Brawl's first layer lacks only movies, but version 4 refused it.
#[tokio::test]
async fn checks_again_a_refused_plain_image_smaller_than_the_disc() {
    let dir = Scratch::new("ppo-iso-");
    let iso = dir.write("brawl.iso", &container(b"RSBE01\x00\x02"));
    let wbfs = dir.write("brawl.wbfs", &container(b"WBFS"));
    let cache = dir.path("cache.json");
    let entry = |p: &str, valid: &str, format: &str| {
        let (size, mtime) = stat_json(p);
        json!({ "v": 4, "size": size, "mtimeMs": mtime, "valid": valid, "detail": format!("{size} bytes, {format}, game ID RSBE01") })
    };
    let write = |entries: &[(&String, Value)]| {
        let old: serde_json::Map<String, Value> = entries.iter().map(|(p, e)| ((*p).clone(), e.clone())).collect();
        std::fs::write(&cache, serde_json::to_string(&old).unwrap()).unwrap();
    };
    write(&[(&iso, entry(&iso, "INVALID", "plain image")), (&wbfs, entry(&wbfs, "INVALID", "WBFS"))]);
    let rechecked = verify_iso_cached(&iso, &cache, None, Some(game_data(base_data()))).await.unwrap();
    assert!(!rechecked.cached);
    assert_eq!(rechecked.valid, IsoValidity::Valid);
    assert!(verify_iso_cached(&wbfs, &cache, None, Some(game_data(base_data()))).await.unwrap().cached);
    write(&[(&iso, entry(&iso, "VALID", "plain image"))]);
    assert!(verify_iso_cached(&iso, &cache, None, Some(game_data(base_data()))).await.unwrap().cached);
}

// Hashing an 8.5 GB image takes a while: opt in with PPO_TEST_REAL_ISO=<path to a Brawl ISO>.
#[tokio::test]
async fn accepts_a_real_brawl_image() {
    let Ok(iso) = std::env::var("PPO_TEST_REAL_ISO") else { return };
    let result = verify_iso_detailed(&iso, None, None).await.unwrap();
    assert_eq!(result.valid, IsoValidity::Valid);
    // /^8511160320 bytes, MD5 [0-9a-f]{32} \(NTSC-U Rev [12]\)$/
    let rev = result.detail.strip_suffix(" (NTSC-U Rev 1)").or(result.detail.strip_suffix(" (NTSC-U Rev 2)")).expect(&result.detail);
    assert!(rev.strip_prefix("8511160320 bytes, MD5 ").is_some_and(is_md5), "{}", result.detail);
}

// With DolphinTool: PPO_TEST_DOLPHIN_TOOL=<DolphinTool> PPO_TEST_REAL_DISCS=<image>;<image>;...
// (any formats of accepted discs).
#[tokio::test]
async fn accepts_real_brawl_images_in_any_format_by_their_game_data() {
    let (Ok(tool), Ok(discs)) = (std::env::var("PPO_TEST_DOLPHIN_TOOL"), std::env::var("PPO_TEST_REAL_DISCS")) else { return };
    for disc in discs.split(';') {
        let tool = tool.clone();
        let reader: GameDataFn = Arc::new(move |p: String, on_progress: Option<ByteProgress>| {
            let tool = tool.clone();
            async move { read_game_data(&tool, &p, on_progress).await }.boxed()
        });
        let result = verify_iso_detailed(disc, None, Some(reader)).await.unwrap();
        assert_eq!(result.valid, IsoValidity::Valid, "{disc}: {}", result.detail);
    }
}

// ---- The golden file (tests/golden/verify_iso.json) ----

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_else(|| panic!("{key} of {value}")).to_string()
}

/// The script's `gameDataOf(mode)`.
fn game_data_of(mode: &Value) -> Option<GameDataFn> {
    match mode["kind"].as_str().unwrap() {
        "none" => None,
        "data" => {
            let mut data = serde_json::to_value(base_data()).unwrap();
            for (key, value) in mode["over"].as_object().unwrap() {
                data[key] = value.clone();
            }
            let data: GameData = serde_json::from_value(data).unwrap();
            Some(Arc::new(move |_disc_path: String, on_progress: Option<ByteProgress>| {
                let data = data.clone();
                async move {
                    if let Some(on_progress) = on_progress {
                        on_progress(0.0, 8511160320.0);
                        on_progress(8511160320.0, 8511160320.0);
                    }
                    Ok(data)
                }
                .boxed()
            }))
        }
        _ => {
            let message: &'static str = Box::leak(text(mode, "message").into_boxed_str());
            let code: Option<&'static str> = mode.get("code").and_then(Value::as_str).map(|c| &*Box::leak(c.to_string().into_boxed_str()));
            Some(failing(message, code))
        }
    }
}

#[test]
fn golden_headers_md5s_and_game_data() {
    let golden = golden("verify_iso");
    let headers = golden["headers"].as_array().unwrap();
    assert_eq!(headers.len(), 68);
    for case in headers {
        assert_eq!(describe_header(&unhex(&text(case, "header"))), text(case, "text"), "{case}");
    }
    for case in golden["md5s"].as_array().unwrap() {
        assert_eq!(md5_to_validity(&text(case, "md5")).as_str(), text(case, "valid"), "{case}");
    }
    let judged = golden["judged"].as_array().unwrap();
    assert_eq!(judged.len(), 10);
    for case in judged {
        let data: GameData = serde_json::from_value(case["data"].clone()).unwrap();
        let answer = judge_game_data(&data);
        ppo_common::assert_json_eq!(json!({ "valid": answer.valid.as_str(), "detail": answer.detail }), case["judged"], "{case}");
    }
}

#[tokio::test]
async fn golden_checks_of_files() {
    let golden = golden("verify_iso");
    let dir = Scratch::new("ppo-iso-golden-");
    let sep = std::path::MAIN_SEPARATOR.to_string();
    let prefix = format!("{}{sep}", dir.0.to_string_lossy());
    for file in golden["files"].as_array().unwrap() {
        dir.write(&text(file, "name"), &unhex(&text(file, "bytes")));
    }
    let detailed = golden["detailed"].as_array().unwrap();
    assert_eq!(detailed.len(), 18 * 7);
    for case in detailed {
        let path = dir.path(&text(case, "file"));
        let progress = Arc::new(Mutex::new(Vec::<Value>::new()));
        let on_progress: ByteProgress = {
            let progress = progress.clone();
            Arc::new(move |done, total| progress.lock().unwrap().push(json!([done, total])))
        };
        let answer = match verify_iso_detailed(&path, Some(on_progress), game_data_of(&case["mode"])).await {
            Ok(check) => json!({ "valid": check.valid.as_str(), "detail": check.detail }),
            Err(err) => json!({ "error": err.message.replace(&prefix, "%DIR%"), "code": err.code }),
        };
        ppo_common::assert_json_eq!(answer, case["answer"], "{} {}", case["file"], case["mode"]);
        let expected: Vec<Value> = case["progress"].as_array().unwrap().iter().map(|p| json!([p[0].as_f64(), p[1].as_f64()])).collect();
        ppo_common::assert_json_eq!(*progress.lock().unwrap(), expected, "{} {}", case["file"], case["mode"]);
    }
    for case in golden["missing"].as_array().unwrap() {
        let err = verify_iso_detailed(&dir.path("gone.iso"), None, game_data_of(&case["mode"])).await.unwrap_err();
        ppo_common::assert_json_eq!(json!({ "error": err.message.replace(&prefix, "%DIR%"), "code": err.code }), json!({ "error": case["error"], "code": case["code"] }));
    }
}

/// An image that cannot be read (tests/golden/verify_iso_unreadable.json, recorded on Windows): a
/// folder (Node opens it and its read fails: `EISDIR: illegal operation on a directory, read`, with
/// no path), a missing file, and a file another handle holds with no sharing.
#[cfg(windows)]
#[tokio::test]
async fn golden_images_that_cannot_be_read() {
    use std::os::windows::fs::OpenOptionsExt;
    let golden = golden("verify_iso_unreadable");
    let dir = Scratch::new("ppo-iso-unreadable-");
    let prefix = format!("{}\\", dir.0.to_string_lossy());
    std::fs::create_dir_all(dir.path("folder.iso")).unwrap();
    let locked = dir.write("locked.iso", b"RSBE01\x00\x01");
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&locked).unwrap();
    let cases = golden["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    let shown = |result: Result<Value, ppo_main::MainError>| match result {
        Ok(answer) => json!({ "answer": answer }),
        Err(err) => json!({ "message": err.message.replace(&prefix, "%DIR%"), "code": err.code }),
    };
    let expected = |case: &Value| match case.get("answer") {
        Some(answer) => json!({ "answer": answer }),
        None => json!({ "message": case["message"], "code": case["code"] }),
    };
    for case in cases {
        let name = text(case, "name");
        let path = dir.path(&name);
        let header = shown(check_iso_header(&path).await.map(|ok| json!(ok)));
        ppo_common::assert_json_eq!(header, expected(&case["checkIsoHeader"]), "checkIsoHeader {name}");
        let detailed = shown(verify_iso_detailed(&path, None, None).await.map(|c| json!({ "valid": c.valid.as_str(), "detail": c.detail })));
        ppo_common::assert_json_eq!(detailed, expected(&case["verifyIsoDetailed"]), "verifyIsoDetailed {name}");
        let cached = shown(
            verify_iso_cached(&path, &dir.path("cache.json"), None, None)
                .await
                .map(|c| json!({ "valid": c.valid.as_str(), "detail": c.detail, "cached": c.cached })),
        );
        ppo_common::assert_json_eq!(cached, expected(&case["verifyIsoCached"]), "verifyIsoCached {name}");
        // The stack's first line is "Error: " and the message (check_iso.rs logs the stack).
        for call in ["checkIsoHeader", "verifyIsoDetailed", "verifyIsoCached"] {
            if let Some(message) = case[call]["message"].as_str() {
                assert_eq!(case[call]["stack"], json!(format!("Error: {message}")));
            }
        }
    }
    drop(held);
}

#[tokio::test]
async fn golden_cache_files() {
    let golden = golden("verify_iso");
    let dir = Scratch::new("ppo-iso-golden-");
    for file in golden["files"].as_array().unwrap() {
        dir.write(&text(file, "name"), &unhex(&text(file, "bytes")));
    }
    let cache_file = dir.path("cache.json");
    let cached = golden["cached"].as_array().unwrap();
    assert_eq!(cached.len(), 2 * 33 * 2);
    // 2026-12-13T10:00:00.123Z
    let now = 1_797_156_000_123_i64;
    for case in cached {
        let path = dir.path(&text(case, "file"));
        let json_path = serde_json::to_string(&path).unwrap();
        let (size, mtime) = stat_json(&path);
        let mtime_text = ppo_common::js::number_to_string(mtime);
        let _ = std::fs::remove_file(&cache_file);
        if let Some(template) = case["template"].as_str() {
            let content = template
                .replace("%PATH%", &json_path)
                .replace("%SIZE%", &ppo_common::js::number_to_string(size))
                .replace("%MTIME%", &mtime_text);
            std::fs::write(&cache_file, content).unwrap();
        }
        let answer = match verify_iso_cached_at(&path, &cache_file, None, game_data_of(&case["mode"]), || now).await {
            Ok(check) => json!({ "valid": check.valid.as_str(), "detail": check.detail, "cached": check.cached }),
            Err(err) => json!({ "error": err.message.replace(&path, "%PATH%") }),
        };
        ppo_common::assert_json_eq!(answer, case["answer"], "{} {} {}", case["file"], case["template"], case["mode"]);
        let after = std::fs::read_to_string(&cache_file).ok().map(|after| {
            after
                .replace(&json_path, "%PATH%")
                .replace(&mtime_text, "%MTIME%")
                // (The script writes %NOW% for every time, also one a kept file already had.)
                .replace("\"checkedAt\": \"2026-12-13T10:00:00.123Z\"", "\"checkedAt\": \"%NOW%\"")
                .replace("\"checkedAt\": \"2026-12-01T10:00:00.000Z\"", "\"checkedAt\": \"%NOW%\"")
        });
        ppo_common::assert_json_eq!(json!(after), case["after"], "{} {} {}", case["file"], case["template"], case["mode"]);
    }
}

/// `stats.mtimeMs` and `stats.mtime` of files with times of every kind, as the launcher's Node reads them.
#[test]
fn a_files_time_is_what_node_reads() {
    let dir = Scratch::new("ppo-iso-stat-");
    let mut paths = Vec::new();
    // Whole seconds, milliseconds, and the 100 ns steps of a Windows file time around a half millisecond.
    for (i, nanos) in [0u32, 123_000_000, 123_456_700, 999_999_900, 500_000, 499_900, 500_100, 1_500_000, 100].into_iter().enumerate() {
        let path = dir.write(&format!("t{i}.bin"), b"x");
        let time = std::time::UNIX_EPOCH + std::time::Duration::new(1_765_600_000 + i as u64 * 86_400, nanos);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        paths.push(path);
    }
    paths.push(dir.write("now.bin", b"x"));
    let args: Vec<&str> = paths.iter().map(String::as_str).collect();
    let script = "console.log(JSON.stringify(process.argv.slice(1).map((p) => { const s = require('fs').statSync(p); return [s.mtimeMs, s.mtime.getTime(), s.size]; })))";
    let Some(out) = node_eval(script, &args) else { return };
    let node: Vec<(f64, f64, f64)> = serde_json::from_str(out.trim()).unwrap();
    for (path, (ms, date, size)) in paths.iter().zip(node) {
        let stat = std::fs::metadata(path).unwrap();
        assert_eq!(mtime_ms(&stat), ms, "{path}");
        assert_eq!(mtime_date_ms(&stat), date, "{path}");
        assert_eq!(stat.len() as f64, size);
    }
}
