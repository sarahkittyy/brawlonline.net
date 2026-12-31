//! `render_queue`'s cases, and the recorded answers of tests/golden/render.json.

use crate::support::{assert_json, from_bits, golden, list, TempDir};
use futures::future::BoxFuture;
use ppo_dolphin_base::from_others::HighlightPlayItem;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::render_queue::{
    render_progress, safe_file_name, RenderConcatFn, RenderDolphin, RenderJob, RenderJobPiece, RenderKey, RenderQueue, RenderQueueDeps,
};
use ppo_dolphin_base::types::{RenderJobInfo, RenderJobState, ReplayCommunication, ReplayPlaybackState, ReplayPlaybackStatus};
use ppo_dolphin_base::{DolphinError, DolphinResult};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::Notify;

#[test]
fn drops_what_file_systems_refuse_and_keeps_the_rest() {
    assert_eq!(safe_file_name("2026-10-20 1635 a/b (Mr. Game & Watch) vs c:d \"e\""), "2026-10-20 1635 ab (Mr. Game & Watch) vs cd e");
    assert_eq!(safe_file_name("  name...  "), "name");
    assert_eq!(safe_file_name("???"), "Highlight");
    assert_eq!(safe_file_name(&"x".repeat(300)).len(), 150);
}

fn status(value: Value) -> ReplayPlaybackStatus {
    serde_json::from_value(value).unwrap()
}

fn close_to(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 0.005, "{actual} is not close to {expected}");
}

#[test]
fn weighs_each_clips_fast_forward_and_the_clip_itself_by_what_their_frames_cost() {
    // 900 frames to fast-forward (a third of a rendered frame each: 300) and a 300-frame clip.
    let seeking = json!({ "state": "seeking", "index": 0, "frame": 550, "seekFrom": 100, "clipStart": 1000, "clipEnd": 1300 });
    close_to(render_progress(Some(&status(seeking.clone())), 2.0), (0.5 * 0.5) / 2.0);
    let mut playing = seeking;
    playing["state"] = json!("playing");
    playing["frame"] = json!(1150);
    close_to(render_progress(Some(&status(playing)), 2.0), (0.5 + 0.5 * 0.5) / 2.0);
    // No fast-forward (straight on): the clip is all of it.
    let next = json!({ "state": "playing", "index": 1, "frame": 2150, "seekFrom": 2000, "clipStart": 2000, "clipEnd": 2300 });
    close_to(render_progress(Some(&status(next)), 2.0), (1.0 + 0.5) / 2.0);
    // A clip written while the next has not started yet.
    let written = json!({ "state": "playing", "index": 0, "rendered": 1, "frame": 1300, "clipStart": 1000 });
    assert_eq!(render_progress(Some(&status(written)), 2.0), 0.5);
    assert_eq!(render_progress(Some(&status(json!({ "state": "ended" }))), 3.0), 1.0);
    assert_eq!(render_progress(None, 3.0), 0.0);
}

/// A render Dolphin that plays each request through: loading, seeking, playing, then writes its
/// file. `kind` is what it does instead (the recording's kinds; the tests use "ok" and "error").
struct FakeDolphin {
    key: RenderKey,
    kind: String,
    fail: String,
    state: Mutex<FakeState>,
}

#[derive(Default)]
struct FakeState {
    open: bool,
    closed: u32,
    polls: u32,
    requests: Vec<ReplayCommunication>,
    /// The requests as they were given (their keys in their order).
    written: Vec<serde_json::Map<String, Value>>,
    status: Option<ReplayPlaybackStatus>,
    steps: VecDeque<ReplayPlaybackStatus>,
}

impl FakeDolphin {
    fn new(key: RenderKey, kind: &str, fail: &str) -> Arc<Self> {
        Arc::new(Self { key, kind: kind.to_string(), fail: fail.to_string(), state: Mutex::default() })
    }

    fn open(&self) -> bool {
        self.state.lock().unwrap().open
    }

    fn requests(&self) -> Vec<ReplayCommunication> {
        self.state.lock().unwrap().requests.clone()
    }
}

