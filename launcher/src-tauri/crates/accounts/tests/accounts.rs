//! The accounts client, manager and session store, case by case. The client talks to a server on
//! this computer (tests/common): the URL a call asked for is the request's first line, and "fetch
//! failed" is a connection that is refused or closed without an answer.

mod common;

use common::{fake_cipher, me, Reply, Server, TempDir, UID};
use ppo_accounts::accounts_manager::START_ANSWER_MS;
use ppo_accounts::client::AccountsHttpClient;
use ppo_accounts::config::resolve_service_urls;
use ppo_accounts::session_store::SessionStore;
use ppo_accounts::types::{
    AccountsErrorBody, AccountsResult, BrowseRulesetsQuery, BugReportSent, Js, LeaderboardQuery, MatchHistoryQuery,
};
use ppo_accounts::AccountsManager;
use ppo_common::rulesets::default_ruleset;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn js(value: Value) -> Js {
    Js::of(value)
}

fn manager(server: &Server, store: &Arc<SessionStore>) -> AccountsManager {
    AccountsManager::new(server.client("test"), store.clone())
}

fn error_of(result: &AccountsResult<Js>) -> &AccountsErrorBody {
    result.as_ref().expect_err("an error")
}

/// Lets pending requests arrive: waits until `done`.
async fn until(done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the requests did not arrive");
}

fn paths(server: &Server) -> Vec<String> {
    server.calls().iter().map(|call| call.path().to_owned()).collect()
}

fn count(server: &Server, path: impl Fn(&str) -> bool) -> usize {
    server.calls().iter().filter(|call| path(call.path())).count()
}

#[test]
fn resolves_hosts_from_config_with_env_overrides() {
    let none = |_: &str| None;
    assert_eq!(resolve_service_urls(&none).accounts_api, "https://brawlonline.net");
    assert_eq!(resolve_service_urls(&none).matchmaking_host, "mm.brawlonline.net");
    let local = resolve_service_urls(&|name| (name == "PPO_ACCOUNTS_URL").then(|| "http://127.0.0.1:8080/".to_owned()));
    assert_eq!(local.accounts_api, "http://127.0.0.1:8080");
    assert_eq!(local.website, "http://127.0.0.1:8080");
}

#[tokio::test]
async fn signs_up_stores_the_session_encrypted_and_uses_it() {
    let dir = TempDir::new();
    let server = Server::routes(vec![
        ("POST /v1/auth/signup", Box::new(|_| Reply::json(201, json!({ "sessionToken": "tok-1", "user": me(json!({})) })))),
        (
            "GET /v1/me",
            Box::new(|c| if c.header("authorization") == Some("Bearer tok-1") { Reply::json(200, me(json!({}))) } else { Reply::unauthorized() }),
        ),
    ])
    .await;
    let sessions_file = dir.join("sessions.json");
    let manager = manager(&server, &Arc::new(SessionStore::new(&sessions_file, fake_cipher())));

    let res = manager.sign_up(&js(json!({ "email": "alice@example.test", "password": "a long password", "displayName": "alice" }))).await;
    assert!(res.is_ok());
    ppo_common::assert_json_eq!(
        server.calls()[0].body(),
        json!({ "email": "alice@example.test", "password": "a long password", "displayName": "alice" })
    );
    let file = std::fs::read_to_string(&sessions_file).unwrap();
    assert!(!file.contains("tok-1"));
    assert!(file.contains("enc:"));

    // A new process restores the session from disk.
    let fresh = self::manager(&server, &Arc::new(SessionStore::new(&sessions_file, fake_cipher())));
    assert_eq!(fresh.me(UID).await, Ok(js(me(json!({})))));
}

