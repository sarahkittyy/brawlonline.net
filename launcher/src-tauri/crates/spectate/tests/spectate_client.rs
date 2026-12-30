//! The spectate client: choosing what to watch, and `SpectateClient` against an HTTP server.

mod common;

use common::*;
use ppo_spectate::live_game_file::{frms_last_frame, LiveGameFile};
use futures::future::BoxFuture;
use ppo_ipc::{IpcError, IpcResult};
use ppo_spectate::spectate_client::{pick_auto_play, start_place, SpectateClient, SpectateClientDeps};
use ppo_spectate::spectator_chat::{SpectatorChat, SpectatorChatDeps};
use ppo_spectate::types::{SpectateStatus, WatchResult};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn path_of(dir: &std::path::Path, name: &str) -> String {
    dir.join(name).to_str().unwrap().to_owned()
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

// ---------------------------------------------------------------- LiveGameFile

#[tokio::test]
async fn writes_the_header_the_chunks_as_relayed_and_the_trailer_a_whole_replay() {
    let dir = temp_dir("spectate-");
    let p = path_of(&dir, "1.brep");
    let mut f = LiveGameFile::create(&p, UID).await.unwrap();
    let info = chunk("INFO", b"{}", false);
    let a = frms(600, 60);
    let b = frms(660, 23);
    let endg = chunk("ENDG", br#"{"endMethod":"game"}"#, false);
    for c in [&info, &a, &b, &endg] {
        f.append(c).await.unwrap();
    }
    f.end().await.unwrap();
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(bytes[..8], [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a]);
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 1);
    assert_eq!(u32_at(&bytes, 12), 32);
    assert_eq!(hex(&bytes[16..32]), UID);
    assert_eq!(bytes[32..bytes.len() - 16], [info.clone(), a.clone(), b.clone(), endg.clone()].concat());
    let t = &bytes[bytes.len() - 16..];
    assert_eq!(&t[..4], b"BRPT");
    assert_eq!(u32_at(t, 4) as usize, 32 + info.len() + a.len() + b.len()); // where ENDG starts
    assert_eq!(u32_at(t, 8), 682); // the last frame
    assert_eq!(u32_at(t, 12), crc32fast::hash(&t[..12]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn has_no_trailer_when_the_game_didnt_end_and_refuses_what_isnt_a_chunk() {
    let dir = temp_dir("spectate-");
    let p = path_of(&dir, "2.brep");
    let mut f = LiveGameFile::create(&p, UID).await.unwrap();
    f.append(&frms(600, 60)).await.unwrap();
    assert!(f.append(b"not a chunk at all, really").await.is_err());
    f.close().await.unwrap();
    assert_eq!(std::fs::read(&p).unwrap().len(), 32 + frms(600, 60).len());
    assert!(LiveGameFile::create(&path_of(&dir, "x.brep"), "../../etc").await.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reads_an_frms_chunks_last_frame_and_nothing_from_a_broken_one() {
    assert_eq!(frms_last_frame(&frms(1200, 60)), Some(1259.0));
    let mut broken = frms(1200, 60);
    broken[20..].fill(0);
    assert_eq!(frms_last_frame(&broken), None);
}

// ---------------------------------------------------------------- choosing what to watch

fn with_game(mut entry: Value, patch: Value) -> Value {
    for (key, value) in patch.as_object().unwrap() {
        if value.is_null() {
            // `place: undefined`
            entry["game"].as_object_mut().unwrap().shift_remove(key);
        } else {
            entry["game"][key] = value.clone();
        }
    }
    entry
}

fn id_of(picked: Option<Value>) -> Option<String> {
    picked.map(|g| g["id"].as_str().unwrap().to_owned())
}

#[test]
fn starts_at_the_game_being_played_or_at_the_next_one_between_games() {
    ppo_common::assert_json_eq!(start_place(&entry(STREAM, "2026-10-14T01:00:00Z")).unwrap(), Some(json!(1)));
    let between = with_game(entry(STREAM, "2026-10-14T01:00:00Z"), json!({ "place": 2, "state": "between" }));
    ppo_common::assert_json_eq!(start_place(&between).unwrap(), Some(json!(3)));
    let old = with_game(entry(STREAM, "2026-10-14T01:00:00Z"), json!({ "place": null }));
    assert_eq!(start_place(&old).unwrap(), None);
    // An ended stream is watched from its first game.
    let ended = with_game(entry(STREAM, "2026-10-14T01:00:00Z"), json!({ "place": 3, "state": "over" }));
    assert_eq!(start_place(&ended).unwrap(), None);
}

#[test]
fn auto_play_takes_the_newest_live_game_leaving_out_the_one_watched_the_players_own_and_ended_ones() {
    let mut mine = entry("cccccccccccc", "2026-10-14T01:09:00Z");
    mine["players"] =
        json!([{ "uid": ME, "displayName": "me", "connectCode": "ME#1", "characterId": 1, "costume": 0, "teamId": null, "wins": 0 }]);
    let games = vec![
        entry("aaaaaaaaaaaa", "2026-10-14T01:00:00Z"),
        entry("bbbbbbbbbbbb", "2026-10-14T01:05:00Z"),
        mine,
        with_game(entry("dddddddddddd", "2026-10-14T01:08:00Z"), json!({ "state": "over" })),
    ];
    let list = json!({ "games": games });
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[], &[]).unwrap()).as_deref(), Some("bbbbbbbbbbbb"));
    assert_eq!(id_of(pick_auto_play(&list, Some("bbbbbbbbbbbb"), ME, &[], &[]).unwrap()).as_deref(), Some("aaaaaaaaaaaa"));
    assert_eq!(pick_auto_play(&json!({ "games": [games[2]] }), None, ME, &[], &[]).unwrap(), None);
    // A game being played comes before a newer one waiting for its set's next game.
    let waiting = with_game(entry("eeeeeeeeeeee", "2026-10-14T01:20:00Z"), json!({ "state": "between" }));
    let with_waiting: Vec<Value> = games.iter().cloned().chain([waiting.clone()]).collect();
    assert_eq!(id_of(pick_auto_play(&json!({ "games": with_waiting }), None, ME, &[], &[]).unwrap()).as_deref(), Some("bbbbbbbbbbbb"));
    assert_eq!(
        id_of(pick_auto_play(&json!({ "games": [games[0], waiting] }), Some("aaaaaaaaaaaa"), ME, &[], &[]).unwrap()).as_deref(),
        Some("eeeeeeeeeeee")
    );
}

#[test]
fn auto_play_picks_only_the_games_spectates_games_filter_picked_waiting_when_none_of_theirs_is_live() {
    let mut rex = entry("ffffffffffff", "2026-10-14T01:30:00Z");
    rex["build"] = json!("rex-0.5");
    let list = json!({ "games": [entry("aaaaaaaaaaaa", "2026-10-14T01:00:00Z"), rex] });
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[], &[]).unwrap()).as_deref(), Some("ffffffffffff"));
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[json!("pplus")], &[]).unwrap()).as_deref(), Some("aaaaaaaaaaaa"));
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[json!("rex-0.5")], &[]).unwrap()).as_deref(), Some("ffffffffffff"));
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[json!("rex-0.5"), json!("pplus")], &[]).unwrap()).as_deref(), Some("ffffffffffff"));
    assert_eq!(pick_auto_play(&json!({ "games": [rex] }), None, ME, &[json!("pplus")], &[]).unwrap(), None);
    // Of the modes Spectate's mode filter picked likewise (bug report #1169).
    let mut ranked = entry("999999999999", "2026-10-14T00:30:00Z");
    ranked["mode"] = json!("ranked");
    let list = json!({ "games": [entry("aaaaaaaaaaaa", "2026-10-14T01:00:00Z"), ranked] });
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[], &[json!("ranked")]).unwrap()).as_deref(), Some("999999999999"));
    assert_eq!(pick_auto_play(&list, None, ME, &[], &[json!("room")]).unwrap(), None);
    assert_eq!(pick_auto_play(&list, None, ME, &[json!("rex-0.5")], &[json!("ranked")]).unwrap(), None);
}