impl RenderDolphin for FakeDolphin {
    fn play(&self, request: serde_json::Map<String, Value>) -> BoxFuture<'_, DolphinResult<()>> {
        Box::pin(async move {
            let comm: ReplayCommunication = serde_json::from_value(Value::Object(request.clone())).unwrap();
            if self.kind == "play-fails" {
                return Err(DolphinError::new("could not write the request"));
            }
            let mut state = self.state.lock().unwrap();
            state.open = true;
            let id = comm.command_id.clone();
            let n = comm.queue.as_ref().map_or(0, Vec::len);
            state.requests.push(comm);
            state.written.push(request);
            let mut steps = Vec::new();
            if self.kind == "other-id" {
                steps.push(json!({ "commandId": "other", "state": "playing", "index": 0 }));
                steps.push(json!({ "commandId": "other", "state": "ended" }));
            }
            steps.push(json!({ "commandId": id, "state": "loading" }));
            if self.kind != "stall" {
                for i in 0..n {
                    if self.kind == "odd" {
                        // Fields of other types, as a hand-made or damaged status file has them.
                        steps.push(json!({ "commandId": id, "state": "seeking", "index": i.to_string(), "frame": "10", "seekFrom": ["0"], "clipStart": " 20 ", "rendered": [i] }));
                        let index = if i == 0 { json!(true) } else { json!("x") };
                        steps.push(json!({ "commandId": id, "state": "playing", "index": index, "frame": [25], "clipStart": 20, "clipEnd": "30", "rendered": null }));
                        steps.push(json!({ "commandId": id, "state": "playing", "index": {}, "frame": 25, "clipStart": false, "clipEnd": "", "rendered": i.to_string() }));
                        continue;
                    }
                    steps.push(json!({ "commandId": id, "state": "seeking", "index": i, "frame": 10, "seekFrom": 0, "clipStart": 20, "rendered": i }));
                    steps.push(json!({ "commandId": id, "state": "playing", "index": i, "frame": 25, "clipStart": 20, "clipEnd": 30, "rendered": i }));
                }
                // (A clip that starts at frame 666 is one the game crashes in: done, and the last.)
                let crash = state.requests.last().unwrap().queue.iter().flatten().position(|q| q.start_frame == Some(666.into()));
                steps.push(match self.kind.as_str() {
                    "ok" if crash.is_some() => json!({ "commandId": id, "state": "ended", "rendered": crash.unwrap() + 1, "hung": true }),
                    "error" => json!({ "commandId": id, "state": "error", "error": self.fail }),
                    "error-empty" => json!({ "commandId": id, "state": "error", "error": "" }),
                    _ => json!({ "commandId": id, "state": "ended", "rendered": n }),
                });
            }
            state.steps = steps.into_iter().map(ReplayPlaybackStatus::from_raw).collect();
            Ok(())
        })
    }

    fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.polls += 1;
            if self.kind == "read-fails" && state.polls == 2 {
                return Err(DolphinError::new("status unreadable"));
            }
            if self.kind == "status-null" && state.polls <= 2 {
                return Ok(None);
            }
            if self.kind == "closes" && state.polls == 3 {
                state.open = false;
            }
            if let Some(next) = state.steps.pop_front() {
                let ended = next.state == Some(ReplayPlaybackState::Ended);
                let ended = ended && next.command_id.as_deref() != Some("other");
                if ended && self.kind != "no-file" {
                    let output = state.requests.last().unwrap().output.clone().unwrap();
                    std::fs::write(output, if self.kind == "empty-file" { "" } else { "mp4" }).unwrap();
                }
                state.status = Some(next);
            }
            Ok(state.status.clone())
        })
    }

    fn is_open(&self) -> bool {
        self.open()
    }

    fn close(&self) -> BoxFuture<'_, DolphinResult<()>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.open = false;
            state.closed += 1;
            if self.kind == "close-fails" {
                return Err(DolphinError::new("would not close"));
            }
            Ok(())
        })
    }
}

fn is_finished(job: &RenderJobInfo) -> bool {
    matches!(job.state, RenderJobState::Done | RenderJobState::Error | RenderJobState::Cancelled)
}

struct Setup {
    queue: RenderQueue,
    dolphins: Arc<Mutex<Vec<Arc<FakeDolphin>>>>,
    events: Arc<Mutex<Vec<RenderJobInfo>>>,
    done: Arc<Notify>,
    folder: TempDir,
}

