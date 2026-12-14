//! room_watch_files.test.ts, and the golden file of tests/golden/misc.golden.ts.

use crate::support::{assert_json, exists, golden, read, write, TempDir};
use ppo_dolphin_base::room_watch_files::{
    parse_room_watch_clips, RoomWatchFiles, RoomWatchFilesDeps, ROOM_WATCH_CLIPS_FILE, ROOM_WATCH_OVERLAY_FILE,
};
use ppo_dolphin_base::types::{PlaybackOverlayFile, ReplayPlaybackStatus};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn clips() -> Value {
    json!({
        "version": 1,
        "run": "1764134400000",
        "savedClips": [{ "path": "C:/U/Online/RoomWatch/ab.brep", "startFrame": 600, "endFrame": 1800 }],
        "renderRequests": [
            {
                "seq": 1,
                "path": "C:/U/Online/RoomWatch/ab.brep",
                "startFrame": 600,
                "endFrame": 1800,
                "music": true,
                "clip": true,
                "label": "Clip 0:10 - 0:30 (20 s)",
            },
        ],
        "showRender": { "seq": 2, "id": "job-1" },
    })
}

fn parsed(text: &str) -> Value {
    parse_room_watch_clips(text).map(|status| serde_json::to_value(status).unwrap()).unwrap_or(Value::Null)
}

// describe("parseRoomWatchClips")

#[test]
fn reads_the_games_clips_file_as_a_playback_status() {
    let clips = clips();
    assert_eq!(
        parsed(&clips.to_string()),
        json!({
            "run": clips["run"],
            "savedClips": clips["savedClips"],
            "renderRequests": clips["renderRequests"],
            "showRender": clips["showRender"],
        })
    );
}

#[test]
fn leaves_out_what_isnt_a_clip_and_refuses_another_file() {
    let mut odd = clips();
    odd["savedClips"] =
        json!([null, { "path": 3, "startFrame": 1, "endFrame": 2 }, { "path": "x", "startFrame": -1, "endFrame": 2 }]);
    odd["renderRequests"] = json!([{ "seq": 1, "path": "x", "startFrame": 1, "endFrame": 2 }]);
    odd["showRender"] = json!({ "seq": "2", "id": "job" });
    assert_eq!(parsed(&odd.to_string()), json!({ "run": clips()["run"], "savedClips": [], "renderRequests": [] }));
    let mut other = clips();
    other["version"] = json!(2);
    assert!(parse_room_watch_clips(&other.to_string()).is_none());
    let mut other = clips();
    other["run"] = json!(5);
    assert!(parse_room_watch_clips(&other.to_string()).is_none());
    assert!(parse_room_watch_clips("{").is_none());
    assert!(parse_room_watch_clips("[]").is_none());
}

// describe("RoomWatchFiles")

struct Fixture {
    tmp: TempDir,
    dir: String,
    open: Arc<AtomicBool>,
    overlay: Arc<Mutex<Option<PlaybackOverlayFile>>>,
    statuses: Arc<Mutex<Vec<ReplayPlaybackStatus>>>,
    files: RoomWatchFiles,
}

fn fixture() -> Fixture {
    let tmp = TempDir::new("room-watch-");
    let dir = tmp.str();
    let open = Arc::new(AtomicBool::new(true));
    let overlay = Arc::new(Mutex::new(Some(PlaybackOverlayFile {
        accent: Some("#3366ff".into()),
        clip: Some("#ff9933".into()),
        toasts: Vec::new(),
        raw: None,
    })));
    let statuses: Arc<Mutex<Vec<ReplayPlaybackStatus>>> = Arc::default();
    let files = RoomWatchFiles::new(RoomWatchFilesDeps {
        online_dir: {
            let (open, dir) = (open.clone(), dir.clone());
            Box::new(move || open.load(Ordering::SeqCst).then(|| dir.clone()))
        },
        overlay: {
            let overlay = overlay.clone();
            Box::new(move || overlay.lock().unwrap().clone())
        },
        on_status: {
            let statuses = statuses.clone();
            Box::new(move |s| statuses.lock().unwrap().push(s))
        },
    });
    Fixture { tmp, dir, open, overlay, statuses, files }
}