#[tokio::test]
async fn changes_an_unverified_email_with_the_session_and_returns_the_new_record() {
    let dir = TempDir::new();
    let server = Server::routes(vec![(
        "POST /v1/auth/change-email",
        Box::new(|c| {
            if c.body()["email"] == "taken@example.test" {
                Reply::error(409, "email_taken", "An account with this email exists")
            } else {
                Reply::json(200, me(json!({ "email": c.body()["email"], "emailVerified": false })))
            }
        }),
    )])
    .await;
    let store = Arc::new(SessionStore::new(dir.join("sessions.json"), None));
    store.set(UID, "tok-1").await.unwrap();
    let manager = manager(&server, &store);

    assert_eq!(
        manager.change_email(UID, &Js::from("alice@right.test")).await,
        Ok(js(me(json!({ "email": "alice@right.test", "emailVerified": false }))))
    );
    let calls = server.calls();
    assert_eq!(calls[0].header("authorization"), Some("Bearer tok-1"));
    ppo_common::assert_json_eq!(calls[0].body(), json!({ "email": "alice@right.test" }));
    let refused = manager.change_email(UID, &Js::from("taken@example.test")).await;
    assert_eq!(error_of(&refused).code, "email_taken");
    // A refused change keeps the session.
    assert_eq!(store.get(UID).await.as_deref(), Some("tok-1"));
}

#[tokio::test]
async fn sends_a_bug_reports_text_then_its_zip_a_failed_zip_keeps_the_report() {
    let dir = TempDir::new();
    let uploads = AtomicU32::new(0);
    let server = Server::routes(vec![
        ("POST /v1/bug-reports", Box::new(|_| Reply::json(201, json!({ "id": 7, "uploadToken": "up-7" })))),
        (
            "PUT /v1/bug-reports/7/logs",
            Box::new(move |_| {
                if uploads.fetch_add(1, Ordering::SeqCst) == 0 {
                    Reply::status(204)
                } else {
                    Reply::error(413, "too_large", "The logs are larger than 32 MB.")
                }
            }),
        ),
    ])
    .await;
    let store = Arc::new(SessionStore::new(dir.join("sessions.json"), None));
    store.set(UID, "tok-1").await.unwrap();
    let manager = manager(&server, &store);
    let req = json!({ "description": "froze", "launcherVersion": "1.0.0", "platform": "Windows 11 x64" });
    let zip: Vec<u8> = vec![0x50, 0x4b, 5, 6];
    let logs = || {
        let zip = zip.clone();
        move || async move { Ok::<_, String>(zip) }
    };

    // Logged in: the session goes with the text; the zip goes with the upload token, not the session.
    assert_eq!(
        manager.send_bug_report(&Js::from(UID), &js(req.clone()), logs()).await,
        Ok(BugReportSent { id: js(json!(7)), logs_sent: true, logs_error: None })
    );
    let calls = server.calls();
    assert_eq!(calls[0].header("authorization"), Some("Bearer tok-1"));
    ppo_common::assert_json_eq!(calls[0].body(), req);
    assert_eq!(calls[1].header("x-upload-token"), Some("up-7"));
    assert_eq!(calls[1].header("content-type"), Some("application/zip"));
    assert_eq!(calls[1].header("authorization"), None);
    assert_eq!(calls[1].raw_body, zip);

    // Logged out, and the zip refused: the report is still there, with the reason.
    assert_eq!(
        manager.send_bug_report(&Js::null(), &js(req.clone()), logs()).await,
        Ok(BugReportSent { id: js(json!(7)), logs_sent: false, logs_error: Some("The logs are larger than 32 MB.".to_owned()) })
    );
    assert_eq!(server.calls()[2].header("authorization"), None);

    // Making the zip failed: the same.
    let res = manager.send_bug_report(&Js::null(), &js(req), || async { Err("disk full".to_owned()) }).await;
    assert_eq!(res, Ok(BugReportSent { id: js(json!(7)), logs_sent: false, logs_error: Some("disk full".to_owned()) }));
}

#[tokio::test]
async fn puts_a_rooms_sd_card_listing_on_the_server_and_fetches_it_back_as_bytes() {
    let dir = TempDir::new();
    let root = "ab".repeat(32);
    let stored: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    let server = Server::start(move |call| {
        let mut stored = stored.lock().unwrap();
        if call.method == "PUT" {
            stored.push(call.raw_body.clone());
            return Reply::status(201);
        }
        match stored.first() {
            Some(listing) => Reply::Bytes(200, listing.clone(), "application/octet-stream"),
            None => Reply::not_found(),
        }
    })
    .await;
    let store = Arc::new(SessionStore::new(dir.join("sessions.json"), None));
    store.set(UID, "tok-1").await.unwrap();
    let manager = manager(&server, &store);

    // None yet: a 404 the mods manager reads as "no listing".
    let none = manager.sd_listing(UID, &root).await;
    assert_eq!(none.as_ref().expect_err("no listing").http_status(), Some(404));

    let listing: Vec<u8> = vec![4, 0, 0, 0, 1, 2, 3, 4, 0xff];
    assert_eq!(manager.upload_sd_listing(UID, &root, listing.clone()).await, Ok(Js::UNDEFINED));
    let calls = server.calls();
    assert_eq!(calls[1].target, format!("/v1/sd-cards/{root}/listing"));
    assert_eq!(calls[1].header("content-type"), Some("application/octet-stream"));
    assert_eq!(calls[1].header("authorization"), Some("Bearer tok-1"));
    let back = manager.sd_listing(UID, &root).await;
    assert_eq!(back, Ok(listing));
}

