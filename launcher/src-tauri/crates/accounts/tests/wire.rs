//! wire.json, recorded reference data (the manager's and client's calls against a raw TCP server):
//! the same calls here send the recorded requests, byte for byte, read the same answers the same
//! way, and leave the same sessions file.

use ppo_common::testing::loopback;
use ppo_accounts::client::{AccountsHttpClient, Thrown};
use ppo_accounts::fetch::Fetch;
use ppo_accounts::session_store::SessionStore;
use ppo_accounts::types::{
    result_value, BrowseRulesetsQuery, ChangelogPageQuery, Js, LeaderboardQuery, MatchHistoryQuery,
};
use ppo_accounts::AccountsManager;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/wire.json")).unwrap()
}

type Log = Arc<Mutex<Vec<Value>>>;

struct Script {
    answers: std::collections::VecDeque<Value>,
    fill: Arc<dyn Fn(&str) -> String + Send + Sync>,
    log: Log,
}

/// A raw server: answers each request with the next of the case's answers as its
/// bytes are. One listener serves every case of a test, one after the other (the recording made a
/// new one for each; on this computer connections to 127.0.0.1 stop being made for a while after
/// some hundreds of new listeners), and a case's connections are closed when it ends.
struct RawServer {
    port: u16,
    script: Arc<Mutex<Option<Script>>>,
    tasks: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl RawServer {
    async fn start(to: Option<&'static str>) -> RawServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let script: Arc<Mutex<Option<Script>>> = Arc::default();
        let tasks: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::default();
        let (playing, connections) = (script.clone(), tasks.clone());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let playing = playing.clone();
                connections.lock().unwrap().push(tokio::spawn(async move {
                    let mut buf: Vec<u8> = Vec::new();
                    loop {
                        let (end, length) = loop {
                            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = latin1(&buf[..end]);
                                let length = head
                                    .split("\r\n")
                                    .skip(1)
                                    .find(|h| h.to_ascii_lowercase().starts_with("content-length:"))
                                    .and_then(|h| h.split(':').nth(1))
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                                    .unwrap_or(0);
                                if buf.len() >= end + 4 + length {
                                    break (end, length);
                                }
                            }
                            let mut chunk = [0u8; 16384];
                            match socket.read(&mut chunk).await {
                                Ok(0) | Err(_) => {
                                    // (kept open: the recording's sockets were, until the case ends)
                                    std::future::pending::<()>().await;
                                }
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            }
                        };
                        let head = latin1(&buf[..end]);
                        let body = buf[end + 4..end + 4 + length].to_vec();
                        buf.drain(..end + 4 + length);
                        let mut lines = head.split("\r\n");
                        let line = lines.next().unwrap_or("").to_owned();
                        let headers: Vec<String> = lines.map(str::to_owned).collect();
                        let is_json = headers.iter().any(|h| h.eq_ignore_ascii_case("content-type: application/json"));
                        let mut rec = Map::new();
                        if let Some(to) = to {
                            rec.insert("to".into(), to.into());
                        }
                        rec.insert("line".into(), line.into());
                        rec.insert("headers".into(), json!(headers));
                        if !body.is_empty() && is_json {
                            rec.insert("body".into(), String::from_utf8_lossy(&body).into_owned().into());
                        } else if !body.is_empty() {
                            rec.insert("bodyHex".into(), hex(&body).into());
                        }
                        let (bytes, then) = {
                            let mut playing = playing.lock().unwrap();
                            let Some(script) = playing.as_mut() else {
                                return;
                            };
                            script.log.lock().unwrap().push(Value::Object(rec));
                            let next = script.answers.pop_front().unwrap_or_else(|| {
                                let body = r#"{"error":{"code":"not_found","message":"Not found"}}"#;
                                json!({ "raw": format!("HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()) })
                            });
                            let bytes: Vec<u8> = (script.fill)(next["raw"].as_str().unwrap()).chars().map(|c| c as u32 as u8).collect();
                            (bytes, next.get("then").and_then(Value::as_str).map(str::to_owned))
                        };
                        let then = then.as_deref();
                        if !bytes.is_empty() {
                            let _ = socket.write_all(&bytes).await;
                        }
                        if then == Some("end") {
                            let _ = socket.shutdown().await;
                            return;
                        }
                        if then == Some("stall") {
                            std::future::pending::<()>().await;
                        }
                    }
                }));
            }
        });
        RawServer { port, script, tasks }
    }