// ---------------------------------------------------------------- SpectateClient

/// Until the client has opened `n` watch streams.
async fn connected(server: &Server, n: usize) {
    wait_for("the watch streams opened", 3000, || server.watch_urls().len() == n).await;
}

type Play = Arc<dyn Fn(Value) -> BoxFuture<'static, IpcResult<()>> + Send + Sync>;

struct Made {
    client: SpectateClient,
    comms: Arc<Mutex<Vec<Value>>>,
    status: Arc<Mutex<Option<Value>>>,
    closed: Arc<AtomicU64>,
    dir: std::path::PathBuf,
}

impl Made {
    fn last_comm(&self) -> Option<Value> {
        self.comms.lock().unwrap().last().cloned()
    }

    /// `expect(comms.at(-1)).toMatchObject(part)`
    fn last_comm_has(&self, part: Value) -> bool {
        self.last_comm().is_some_and(|comm| has(&comm, &part))
    }

    fn set_status(&self, status: Value) {
        *self.status.lock().unwrap() = Some(status);
    }

    fn brep(&self, stream: &str, name: &str) -> String {
        self.dir.join(stream).join(name).to_str().unwrap().to_owned()
    }

    /// The watch's outcome, as it is awaited later.
    fn watch(&self, uid: &'static str, stream: &'static str) -> tokio::task::JoinHandle<WatchResult> {
        let client = self.client.clone();
        tokio::spawn(async move { client.watch(uid, stream).await.unwrap() })
    }

