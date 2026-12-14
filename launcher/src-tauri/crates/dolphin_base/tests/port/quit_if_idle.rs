//! quit_if_idle.test.ts

use crate::support::{exists, write, TempDir};
use ppo_dolphin_base::js::{date_now, to_iso_string};
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::quit_if_idle::{close_if_idle, QuitIfIdleOptions, QUIT_IF_IDLE_ANSWER_FILE, QUIT_IF_IDLE_FILE};
use ppo_dolphin_base::room_handoff::{NowFn, SleepFn, GAME_STATUS_FILE};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct FakeOpts {
    in_game: bool,
    /// `answers: false`: an older build.
    no_answer: bool,
    close_after_polls: Option<i64>,
    never_closes: bool,
    no_force: bool,
}

struct State {
    open: bool,
    closing_in: Option<i64>,
    clock: i64,
    seen: Vec<Value>,
}

/// A fake Dolphin main window: every poll it reads quit-if-idle.json as MainWindow's timer does,
/// deletes it, answers (or not, as an older build) and, without a game, closes `closeAfterPolls`
/// polls later. Asked with `force`, it closes with a game too, unless it is a build before `force`.
#[derive(Clone)]
struct FakeDolphin {
    dir: String,
    opts: FakeOpts,
    state: Arc<Mutex<State>>,
}

impl FakeDolphin {
    fn new(dir: &str, opts: FakeOpts) -> Self {
        let state = State { open: true, closing_in: None, clock: 0, seen: Vec::new() };
        Self { dir: dir.to_string(), opts, state: Arc::new(Mutex::new(state)) }
    }

    fn poll(&self, ms: u64) {
        {
            let mut state = self.state.lock().unwrap();
            state.clock += ms as i64;
            if let Some(left) = state.closing_in.as_mut() {
                *left -= 1;
                if *left <= 0 {
                    state.open = false;
                }
            }
        }
        let file = node_path::join(&[&self.dir, QUIT_IF_IDLE_FILE]);
        let Ok(text) = std::fs::read_to_string(&file) else {
            return;
        };
        std::fs::remove_file(&file).unwrap();
        let request: Value = serde_json::from_str(&text).unwrap();
        let stays = self.opts.in_game && !(request["force"] == true && !self.opts.no_force);
        if !self.opts.no_answer {
            let answer = json!({ "version": 1, "id": request["id"], "result": if stays { "in-game" } else { "closing" } });
            write(&node_path::join(&[&self.dir, QUIT_IF_IDLE_ANSWER_FILE]), answer.to_string());
        }
        let mut state = self.state.lock().unwrap();
        state.seen.push(request);
        if !stays && !self.opts.never_closes {
            state.closing_in = Some(self.opts.close_after_polls.unwrap_or(1));
        }
    }

    fn is_open(&self) -> bool {
        self.state.lock().unwrap().open
    }

    fn sleep(&self) -> SleepFn {
        let me = self.clone();
        Arc::new(move |ms| {
            let me = me.clone();
            Box::pin(async move { me.poll(ms) })
        })
    }

    fn now(&self) -> NowFn {
        let me = self.clone();
        Arc::new(move || me.state.lock().unwrap().clock)
    }

    fn seen(&self) -> Vec<Value> {
        self.state.lock().unwrap().seen.clone()
    }

    fn elapsed(&self) -> i64 {
        self.state.lock().unwrap().clock
    }

    /// `{ ...dolphin }` as closeIfIdle's options: its sleep and its clock.
    fn opts(&self) -> QuitIfIdleOptions {
        QuitIfIdleOptions { sleep: Some(self.sleep()), now: Some(self.now()), ..Default::default() }
    }

    async fn close_if_idle(&self, opts: QuitIfIdleOptions) -> bool {
        let me = self.clone();
        close_if_idle(&self.dir, &move || me.is_open(), opts).await.unwrap()
    }
}

// describe("quit if idle")

#[tokio::test]
async fn closes_a_dolphin_whose_game_was_stopped_though_its_status_still_looks_fresh() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    // The rooms thread keeps writing the status after Stop, with the last screen the game showed.
    write(
        &tmp.join(&[GAME_STATUS_FILE]),
        json!({ "version": 1, "state": "idle", "screen": "menus", "updatedAt": to_iso_string(date_now()) }).to_string(),
    );
    let dolphin = FakeDolphin::new(&dir, FakeOpts::default());
    assert!(dolphin.close_if_idle(dolphin.opts()).await);
    assert!(!dolphin.is_open());
    assert_eq!(dolphin.seen().len(), 1);
}

#[tokio::test]
async fn answers_at_once_for_a_dolphin_in_a_game_which_stays_open() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let dolphin = FakeDolphin::new(&dir, FakeOpts { in_game: true, ..Default::default() });
    assert!(!dolphin.close_if_idle(dolphin.opts()).await);
    assert!(dolphin.is_open());
    // One poll, not the whole wait.
    assert!(dolphin.elapsed() < 500);
    assert!(!exists(&tmp.join(&[QUIT_IF_IDLE_FILE])));
    assert!(!exists(&tmp.join(&[QUIT_IF_IDLE_ANSWER_FILE])));
}