    fn play(&self, answers: Vec<Value>, fill: Arc<dyn Fn(&str) -> String + Send + Sync>, log: Log) {
        *self.script.lock().unwrap() = Some(Script { answers: answers.into(), fill, log });
    }

    /// Ends the case: its connections are closed before this returns. (An endpoint's requests go
    /// through the process's one fetch, whose pool keeps a connection for the next case's request
    /// to the same listener; a connection only being closed when that request leaves would carry
    /// it and fail with `read ECONNRESET`. Closed first, the pool sees its end and connects anew.)
    async fn close(&self) {
        *self.script.lock().unwrap() = None;
        let tasks: Vec<JoinHandle<()>> = self.tasks.lock().unwrap().drain(..).collect();
        for task in tasks {
            task.abort();
            let _ = task.await;
        }
    }
}

/// The two servers of a case, and a port nothing listens on.
struct Rig {
    a: RawServer,
    b: RawServer,
    closed: u16,
}

impl Rig {
    async fn new() -> Rig {
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            listener.local_addr().unwrap().port()
        };
        Rig { a: RawServer::start(None).await, b: RawServer::start(Some("b")).await, closed }
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

/// The script's `realArg`.
fn real_arg(arg: Option<&Value>) -> Js {
    fn fields(object: &Map<String, Value>) -> Value {
        let mut out = Map::new();
        for (key, value) in object {
            match value {
                Value::Object(inner) if inner.contains_key("$undefined") => {}
                Value::Object(inner) => {
                    out.insert(key.clone(), fields(inner));
                }
                other => {
                    out.insert(key.clone(), other.clone());
                }
            }
        }
        Value::Object(out)
    }
    match arg {
        None => Js::UNDEFINED,
        Some(Value::Object(object)) if object.contains_key("$undefined") => Js::UNDEFINED,
        Some(Value::Object(object)) => Js::of(fields(object)),
        Some(other) => Js::of(other.clone()),
    }
}

enum Out {
    Result(Value),
    Threw(Thrown),
}

fn bytes_result(result: Result<Vec<u8>, ppo_accounts::AccountsErrorBody>) -> Value {
    match result {
        Ok(bytes) => json!({ "ok": true, "value": { "$ppo": "bytes", "t": "Uint8Array", "v": ppo_ipc::js::base64_encode(&bytes) } }),
        Err(error) => result_value::<Js>(&Err(error)),
    }
}

fn thrown<T: serde::Serialize>(result: Result<T, Thrown>) -> Out {
    match result {
        Ok(value) => Out::Result(serde_json::to_value(value).unwrap()),
        Err(err) => Out::Threw(err),
    }
}

async fn call(manager: &AccountsManager, client: &AccountsHttpClient, target: Option<&str>, method: &str, args: &[Value]) -> Out {
    let a = |i: usize| real_arg(args.get(i));
    let s = |i: usize| real_arg(args.get(i)).to_js_string();
    let b = |i: usize| unhex(args[i]["$bytes"].as_str().unwrap());
    let f = |i: usize, key: &str| match a(i).0 {
        Some(Value::Object(object)) => Js(object.get(key).cloned()),
        _ => Js::UNDEFINED,
    };
    if target == Some("client") {
        return match method {
            "userJson" => thrown(client.user_json(&s(0)).await),
            "me" => thrown(client.me(&s(0)).await),
            "cooldownNotice" => thrown(client.cooldown_notice(&s(0)).await),
            "uploadBugReportLogs" => thrown(client.upload_bug_report_logs(&a(0), &a(1), b(2)).await.map(|()| Js::UNDEFINED)),
            other => panic!("no client method {other}"),
        };
    }
    let m = manager;
    let result = match method {
        "signUp" => m.sign_up(&a(0)).await,
        "login" => m.login(&a(0), &a(1)).await,
        "logout" => m.logout(&s(0)).await,
        "hasSession" => m.has_session(&s(0)).await,
        "me" => m.me(&s(0)).await,
        "resendVerification" => m.resend_verification(&s(0)).await,
        "changeEmail" => m.change_email(&s(0), &a(1)).await,
        "requestPasswordReset" => m.request_password_reset(&a(0)).await,
        "initNetplay" => m.init_netplay(&s(0), &a(1)).await,
        "rename" => m.rename(&s(0), &a(1)).await,
        "publicUser" => m.public_user(&s(0), &a(1)).await,
        "updateProfile" => m.update_profile(&s(0), &a(1)).await,
        "profile" => m.profile(&a(0), &a(1)).await,
        "cooldownNotice" => m.cooldown_notice(&s(0)).await,
        "dismissCooldownNotice" => m.dismiss_cooldown_notice(&s(0)).await,
        "twitchLink" => m.twitch_link(&s(0)).await,
        "twitchConnect" => m.twitch_connect(&s(0)).await,
        "twitchDisconnect" => m.twitch_disconnect(&s(0)).await,
        "twitchStreams" => m.twitch_streams(&s(0)).await,
        "launcherSettings" => m.launcher_settings().await,
        "leaderboard" => {
            m.leaderboard(&LeaderboardQuery { limit: f(0, "limit"), after: f(0, "after"), q: f(0, "q"), game: f(0, "game") }).await
        }
        "matchHistory" => {
            let query = MatchHistoryQuery { mode: f(1, "mode"), limit: f(1, "limit"), before: f(1, "before"), opponent: f(1, "opponent"), ..Default::default() };
            m.match_history(&s(0), &query).await
        }
        "opponents" => m.opponents(&s(0), &a(1)).await,
        "friendsLeaderboard" => m.friends_leaderboard(&s(0), &a(1)).await,
        "rankCounts" => m.rank_counts(&a(0)).await,
        "rooms" => m.rooms(&s(0)).await,
        "startSearch" => m.start_search(&s(0), &a(1), &a(2)).await,
        "cancelSearch" => m.cancel_search(&s(0)).await,
        "searchStatus" => m.search_status(&s(0)).await,
        "setRoomName" => m.set_room_name(&s(0), &a(1), &a(2)).await,
        "adminPlayers" => m.admin_players(&s(0), &a(1)).await,
        "adminUser" => m.admin_user(&s(0), &a(1)).await,
        "adminSetMuted" => m.admin_set_muted(&s(0), &a(1), &a(2)).await,
        "adminSetBanned" => m.admin_set_banned(&s(0), &a(1), &a(2)).await,
        "adminUpdateUser" => m.admin_update_user(&s(0), &a(1), &a(2)).await,
        "adminCodeOwner" => m.admin_code_owner(&s(0), &a(1)).await,
        "adminRenameRoom" => m.admin_rename_room(&s(0), &a(1), &a(2)).await,
        "modRoom" => m.mod_room(&s(0), &s(1)).await,
        "uploadSdListing" => m.upload_sd_listing(&s(0), &s(1), b(2)).await,
        "sdListing" => return Out::Result(bytes_result(m.sd_listing(&s(0), &s(1)).await)),
        "uploadRoomSave" => m.upload_room_save(&s(0), &s(1), b(2)).await,
        "roomSave" => return Out::Result(bytes_result(m.room_save(&s(0), &s(1)).await)),
        "ruleset" => m.ruleset(&a(0)).await,
        "latestChangelog" => m.latest_changelog().await,
        "changelogs" => {
            let query = ChangelogPageQuery { limit: f(0, "limit"), before: f(0, "before"), after: f(0, "after"), emissary: f(0, "emissary") };
            m.changelogs(&query).await
        }
        "browseRulesets" => {
            m.browse_rulesets(&BrowseRulesetsQuery { q: f(0, "q"), game: f(0, "game"), limit: f(0, "limit"), after: f(0, "after") }).await
        }
        "myRulesets" => m.my_rulesets(&s(0)).await,
        "recentRulesets" => m.recent_rulesets(&s(0)).await,
        "publishRuleset" => m.publish_ruleset(&s(0), &a(1)).await,
        "setRulesetHidden" => m.set_ruleset_hidden(&s(0), &a(1), &a(2)).await,
        "createRulesetDraft" => m.create_ruleset_draft(&s(0), &a(1)).await,
        "updateRulesetDraft" => m.update_ruleset_draft(&s(0), &a(1), &a(2)).await,
        "deleteRulesetDraft" => m.delete_ruleset_draft(&s(0), &a(1)).await,
        "rememberedRuleset" => m.remembered_ruleset(&s(0)).await,
        "setRememberedRuleset" => m.set_remembered_ruleset(&s(0), &a(1)).await,
        "sendBugReport" => {
            let logs = args[2].clone();
            let sent = m
                .send_bug_report(&a(0), &a(1), || async move {
                    match logs.get("$logsError").and_then(Value::as_str) {
                        Some(message) => Err(message.to_owned()),
                        None => Ok(unhex(logs["$logs"].as_str().unwrap())),
                    }
                })
                .await;
            return Out::Result(result_value(&sent));
        }
        "sessionToken" => {
            return Out::Result(serde_json::to_value(Js(m.session_token(&s(0)).await.map(Value::String))).unwrap());
        }
        other => panic!("no manager method {other}"),
    };
    Out::Result(result_value(&result))
}

/// The names ipc.ts gives an endpoint's payload, in the order of the manager method's
/// arguments ("*": the fields of the argument that is the query). `None`: no endpoint.
fn payload_names(method: &str) -> Option<&'static [&'static str]> {
    Some(match method {
        "signUp" => &["req"],
        "login" => &["email", "password"],
        "requestPasswordReset" => &["email"],
        "launcherSettings" | "latestChangelog" => &[],
        "leaderboard" | "changelogs" | "browseRulesets" => &["*"],
        "matchHistory" => &["uid", "*"],
        "logout" | "hasSession" | "me" | "resendVerification" | "cooldownNotice" | "dismissCooldownNotice" | "twitchLink"
        | "twitchConnect" | "twitchDisconnect" | "twitchStreams" | "rooms" | "cancelSearch" | "searchStatus" | "myRulesets"
        | "recentRulesets" | "rememberedRuleset" => &["uid"],
        "changeEmail" => &["uid", "email"],
        "initNetplay" => &["uid", "codeStart"],
        "rename" => &["uid", "displayName"],
        "publicUser" | "friendsLeaderboard" => &["uid", "game"],
        "profile" => &["id", "game"],
        "updateProfile" => &["uid", "update"],
        "opponents" | "adminPlayers" => &["uid", "q"],
        "startSearch" => &["uid", "mode", "games"],
        "setRoomName" => &["uid", "kind", "name"],
        "adminUser" => &["uid", "target"],
        "adminSetMuted" => &["uid", "target", "muted"],
        "adminSetBanned" => &["uid", "target", "banned"],
        "adminUpdateUser" => &["uid", "target", "update"],
        "adminCodeOwner" | "setRememberedRuleset" => &["uid", "code"],
        "adminRenameRoom" => &["uid", "code", "name"],
        "modRoom" => &["uid", "code"],
        "ruleset" => &["code"],
        "rankCounts" => &["game"],
        "publishRuleset" | "createRulesetDraft" => &["uid", "req"],
        "setRulesetHidden" => &["uid", "code", "hidden"],
        "updateRulesetDraft" => &["uid", "id", "req"],
        "deleteRulesetDraft" => &["uid", "id"],
        _ => return None,
    })
}

