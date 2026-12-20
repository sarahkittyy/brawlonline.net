//! End-to-end: a Ranked set that changes the players' ratings tells both launchers (`rating` on the
//! social stream), so Home's rank card reads the new rating at once (bug report #884); a void set
//! tells nobody.

use std::time::{Duration, Instant};

use common::chat::{identity_public, kx_public, random_secret, sign_kx};
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(8);

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A launcher's social stream.
struct Launcher {
    resp: reqwest::Response,
    buf: String,
}

async fn connect(stack: &Stack, session: &str, user: &UserJson) -> Launcher {
    let id_seed = random_secret();
    let kx = kx_public(&random_secret());
    let sig = sign_kx(&id_seed, &format!("dm-{}", user.uid), &kx);
    let resp = stack
        .http
        .get(stack.url("/v1/social/stream"))
        .bearer_auth(session)
        .header("x-chat-key", hex(&identity_public(&id_seed)))
        .header("x-chat-kx", hex(&kx))
        .header("x-chat-kx-sig", hex(&sig))
        .send()
        .await
        .expect("stream");
    assert_eq!(resp.status(), 200);
    Launcher { resp, buf: String::new() }
}

impl Launcher {
    /// The next event within `wait` (keep-alive comments skipped).
    async fn next(&mut self, wait: Duration) -> Option<Value> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
                if !data.is_empty() {
                    return Some(serde_json::from_str(&data).unwrap());
                }
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.ok()?.unwrap();
            self.buf.push_str(std::str::from_utf8(&chunk.expect("stream still open")).unwrap());
        }
    }

    /// Whether a `rating` event comes within `wait` (other events skipped).
    async fn rating_within(&mut self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        while let Some(ev) = self.next(deadline.saturating_duration_since(Instant::now())).await {
            if ev["type"] == "rating" {
                return true;
            }
        }
        false
    }
}

/// A ranked set record made directly (as mm would).
async fn direct_set(stack: &Stack, a: &UserJson, b: &UserJson) -> String {
    let id = format!("mode.ranked-test-{}", Uuid::new_v4());
    let players = [Uuid::parse_str(&a.uid).unwrap(), Uuid::parse_str(&b.uid).unwrap()];
    common::db::insert_match(&stack.pool, &id, 0, &players, players[0], &[], "other", None).await.unwrap();
    id
}

async fn report(stack: &Stack, by: &UserJson, id: &str, game: u32, winner: &UserJson) {
    let (st, body) = stack
        .post(
            "/v1/ranked/report-game",
            None,
            json!({
                "uid": by.uid, "playKey": by.play_key, "matchId": id, "gameIndex": game,
                "winner": winner.uid, "stageId": 31, "durationFrames": 9000,
                "players": [{"uid": by.uid, "characterId": 9, "stocksRemaining": 2, "damage": 40.5}],
            }),
        )
        .await;
    assert_eq!(st, 200, "{body}");
}

async fn leave(stack: &Stack, by: &UserJson, id: &str, before_stage_select: bool) {
    let (st, body) = stack
        .post(
            "/v1/ranked/report-leave",
            None,
            json!({"uid": by.uid, "playKey": by.play_key, "matchId": id, "kind": "left",
                   "beforeStageSelect": before_stage_select}),
        )
        .await;
    assert_eq!(st, 200, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rated_set_tells_both_launchers() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, a) = stack.create_player("rita@example.test", "rita", "ri").await;
    let (sb, b) = stack.create_player("sven@example.test", "sven", "sv").await;
    let mut la = connect(&stack, &sa, &a).await;
    let mut lb = connect(&stack, &sb, &b).await;

    // Game 1 decides nothing: no event.
    let id = direct_set(&stack, &a, &b).await;
    for p in [&a, &b] {
        report(&stack, p, &id, 1, &a).await;
    }
    assert!(!la.rating_within(Duration::from_millis(700)).await);
    // Game 2 wins the set: both are told.
    for p in [&a, &b] {
        report(&stack, p, &id, 2, &a).await;
    }
    assert!(la.rating_within(WAIT).await, "the winner's launcher was not told");
    assert!(lb.rating_within(WAIT).await, "the loser's launcher was not told");

    // An abandoned set is rated too (the leaver loses).
    let id = direct_set(&stack, &a, &b).await;
    leave(&stack, &b, &id, false).await;
    assert!(la.rating_within(WAIT).await);
    assert!(lb.rating_within(WAIT).await);

    // A leave before the stage select is void: nobody's rating moved, nobody is told.
    let id = direct_set(&stack, &a, &b).await;
    leave(&stack, &b, &id, true).await;
    assert!(!la.rating_within(Duration::from_millis(700)).await);
    assert!(!lb.rating_within(Duration::from_millis(700)).await);
    stack.shutdown().await;
}
