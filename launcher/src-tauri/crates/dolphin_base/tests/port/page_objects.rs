//! Objects the page gets whose keys the original writes even when their value is `undefined`
//! (Electron's clone keeps such a key; the bridge has it as `{"$ppo": "undefined"}`), read against
//! the TypeScript's object literals. No golden sees these: the golden scripts write their records
//! with JSON.stringify, which drops an undefined key.

use ppo_common::assert_json_eq;
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::types::{
    DolphinDownloadProgress, DolphinDownloadProgressEvent, DolphinEvent, DolphinLaunchType, DolphinSetupPhase, ReplayPlayResult,
};
use serde_json::json;

/// manager.ts `_onProgress`: `{ type, dolphinType, progress: { current, total, phase } }`, with
/// `phase` undefined where the caller gave none (the Slippi-style Dolphin download, line 846).
#[test]
fn a_download_progress_without_a_phase_has_the_key() {
    let event = |phase| {
        serde_json::to_value(DolphinEvent::DownloadProgress(DolphinDownloadProgressEvent {
            dolphin_type: DolphinLaunchType::Netplay.into(),
            progress: DolphinDownloadProgress { current: JsNumber(5.0), total: JsNumber(10.0), phase },
        }))
        .unwrap()
    };
    assert_json_eq!(
        event(None),
        json!({ "type": "DOWNLOAD_PROGRESS", "dolphinType": "netplay", "progress": { "current": 5, "total": 10, "phase": { "$ppo": "undefined" } } })
    );
    assert_json_eq!(
        event(Some(DolphinSetupPhase::InstallDolphin)),
        json!({ "type": "DOWNLOAD_PROGRESS", "dolphinType": "netplay", "progress": { "current": 5, "total": 10, "phase": "installDolphin" } })
    );
}

/// manager.ts `decideReplayRelease`'s `{ status: "playing", release, skipped, skippedRelease }`
/// writes `skippedRelease` always (undefined when nothing was skipped); setup.ts's answer to an
/// update of a list no Dolphin plays, `{ status: "playing", release: null, skipped: 0 }`, has no
/// such key.
#[test]
fn a_playing_answer_has_skipped_release_as_the_original_writes_it() {
    let playing = |skipped_release| serde_json::to_value(ReplayPlayResult::Playing { release: None, skipped: JsNumber(0.0), skipped_release }).unwrap();
    assert_json_eq!(playing(None), json!({ "status": "playing", "release": null, "skipped": 0 }));
    assert_json_eq!(playing(Some(None)), json!({ "status": "playing", "release": null, "skipped": 0, "skippedRelease": { "$ppo": "undefined" } }));
    assert_json_eq!(
        playing(Some(Some("v3.2.0".into()))),
        json!({ "status": "playing", "release": null, "skipped": 0, "skippedRelease": "v3.2.0" })
    );
}