/// The call through its endpoint, as the page makes it: the accounts set up on a profile folder
/// (`root`/userData, with the case's sessions file) and the server of the case.
async fn call_endpoint(base_url: String, root: &std::path::Path, method: &str, args: &[Value]) -> Out {
    let mut payload = Map::new();
    for (i, name) in payload_names(method).unwrap().iter().enumerate() {
        match (real_arg(args.get(i)).0, *name) {
            // (the bridge leaves out a field that is undefined)
            (None, _) => {}
            (Some(Value::Object(query)), "*") => payload.extend(query),
            (Some(value), name) => {
                payload.insert(name.to_owned(), value);
            }
        }
    }
    let mut registry = ppo_ipc::Registry::new();
    let mut app = ppo_core::AppInfo::for_tests(root);
    // (no encryption, as the recording's store had none: the launcher's own case of macOS in test mode)
    app.platform = ppo_core::Platform::Mac;
    let env = move |name: &str| (name == "PPO_ACCOUNTS_URL").then(|| base_url.clone());
    let deps = ppo_accounts::AccountsSetup { app, env: Arc::new(env), test_mode_active: true };
    ppo_accounts::setup(&mut registry, ppo_ipc::Events::new(ppo_ipc::RecordedEvents::new()), deps);
    let answer = registry.invoke(&format!("accounts_{method}"), Value::Object(payload)).expect("the endpoint is there").await;
    Out::Result(answer.expect("the endpoint answers"))
}

