//! The Discord client, the recorded answers (tests/golden/discord.json: 22 activities as Discord
//! gets them, 6 frames written, 10 buffers read, the places looked at for 11 platforms and
//! environments, 12 values of game-status.json's `game`) against this crate's, and the two
//! endpoints.

use ppo_common::js_value::JsValue;
use ppo_ipc::Registry;
use ppo_social::discord::discord_rpc::*;
use ppo_social::discord::setup::{read_status_game, setup, DiscordSetup, PlaybackStatus};
use ppo_social::discord::types::*;
use ppo_social::js::json_stringify;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn activity(v: Value) -> JsValue {
    JsValue::from_wire(&v)
}

/// wireActivity's object, read back from its JSON text.
fn wired(v: Value) -> serde_json::Map<String, Value> {
    let text = ppo_common::js_json::stringify(&wire_activity(&activity(v)).unwrap()).unwrap();
    serde_json::from_str::<Value>(&text).unwrap().as_object().unwrap().clone()
}

const ICON: &str = "https://brawlonline.net/assets/icon-512.png";

// -------------------------------------------------------------------- Discord RPC frames

/// Frames compared with their data's key order (`Frame`'s `==` compares objects as maps; the
/// order is the bytes Discord is sent).
#[track_caller]
fn assert_frames(got: &[Frame], want: &[Frame]) {
    let list = |frames: &[Frame]| json!(frames.iter().map(|f| json!([f.op, f.data])).collect::<Vec<_>>());
    ppo_common::assert_json_eq!(list(got), list(want));
}

#[test]
fn round_trips_frames_a_split_one_waiting_for_the_rest() {
    let a = encode_frame(1, &json!({ "cmd": "SET_ACTIVITY", "nonce": "1" }));
    let b = encode_frame(3, &json!({ "x": "é" }));
    let both = [a.clone(), b].concat();
    let (frames, used) = decode_frames(&both[..a.len() + 5]).unwrap();
    assert_frames(&frames, &[Frame { op: 1, data: json!({ "cmd": "SET_ACTIVITY", "nonce": "1" }) }]);
    let rest = &both[used..a.len() + 5];
    assert_eq!(rest.len(), 5);
    let (frames, used) = decode_frames(&[rest, &both[a.len() + 5..]].concat()).unwrap();
    assert_frames(&frames, &[Frame { op: 3, data: json!({ "x": "é" }) }]);
    assert_eq!(both.len() - a.len() - used, 0);
}

#[test]
fn lists_windows_pipes_and_the_unix_sockets_flatpak_snap() {
    let none = |_: &str| None;
    assert_eq!(ipc_paths("win32", &none)[0], "\\\\?\\pipe\\discord-ipc-0");
    assert_eq!(ipc_paths("win32", &none).len(), 10);
    let unix = ipc_paths("linux", &|name| (name == "XDG_RUNTIME_DIR").then(|| "/run/user/1000".to_owned()));
    assert!(unix.contains(&"/run/user/1000/discord-ipc-0".to_owned()));
    assert!(unix.contains(&"/run/user/1000/app/com.discordapp.Discord/discord-ipc-0".to_owned()));
    assert!(unix.contains(&"/tmp/snap.discord/discord-ipc-3".to_owned()));
}

// -------------------------------------------------------------------- wireActivity

#[test]
fn shows_the_details_in_the_member_list_and_keeps_discords_limits() {
    let w = wired(json!({
        "details": "Ranked · vs Peachy",
        "state": "x",
        "largeImage": ICON,
        "largeText": "B".repeat(200),
        "startedAt": 1_700_000_000_500u64,
        "party": { "size": 3, "max": 4 },
        "buttons": [
            { "label": "Join their room", "url": "https://brawlonline.net/?join=KFQB" },
            { "label": "Bad", "url": "brawlonline://room/join?code=KFQB" },
        ],
    }));
    assert_eq!(w["status_display_type"], 2);
    assert_eq!(w["details"], "Ranked · vs Peachy");
    // Under 2 characters: Discord would refuse the whole activity.
    assert!(!w.contains_key("state"));
    assert_eq!(w["assets"]["large_text"].as_str().unwrap().chars().count(), 128);
    ppo_common::assert_json_eq!(w["timestamps"], json!({ "start": 1_700_000_000 }));
    ppo_common::assert_json_eq!(w["party"], json!({ "id": "brawl-online", "size": [3, 4] }));
    ppo_common::assert_json_eq!(w["buttons"], json!([{ "label": "Join their room", "url": "https://brawlonline.net/?join=KFQB" }]));
}

