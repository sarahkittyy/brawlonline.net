//! End-to-end: a search of several games from the launcher (docs/design/every-game.md §6). Postgres + accounts
//! (`POST /v1/me/search`, the social stream's `search-found`) + mm (its reserved pair from `search_pairs`), with
//! launchers made of reqwest and games made of `mmclient`.

use std::time::{Duration, Instant};

use common::chat::{identity_public, kx_public, random_secret, sign_kx};
use e2e::{creds, Stack, StackOptions, UserJson};
use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(8);

/// A launcher's social stream.
struct Launcher {
    resp: reqwest::Response,
    buf: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The launcher's stream, with the chat keys it sends (`docs/social-protocol.md`).
async fn connect(stack: &Stack, session: &str, user: &UserJson) -> Launcher {
    let (id_seed, kx_secret) = (random_secret(), random_secret());
    let kx = kx_public(&kx_secret);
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
    async fn next_of(&mut self, kind: &str) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
                if !data.is_empty() {
                    let ev: Value = serde_json::from_str(&data).unwrap();
                    if ev["type"] == kind {
                        return ev;
                    }
                }
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.expect("an event in time").unwrap();
            self.buf.push_str(std::str::from_utf8(&chunk.expect("stream still open")).unwrap());
        }
    }
}

fn unranked(
    stack: &Stack,
    u: &UserJson,
    wait: Duration,
) -> tokio::task::JoinHandle<anyhow::Result<mmclient::SearchResult>> {
    let mut opts = mmclient::SearchOptions::unranked(stack.mm_addr, creds(u));
    opts.match_timeout = Some(wait);
    tokio::task::spawn_blocking(move || mmclient::search(&opts))
}

/// A player's game running: online on mm, sending `game-alive` every second until dropped. mm holds a player for a
/// partner whose game it sees running (docs/design/game-switch.md §4.2), not for one it cannot see.
struct RunningGame {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pump: Option<std::thread::JoinHandle<()>>,
}

impl RunningGame {
    fn start(stack: &Stack, u: &UserJson) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut game, hello) =
            mmclient::room::OnlineClient::connect_game_alive(stack.mm_addr, &creds(u), "0.1.0").unwrap();
        assert_eq!(hello["type"], "hello-resp");
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let pump = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    game.send_game_alive();
                    game.drain(Duration::from_millis(1000));
                }
            })
        };
        Self { stop, pump: Some(pump) }
    }
}

impl Drop for RunningGame {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(p) = self.pump.take() {
            let _ = p.join();
        }
    }
}

fn opponent(r: &mmclient::SearchResult) -> String {
    let t = r.ticket_response.as_ref().expect("a ticket response");
    t.players.as_ref().unwrap().iter().find(|p| !p.is_local_player).unwrap().uid.clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_launcher_searches_meet_in_their_shared_game_and_mm_pairs_them_first() {
    let engine =
        mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let stack = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (sa, anna) = stack.create_player("anna@example.test", "anna", "an").await;
    let (sb, boris) = stack.create_player("boris@example.test", "boris", "bo").await;
    let (_, carla) = stack.create_player("carla@example.test", "carla", "ca").await;
    let mut la = connect(&stack, &sa, &anna).await;
    let mut lb = connect(&stack, &sb, &boris).await;

    // Refused: another mode, no game.
    let (status, _) = stack.post("/v1/me/search", Some(&sa), json!({"mode": "twos", "games": ["pplus"]})).await;
    assert_eq!(status, 400);
    let (status, _) = stack.post("/v1/me/search", Some(&sa), json!({"mode": "unranked", "games": []})).await;
    assert_eq!(status, 400);

    // Anna searches REX and Project+, boris Project+ alone: they meet in Project+.
    let (status, body) =
        stack.post("/v1/me/search", Some(&sa), json!({"mode": "unranked", "games": ["rex-0.5", "pplus"]})).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = stack.post("/v1/me/search", Some(&sb), json!({"mode": "unranked", "games": ["pplus"]})).await;
    assert_eq!(status, 200, "{body}");
    let (pair, mode, game): (i64, String, String) =
        sqlx::query_as("SELECT id, mode, game FROM search_pairs ORDER BY id DESC LIMIT 1")
            .fetch_one(&stack.pool)
            .await
            .unwrap();
    assert_eq!((mode.as_str(), game.as_str()), ("unranked", ""));
    for (l, other) in [(&mut la, &boris), (&mut lb, &anna)] {
        let ev = l.next_of("search-found").await;
        assert_eq!(
            ev,
            json!({"type": "search-found", "pair": pair, "mode": "unranked", "game": "pplus",
                   "opponent": {"uid": other.uid, "displayName": other.display_name, "connectCode": other.connect_code}})
        );
    }
    // Paired searches are over; GET /v1/me/search tells the match again (a launcher whose stream was down).
    let (status, body) = stack.get("/v1/me/search", Some(&sa)).await;
    assert_eq!((status, &body["state"], &body["found"]["pair"]), (200, &json!("found"), &json!(pair)), "{body}");

    // mm reads the pair (it polls every second). Boris's game starts.
    let _boris_game = RunningGame::start(&stack, &boris);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    // Carla searches Project+ first, then anna: mm holds anna for boris, whose game runs, so carla is not paired
    // with her.
    let carla_search = unranked(&stack, &carla, Duration::from_secs(6));
    tokio::time::sleep(Duration::from_millis(800)).await;
    let anna_search = unranked(&stack, &anna, Duration::from_secs(20));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let boris_search = unranked(&stack, &boris, Duration::from_secs(20));
    let (ra, rb) = (anna_search.await.unwrap().unwrap(), boris_search.await.unwrap().unwrap());
    assert!(ra.status == mmclient::Status::Matched && rb.status == mmclient::Status::Matched, "{ra:?} {rb:?}");
    assert_eq!((opponent(&ra), opponent(&rb)), (boris.uid.clone(), anna.uid.clone()));
    let rc = carla_search.await.unwrap();
    assert!(rc.as_ref().map(|r| r.status != mmclient::Status::Matched).unwrap_or(true), "{rc:?}");
    stack.shutdown().await;
}

/// A launcher that cancels (or can't hand its game off) right after its search was paired ends the pair on mm too
/// (games-review.md §11): its player meets anyone at once instead of being held 3 minutes for a partner who isn't
/// coming.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancel_after_the_pair_frees_both_on_mm() {
    let engine =
        mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let stack = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (sa, anna) = stack.create_player("anna@example.test", "anna", "an").await;
    let (sb, boris) = stack.create_player("boris@example.test", "boris", "bo").await;
    let (_, carla) = stack.create_player("carla@example.test", "carla", "ca").await;
    let mut la = connect(&stack, &sa, &anna).await;
    let _lb = connect(&stack, &sb, &boris).await;
    for s in [&sa, &sb] {
        let (status, body) =
            stack.post("/v1/me/search", Some(s), json!({"mode": "unranked", "games": ["pplus"]})).await;
        assert_eq!(status, 200, "{body}");
    }
    la.next_of("search-found").await;
    // mm holds anna for boris (it polls every second); then anna's launcher ends it.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let (status, body) = stack.delete("/v1/me/search", Some(&sa)).await;
    assert_eq!((status, &body["cancelled"], &body["pairEnded"]), (200, &json!(false), &json!(true)), "{body}");
    let (_, body) = stack.get("/v1/me/search", Some(&sa)).await;
    assert_eq!(body["state"], "none", "{body}");
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let carla_search = unranked(&stack, &carla, Duration::from_secs(10));
    tokio::time::sleep(Duration::from_millis(800)).await;
    let anna_search = unranked(&stack, &anna, Duration::from_secs(10));
    let (rc, ra) = (carla_search.await.unwrap().unwrap(), anna_search.await.unwrap().unwrap());
    assert!(ra.status == mmclient::Status::Matched && rc.status == mmclient::Status::Matched, "{ra:?} {rc:?}");
    assert_eq!((opponent(&ra), opponent(&rc)), (carla.uid.clone(), anna.uid.clone()));
    stack.shutdown().await;
}

