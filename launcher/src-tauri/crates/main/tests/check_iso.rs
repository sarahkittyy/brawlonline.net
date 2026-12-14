//! main/check_iso.ts has no test file: this checks its sharing of a running check, its progress
//! events and its log lines.

mod common;

use common::Scratch;
use futures::FutureExt;
use ppo_common::types::IsoValidity;
use ppo_core::log::Level;
use ppo_dolphin_base::game_data::{ByteProgress, DiscPlatform, GameData, GameDataFn};
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::DolphinError;
use ppo_ipc::{Events, RecordedEvents};
use ppo_main::check_iso::IsoChecker;
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

fn brawl() -> GameData {
    GameData {
        game_id: "RSBE01".into(),
        revision: JsNumber(2.0),
        platform: DiscPlatform::Wii,
        data_offset: Some(JsNumber(0xf800000 as f64)),
        tmd_sha1: Some("4f952258cd18278be7f9f3fa66efed82c0342898".into()),
        h3_ok: true,
        used_block_errors: Some(JsNumber(0.0)),
        unused_block_errors: Some(JsNumber(0.0)),
        game_data: Some("e6ae2404f96cff10be1c4dda8559001c3a7dfd34".into()),
    }
}

#[tokio::test]
async fn one_check_per_image_with_its_progress_and_log_lines() {
    let captured = ppo_core::log::capture();
    let dir = Scratch::new("ppo-check-iso-");
    let mut wbfs = b"WBFS".to_vec();
    wbfs.resize(64, 0);
    let image = dir.write("RSBE01.wbfs", &wbfs);
    let user_data = dir.path("userData");
    std::fs::create_dir_all(&user_data).unwrap();
    let recorded = RecordedEvents::new();
    let checker = IsoChecker::new(user_data.clone(), Events::new(recorded.clone()));

    let calls = Arc::new(AtomicU32::new(0));
    let reader: GameDataFn = {
        let calls = calls.clone();
        Arc::new(move |_disc: String, on_progress: Option<ByteProgress>| {
            let calls = calls.clone();
            async move {
                calls.fetch_add(1, Ordering::Relaxed);
                let on_progress = on_progress.expect("the check reports its progress");
                on_progress(0.0, 8511160320.0);
                // Within 100 ms of the first: not sent.
                on_progress(1048576.0, 8511160320.0);
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                on_progress(8511160320.0, 8511160320.0);
                Ok(brawl())
            }
            .boxed()
        })
    };

    // Two callers while it runs: one check.
    let (a, b) = tokio::join!(checker.check_iso(&image, reader.clone()), checker.check_iso(&image, reader.clone()));
    assert_eq!((a, b), (IsoValidity::Valid, IsoValidity::Valid));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    ppo_common::assert_json_eq!(
        recorded.take(),
        vec![
            ("isoVerification_progress".to_string(), json!({ "path": image, "current": 0, "total": 8511160320u64 })),
            ("isoVerification_progress".to_string(), json!({ "path": image, "current": 8511160320u64, "total": 8511160320u64 })),
        ]
    );
    let lines = captured.take();
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].level, lines[0].scope), (Level::Info, "main/check_iso"));
    let line = &lines[0].text;
    let rest = line.strip_prefix(&format!("ISO check of {image}: VALID in 0.")).expect(line);
    assert!(rest[1..].starts_with(" s; 64 bytes, WBFS, game ID RSBE01, revision 2, "), "{line}");
    assert!(line.ends_with(" (NTSC-U Rev 2)"), "{line}");

    // The cache file is in userData; the second check reads it, reports nothing and says so.
    assert!(std::path::Path::new(&user_data).join("iso-verification.json").exists());
    assert_eq!(checker.check_iso(&image, reader.clone()).await, IsoValidity::Valid);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(recorded.take(), vec![]);
    let lines = captured.take();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].text.starts_with(&format!("ISO check of {image}: VALID; cached 20")), "{}", lines[0].text);

    // A rejected image is a warning; a check that fails is one too, with the error's code, and the image is invalid.
    let melee = dir.write("melee.iso", b"GALE01\x00\x02 and the rest");
    assert_eq!(checker.check_iso(&melee, reader.clone()).await, IsoValidity::Invalid);
    let lines = captured.take();
    assert_eq!(
        lines.iter().map(|l| (l.level, l.text.clone())).collect::<Vec<_>>(),
        vec![(
            Level::Warn,
            format!(
                "ISO check of {melee}: INVALID; 21 bytes, header [47 41 4c 45 30 31 00 02] (game ID \"GALE01\", revision 2) is not RSBE01 revision 1 or 2"
            )
        )]
    );
    let rvz = dir.write("brawl.rvz", b"RVZ\x01 and the rest");
    let failing: GameDataFn = Arc::new(|_disc: String, _on_progress: Option<ByteProgress>| {
        async { Err(DolphinError { message: "spawn DolphinTool.exe EPERM".into(), code: Some("EPERM"), name: None }) }.boxed()
    });
    assert_eq!(checker.check_iso(&rvz, failing).await, IsoValidity::Invalid);
    let gone = dir.path("gone.iso");
    assert_eq!(checker.check_iso(&gone, reader).await, IsoValidity::Invalid);
    let lines = captured.take();
    assert_eq!(
        lines.iter().map(|l| (l.level, l.text.clone())).collect::<Vec<_>>(),
        vec![
            (
                Level::Warn,
                format!("ISO check of {rvz} failed (EPERM), treating the image as invalid: Error: spawn DolphinTool.exe EPERM")
            ),
            (
                Level::Warn,
                format!(
                    "ISO check of {gone} failed (ENOENT), treating the image as invalid: Error: ENOENT: no such file or directory, stat '{gone}'"
                )
            ),
        ]
    );
}