/// The numbers JSON has no word for come from the page tagged: they are taken as the numbers they are.
#[test]
fn takes_the_numbers_the_bridge_tags() {
    let tagged = |v: &str| json!({ "$ppo": "number", "v": v });
    let wire = |a: Value| ppo_common::js_json::stringify(&wire_activity(&activity(a)).unwrap()).unwrap();
    let bare = format!(r#"{{"type":0,"status_display_type":2,"assets":{{"large_image":"{ICON}"}},"instance":false"#);
    // Not finite: no timer. A party whose numbers do not compare: none.
    let none = json!({ "largeImage": ICON, "startedAt": tagged("NaN"), "party": { "size": tagged("NaN"), "max": 4 } });
    assert_eq!(wire(none), format!("{bare}}}"));
    assert_eq!(wire(json!({ "largeImage": ICON, "startedAt": tagged("Infinity") })), format!("{bare}}}"));
    // `-0` is a time, and JSON.stringify writes an infinite number as null.
    let odd = json!({ "largeImage": ICON, "startedAt": tagged("-0"), "party": { "size": 2, "max": tagged("Infinity") } });
    assert_eq!(wire(odd), format!(r#"{bare},"timestamps":{{"start":0}},"party":{{"id":"brawl-online","size":[2,null]}}}}"#));
}

// -------------------------------------------------------------------- DiscordRpc

static NEXT: AtomicU64 = AtomicU64::new(0);

type Frames = Arc<Mutex<Vec<Frame>>>;

/// A Discord app stand-in's end of a connection: answers the handshake with READY and records every frame.
async fn discord_end<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut sock: S, frames: Frames) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match sock.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
        let (decoded, used) = decode_frames(&buf).unwrap();
        buf.drain(..used);
        for f in decoded {
            let hello = f.op == 0;
            frames.lock().unwrap().push(f);
            if hello {
                let ready = encode_frame(1, &json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }));
                if sock.write_all(&ready).await.is_err() {
                    return;
                }
            }
        }
    }
}

/// A Discord app stand-in on a pipe of its own. Gives the pipe's name and the frames it gets.
fn fake_discord() -> (String, Frames) {
    let frames: Frames = Arc::default();
    let seen = frames.clone();
    let name = format!("ppo-discord-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
    #[cfg(windows)]
    let pipe = {
        use tokio::net::windows::named_pipe::ServerOptions;
        let pipe = format!("\\\\?\\pipe\\{name}");
        let mut server = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
        let path = pipe.clone();
        tokio::spawn(async move {
            loop {
                if server.connect().await.is_err() {
                    return;
                }
                let connected = std::mem::replace(&mut server, ServerOptions::new().create(&path).unwrap());
                tokio::spawn(discord_end(connected, seen.clone()));
            }
        });
        pipe
    };
    #[cfg(unix)]
    let pipe = {
        let pipe = std::env::temp_dir().join(name).to_string_lossy().into_owned();
        let listener = tokio::net::UnixListener::bind(&pipe).unwrap();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(discord_end(sock, seen.clone()));
            }
        });
        pipe
    };
    (pipe, frames)
}

/// Gives up after a minute: a busy PC is slow, and only a hang is that slow.
async fn until(cond: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !cond() && started.elapsed() < Duration::from_secs(60) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(cond());
}