#[tokio::test]
async fn returns_the_servers_error_message_and_forgets_a_rejected_session() {
    let dir = TempDir::new();
    let server = Server::routes(vec![
        ("POST /v1/auth/login", Box::new(|_| Reply::error(401, "bad_credentials", "Wrong email or password"))),
        ("GET /v1/me", Box::new(|_| Reply::unauthorized())),
    ])
    .await;
    let store = Arc::new(SessionStore::new(dir.join("sessions.json"), None));
    let manager = manager(&server, &store);

    assert_eq!(
        manager.login(&Js::from("a@b.c"), &Js::from("nope")).await,
        Err(AccountsErrorBody {
            code: "bad_credentials".to_owned(),
            message: "Wrong email or password".to_owned(),
            status: Some(Some(401)),
            retry_after: None
        })
    );

    store.set("uid-1", "old-token").await.unwrap();
    assert!(manager.me("uid-1").await.is_err());
    assert_eq!(store.get("uid-1").await, None);
    let again = manager.me("uid-1").await;
    assert_eq!(error_of(&again).code, "no_session");
}

#[tokio::test]
async fn asks_for_the_launcher_settings_without_a_session() {
    let dir = TempDir::new();
    let server =
        Server::routes(vec![("GET /v1/launcher", Box::new(|_| Reply::json(200, json!({ "tournamentsUrl": "https://start.gg/catfight" }))))])
            .await;
    let manager = manager(&server, &Arc::new(SessionStore::new(dir.join("s.json"), None)));
    assert_eq!(manager.launcher_settings().await, Ok(js(json!({ "tournamentsUrl": "https://start.gg/catfight" }))));
    let calls = server.calls();
    assert_eq!(calls[0].target, "/v1/launcher");
    assert_eq!(calls[0].header("authorization"), None);
}

#[tokio::test]
async fn pages_the_leaderboard_and_the_match_history_and_passes_on_a_429s_retry_after() {
    let dir = TempDir::new();
    let limited = Arc::new(AtomicBool::new(false));
    let page = json!({ "entries": [], "next": "Y3Vy", "total": 0 });
    let (is_limited, the_page) = (limited.clone(), page.clone());
    let server = Server::routes(vec![
        (
            "GET /v1/ranked/leaderboard",
            Box::new(move |_| {
                if is_limited.load(Ordering::SeqCst) {
                    Reply::Json(
                        429,
                        Some(json!({ "error": { "code": "rate_limited", "message": "Too many requests. Try again in 17 s." } })),
                        vec![("retry-after", "17".to_owned())],
                    )
                } else {
                    Reply::json(200, the_page.clone())
                }
            }),
        ),
        (
            "GET /v1/me/matches",
            Box::new(|c| {
                if c.header("authorization") == Some("Bearer tok-1") {
                    Reply::json(200, json!({ "matches": [], "next": null }))
                } else {
                    Reply::unauthorized()
                }
            }),
        ),
    ])
    .await;
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set(UID, "tok-1").await.unwrap();
    let manager = manager(&server, &store);

    assert_eq!(manager.leaderboard(&LeaderboardQuery::default()).await, Ok(js(page)));
    assert_eq!(server.calls()[0].target, "/v1/ranked/leaderboard");
    let _ = manager.leaderboard(&LeaderboardQuery { limit: js(json!(50)), after: Js::from("a+b/c"), ..Default::default() }).await;
    assert_eq!(server.calls()[1].target, "/v1/ranked/leaderboard?limit=50&after=a%2Bb%2Fc");
    // Public: no session token.
    assert_eq!(server.calls()[1].header("authorization"), None);

    assert!(manager
        .match_history(UID, &MatchHistoryQuery { mode: Js::from("ranked"), before: Js::from("Yz"), ..Default::default() })
        .await
        .is_ok());
    assert_eq!(server.calls()[2].target, "/v1/me/matches?mode=ranked&before=Yz");
    // A search goes in `q`; an empty one is left out.
    let _ = manager.leaderboard(&LeaderboardQuery { limit: js(json!(50)), q: Js::from("beef#5 "), ..Default::default() }).await;
    assert_eq!(server.calls()[3].target, "/v1/ranked/leaderboard?limit=50&q=beef%235+");
    let _ = manager.leaderboard(&LeaderboardQuery { q: Js::from(""), ..Default::default() }).await;
    assert_eq!(server.calls()[4].target, "/v1/ranked/leaderboard");
    // A page by its first position.
    let _ = manager.leaderboard(&LeaderboardQuery { limit: js(json!(100)), from: js(json!(6101)), ..Default::default() }).await;
    assert_eq!(server.calls()[5].target, "/v1/ranked/leaderboard?limit=100&from=6101");

    limited.store(true, Ordering::SeqCst);
    assert_eq!(
        manager.leaderboard(&LeaderboardQuery { after: Js::from("x"), ..Default::default() }).await,
        Err(AccountsErrorBody {
            code: "rate_limited".to_owned(),
            message: "Too many requests. Try again in 17 s.".to_owned(),
            status: Some(Some(429)),
            retry_after: Some(17.0)
        })
    );
    // No session: the history asks for a login.
    let none = manager.match_history("someone-else", &MatchHistoryQuery { mode: Js::from("all"), ..Default::default() }).await;
    assert_eq!(error_of(&none).code, "no_session");
}