/// A launcher search meets a player already waiting in mm's queue in one of its games (board card, 2026-12-08: a
/// launcher search of Project+ and Cobalt and a search of Cobalt alone in the game waited side by side). Only the
/// launcher's player is told; mm holds the waiting player for them, so a third player searching meanwhile is not
/// paired with the waiting one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_launcher_search_meets_a_player_waiting_in_the_queue() {
    let engine =
        mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let stack = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (sa, anna) = stack.create_player("anna@example.test", "anna", "an").await;
    let (sb, boris) = stack.create_player("boris@example.test", "boris", "bo").await;
    let (_, carla) = stack.create_player("carla@example.test", "carla", "ca").await;
    let mut la = connect(&stack, &sa, &anna).await;
    let mut lb = connect(&stack, &sb, &boris).await;

    // Boris searches Project+ in the game.
    let boris_search = unranked(&stack, &boris, Duration::from_secs(25));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    // Anna searches REX and Project+ from the launcher: she meets boris in Project+.
    let (status, body) =
        stack.post("/v1/me/search", Some(&sa), json!({"mode": "unranked", "games": ["rex-0.5", "pplus"]})).await;
    assert_eq!(status, 200, "{body}");
    let ev = la.next_of("search-found").await;
    let (pair, mode, game): (i64, String, String) =
        sqlx::query_as("SELECT id, mode, game FROM search_pairs ORDER BY id DESC LIMIT 1")
            .fetch_one(&stack.pool)
            .await
            .unwrap();
    assert_eq!((mode.as_str(), game.as_str()), ("unranked", ""));
    assert_eq!(
        ev,
        json!({"type": "search-found", "pair": pair, "mode": "unranked", "game": "pplus",
               "opponent": {"uid": boris.uid, "displayName": boris.display_name, "connectCode": boris.connect_code}})
    );
    // Boris's launcher is not told: he is searching in the game already.
    let told = tokio::time::timeout(Duration::from_secs(2), lb.next_of("search-found")).await;
    assert!(told.is_err(), "{told:?}");

    // Anna's game starts. Carla searches Project+ now: mm holds boris for anna, whose game runs, so carla is not
    // paired with him.
    let _anna_game = RunningGame::start(&stack, &anna);
    let carla_search = unranked(&stack, &carla, Duration::from_secs(6));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let anna_search = unranked(&stack, &anna, Duration::from_secs(20));
    let (ra, rb) = (anna_search.await.unwrap().unwrap(), boris_search.await.unwrap().unwrap());
    assert!(ra.status == mmclient::Status::Matched && rb.status == mmclient::Status::Matched, "{ra:?} {rb:?}");
    assert_eq!((opponent(&ra), opponent(&rb)), (boris.uid.clone(), anna.uid.clone()));
    let rc = carla_search.await.unwrap();
    assert!(rc.as_ref().map(|r| r.status != mmclient::Status::Matched).unwrap_or(true), "{rc:?}");
    stack.shutdown().await;
}