static FILES: AtomicU32 = AtomicU32::new(0);

struct Ran {
    requests: Vec<Value>,
    result: Option<Value>,
    threw: Option<Thrown>,
    sessions_after: Option<String>,
}

/// The script's `runOnce`.
async fn run(rig: &Rig, seed: &Value, case: &Value) -> Ran {
    let log: Log = Arc::default();
    let closed = rig.closed;
    let port_a = rig.a.port;
    let port_b = if case.get("answersB").is_some() { rig.b.port } else { 0 };
    let fill: Arc<dyn Fn(&str) -> String + Send + Sync> = Arc::new(move |s: &str| {
        s.replace("<port>", &port_a.to_string()).replace("<portB>", &port_b.to_string()).replace("<closed>", &closed.to_string())
    });
    let mark = move |s: &str| {
        let s = s.replace(&format!(":{port_a}"), ":<port>");
        let s = if port_b == 0 { s } else { s.replace(&format!(":{port_b}"), ":<portB>") };
        s.replace(&format!(":{closed}"), ":<closed>")
    };
    let answers = |key: &str| case.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    rig.a.play(answers("answers"), fill.clone(), log.clone());
    if port_b != 0 {
        rig.b.play(answers("answersB"), fill.clone(), log.clone());
    }
    // (a client of its own, as in the recording: no connection is kept from one case to the next)
    let http = Arc::new(Fetch::default());

    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-accounts-wire");
    let endpoint = case.get("$endpoint").is_some();
    let name = format!("{}-{}", std::process::id(), FILES.fetch_add(1, Ordering::Relaxed));
    // (an endpoint's sessions are in the profile folder the accounts are set up with)
    let file = if endpoint { dir.join(&name).join("userData").join("sessions.json") } else { dir.join(format!("{name}.json")) };
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let seed_text = ppo_social::js::json_stringify_pretty(&json!({ "version": 1, "sessions": seed }), 2);
    std::fs::write(&file, &seed_text).unwrap();

    let base_url = fill(case.get("baseUrl").and_then(Value::as_str).unwrap_or("http://127.0.0.1:<port>"));
    let args = case["args"].as_array().cloned().unwrap_or_default();
    let out = if endpoint {
        drop(http);
        call_endpoint(base_url, &dir.join(&name), case["method"].as_str().unwrap(), &args).await
    } else {
        let client = AccountsHttpClient::with_http(base_url, "brawl-online-launcher/0.2.44", http);
        let manager = AccountsManager::new(client.clone(), Arc::new(SessionStore::new(&file, None)));
        call(&manager, &client, case.get("target").and_then(Value::as_str), case["method"].as_str().unwrap(), &args).await
    };
    rig.a.close().await;
    rig.b.close().await;
    let after = std::fs::read_to_string(&file).unwrap();
    let _ = std::fs::remove_file(&file);
    if endpoint {
        let _ = std::fs::remove_dir_all(dir.join(&name));
    }
    let requests = log
        .lock()
        .unwrap()
        .iter()
        .map(|rec| {
            let mut rec = rec.clone();
            rec["line"] = mark(rec["line"].as_str().unwrap()).into();
            rec["headers"] = rec["headers"].as_array().unwrap().iter().map(|h| Value::from(mark(h.as_str().unwrap()))).collect();
            rec
        })
        .collect();
    let (result, threw) = match out {
        Out::Result(value) => (Some(serde_json::from_str(&mark(&value.to_string())).unwrap()), None),
        Out::Threw(Thrown::Http(mut err)) => {
            err.message = mark(&err.message);
            (None, Some(Thrown::Http(err)))
        }
        Out::Threw(Thrown::Other(message)) => (None, Some(Thrown::Other(mark(&message)))),
    };
    Ran { requests, result, threw, sessions_after: (after != seed_text).then_some(after) }
}