#[tokio::test]
async fn fetches_the_room_list_with_the_session_and_passes_on_the_servers_503() {
    let dir = TempDir::new();
    let down = Arc::new(AtomicBool::new(false));
    let list = json!({
        "online": 3,
        "updatedAt": "2026-10-09T12:00:00.000Z",
        "rooms": [{
            "code": "KFQB", "host": "alice", "players": 1, "openSlots": 2, "mode": "1v1", "status": "waiting",
            "names": ["alice"], "joinable": true,
        }],
    });
    let (is_down, the_list) = (down.clone(), list.clone());
    let server = Server::routes(vec![(
        "GET /v1/rooms",
        Box::new(move |c| {
            if c.header("authorization") != Some("Bearer tok-1") {
                Reply::unauthorized()
            } else if is_down.load(Ordering::SeqCst) {
                Reply::error(503, "mm_unavailable", "The matchmaking server is not answering. Try again later.")
            } else {
                Reply::json(200, the_list.clone())
            }
        }),
    )])
    .await;
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set(UID, "tok-1").await.unwrap();
    let manager = manager(&server, &store);

    assert_eq!(manager.rooms(UID).await, Ok(js(list)));
    assert_eq!(server.calls()[0].target, "/v1/rooms");
    down.store(true, Ordering::SeqCst);
    let res = manager.rooms(UID).await;
    assert_eq!(
        error_of(&res),
        &AccountsErrorBody {
            code: "mm_unavailable".to_owned(),
            message: "The matchmaking server is not answering. Try again later.".to_owned(),
            status: Some(Some(503)),
            retry_after: None
        }
    );
    // Without a session nothing is sent.
    let none = manager.rooms("someone-else").await;
    assert_eq!(error_of(&none).code, "no_session");
    assert_eq!(server.calls().len(), 2);
}

#[tokio::test]
async fn pages_the_public_rulesets_without_a_session_with_the_search() {
    let dir = TempDir::new();
    let page = json!({ "rulesets": [], "next": "cjE" });
    let the_page = page.clone();
    let server = Server::routes(vec![("GET /v1/rulesets", Box::new(move |_| Reply::json(200, the_page.clone())))]).await;
    let manager = manager(&server, &Arc::new(SessionStore::new(dir.join("s.json"), None)));
    assert_eq!(manager.browse_rulesets(&BrowseRulesetsQuery::default()).await, Ok(js(page)));
    assert_eq!(server.calls()[0].target, "/v1/rulesets");
    let _ = manager
        .browse_rulesets(&BrowseRulesetsQuery { q: Js::from("nor cal"), limit: js(json!(30)), after: Js::from("cjE"), ..Default::default() })
        .await;
    assert_eq!(server.calls()[1].target, "/v1/rulesets?q=nor+cal&limit=30&after=cjE");
    assert_eq!(server.calls()[1].header("authorization"), None);
    // One game's (the Rulesets page's game tabs).
    let _ = manager.browse_rulesets(&BrowseRulesetsQuery { game: Js::from("rex-0.5"), limit: js(json!(30)), ..Default::default() }).await;
    assert_eq!(server.calls()[2].target, "/v1/rulesets?game=rex-0.5&limit=30");
}