fn setup(fail: Option<&'static str>, concat: Option<RenderConcatFn>) -> Setup {
    let folder = TempDir::new("render-queue-");
    let dolphins: Arc<Mutex<Vec<Arc<FakeDolphin>>>> = Arc::default();
    let events: Arc<Mutex<Vec<RenderJobInfo>>> = Arc::default();
    let done = Arc::new(Notify::new());
    let slot: Arc<OnceLock<RenderQueue>> = Arc::default();
    let queue = RenderQueue::new(RenderQueueDeps {
        launch: {
            let dolphins = dolphins.clone();
            Box::new(move |key| {
                let d = FakeDolphin::new(key, if fail.is_some() { "error" } else { "ok" }, fail.unwrap_or(""));
                dolphins.lock().unwrap().push(d.clone());
                Box::pin(async move { Ok(d as Arc<dyn RenderDolphin>) })
            })
        },
        folder: {
            let folder = folder.str();
            Box::new(move || folder.clone())
        },
        emit: {
            let (events, done, slot) = (events.clone(), done.clone(), slot.clone());
            Box::new(move |job| {
                events.lock().unwrap().push(job);
                if slot.get().unwrap().jobs().iter().all(is_finished) {
                    done.notify_one();
                }
            })
        },
        now: None,
        sleep: Some(Arc::new(|_| Box::pin(async {}))),
        concat,
    });
    let _ = slot.set(queue.clone());
    Setup { queue, dolphins, events, done, folder }
}

fn item(start_frame: i32) -> HighlightPlayItem {
    HighlightPlayItem { path: "C:/r/2026-10-20 1635 Room G1.brep".into(), start_frame: start_frame.into(), end_frame: (start_frame + 60).into() }
}

fn job(name: &str, music: bool, pieces: Vec<(Option<&str>, Vec<HighlightPlayItem>)>) -> RenderJob {
    RenderJob {
        name: Some(name.into()),
        music,
        play_anyway: false,
        resolution: 720,
        pieces: pieces.into_iter().map(|(release, items)| RenderJobPiece { release: release.map(str::to_string), items }).collect(),
        whole_match: None,
    }
}

fn states(jobs: &[RenderJobInfo]) -> Vec<RenderJobState> {
    jobs.iter().map(|j| j.state).collect()
}

#[tokio::test]
async fn renders_jobs_one_after_another_in_one_dolphin_while_they_need_the_same_one() {
    let s = setup(None, None);
    s.queue.add(vec![
        job("a vs b", true, vec![(None, vec![item(100)])]),
        job("a vs b", true, vec![(None, vec![item(400)])]),
        job("combo", false, vec![(None, vec![item(700), item(900)])]),
    ])
    .unwrap();
    s.done.notified().await;
    let jobs = s.queue.jobs();
    assert_eq!(states(&jobs), vec![RenderJobState::Done; 3]);
    // Same name: the second gets " (2)"; every file is there.
    let names: Vec<String> = jobs.iter().map(|j| node_path::basename(j.output.as_deref().unwrap())).collect();
    assert_eq!(names, ["a vs b.mp4", "a vs b (2).mp4", "combo.mp4"]);
    assert_eq!(list(&s.folder.str()), ["a vs b (2).mp4", "a vs b.mp4", "combo.mp4"]);
    // Music on twice in one Dolphin, then another for music off; closed once the queue is empty.
    while s.queue.busy() || s.dolphins.lock().unwrap().iter().any(|d| d.open()) {
        tokio::task::yield_now().await;
    }
    let dolphins = s.dolphins.lock().unwrap().clone();
    let used: Vec<(bool, usize)> = dolphins.iter().map(|d| (d.key.music, d.requests().len())).collect();
    assert_eq!(used, [(true, 2), (false, 1)]);
    let request = serde_json::to_value(&dolphins[1].requests()[0]).unwrap();
    assert_eq!(request["mode"], "render");
    assert_eq!(request["height"], 720);
    assert_eq!(request["queue"], serde_json::to_value(vec![item(700), item(900)]).unwrap());
    assert!(dolphins.iter().all(|d| !d.open()));
}

#[tokio::test]
async fn reports_progress_then_an_error_and_deletes_the_failed_file() {
    let s = setup(Some("setup differs"), None);
    let added = s.queue.add(vec![job("combo", true, vec![(None, vec![item(100), item(300)])])]).unwrap();
    s.done.notified().await;
    let mine: Vec<RenderJobInfo> = s.events.lock().unwrap().iter().filter(|e| e.job_id == added[0].job_id).cloned().collect();
    assert!(states(&mine).contains(&RenderJobState::Rendering));
    assert!(mine.iter().map(|e| e.progress.get()).fold(f64::MIN, f64::max) > 0.5);
    let first = &s.queue.jobs()[0];
    assert_eq!((first.state, first.error.as_deref()), (RenderJobState::Error, Some("setup differs")));
    assert_eq!(list(&s.folder.str()), Vec::<String>::new());
}