/// What differs between a run and the recording of it.
fn differences(what: &str, expected: &Value, ran: &Ran, requests: bool) -> Vec<String> {
    let mut out = Vec::new();
    if requests {
        let want = expected["requests"].as_array().cloned().unwrap_or_default();
        if Value::Array(want.clone()).to_string() != Value::Array(ran.requests.clone()).to_string() {
            out.push(format!("{what}: requests\n  want {}\n  got  {}", Value::Array(want), Value::Array(ran.requests.clone())));
        }
    } else if expected["asked"].as_u64() != Some(ran.requests.len() as u64) {
        out.push(format!("{what}: asked {} times, not {}", ran.requests.len(), expected["asked"]));
    }
    match (expected.get("result"), &ran.result) {
        // (as JavaScript writes them: the page reads `7.0` and `7` as the same number)
        (Some(want), Some(got)) if ppo_social::js::json_stringify(want) == ppo_social::js::json_stringify(got) => {}
        (None, None) => {}
        (want, got) => out.push(format!("{what}: result\n  want {want:?}\n  got  {got:?} / threw {:?}", ran.threw)),
    }
    match (expected.get("threw"), &ran.threw) {
        (None, None) => {}
        (Some(want), Some(Thrown::Http(err))) => {
            let got = json!({ "name": "AccountsHttpError", "message": err.message, "code": err.code, "status": err.status, "retryAfter": err.retry_after });
            let want = json!({ "name": want["name"], "message": want["message"], "code": want.get("code"), "status": want.get("status"), "retryAfter": want.get("retryAfter") });
            if ppo_social::js::json_stringify(&want) != ppo_social::js::json_stringify(&got) {
                out.push(format!("{what}: threw\n  want {want}\n  got  {got}"));
            }
        }
        (Some(want), Some(Thrown::Other(message))) => {
            if want["name"] == "AccountsHttpError" || want["message"].as_str() != Some(message) {
                out.push(format!("{what}: threw\n  want {want}\n  got  {message}"));
            }
        }
        (want, got) => out.push(format!("{what}: threw\n  want {want:?}\n  got  {got:?}")),
    }
    let want_after = expected.get("sessionsAfter").and_then(Value::as_str);
    if want_after != ran.sessions_after.as_deref() {
        out.push(format!("{what}: sessions file\n  want {want_after:?}\n  got  {:?}", ran.sessions_after));
    }
    out
}