    /// afterEach: the folder goes (the files are closed first).
    async fn finish(self) {
        self.client.stop();
        for _ in 0..3 {
            tick().await;
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `toMatchObject`: every member of `part` is in `whole` with that value.
fn has(whole: &Value, part: &Value) -> bool {
    match (whole, part) {
        (Value::Object(whole), Value::Object(part)) => part.iter().all(|(key, want)| whole.get(key).is_some_and(|got| has(got, want))),
        (Value::Array(whole), Value::Array(part)) => whole.len() == part.len() && whole.iter().zip(part).all(|(got, want)| has(got, want)),
        _ => whole == part,
    }
}

fn make(server: &Server, close_on_end: Option<bool>, play: Option<Play>) -> Made {
    make_with_chat(server, close_on_end, play, None)
}

/// make() with the spectator chat the launcher gives the client (its file written to nowhere).
fn with_chat(server: &Server) -> Made {
    let chat = SpectatorChat::new(SpectatorChatDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        write: Arc::new(|_file| Box::pin(async { Ok(true) })),
        write_list: Arc::new(|_| Box::pin(async { Ok(true) })),
        read_hidden: Arc::new(|| Ok(Box::pin(async { Ok(Vec::new()) }))),
        set_hidden: Arc::new(|_, _| Box::pin(async { Ok(()) })),
        disabled: Arc::new(|| false),
        http: Some(server.http()),
    });
    make_with_chat(server, None, None, Some(chat))
}

fn make_with_chat(server: &Server, close_on_end: Option<bool>, play: Option<Play>, chat: Option<SpectatorChat>) -> Made {
    let dir = temp_dir("spectate-");
    let comms: Arc<Mutex<Vec<Value>>> = Arc::default();
    let status: Arc<Mutex<Option<Value>>> = Arc::default();
    let open = Arc::new(AtomicBool::new(false));
    let closed = Arc::new(AtomicU64::new(0));
    let spectate_dir = dir.to_str().unwrap().to_owned();
    let client = SpectateClient::new(SpectateClientDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        spectate_dir: Arc::new(move || Ok(spectate_dir.clone())),
        play: Arc::new({
            let (comms, open) = (comms.clone(), open.clone());
            move |comm, _build| {
                let (comms, open, play) = (comms.clone(), open.clone(), play.clone());
                Box::pin(async move {
                    comms.lock().unwrap().push(comm.clone());
                    if let Some(play) = play {
                        play(comm).await?;
                    }
                    open.store(true, Ordering::SeqCst);
                    Ok(())
                })
            }
        }),
        playback_status: Arc::new({
            let status = status.clone();
            move || {
                let status = status.lock().unwrap().clone();
                Box::pin(async move { status })
            }
        }),
        is_playback_open: Arc::new({
            let open = open.clone();
            move || open.load(Ordering::SeqCst)
        }),
        close_playback: Arc::new({
            let (closed, open) = (closed.clone(), open.clone());
            move || {
                closed.fetch_add(1, Ordering::SeqCst);
                open.store(false, Ordering::SeqCst);
                Box::pin(async {})
            }
        }),
        close_on_end: Arc::new(move || close_on_end.unwrap_or(true)),
        chat,
        http: Some(server.http()),
        sleep: Some(Arc::new(|_, _| Box::pin(async {}))),
        now: None,
        timer: None,
    });
    Made { client, comms, status, closed, dir }
}

fn welcome(server: &Server, game: usize) -> Value {
    json!({ "type": "welcome", "stream": server.list()["games"][game], "you": ME, "chat": [] })
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in bytes.chunks(3) {
        let n = u32::from(group[0]) << 16 | u32::from(*group.get(1).unwrap_or(&0)) << 8 | u32::from(*group.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= group.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_the_games_as_they_come_and_keeps_the_playback_dolphins_mirror_request_up_to_date() {
    let server = Server::start().await;
    let t = make(&server, None, None);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    let mut stream = server.list()["games"][0].clone();
    stream["spectators"] = json!(3);
    server.send(json!({ "type": "welcome", "stream": stream, "you": ME, "chat": [] }));
    assert_eq!(watching.await.unwrap(), WatchResult::Ok);
    assert_eq!(server.watch_urls()[0], format!("/v1/live/{STREAM}/watch?game=1&chunk=0&builds=1"));
    let state = t.client.get_state();
    assert_eq!(state.status, SpectateStatus::Watching);
    assert_eq!(state.stream.as_deref(), Some(STREAM));
    assert_eq!(state.spectators, 3);

    server.send(json!({ "type": "game", "game": 1, "number": 1, "uid": UID }));
    server.send(json!({ "type": "chunk", "game": 1, "i": 0, "b": base64(&chunk("INFO", b"{}", false)) }));
    server.send(json!({ "type": "chunk", "game": 1, "i": 1, "b": base64(&frms(600, 60)) }));
    server.send(json!({ "type": "spectators", "count": 4 }));
    let first = t.brep(STREAM, "1.brep");
    wait_for("the first game's request", 1000, || {
        t.last_comm_has(json!({ "mode": "mirror", "queue": [{ "path": first }], "streamOver": false, "closeOnEnd": true }))
            && t.client.get_state().spectators == 4
    })
    .await;

    // The set's next game is added under the same request; the first one ended whole.
    server.send(json!({ "type": "chunk", "game": 1, "i": 2, "b": base64(&chunk("ENDG", b"{}", false)) }));
    server.send(json!({ "type": "end", "game": 1 }));
    server.send(json!({ "type": "game", "game": 2, "number": 2, "uid": UID }));
    let second = t.brep(STREAM, "2.brep");
    wait_for("the second game in the request", 1000, || {
        t.last_comm().is_some_and(|comm| comm["queue"] == json!([{ "path": first }, { "path": second }]))
    })
    .await;
    let id = t.last_comm().unwrap()["commandId"].clone();
    let bytes = std::fs::read(&first).unwrap();
    assert_eq!(&bytes[bytes.len() - 16..bytes.len() - 12], b"BRPT");

    // An uploader that stopped: the game is cut, the stream goes on; then the stream is over.
    server.send(json!({ "type": "bad", "game": 2, "error": "The rest of this game wasn't streamed." }));
    wait_for("the second game cut", 1000, || {
        t.last_comm().is_some_and(|comm| comm["queue"] == json!([{ "path": first }, { "path": second, "cut": true }]))
    })
    .await;
    server.send(json!({ "type": "over" }));
    wait_for("the stream over in the request", 1000, || t.last_comm_has(json!({ "commandId": id, "streamOver": true }))).await;
    assert_eq!(t.client.get_state().status, SpectateStatus::Over);
    t.finish().await;
}

// Bug report #909: a set watched between its games whose next game never came (its players had left). The stream's
// end cuts that game, which has no file, so Dolphin stops waiting for it (it closes, or Auto play goes on) instead of
// showing "Game found, waiting for data..." on the title screen for ever.
#[tokio::test(flavor = "multi_thread")]
async fn the_streams_end_cuts_a_game_the_set_never_played() {
    let server = Server::start().await;
    let mut list = server.list();
    list["games"][0]["game"] = json!({ "number": 1, "place": 1, "startedAt": "2026-12-20T12:51:00Z", "state": "between" });
    server.set_list(list);
    let t = make(&server, None, None);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    assert_eq!(watching.await.unwrap(), WatchResult::Ok);
    assert_eq!(server.watch_urls()[0], format!("/v1/live/{STREAM}/watch?game=2&chunk=0&builds=1"));
    let next = t.brep(STREAM, "2.brep");
    wait_for("the next game's request", 1000, || t.last_comm_has(json!({ "queue": [{ "path": next }], "streamOver": false }))).await;
    server.send(json!({ "type": "over" }));
    wait_for("the stream over, the game cut", 1000, || {
        t.last_comm_has(json!({ "queue": [{ "path": next, "cut": true }], "streamOver": true }))
    })
    .await;
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnects_from_the_chunk_after_the_newest_one() {
    let server = Server::start().await;
    let t = make(&server, None, None);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    watching.await.unwrap();
    server.send(json!({ "type": "game", "game": 1, "number": 1, "uid": UID }));
    server.send(json!({ "type": "chunk", "game": 1, "i": 0, "b": base64(&chunk("INFO", b"{}", false)) }));
    server.send(json!({ "type": "chunk", "game": 1, "i": 1, "b": base64(&frms(600, 60)) }));
    server.end();
    connected(&server, 2).await;
    assert_eq!(server.watch_urls().last().unwrap(), &format!("/v1/live/{STREAM}/watch?game=1&chunk=2&builds=1"));
    t.client.stop();
    t.finish().await;
}

// (The launcher looks the game up in the live games feed first: board card 2026-12-15.)
#[tokio::test(flavor = "multi_thread")]
async fn looks_the_game_up_in_the_live_games_feeds_list_and_fetches_the_list_only_for_a_game_it_has_not() {
    let server = Server::start().await;
    let t = make(&server, None, None);
    let list = server.list();
    t.client.set_live_list(Arc::new(move |uid| (uid == ME).then(|| list.clone())));
    let list_reads = |server: &Server| server.requests().iter().filter(|r| r.line.starts_with("GET /v1/live?")).count();
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    assert_eq!(watching.await.unwrap(), WatchResult::Ok);
    assert_eq!(list_reads(&server), 0);
    assert_eq!(t.client.watch(ME, "000000000000").await.unwrap(), WatchResult::refused("This game has ended."));
    assert_eq!(list_reads(&server), 1);
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_game_the_player_plays_in_and_one_that_has_ended() {
    let server = Server::start().await;
    let t = make(&server, None, None);
    let mut list = server.list();
    list["games"][0]["players"][0]["uid"] = json!(ME);
    server.set_list(list);
    assert_eq!(t.client.watch(ME, STREAM).await.unwrap(), WatchResult::refused("You're playing in this game."));
    assert_eq!(t.client.watch(ME, "000000000000").await.unwrap(), WatchResult::refused("This game has ended."));
    assert_eq!(server.watch_urls(), Vec::<String>::new());
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn closes_the_playback_dolphin_when_it_asks_at_the_streams_end_auto_play_turns_that_off() {
    let server = Server::start().await;
    let t = make(&server, None, None);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    watching.await.unwrap();
    wait_for("a request", 1000, || !t.comms.lock().unwrap().is_empty()).await;
    t.client.set_auto_play(Some(json!(true)));
    wait_for("closeOnEnd off", 1000, || t.last_comm().unwrap()["closeOnEnd"] == false).await;
    t.client.set_auto_play(Some(json!(false)));
    wait_for("closeOnEnd on", 1000, || t.last_comm().unwrap()["closeOnEnd"] == true).await;
    t.set_status(json!({ "commandId": t.last_comm().unwrap()["commandId"], "state": "close" }));
    wait_for("playback closed", 3000, || t.closed.load(Ordering::SeqCst) == 1).await;
    assert_eq!(t.client.get_state().status, SpectateStatus::Idle);
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_play_waits_for_dolphins_countdown_state_next_before_it_plays_the_newest_live_game() {
    let server = Server::start().await;
    const OTHER: &str = "bbbbbbbbbbbb";
    let mut list = server.list();
    list["games"].as_array_mut().unwrap().push(entry(OTHER, "2026-10-14T01:05:00Z"));
    server.set_list(list);
    let t = make(&server, None, None);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    watching.await.unwrap();
    t.client.set_auto_play(Some(json!(true)));
    wait_for("Auto play in the request", 1000, || t.last_comm_has(json!({ "autoPlay": true, "closeOnEnd": false }))).await;
    server.send(json!({ "type": "over" }));
    wait_for("the stream over in the request", 1000, || t.last_comm().unwrap()["streamOver"] == true).await;
    let id = t.last_comm().unwrap()["commandId"].clone();
    // At the end, counting down (or held in clip mode, or its X clicked): it stays.
    t.set_status(json!({ "commandId": id, "state": "ended", "nextIn": 3 }));
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(server.watch_urls().len(), 1);
    // The countdown ran out.
    t.set_status(json!({ "commandId": id, "state": "next" }));
    connected(&server, 2).await;
    assert!(server.watch_urls()[1].contains(&format!("/v1/live/{OTHER}/watch")));
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_play_picks_only_a_game_of_the_games_the_spectate_filter_picked() {
    let server = Server::start().await;
    const REX: &str = "bbbbbbbbbbbb";
    const OTHER: &str = "cccccccccccc";
    let mut list = server.list();
    let mut rex = entry(REX, "2026-10-14T01:05:00Z");
    rex["build"] = json!("rex-0.5");
    list["games"].as_array_mut().unwrap().push(rex);
    list["games"].as_array_mut().unwrap().push(entry(OTHER, "2026-10-14T01:02:00Z"));
    server.set_list(list);
    let t = make(&server, None, None);
    t.client.set_auto_play_games(Some(&json!(["pplus"]))).unwrap();
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    watching.await.unwrap();
    t.client.set_auto_play(Some(json!(true)));
    server.send(json!({ "type": "over" }));
    wait_for("the stream over with Auto play", 1000, || t.last_comm_has(json!({ "autoPlay": true, "streamOver": true }))).await;
    t.set_status(json!({ "commandId": t.last_comm().unwrap()["commandId"], "state": "next" }));
    connected(&server, 2).await;
    assert!(server.watch_urls()[1].contains(&format!("/v1/live/{OTHER}/watch")));
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_play_picks_only_a_game_of_the_modes_the_spectate_filter_picked() {
    let server = Server::start().await;
    const RANKED: &str = "bbbbbbbbbbbb";
    const OTHER: &str = "cccccccccccc";
    let mut list = server.list();
    let mut ranked = entry(RANKED, "2026-10-14T01:05:00Z");
    ranked["mode"] = json!("ranked");
    list["games"].as_array_mut().unwrap().push(ranked);
    list["games"].as_array_mut().unwrap().push(entry(OTHER, "2026-10-14T01:02:00Z"));
    server.set_list(list);
    let t = make(&server, None, None);
    t.client.set_auto_play_modes(Some(&json!(["direct", "room"])));
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    watching.await.unwrap();
    t.client.set_auto_play(Some(json!(true)));
    server.send(json!({ "type": "over" }));
    wait_for("the stream over with Auto play", 1000, || t.last_comm_has(json!({ "autoPlay": true, "streamOver": true }))).await;
    t.set_status(json!({ "commandId": t.last_comm().unwrap()["commandId"], "state": "next" }));
    connected(&server, 2).await;
    assert!(server.watch_urls()[1].contains(&format!("/v1/live/{OTHER}/watch")));
    t.finish().await;
}

/// Bug report #829: with spectator chat, the game Auto play went on to never got past what came with its welcome
/// (the chat's file was held while Auto play waited for that welcome's write, which waits for the chat's file), and
/// every game watched after it buffered for ever too, until the launcher restarted.
#[tokio::test(flavor = "multi_thread")]
async fn auto_play_with_spectator_chat_writes_the_next_games_chunks_and_later_watches_go_on_bug_report_829() {
    let server = Server::start().await;
    const OTHER: &str = "bbbbbbbbbbbb";
    let mut list = server.list();
    list["games"].as_array_mut().unwrap().push(entry(OTHER, "2026-10-14T01:05:00Z"));
    server.set_list(list);
    let t = with_chat(&server);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    assert_eq!(watching.await.unwrap(), WatchResult::Ok);
    t.client.set_auto_play(Some(json!(true)));
    server.send(json!({ "type": "over" }));
    wait_for("the stream over with Auto play", 1000, || t.last_comm_has(json!({ "autoPlay": true, "streamOver": true }))).await;
    t.set_status(json!({ "commandId": t.last_comm().unwrap()["commandId"], "state": "next" }));
    connected(&server, 2).await;
    assert!(server.watch_urls()[1].contains(&format!("/v1/live/{OTHER}/watch")));
    server.send(welcome(&server, 1));
    server.send(json!({ "type": "game", "game": 1, "number": 1, "uid": UID }));
    server.send(json!({ "type": "chunk", "game": 1, "i": 0, "b": base64(&chunk("INFO", b"{}", false)) }));
    let next = t.brep(OTHER, "1.brep");
    let size = |path: &str| std::fs::metadata(path).map_or(0, |m| m.len());
    // (What came in the welcome's read may be written before the welcome's own write: a chunk after it.)
    tokio::time::sleep(Duration::from_millis(300)).await;
    let had = size(&next);
    server.send(json!({ "type": "chunk", "game": 1, "i": 1, "b": base64(&frms(0, 60)) }));
    wait_for("Auto play's game written past its welcome", 3000, || size(&next) > had).await;

    // A game clicked after it is written too.
    let watching = t.watch(ME, STREAM);
    connected(&server, 3).await;
    server.send(welcome(&server, 0));
    assert_eq!(watching.await.unwrap(), WatchResult::Ok);
    server.send(json!({ "type": "game", "game": 1, "number": 1, "uid": UID }));
    server.send(json!({ "type": "chunk", "game": 1, "i": 0, "b": base64(&chunk("INFO", b"{}", false)) }));
    let clicked = t.brep(STREAM, "1.brep");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let had = size(&clicked);
    server.send(json!({ "type": "chunk", "game": 1, "i": 1, "b": base64(&frms(0, 60)) }));
    wait_for("the clicked game written past its welcome", 3000, || size(&clicked) > had).await;
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_play_waiting_for_a_live_game_stops_when_dolphins_x_keeps_the_game_state_ended() {
    let server = Server::start().await;
    let t = make(&server, None, None);
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    watching.await.unwrap();
    t.client.set_auto_play(Some(json!(true)));
    server.send(json!({ "type": "over" }));
    wait_for("the stream over with Auto play", 1000, || t.last_comm_has(json!({ "autoPlay": true, "streamOver": true }))).await;
    let id = t.last_comm().unwrap()["commandId"].clone();
    // Nothing else live: it waits, and says so.
    t.set_status(json!({ "commandId": id, "state": "next" }));
    wait_for("the banner", 3000, || t.last_comm().unwrap()["banner"] == "Waiting for the next live game...").await;
    assert!(t.client.get_state().waiting_for_game);
    t.set_status(json!({ "commandId": id, "state": "ended" }));
    wait_for("not waiting any more", 3000, || !t.client.get_state().waiting_for_game).await;
    wait_for("no banner", 1000, || t.last_comm().unwrap().get("banner").is_none()).await;
    assert_eq!(server.watch_urls().len(), 1);
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn says_why_the_playback_dolphin_cant_open_and_tries_no_more_bug_report_19() {
    let server = Server::start().await;
    let why = "Another Dolphin is using the game files. Close it, then try again.";
    let t = make(&server, None, Some(Arc::new(move |_| Box::pin(async move { Err(IpcError::new(why)) }))));
    let watching = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    assert_eq!(watching.await.unwrap(), WatchResult::refused(why));
    let state = t.client.get_state();
    assert_eq!(state.status, SpectateStatus::Error);
    assert_eq!(state.message.text(), Some(why));
    assert_eq!(t.comms.lock().unwrap().len(), 1);
    t.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watch_another_click_replaced_never_opens_or_switches_the_playback_dolphin_bug_report_19() {
    let server = Server::start().await;
    const OTHER: &str = "bbbbbbbbbbbb";
    let mut list = server.list();
    list["games"].as_array_mut().unwrap().push(entry(OTHER, "2026-10-14T01:05:00Z"));
    server.set_list(list);
    let (release, first_open) = tokio::sync::watch::channel(false);
    let calls = Arc::new(AtomicU64::new(0));
    let t = make(
        &server,
        None,
        Some(Arc::new(move |_| {
            // (The request was noted before this: the first one is the only one so far.)
            let first = calls.fetch_add(1, Ordering::SeqCst) == 0;
            let mut first_open = first_open.clone();
            Box::pin(async move {
                if first {
                    let _ = first_open.wait_for(|released| *released).await;
                }
                Ok(())
            })
        })),
    );

    // The first game's Dolphin is still opening (copying the SD card) when its game event comes.
    let first = t.watch(ME, STREAM);
    connected(&server, 1).await;
    server.send(welcome(&server, 0));
    wait_for("the first request", 1000, || t.comms.lock().unwrap().len() == 1).await;
    server.send(json!({ "type": "game", "game": 2, "number": 2, "uid": UID }));

    // Another game clicked meanwhile: only it may play once the first start is done.
    let second = t.watch(ME, OTHER);
    connected(&server, 2).await;
    server.send(welcome(&server, 1));
    assert_eq!(second.await.unwrap(), WatchResult::Ok);
    release.send(true).unwrap();
    assert_eq!(first.await.unwrap(), WatchResult::Ok);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let streams: Vec<String> =
        t.comms.lock().unwrap().iter().map(|c| c["commandId"].as_str().unwrap().split('-').nth(1).unwrap().to_owned()).collect();
    assert_eq!(streams, [STREAM, OTHER]);
    let state = t.client.get_state();
    assert_eq!(state.status, SpectateStatus::Watching);
    assert_eq!(state.stream.as_deref(), Some(OTHER));
    t.client.stop();
    t.finish().await;
}