#[tokio::test]
async fn hands_on_each_new_clips_file_once_and_writes_the_seek_bars_side_when_it_changes() {
    let f = fixture();
    let overlay_file = f.tmp.join(&[ROOM_WATCH_OVERLAY_FILE]);
    f.files.tick().await;
    assert!(f.statuses.lock().unwrap().is_empty());
    assert_eq!(
        serde_json::from_str::<Value>(&read(&overlay_file)).unwrap(),
        json!({ "accent": "#3366ff", "clip": "#ff9933", "toasts": [] })
    );

    write(&f.tmp.join(&[ROOM_WATCH_CLIPS_FILE]), clips().to_string());
    f.files.tick().await;
    f.files.tick().await;
    assert_eq!(f.statuses.lock().unwrap().len(), 1);
    assert_eq!(serde_json::to_value(&f.statuses.lock().unwrap()[0].saved_clips).unwrap(), clips()["savedClips"]);

    let mut more = clips();
    let mut second = more["savedClips"][0].clone();
    second["startFrame"] = json!(2000);
    second["endFrame"] = json!(2600);
    more["savedClips"].as_array_mut().unwrap().push(second);
    write(&f.tmp.join(&[ROOM_WATCH_CLIPS_FILE]), more.to_string());
    *f.overlay.lock().unwrap() = Some(PlaybackOverlayFile { accent: None, clip: None, toasts: Vec::new(), raw: None });
    f.files.tick().await;
    assert_eq!(f.statuses.lock().unwrap().len(), 2);
    assert_eq!(f.statuses.lock().unwrap()[1].saved_clips.as_ref().unwrap().len(), 2);
    assert_eq!(serde_json::from_str::<Value>(&read(&overlay_file)).unwrap(), json!({ "toasts": [] }));

    // The page's object is written as it came: no toasts, a field of its own, its key order.
    *f.overlay.lock().unwrap() = Some(PlaybackOverlayFile::from_raw(json!({ "mine": 1, "accent": "#123456" })));
    f.files.tick().await;
    assert_eq!(read(&overlay_file), r##"{"mine":1,"accent":"#123456"}"##);

    *f.overlay.lock().unwrap() = None;
    f.files.tick().await;
    assert!(!exists(&overlay_file));
    let _ = &f.dir;
}

#[tokio::test]
async fn does_nothing_while_no_netplay_game_is_open() {
    let f = fixture();
    f.open.store(false, Ordering::SeqCst);
    write(&f.tmp.join(&[ROOM_WATCH_CLIPS_FILE]), clips().to_string());
    f.files.tick().await;
    assert!(f.statuses.lock().unwrap().is_empty());
    assert!(!exists(&f.tmp.join(&[ROOM_WATCH_OVERLAY_FILE])));
}

// The golden file: clips files as the TypeScript reads them, and the overlay file's bytes.

#[test]
fn golden_clips_files() {
    let g = golden("misc");
    let cases = g["clips"].as_array().unwrap();
    assert!(cases.len() > 60);
    for case in cases {
        let text = case["text"].as_str().unwrap();
        assert_json(&parsed(text), &case["out"], text);
    }
}

#[tokio::test]
async fn golden_overlay_files() {
    let g = golden("misc");
    for case in g["overlays"].as_array().unwrap() {
        let f = fixture();
        *f.overlay.lock().unwrap() = Some(PlaybackOverlayFile::from_raw(case["overlay"].clone()));
        f.files.tick().await;
        let file = f.tmp.join(&[ROOM_WATCH_OVERLAY_FILE]);
        let text = if exists(&file) { Some(read(&file)) } else { None };
        assert_eq!(text.as_deref(), case["text"].as_str(), "{}", case["overlay"]);
    }
}