/// Runs a case and compares it. It stays on TCP (its cases reach two servers and a port nothing listens
/// on, and the endpoints' cases go through the setup's client, which has no socketPath), and on the PC
/// this is developed on connections of this computer to itself stop getting through for minutes at a
/// time. A case that differs is run again only when a connection did not get through:
/// ppo_common::testing::loopback's watcher saw one not get through while it ran, or fewer requests
/// reached the server than were recorded. At most `loopback::AGAIN` times, each printed with its
/// reason.
async fn check(rig: &Rig, seed: &Value, what: &str, case: &Value, expected: &Value, requests: bool) -> Vec<String> {
    let want = if requests { expected["requests"].as_array().map_or(0, Vec::len) } else { expected["asked"].as_u64().unwrap_or(0) as usize };
    let mut again = 0;
    loop {
        let began = loopback::start();
        let ran = run(rig, seed, case).await;
        let differ = differences(what, expected, &ran, requests);
        if differ.is_empty() || again == loopback::AGAIN {
            return differ;
        }
        let Some(reason) = not_through(began, ran.requests.len(), want).await else { return differ };
        again += 1;
        loopback::say(&format!("{what}: {reason}; running it again once connections get through ({again} of {})", loopback::AGAIN));
        through().await;
    }
}

/// Why a run that differs is taken for one whose connection did not get through, if it is.
async fn not_through(began: std::time::Instant, arrived: usize, want: usize) -> Option<String> {
    if tokio::task::spawn_blocking(move || loopback::held_up_since(began)).await.unwrap() {
        Some(format!("a connection of this computer to itself did not get through while it ran ({arrived} of {want} requests arrived)"))
    } else if arrived < want {
        Some(format!("{arrived} of {want} requests reached the server (a connection that was not made)"))
    } else {
        None
    }
}