#[tokio::test]
async fn cancels_a_queued_job_before_it_starts() {
    let s = setup(None, None);
    let added = s.queue.add(vec![job("one", true, vec![(None, vec![item(100)])]), job("two", true, vec![(None, vec![item(200)])])]).unwrap();
    s.queue.cancel(&added[1].job_id);
    s.done.notified().await;
    assert_eq!(states(&s.queue.jobs()), [RenderJobState::Done, RenderJobState::Cancelled]);
    assert_eq!(list(&s.folder.str()), ["one.mp4"]);
}

#[tokio::test]
async fn renders_a_combo_of_two_project_plus_releases_in_pieces_and_joins_them_into_one_file() {
    let joined: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let concat: RenderConcatFn = {
        let joined = joined.clone();
        Arc::new(move |pieces, output| {
            joined.lock().unwrap().push(pieces.iter().map(|p| node_path::basename(p)).collect());
            Box::pin(async move {
                std::fs::write(output, "joined").unwrap();
                Ok(())
            })
        })
    };
    let s = setup(None, Some(concat));
    let added = s.queue.add(vec![job(
        "combo",
        true,
        vec![(Some("v3.2.0"), vec![item(100), item(300)]), (None, vec![item(500)]), (Some("v3.2.0"), vec![item(700)])],
    )])
    .unwrap();
    s.done.notified().await;
    let first = &s.queue.jobs()[0];
    assert_eq!((first.state, first.clips.get(), first.clip.get(), first.progress.get()), (RenderJobState::Done, 4.0, 4.0, 1.0));
    // A Dolphin for each run of one release, in the list's order.
    let dolphins = s.dolphins.lock().unwrap().clone();
    let used: Vec<(Option<String>, usize)> = dolphins.iter().map(|d| (d.key.release.clone(), d.requests()[0].queue.as_ref().unwrap().len())).collect();
    assert_eq!(used, [(Some("v3.2.0".to_string()), 2), (None, 1), (Some("v3.2.0".to_string()), 1)]);
    assert_eq!(*joined.lock().unwrap(), [["combo.mp4.piece1.mp4", "combo.mp4.piece2.mp4", "combo.mp4.piece3.mp4"]]);
    // One movie, nothing else left.
    assert_eq!(list(&s.folder.str()), ["combo.mp4"]);
    assert_eq!(node_path::basename(&added[0].name), "combo");
}

#[tokio::test]
async fn a_game_that_crashed_ends_its_clip_and_another_dolphin_renders_the_rest() {
    let joined: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let concat: RenderConcatFn = {
        let joined = joined.clone();
        Arc::new(move |pieces, output| {
            assert!(pieces.iter().all(|p| std::path::Path::new(p).exists()));
            joined.lock().unwrap().push(pieces.iter().map(|p| node_path::basename(p)).collect());
            Box::pin(async move {
                std::fs::write(output, "joined").unwrap();
                Ok(())
            })
        })
    };
    let s = setup(None, Some(concat));
    // A whole match that ended in a crash, a combo with such a clip in its middle, one after it.
    s.queue.add(vec![
        job("match", true, vec![(None, vec![item(666)])]),
        job("combo", true, vec![(None, vec![item(100), item(666), item(300)])]),
        job("last", true, vec![(None, vec![item(400)])]),
    ])
    .unwrap();
    s.done.notified().await;
    let jobs = s.queue.jobs();
    assert_eq!(states(&jobs), vec![RenderJobState::Done; 3]);
    assert_eq!(jobs[1].clip.get(), 3.0);
    assert_eq!(*joined.lock().unwrap(), [["combo.mp4.piece1.mp4", "combo.mp4.piece2.mp4"]]);
    assert_eq!(list(&s.folder.str()), ["combo.mp4", "last.mp4", "match.mp4"]);
    // A crashed game's Dolphin plays nothing more: the match, the combo, then its rest and "last".
    let dolphins = s.dolphins.lock().unwrap().clone();
    let used: Vec<Vec<usize>> = dolphins.iter().map(|d| d.requests().iter().map(|r| r.queue.as_ref().unwrap().len()).collect()).collect();
    assert_eq!(used, [vec![1], vec![3], vec![1, 1]]);
}

// The golden file: the recorded answers.