#[tokio::test]
async fn sends_rulesets_without_the_special_rows_and_stamina_type_they_do_not_use() {
    // A server from before P+'s special modes refuses rules fields it does not know: a ruleset that does not use them
    // goes as it always did (the editor's {} and 1 left out); one that does, with them.
    let server = Server::routes(vec![
        ("POST /v1/rulesets", Box::new(|_| Reply::json(200, json!({ "code": "BCDFGH" })))),
        ("POST /v1/me/ruleset-drafts", Box::new(|_| Reply::json(200, json!({ "id": "d1" })))),
        ("PUT /v1/me/ruleset-drafts/d1", Box::new(|_| Reply::json(200, json!({ "id": "d1" })))),
    ])
    .await;
    let client = server.client("test");
    let plain = default_ruleset();
    client.publish_ruleset("tok", &js(json!({ "ruleset": plain }))).await.unwrap();
    client.create_ruleset_draft("tok", &js(json!({ "ruleset": plain }))).await.unwrap();
    for call in server.calls() {
        let rules = call.body()["ruleset"]["rules"].clone();
        assert!(rules.is_object());
        assert!(rules.get("special").is_none() && rules.get("staminaType").is_none());
    }
    let mut stamina = plain.clone();
    stamina["rules"]["special"] = json!({ "stamina": "stamina" });
    stamina["rules"]["staminaType"] = json!(2);
    client.update_ruleset_draft("tok", "d1", &js(json!({ "ruleset": stamina }))).await.unwrap();
    client.publish_ruleset("tok", &js(json!({ "draftId": "d1" }))).await.unwrap();
    let calls = server.calls();
    ppo_common::assert_json_eq!(calls[2].body()["ruleset"]["rules"]["special"], json!({ "stamina": "stamina" }));
    ppo_common::assert_json_eq!(calls[2].body()["ruleset"]["rules"]["staminaType"], json!(2));
    ppo_common::assert_json_eq!(calls[3].body(), json!({ "draftId": "d1" }));
}

#[tokio::test]
async fn reports_an_unreachable_server_as_a_network_error() {
    let dir = TempDir::new();
    let manager = AccountsManager::new(
        AccountsHttpClient::new(common::unreachable_url().await, "test"),
        Arc::new(SessionStore::new(dir.join("s.json"), None)),
    );
    let res = manager.request_password_reset(&Js::from("a@b.c")).await;
    assert_eq!(error_of(&res).code, "network");
}

#[tokio::test]
async fn logs_out_locally_even_when_the_server_is_unreachable() {
    let dir = TempDir::new();
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set("uid-1", "tok").await.unwrap();
    let manager = AccountsManager::new(AccountsHttpClient::new(common::unreachable_url().await, "test"), store.clone());
    assert!(manager.logout("uid-1").await.is_ok());
    assert_eq!(store.get("uid-1").await, None);
}

#[tokio::test]
async fn asks_at_start_for_what_the_pages_start_needs_and_answers_its_first_call_for_each_with_it() {
    let dir = TempDir::new();
    let me_answers = AtomicU32::new(0);
    let server = Server::start(move |call| match (call.method.as_str(), call.path()) {
        ("GET", "/v1/me") => {
            Reply::json(200, me(json!({ "displayName": format!("alice {}", me_answers.fetch_add(1, Ordering::SeqCst) + 1) })))
        }
        ("GET", path) if path == format!("/user/{UID}") => {
            Reply::json(200, json!({ "uid": UID, "displayName": "alice", "connectCode": "ALIC#1" }))
        }
        _ => Reply::not_found(),
    })
    .await;
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set(UID, "tok").await.unwrap();
    let manager = manager(&server, &store);

    manager.prefetch_at_start(UID);
    // Both asked for at once, before the page calls.
    until(|| server.calls().len() == 2).await;
    let mut asked = paths(&server);
    asked.sort();
    assert_eq!(asked, vec![format!("/user/{UID}"), "/v1/me".to_owned()]);
    let first = manager.me(UID).await.unwrap();
    assert_eq!(first.get("displayName").unwrap(), Js::from("alice 1"));
    assert!(manager.public_user(UID, &Js::UNDEFINED).await.is_ok());
    assert_eq!(server.calls().len(), 2);

    // Later calls ask the server.
    let second = manager.me(UID).await.unwrap();
    assert_eq!(second.get("displayName").unwrap(), Js::from("alice 2"));
    let _ = manager.public_user(UID, &Js::UNDEFINED).await;
    assert_eq!(server.calls().len(), 4);
}