/// Until connections of this computer to itself get through (at most `loopback::WAIT`).
async fn through() {
    tokio::task::spawn_blocking(|| loopback::wait_until_through(loopback::WAIT)).await.unwrap();
}

fn report(differences: Vec<String>, cases: usize) {
    if !differences.is_empty() {
        let shown: Vec<&str> = differences.iter().take(12).map(String::as_str).collect();
        panic!("{} differences in {cases} cases:\n{}", differences.len(), shown.join("\n"));
    }
}

#[tokio::test]
async fn every_call_sends_what_was_recorded() {
    let golden = golden();
    let rig = Rig::new().await;
    let mut differ = Vec::new();
    let calls = golden["calls"].as_array().unwrap();
    for case in calls {
        differ.extend(check(&rig, &golden["seed"], &format!("{} ({})", case["name"], case["method"]), case, case, true).await);
    }
    assert!(calls.len() >= 109);
    report(differ, calls.len());
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn every_answer_is_read_as_recorded() {
    let golden = golden();
    let rig = Rig::new().await;
    let mut differ = Vec::new();
    let mut cases = 0;
    let readers = golden["readers"].as_array().unwrap();
    for response in golden["responses"].as_array().unwrap() {
        for (reader, expected) in readers.iter().zip(response["read"].as_array().unwrap()) {
            let mut case = reader.clone();
            case["answers"] = json!([response["answer"], response["answer"]]);
            differ.extend(check(&rig, &golden["seed"], &format!("{} read by {}", response["name"], reader["method"]), &case, expected, false).await);
            cases += 1;
        }
    }
    assert!(cases >= 78 * 25);
    report(differ, cases);
}

#[tokio::test]
async fn every_failure_ends_as_recorded() {
    let golden = golden();
    let rig = Rig::new().await;
    let mut differ = Vec::new();
    let failures = golden["failures"].as_array().unwrap();
    for case in failures.iter().filter(|case| case.get("slow").is_none()) {
        differ.extend(check(&rig, &golden["seed"], &format!("{} ({})", case["name"], case["method"]), case, case, true).await);
    }
    report(differ, failures.len());
}

/// The cases that wait for the client's 15 s, beside each other.
#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_15_seconds_end_as_recorded() {
    let golden = golden();
    let rigs = [Rig::new().await, Rig::new().await, Rig::new().await, Rig::new().await];
    let slow: Vec<&Value> = golden["failures"].as_array().unwrap().iter().filter(|case| case.get("slow").is_some()).collect();
    assert_eq!(slow.len(), 4);
    let mut again = 0;
    let ran = loop {
        let began = loopback::start();
        let ran = futures::future::join_all(slow.iter().zip(&rigs).map(|(case, rig)| run(rig, &golden["seed"], case))).await;
        let waited = began.elapsed().as_secs_f64();
        // (a connection that was not made: see `check`)
        let arrived: usize = ran.iter().map(|ran| ran.requests.len()).sum();
        let want: usize = slow.iter().map(|case| case["requests"].as_array().unwrap().len()).sum();
        let in_time = (14.5..17.0).contains(&waited);
        if (arrived >= want && in_time) || again == loopback::AGAIN {
            assert!(in_time, "waited {waited} s");
            break ran;
        }
        let Some(reason) = not_through(began, arrived, want).await else {
            panic!("waited {waited} s");
        };
        again += 1;
        loopback::say(&format!("the_15_seconds_end_as_recorded: {reason} (waited {waited} s); running it again once connections get through ({again} of {})", loopback::AGAIN));
        through().await;
    };
    let mut differ = Vec::new();
    for (case, ran) in slow.iter().zip(&ran) {
        differ.extend(differences(&format!("{} ({})", case["name"], case["method"]), case, ran, true));
    }
    report(differ, slow.len());
}