#[tokio::test]
async fn connects_sets_the_activity_sends_a_change_only_once_and_clears_it() {
    let (pipe, frames) = fake_discord();
    let clock = Arc::new(Mutex::new(0.0));
    let paths = vec![format!("{pipe}-missing"), pipe.clone()];
    let rpc = DiscordRpc::new(
        "123",
        DiscordRpcOptions {
            connect: None,
            paths: Some(Arc::new(move || paths.clone())),
            pid: Some(42),
            // Every read is 10 s later: no wait between sends.
            now: Some(Arc::new(move || {
                let mut clock = clock.lock().unwrap();
                *clock += 10_000.0;
                *clock
            })),
        },
    );
    let shown = activity(json!({ "details": "In the launcher", "largeImage": ICON }));
    rpc.set_activity(shown.clone());
    until(|| frames.lock().unwrap().len() >= 2).await;
    let got = frames.lock().unwrap().clone();
    assert_frames(&got[..1], &[Frame { op: 0, data: json!({ "v": 1, "client_id": "123" }) }]);
    assert_eq!(got[1].data["cmd"], "SET_ACTIVITY");
    assert_eq!(got[1].data["args"]["pid"], 42);
    assert_eq!(got[1].data["args"]["activity"]["details"], "In the launcher");
    // The whole frame, byte for byte.
    assert_eq!(
        json_stringify(&got[1].data),
        concat!(
            r#"{"cmd":"SET_ACTIVITY","nonce":"1","args":{"pid":42,"activity":{"type":0,"status_display_type":2,"#,
            r#""assets":{"large_image":"https://brawlonline.net/assets/icon-512.png"},"instance":false,"#,
            r#""details":"In the launcher"}}}"#
        )
    );

    rpc.set_activity(shown.clone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(frames.lock().unwrap().len(), 2);

    rpc.set_activity(JsValue::Null);
    until(|| frames.lock().unwrap().len() >= 3).await;
    let cleared = frames.lock().unwrap()[2].clone();
    ppo_common::assert_json_eq!(cleared.data["args"], json!({ "pid": 42 }));
    assert_eq!(json_stringify(&cleared.data), r#"{"cmd":"SET_ACTIVITY","nonce":"2","args":{"pid":42}}"#);
    rpc.close();
}

#[tokio::test]
async fn does_nothing_without_a_discord_app() {
    let missing = std::env::temp_dir().join("no-discord-here").to_string_lossy().into_owned();
    let rpc = DiscordRpc::new("123", DiscordRpcOptions { paths: Some(Arc::new(move || vec![missing.clone()])), ..Default::default() });
    rpc.set_activity(activity(json!({ "largeImage": ICON })));
    tokio::time::sleep(Duration::from_millis(50)).await;
    rpc.close();
}

// -------------------------------------------------------------------- the recorded answers

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/discord.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn hex(v: &Value) -> Vec<u8> {
    ppo_social::crypto::from_hex(v.as_str().unwrap(), None).unwrap()
}

#[test]
fn activities_go_to_discord_as_recorded() {
    let g = golden();
    let cases = g["activities"].as_array().unwrap();
    assert_eq!(cases.len(), 22);
    for case in cases {
        let wire = wire_activity(&activity(case["activity"].clone())).unwrap();
        assert_eq!(ppo_common::js_json::stringify(&wire).unwrap(), case["wire"].as_str().unwrap(), "{}", case["activity"]);
    }
}

#[test]
fn frames_are_the_recorded_bytes() {
    let g = golden();
    let encoded = g["encoded"].as_array().unwrap();
    assert_eq!(encoded.len(), 6);
    for case in encoded {
        let frame = encode_frame(case["op"].as_u64().unwrap() as u32, &case["payload"]);
        assert_eq!(ppo_social::crypto::to_hex(&frame), case["frame"].as_str().unwrap(), "{}", case["payload"]);
    }
    let decoded = g["decoded"].as_array().unwrap();
    assert_eq!(decoded.len(), 10);
    for case in decoded {
        let buffer = hex(&case["buffer"]);
        match decode_frames(&buffer) {
            Ok((frames, used)) => {
                let frames: Vec<Value> = frames.iter().map(|f| json!({ "op": f.op, "data": f.data })).collect();
                assert_eq!(json_stringify(&Value::Array(frames)), case["frames"].as_str().unwrap(), "{case}");
                assert_eq!((buffer.len() - used) as u64, case["rest"].as_u64().unwrap(), "{case}");
            }
            Err(message) => assert_eq!(message, case["error"].as_str().unwrap_or("no error"), "{case}"),
        }
    }
}

#[test]
fn the_discord_app_is_looked_for_in_the_recorded_places() {
    let g = golden();
    let cases = g["paths"].as_array().unwrap();
    assert_eq!(cases.len(), 11);
    for case in cases {
        let env = case["env"].as_object().unwrap();
        let paths = ipc_paths(case["platform"].as_str().unwrap(), &|name| env.get(name).map(|v| v.as_str().unwrap().to_owned()));
        ppo_common::assert_json_eq!(json!(paths), case["paths"], "{}", case["env"]);
    }
}

#[test]
fn the_status_files_game_is_read_as_recorded() {
    let g = golden();
    let cases = g["games"].as_array().unwrap();
    assert_eq!(cases.len(), 12);
    for case in cases {
        let game = Some(&case["game"]).filter(|game| !ppo_ipc::js::is_undefined(game));
        match read_status_game(game) {
            Ok(read) => assert_eq!(json_stringify(&serde_json::to_value(read).unwrap()), case["read"].as_str().unwrap(), "{case}"),
            Err(err) => assert_eq!(err.js_string(), case["error"].as_str().unwrap_or("no error"), "{case}"),
        }
    }
}

// -------------------------------------------------------------------- the endpoints

#[derive(Default)]
struct Dolphin {
    netplay: bool,
    plus_family: Option<String>,
    other_game: Option<String>,
    status: Option<Value>,
    playback: Option<PlaybackStatus>,
    headers_read: Vec<String>,
}

#[tokio::test]
async fn the_endpoints_answer_in_the_pages_shapes() {
    let captured = ppo_core::log::capture();
    let dolphin: Arc<Mutex<Dolphin>> = Arc::default();
    let (pipe, frames) = fake_discord();
    let d = dolphin.clone();
    let deps = DiscordSetup {
        is_netplay_running: Arc::new({
            let d = d.clone();
            move || d.lock().unwrap().netplay
        }),
        running_plus_family: Arc::new({
            let d = d.clone();
            move || d.lock().unwrap().plus_family.clone()
        }),
        running_other_game: Arc::new({
            let d = d.clone();
            move || d.lock().unwrap().other_game.clone()
        }),
        netplay_online_dir: Arc::new(|| Ok(PathBuf::from("online"))),
        is_playback_open: Arc::new({
            let d = d.clone();
            move || d.lock().unwrap().playback.is_some()
        }),
        playback_status: Arc::new({
            let d = d.clone();
            move || {
                let status = d.lock().unwrap().playback.clone();
                Box::pin(async move { Ok(status) })
            }
        }),
        read_game_status: Arc::new({
            let d = d.clone();
            move |dir| {
                assert_eq!(dir, PathBuf::from("online"));
                let status = d.lock().unwrap().status.clone();
                Box::pin(async move { status })
            }
        }),
        read_replay_header: Arc::new({
            let d = d.clone();
            move |file| {
                d.lock().unwrap().headers_read.push(file.clone());
                Box::pin(async move {
                    if file.ends_with("bad.brep") {
                        return Err("the file is too large to be a replay".to_owned());
                    }
                    Ok(DiscordReplay {
                        stage_id: Some(31.into()),
                        game_build: None,
                        players: vec![DiscordReplayPlayer { display_name: "Peachy".into(), character_id: 12.into(), team_id: None }],
                    })
                })
            }
        }),
        rpc: Some(DiscordRpcOptions { paths: Some(Arc::new(move || vec![pipe.clone()])), pid: Some(7), ..Default::default() }),
    };
    let mut registry = Registry::new();
    let rpc = setup(&mut registry, deps);
    let mut channels = registry.channels();
    channels.sort();
    assert_eq!(channels, ["discord_gameState", "discord_setActivity"]);
    let invoke = |channel: &'static str, payload: Value| {
        let call = registry.invoke(channel, payload).unwrap();
        async move { call.await.map(|answer| answer.to_string()).map_err(|err| err.js_string()) }
    };

    // Nothing open.
    assert_eq!(
        invoke("discord_gameState", json!({})).await.unwrap(),
        concat!(
            r#"{"state":{"netplayOpen":false,"otherGame":null,"screen":null,"scene":null,"game":null,"onlineGame":null,"#,
            r#""onlineGameName":null,"playbackOpen":false,"replay":null}}"#
        )
    );
    // Project+ in a match, a replay playing beside it.
    {
        let mut d = dolphin.lock().unwrap();
        d.netplay = true;
        d.status = Some(json!({
            "state": "busy",
            "screen": "match",
            "scene": "scMelee",
            "game": { "mode": "ranked", "gameIndex": 1, "stageId": 2, "players": [{ "port": 1, "uid": "u" }], "recorder": { "port": 1 } },
        }));
        d.playback = Some(PlaybackStatus { state: "playing".into(), replay: Some("C:/replays/a.brep".into()) });
    }
    let game = concat!(
        r#"{"mode":"ranked","gameIndex":1,"stageId":2,"isTeams":false,"startTime":null,"players":[{"port":1,"uid":"u","#,
        r#""displayName":"","connectCode":"","characterId":-1,"teamId":null}],"ownPort":1}"#
    );
    let replay = r#"{"stageId":31,"gameBuild":null,"players":[{"displayName":"Peachy","characterId":12,"teamId":null}]}"#;
    let playing = format!(
        r#"{{"state":{{"netplayOpen":true,"otherGame":null,"screen":"match","scene":"scMelee","game":{game},"onlineGame":null,"onlineGameName":null,"playbackOpen":true,"replay":{replay}}}}}"#
    );
    assert_eq!(invoke("discord_gameState", json!({})).await.unwrap(), playing);
    // The header is read once per file.
    assert_eq!(invoke("discord_gameState", json!({})).await.unwrap(), playing);
    assert_eq!(dolphin.lock().unwrap().headers_read, ["C:/replays/a.brep"]);
    // A plugin game has its id and name, and its status is read; a game without the plugin has only its name.
    {
        let mut d = dolphin.lock().unwrap();
        d.plus_family = Some("cobalt-1.35".into());
        d.other_game = Some("Cobalt 1.35".into());
        d.status = Some(json!({ "state": "idle", "screen": "menus", "scene": "" }));
        d.playback = Some(PlaybackStatus { state: "playing".into(), replay: Some("C:/replays/bad.brep".into()) });
    }
    assert_eq!(
        invoke("discord_gameState", json!({})).await.unwrap(),
        concat!(
            r#"{"state":{"netplayOpen":true,"otherGame":null,"screen":"menus","scene":null,"game":null,"onlineGame":"cobalt-1.35","#,
            r#""onlineGameName":"Cobalt 1.35","playbackOpen":true,"replay":null}}"#
        )
    );
    {
        let mut d = dolphin.lock().unwrap();
        d.plus_family = None;
        d.other_game = Some("Project Punch".into());
        d.playback = Some(PlaybackStatus { state: "loading".into(), replay: Some("C:/replays/a.brep".into()) });
    }
    assert_eq!(
        invoke("discord_gameState", json!({})).await.unwrap(),
        concat!(
            r#"{"state":{"netplayOpen":true,"otherGame":"Project Punch","screen":null,"scene":null,"game":null,"onlineGame":null,"#,
            r#""onlineGameName":null,"playbackOpen":true,"replay":null}}"#
        )
    );
    // A player that is null in the status file: a TypeError.
    {
        let mut d = dolphin.lock().unwrap();
        d.other_game = None;
        d.status = Some(json!({ "state": "busy", "game": { "players": [null] } }));
    }
    assert_eq!(
        invoke("discord_gameState", json!({})).await.unwrap_err(),
        "TypeError: Cannot read properties of null (reading 'port')"
    );

    // The activity goes to the Discord app; null clears it.
    let shown = json!({ "activity": { "details": "In the launcher", "largeImage": ICON } });
    assert_eq!(invoke("discord_setActivity", shown).await.unwrap(), r#"{"success":true}"#);
    until(|| frames.lock().unwrap().len() >= 2).await;
    ppo_common::assert_json_eq!(frames.lock().unwrap()[0].data, json!({ "v": 1, "client_id": DISCORD_APPLICATION_ID }));
    assert_eq!(frames.lock().unwrap()[1].data["args"]["pid"], 7);
    assert_eq!(invoke("discord_setActivity", json!({ "activity": null })).await.unwrap(), r#"{"success":true}"#);
    rpc.close();

    let logged: Vec<String> = captured.take().iter().map(|l| format!("{} ({}) {}", l.level.name(), l.scope, l.text)).collect();
    assert!(
        logged.contains(&"info (discord) No replay header for the activity: the file is too large to be a replay".to_owned()),
        "{logged:?}"
    );
    assert!(logged.contains(&"info (discord) Connected to Discord".to_owned()), "{logged:?}");
}