#[tokio::test]
async fn asks_again_after_a_start_answer_that_never_reached_the_server_and_drops_stale_or_other_accounts_ones() {
    let dir = TempDir::new();
    let up = Arc::new(AtomicBool::new(false));
    let is_up = up.clone();
    let server = Server::start(move |_| if is_up.load(Ordering::SeqCst) { Reply::json(200, me(json!({}))) } else { Reply::Fail }).await;
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set(UID, "tok").await.unwrap();
    store.set("uid-2", "tok-2").await.unwrap();
    let now = Arc::new(AtomicU64::new(1_000));
    let clock = now.clone();
    let manager =
        AccountsManager::with_clock(server.client("test"), store.clone(), move || clock.load(Ordering::SeqCst) as f64);

    manager.prefetch_at_start(UID);
    until(|| server.calls().len() == 2).await;
    up.store(true, Ordering::SeqCst);
    assert_eq!(manager.me(UID).await, Ok(js(me(json!({})))));
    assert_eq!(count(&server, |path| path == "/v1/me"), 2);

    // Another account's call is not answered with it, and none is after START_ANSWER_MS.
    up.store(false, Ordering::SeqCst);
    manager.prefetch_at_start(UID);
    until(|| server.calls().len() == 5).await;
    up.store(true, Ordering::SeqCst);
    assert!(manager.me("uid-2").await.is_ok());
    now.fetch_add(START_ANSWER_MS as u64 + 1, Ordering::SeqCst);
    assert!(manager.public_user(UID, &Js::UNDEFINED).await.is_ok());
    assert_eq!(count(&server, |path| path.starts_with("/user/")), 3);
}

#[tokio::test]
async fn passes_on_an_expired_session_from_the_starts_answer_and_forgets_the_answers_at_a_login() {
    let dir = TempDir::new();
    let expired = Arc::new(AtomicBool::new(true));
    let is_expired = expired.clone();
    let server = Server::routes(vec![(
        "GET /v1/me",
        Box::new(move |_| if is_expired.load(Ordering::SeqCst) { Reply::unauthorized() } else { Reply::json(200, me(json!({}))) }),
    )])
    .await;
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set(UID, "tok").await.unwrap();
    let manager = manager(&server, &store);

    manager.prefetch_at_start(UID);
    let res = manager.me(UID).await;
    assert_eq!(error_of(&res).http_status(), Some(401));
    assert_eq!(count(&server, |path| path.ends_with("/v1/me")), 1);

    expired.store(false, Ordering::SeqCst);
    store.set(UID, "tok").await.unwrap();
    manager.prefetch_at_start(UID);
    let _ = manager.login(&Js::from("a@b.c"), &Js::from("pw")).await;
    assert!(manager.me(UID).await.is_ok());
    until(|| count(&server, |path| path.ends_with("/v1/me")) >= 3).await;
    assert_eq!(count(&server, |path| path.ends_with("/v1/me")), 3);
}

#[tokio::test]
async fn reads_the_stored_sessions_synchronously_at_start() {
    let dir = TempDir::new();
    let file = dir.join("s.json");
    SessionStore::new(&file, fake_cipher()).set(UID, "tok-1").await.unwrap();
    let store = SessionStore::new(&file, fake_cipher());
    store.load_sync();
    assert_eq!(store.get(UID).await.as_deref(), Some("tok-1"));
    let missing = SessionStore::new(dir.join("none.json"), fake_cipher());
    missing.load_sync();
    assert_eq!(missing.get(UID).await, None);
}