/// The endpoints of [`ppo_accounts::setup`], called as the page calls them (one object, a field that is
/// undefined left out), send and answer what the manager's methods do in wire.json.
#[tokio::test]
async fn every_endpoint_is_its_method() {
    let golden = golden();
    let rig = Rig::new().await;
    let agent = format!("user-agent: brawl-online-launcher/{}", ppo_common::constants::app_version());
    let mut differ = Vec::new();
    let mut endpoints = std::collections::BTreeSet::new();
    for case in golden["calls"].as_array().unwrap() {
        let method = case["method"].as_str().unwrap();
        if case.get("target").is_some() || payload_names(method).is_none() {
            continue;
        }
        endpoints.insert(method.to_owned());
        let mut asked = case.clone();
        asked["$endpoint"] = true.into();
        // (the launcher's own version in the user agent)
        let mut expected = case.clone();
        for request in expected["requests"].as_array_mut().unwrap() {
            for header in request["headers"].as_array_mut().unwrap() {
                if header.as_str().unwrap().starts_with("user-agent: ") {
                    *header = agent.clone().into();
                }
            }
        }
        differ.extend(check(&rig, &golden["seed"], &format!("{} ({method})", case["name"]), &asked, &expected, true).await);
    }
    assert_eq!(endpoints.len(), 51);
    report(differ, endpoints.len());
}

/// The endpoints are the 55 of ipc.ts, and `accounts_serviceUrls` answers the URLs as
/// `resolveServiceUrls` writes them.
#[tokio::test]
async fn the_endpoints_are_those_of_ipc_ts() {
    let ipc = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/accounts/ipc.ts")).unwrap();
    let mut theirs: Vec<String> = ipc
        .split('"')
        .filter(|part| part.starts_with("accounts_") && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(str::to_owned)
        .collect();
    theirs.sort();
    assert_eq!(theirs.len(), 55);

    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-accounts-wire").join(format!("{}-setup", std::process::id()));
    let mut registry = ppo_ipc::Registry::new();
    let env = |name: &str| match name {
        "PPO_ACCOUNTS_URL" => Some(" http://127.0.0.1:9/// ".to_owned()),
        _ => None,
    };
    let deps = ppo_accounts::AccountsSetup { app: ppo_core::AppInfo::for_tests(&root), env: Arc::new(env), test_mode_active: true };
    let accounts = ppo_accounts::setup(&mut registry, ppo_ipc::Events::new(ppo_ipc::RecordedEvents::new()), deps);
    let mut ours = registry.channels();
    ours.sort();
    assert_eq!(ours, theirs);
    let mut named: Vec<String> = ppo_accounts::ipc::CHANNELS.iter().map(|name| (*name).to_owned()).collect();
    named.sort();
    assert_eq!(named, theirs);

    assert_eq!(accounts.service_urls.accounts_api, "http://127.0.0.1:9");
    let urls = registry.invoke("accounts_serviceUrls", json!({})).unwrap().await.unwrap();
    assert_eq!(
        urls.to_string(),
        r#"{"accountsApi":"http://127.0.0.1:9","website":"http://127.0.0.1:9","matchmakingHost":"mm.brawlonline.net","launcherUpdates":"https://brawlonline.net/updates/launcher"}"#
    );
    // No account, no request: the answer of a call without a session, as the page gets it.
    let none = registry.invoke("accounts_rooms", json!({ "uid": "nobody" })).unwrap().await.unwrap();
    assert_eq!(
        none.to_string(),
        r#"{"ok":false,"error":{"code":"no_session","message":"Your session has expired. Please log in again.","status":401}}"#
    );
    assert_eq!(accounts.accounts_manager.session_token("nobody").await, None);
    let _ = std::fs::remove_dir_all(&root);
}