#[test]
fn golden_safe_file_names() {
    let g = golden("render");
    let names = g["names"].as_array().unwrap();
    assert!(names.len() > 150);
    for case in names {
        let name = case["name"].as_str().unwrap();
        let safe = safe_file_name(name);
        match case.get("units") {
            // (A pair of UTF-16 units cut in two: half of it there, U+FFFD here.)
            Some(units) => {
                let expected: Vec<u16> = units.as_array().unwrap().iter().map(|u| u.as_u64().unwrap() as u16).collect();
                assert_eq!(safe, String::from_utf16_lossy(&expected), "{name:?}");
                assert_eq!(safe.encode_utf16().count(), expected.len(), "{name:?}");
            }
            None => assert_eq!(safe, case["safe"].as_str().unwrap(), "{name:?}"),
        }
    }
}

#[test]
fn golden_render_progress() {
    let g = golden("render");
    let cases = g["progress"].as_array().unwrap();
    assert_eq!(cases.len(), 400);
    for case in cases {
        let parsed = (!case["status"].is_null()).then(|| status(case["status"].clone()));
        let value = render_progress(parsed.as_ref(), case["clips"].as_f64().unwrap());
        assert_eq!(value.to_bits(), from_bits(case["bits"].as_str().unwrap()).to_bits(), "{case}: {value}");
    }
}

/// Statuses whose numbers are text, booleans, lists, objects: the progress JavaScript's arithmetic
/// makes of them (NaN written as "NaN", its bits being the machine's).
#[test]
fn golden_render_progress_of_fields_of_other_types() {
    let g = golden("render");
    let cases = g["oddProgress"].as_array().unwrap();
    assert_eq!(cases.len(), 6 * 20 * 2 * 2 + 300);
    for case in cases {
        let parsed = ReplayPlaybackStatus::from_raw(case["status"].clone());
        let value = render_progress(Some(&parsed), case["clips"].as_f64().unwrap());
        match case["value"].as_str().unwrap() {
            "NaN" => assert!(value.is_nan(), "{case}: {value}"),
            bits => assert_eq!(value.to_bits(), from_bits(bits).to_bits(), "{case}: {value}"),
        }
    }
}

fn id(text: &str) -> String {
    // `render-<the time in base 36>-<n>` without the time.
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("render-") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 7..];
        let end = tail.find('-').unwrap();
        out.push_str("render-T-");
        rest = &tail[end + 1..];
    }
    out + rest
}

fn info(job: &RenderJobInfo) -> Value {
    let mut value = serde_json::to_value(job).unwrap();
    value["jobId"] = json!(id(&job.job_id));
    value["output"] = json!(job.output.as_deref().map(node_path::basename));
    value
}

fn event(job: &RenderJobInfo) -> Value {
    let n: u64 = job.job_id.rsplit('-').next().unwrap().parse().unwrap();
    json!([n, job.state, job.progress, job.clip, job.output.as_deref().map(node_path::basename), job.error])
}

fn to_job(spec: &Value) -> RenderJob {
    let mut frame = 0;
    RenderJob {
        name: spec["name"].as_str().map(Into::into),
        music: spec["music"].as_bool().unwrap(),
        play_anyway: spec["playAnyway"].as_bool().unwrap(),
        resolution: spec["resolution"].as_u64().unwrap() as u32,
        whole_match: spec.get("wholeMatch").and_then(Value::as_bool),
        pieces: spec["pieces"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(p, piece)| RenderJobPiece {
                release: piece[0].as_str().map(str::to_string),
                items: (0..piece[1].as_u64().unwrap())
                    .map(|_| {
                        frame += 100;
                        HighlightPlayItem { path: format!("C:/r/replay {}.brep", p % 2 + 1), start_frame: frame.into(), end_frame: (frame + 60).into() }
                    })
                    .collect(),
            })
            .collect(),
    }
}