#[tokio::test]
async fn waits_longer_than_the_answer_timeout_for_a_dolphin_that_said_it_is_closing() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    // Leaving a room and logging out: 6 s.
    let dolphin = FakeDolphin::new(&dir, FakeOpts { close_after_polls: Some(60), ..Default::default() });
    assert!(dolphin.close_if_idle(QuitIfIdleOptions { answer_timeout_ms: Some(4000), ..dolphin.opts() }).await);
    assert!(dolphin.elapsed() > 4000);
}

#[tokio::test]
async fn gives_up_on_a_dolphin_that_said_it_is_closing_but_never_closes() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let dolphin = FakeDolphin::new(&dir, FakeOpts { never_closes: true, ..Default::default() });
    assert!(!dolphin.close_if_idle(QuitIfIdleOptions { closing_timeout_ms: Some(2000), ..dolphin.opts() }).await);
    assert!(dolphin.elapsed() < 2500);
}

#[tokio::test]
async fn an_older_dolphin_without_the_answer_closes_without_a_game_stays_in_one_after_the_wait() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let idle = FakeDolphin::new(&dir, FakeOpts { no_answer: true, ..Default::default() });
    assert!(idle.close_if_idle(idle.opts()).await);
    let in_game = FakeDolphin::new(&dir, FakeOpts { in_game: true, no_answer: true, ..Default::default() });
    assert!(!in_game.close_if_idle(QuitIfIdleOptions { answer_timeout_ms: Some(1000), ..in_game.opts() }).await);
    assert!(in_game.elapsed() >= 1000);
}

#[tokio::test]
async fn with_force_the_launcher_quitting_closes_a_dolphin_in_a_game_too() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let dolphin = FakeDolphin::new(&dir, FakeOpts { in_game: true, close_after_polls: Some(5), ..Default::default() });
    assert!(dolphin.close_if_idle(QuitIfIdleOptions { force: Some(true), ..dolphin.opts() }).await);
    assert!(!dolphin.is_open());
    let seen = dolphin.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["force"], true);
}

#[tokio::test]
async fn without_force_asks_no_dolphin_to_close_its_game() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let dolphin = FakeDolphin::new(&dir, FakeOpts { in_game: true, ..Default::default() });
    assert!(!dolphin.close_if_idle(dolphin.opts()).await);
    let seen = dolphin.seen();
    assert_eq!(seen.len(), 1);
    assert_ne!(seen[0].get("force"), Some(&json!(true)));
}

#[tokio::test]
async fn with_force_a_dolphin_before_force_answers_in_game_at_once_the_launcher_then_ends_it() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let dolphin = FakeDolphin::new(&dir, FakeOpts { in_game: true, no_force: true, ..Default::default() });
    assert!(!dolphin.close_if_idle(QuitIfIdleOptions { force: Some(true), ..dolphin.opts() }).await);
    assert!(dolphin.elapsed() < 500);
}

#[tokio::test]
async fn ignores_an_answer_left_from_an_earlier_request() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    write(
        &tmp.join(&[QUIT_IF_IDLE_ANSWER_FILE]),
        json!({ "version": 1, "id": "earlier", "result": "in-game" }).to_string(),
    );
    let dolphin = FakeDolphin::new(&dir, FakeOpts::default());
    assert!(dolphin.close_if_idle(dolphin.opts()).await);
}

#[tokio::test]
async fn asks_nothing_when_no_dolphin_is_open() {
    let tmp = TempDir::new("quit-if-idle-");
    let dir = tmp.str();
    let dolphin = FakeDolphin::new(&dir, FakeOpts { in_game: true, ..Default::default() });
    assert!(close_if_idle(&dir, &|| false, dolphin.opts()).await.unwrap());
    assert_eq!(dolphin.seen().len(), 0);
    assert!(!exists(&tmp.join(&[QUIT_IF_IDLE_FILE])));
}

#[tokio::test]
async fn asks_only_the_dolphin_whose_online_folder_it_is_given_a_replays_dolphin_has_its_own() {
    let tmp = TempDir::new("quit-if-idle-");
    let playback_dir = tmp.join(&["playback"]);
    let netplay_dir = tmp.join(&["netplay"]);
    for d in [&playback_dir, &netplay_dir] {
        std::fs::create_dir(d).unwrap();
    }
    let replay = FakeDolphin::new(&playback_dir, FakeOpts { in_game: true, ..Default::default() });
    let game = FakeDolphin::new(&netplay_dir, FakeOpts::default());
    let sleep: SleepFn = {
        let (replay, game) = (replay.clone(), game.clone());
        Arc::new(move |ms| {
            let (replay, game) = (replay.clone(), game.clone());
            Box::pin(async move {
                replay.poll(0);
                game.poll(ms);
            })
        })
    };
    let opts = QuitIfIdleOptions { sleep: Some(sleep), now: Some(game.now()), ..Default::default() };
    assert!(game.close_if_idle(opts).await);
    assert_eq!(replay.seen().len(), 0);
    assert!(replay.is_open());
}