async fn run(sc: &Value) -> Value {
    let folder = TempDir::new("render-golden-");
    let dolphins: Arc<Mutex<Vec<Arc<FakeDolphin>>>> = Arc::default();
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let added: Arc<Mutex<Vec<Value>>> = Arc::default();
    let slot: Arc<OnceLock<RenderQueue>> = Arc::default();
    let launches = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(AtomicI64::new(0));
    let fails = sc["concat"] == "fail";
    let queue = RenderQueue::new(RenderQueueDeps {
        launch: {
            let (dolphins, launches, kinds) = (dolphins.clone(), launches.clone(), sc["kinds"].clone());
            Box::new(move |key| {
                let kind = kinds[launches.fetch_add(1, Ordering::SeqCst)].as_str().unwrap_or("ok").to_string();
                let dolphins = dolphins.clone();
                Box::pin(async move {
                    if kind == "launch-fails" {
                        return Err(DolphinError::new("no Dolphin here"));
                    }
                    let d = FakeDolphin::new(key, &kind, "setup differs");
                    dolphins.lock().unwrap().push(d.clone());
                    Ok(d as Arc<dyn RenderDolphin>)
                })
            })
        },
        folder: {
            let folder = folder.str();
            Box::new(move || folder.clone())
        },
        emit: {
            let (events, added, slot, actions) = (events.clone(), added.clone(), slot.clone(), sc["actions"].clone());
            Box::new(move |job| {
                let queue = slot.get().unwrap();
                let n = {
                    let mut events = events.lock().unwrap();
                    events.push(event(&job));
                    events.len() as u64
                };
                for a in actions.as_array().unwrap() {
                    if a["at"].as_u64() != Some(n) {
                        continue;
                    }
                    if let Some(cancel) = a.get("cancel").and_then(Value::as_u64) {
                        let job_id = queue.jobs().get(cancel as usize).map_or("none".to_string(), |j| j.job_id.clone());
                        queue.cancel(&job_id);
                    }
                    if let Some(add) = a.get("add").and_then(Value::as_array) {
                        let infos: Vec<Value> = queue.add(add.iter().map(to_job).collect()).unwrap().iter().map(info).collect();
                        added.lock().unwrap().push(json!(infos));
                    }
                }
            })
        },
        now: Some({
            let clock = clock.clone();
            Arc::new(move || clock.fetch_add(100_000, Ordering::SeqCst) + 100_000)
        }),
        sleep: Some(Arc::new(|_| Box::pin(async {}))),
        concat: Some(Arc::new(move |pieces, output| {
            Box::pin(async move {
                if fails {
                    return Err(DolphinError::new("the pieces differ"));
                }
                let names: Vec<String> = pieces.iter().map(|p| node_path::basename(p)).collect();
                std::fs::write(output, format!("joined {}", names.join(", "))).unwrap();
                Ok(())
            })
        })),
    });
    let _ = slot.set(queue.clone());
    let jobs: Vec<RenderJob> = sc["jobs"].as_array().unwrap().iter().map(to_job).collect();
    let first: Vec<Value> = queue.add(jobs).unwrap().iter().map(info).collect();
    added.lock().unwrap().push(json!(first));
    let busy_after_add = queue.busy();
    // (Until every job has ended and the queue has closed its Dolphin.)
    let ended = async {
        while queue.busy() || !queue.jobs().iter().all(is_finished) {
            tokio::task::yield_now().await;
        }
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), ended).await.expect("the queue ends");
    let dolphins: Vec<Value> = dolphins
        .lock()
        .unwrap()
        .iter()
        .map(|d| {
            let state = d.state.lock().unwrap();
            let requests: Vec<Value> = state
                .requests
                .iter()
                .zip(&state.written)
                .map(|(r, written)| {
                    let mut value = Value::Object(written.clone());
                    value["commandId"] = json!(id(r.command_id.as_deref().unwrap_or("")));
                    value["output"] = json!(node_path::basename(r.output.as_deref().unwrap_or("")));
                    value
                })
                .collect();
            json!({
                "key": { "release": d.key.release, "music": d.key.music, "playAnyway": d.key.play_anyway, "resolution": d.key.resolution },
                "kind": d.kind,
                "open": state.open,
                "closed": state.closed,
                "requests": requests,
            })
        })
        .collect();
    let files: Vec<String> = list(&folder.str())
        .iter()
        .map(|name| format!("{name}: {}", String::from_utf8_lossy(&std::fs::read(folder.join(&[name])).unwrap())))
        .collect();
    let all_added = added.lock().unwrap().clone();
    let all_events = events.lock().unwrap().clone();
    let jobs: Vec<Value> = queue.jobs().iter().map(info).collect();
    json!({
        "scenario": sc,
        "added": all_added,
        "busyAfterAdd": busy_after_add,
        "busy": queue.busy(),
        "events": all_events,
        "jobs": jobs,
        "dolphins": dolphins,
        "files": files,
    })
}

#[tokio::test]
async fn golden_queues() {
    let g = golden("render");
    let runs = g["runs"].as_array().unwrap();
    assert!(runs.len() > 150);
    for (i, expected) in runs.iter().enumerate() {
        let ours = run(&expected["scenario"]).await;
        for key in ["added", "busyAfterAdd", "busy", "events", "jobs", "dolphins", "files"] {
            assert_json(&ours[key], &expected[key], format!("run {i}, {key}: {}", expected["scenario"]));
        }
    }
}
