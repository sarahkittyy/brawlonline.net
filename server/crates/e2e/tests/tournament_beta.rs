//! End-to-end: the tournaments' closed beta (`accounts/src/tournaments/access.rs`,
//! docs/design/tournaments.md 12.1) and what launchers are told instead of asking again and again
//! (`changes.rs`): the Admin window's two lists, who creates, who cannot be put into a tournament,
//! and the notices. Postgres + accounts.

use std::time::{Duration, Instant};

use common::chat::{identity_public, kx_public, random_secret, sign_kx};
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};

const LISTS: &str = "/v1/admin/tournaments/beta";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A launcher's social stream.
struct Launcher {
    resp: reqwest::Response,
    buf: String,
}

impl Launcher {
    async fn open(s: &Stack, session: &str, user: &UserJson) -> Launcher {
        let (id, secret) = (random_secret(), random_secret());
        let kx = kx_public(&secret);
        let sig = sign_kx(&id, &format!("dm-{}", user.uid), &kx);
        let request = s.http.get(s.url("/v1/social/stream")).bearer_auth(session);
        let request = request.header("x-chat-key", hex(&identity_public(&id))).header("x-chat-kx", hex(&kx));
        let resp = request.header("x-chat-kx-sig", hex(&sig)).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let mut launcher = Launcher { resp, buf: String::new() };
        // (Its hello: the server has it from here on.)
        launcher.until(|event| event["type"] == "welcome", Duration::from_secs(8)).await.expect("a welcome");
        launcher
    }

    /// The first event `wanted` takes, or None when none came in `within`.
    async fn until(&mut self, wanted: impl Fn(&Value) -> bool, within: Duration) -> Option<Value> {
        let deadline = Instant::now() + within;
        loop {
            while let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
                let event: Value = serde_json::from_str(&data).unwrap_or_default();
                if wanted(&event) {
                    return Some(event);
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.ok()?.unwrap().expect("the stream is open");
            self.buf.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    /// The next notice of tournaments with that `change` within eight seconds.
    async fn told(&mut self, change: &str) -> Value {
        let wanted = |event: &Value| event["type"] == "tournament" && event["change"] == change;
        self.until(wanted, Duration::from_secs(8)).await.unwrap_or_else(|| panic!("never told \"{change}\""))
    }

    /// Nothing of tournaments comes for `seconds`.
    async fn quiet(&mut self, seconds: u64) {
        let got = self.until(|event| event["type"] == "tournament", Duration::from_secs(seconds)).await;
        assert_eq!(got, None);
    }
}

/// A call's status and answer.
async fn call(s: &Stack, method: &str, path: &str, session: &str, body: Value) -> (u16, Value) {
    match method {
        "GET" => s.get(path, Some(session)).await,
        "POST" => s.post(path, Some(session), body).await,
        "PUT" => s.put(path, Some(session), body).await,
        _ => s.delete(path, Some(session)).await,
    }
}

async fn ok(s: &Stack, method: &str, path: &str, session: &str, body: Value) -> Value {
    let (status, answer) = call(s, method, path, session, body).await;
    assert!((200..300).contains(&status), "{method} {path}: {status} {answer}");
    answer
}

async fn refused(s: &Stack, method: &str, path: &str, session: &str, body: Value, code: &str) {
    let (_, answer) = call(s, method, path, session, body).await;
    assert_eq!(answer["error"]["code"].as_str(), Some(code), "{method} {path}: {answer}");
}

/// Each account of one of the two lists, with whether it is there as a tester and as an organizer.
fn names(lists: &Value, list: &str) -> Vec<(String, bool, bool)> {
    let flag = |p: &Value, name: &str| p[name].as_bool().unwrap_or(false);
    let one = |p: &Value| (p["displayName"].as_str().unwrap().to_string(), flag(p, "tester"), flag(p, "organizer"));
    lists[list].as_array().unwrap().iter().map(one).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_two_lists_and_who_is_not_in_the_beta() {
    let s = Stack::start(StackOptions { tournaments_first_push: true, ..Default::default() }).await.unwrap();
    let (ada, _) = s.create_player("ada@x.test", "ada", "ada").await;
    let (toa, toa_json) = s.create_player("toa@x.test", "toa", "toa").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'ada@x.test'").execute(&s.pool).await.unwrap();

    // The lists are an admin's alone, and nothing says to anyone else that they are there.
    for session in [&toa, &bo] {
        refused(&s, "GET", LISTS, session, json!({}), "no_tournament").await;
        let path = format!("{LISTS}/testers/{}", bo_json.uid);
        refused(&s, "PUT", &path, session, json!({}), "no_tournament").await;
    }
    assert_eq!(ok(&s, "GET", LISTS, &ada, json!({})).await, json!({"testers": [], "organizers": []}));
    // A TO is in the beta without being on its list, and creates tournaments; a tester does not.
    ok(&s, "PUT", &format!("{LISTS}/organizers/{}", toa_json.uid), &ada, json!({})).await;
    let lists = ok(&s, "PUT", &format!("{LISTS}/testers/{}", bo_json.uid), &ada, json!({})).await;
    assert_eq!(names(&lists, "testers"), [("bo".into(), true, false), ("toa".into(), false, true)]);
    assert_eq!(names(&lists, "organizers"), [("toa".into(), false, false)]);
    refused(&s, "GET", LISTS, &toa, json!({}), "not_admin").await;
    refused(&s, "PUT", &format!("{LISTS}/nobody/{}", bo_json.uid), &ada, json!({}), "invalid").await;
    for (session, creates) in [(&toa, true), (&bo, false)] {
        let list = ok(&s, "GET", "/v1/tournaments", session, json!({})).await;
        assert_eq!((&list["visible"], &list["canCreate"]), (&json!(true), &json!(creates)));
    }
    refused(&s, "POST", "/v1/tournaments", &bo, json!({"name": "Bo's"}), "admins_only").await;
    let events = json!([{}, {"name": "Doubles", "settings": {"players": 2}}]);
    let made = ok(&s, "POST", "/v1/tournaments", &toa, json!({"name": "Night", "events": events})).await;
    let path = format!("/v1/tournaments/{}", made["code"].as_str().unwrap());
    ok(&s, "POST", &format!("{path}/state"), &toa, json!({"to": "open"})).await;

    // Nobody puts cy, who is not in the beta, anywhere.
    let singles = |uid: &str| format!("{path}/events/1/players/{uid}");
    let doubles = |uid: &str| format!("{path}/events/2/players/{uid}");
    let staff = |uid: &str| format!("{path}/staff/{uid}");
    refused(&s, "POST", &singles(&cy_json.uid), &toa, json!({"do": "enter"}), "not_in_beta").await;
    refused(&s, "PUT", &staff(&cy_json.uid), &toa, json!({"role": "mod"}), "not_in_beta").await;
    let with_cy = json!({"do": "enter", "partner": cy_json.connect_code});
    refused(&s, "POST", &doubles(&bo_json.uid), &bo, with_cy.clone(), "not_in_beta").await;
    ok(&s, "POST", &singles(&bo_json.uid), &bo, json!({"do": "enter"})).await;
    let instead = json!({"do": "substitute", "for": bo_json.uid});
    refused(&s, "POST", &singles(&cy_json.uid), &toa, instead.clone(), "not_in_beta").await;
    refused(&s, "GET", &path, &cy, json!({}), "no_tournament").await;
    // In it, cy can be.
    ok(&s, "PUT", &format!("{LISTS}/testers/{}", cy_json.uid), &ada, json!({})).await;
    ok(&s, "POST", &doubles(&bo_json.uid), &bo, with_cy).await;
    ok(&s, "POST", &singles(&cy_json.uid), &toa, instead).await;
    ok(&s, "PUT", &staff(&cy_json.uid), &toa, json!({"role": "mod"})).await;
    // Off the lists again: none of it is there any more.
    let lists = ok(&s, "DELETE", &format!("{LISTS}/testers/{}", cy_json.uid), &ada, json!({})).await;
    assert_eq!(names(&lists, "testers").len(), 2);
    refused(&s, "GET", &path, &cy, json!({}), "no_tournament").await;
    ok(&s, "DELETE", &format!("{LISTS}/organizers/{}", toa_json.uid), &ada, json!({})).await;
    refused(&s, "PUT", &path, &toa, json!({"name": "Mine"}), "no_tournament").await;
    // Each change is in the audit log.
    let logged: Vec<(String,)> =
        sqlx::query_as("SELECT action FROM audit_log WHERE action LIKE 'tournament.%' ORDER BY id")
            .fetch_all(&s.pool)
            .await
            .unwrap();
    let logged: Vec<&str> = logged.iter().map(|(action,)| action.as_str()).collect();
    let (add, remove) = ("tournament.testers_add", "tournament.testers_remove");
    assert_eq!(logged, ["tournament.organizers_add", add, add, remove, "tournament.organizers_remove"]);
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn launchers_are_told_and_need_not_ask() {
    let s = Stack::start(StackOptions { tournaments_first_push: true, ..Default::default() }).await.unwrap();
    let (ada, ada_json) = s.create_player("ada@x.test", "ada", "ada").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'ada@x.test'").execute(&s.pool).await.unwrap();
    let mut bos = Launcher::open(&s, &bo, &bo_json).await;
    let mut cys = Launcher::open(&s, &cy, &cy_json).await;
    // (What the access watcher compares with is there.)
    tokio::time::sleep(Duration::from_secs(3)).await;

    // Put on a list, an account's launcher is told at once; nobody else's is.
    for (list, uid) in [("testers", &bo_json.uid), ("organizers", &cy_json.uid)] {
        ok(&s, "PUT", &format!("{LISTS}/{list}/{uid}"), &ada, json!({})).await;
    }
    assert_eq!(bos.told("access").await, json!({"type": "tournament", "code": "", "event": 0, "change": "access"}));
    cys.told("access").await;

    // bo has the list open, and hears that a tournament came. cy has nothing open.
    refused(&s, "POST", "/v1/tournaments/watch", &ada, json!({"list": true}), "not_connected").await;
    ok(&s, "POST", "/v1/tournaments/watch", &bo, json!({"list": true})).await;
    let events = json!([{"settings": {"absenceSeconds": 60}}]);
    let made = ok(&s, "POST", "/v1/tournaments", &ada, json!({"name": "Night", "events": events})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/state"), &ada, json!({"to": "open"})).await;
    assert_eq!(bos.told("list").await["code"], "");
    // The page open instead: that tournament's changes, one notice for many at once.
    ok(&s, "POST", "/v1/tournaments/watch", &bo, json!({"code": code})).await;
    for name in ["A", "B", "C", "D"] {
        ok(&s, "PUT", &path, &ada, json!({ "name": name })).await;
    }
    assert_eq!(bos.told("changed").await["code"], json!(code));
    bos.quiet(4).await;
    cys.quiet(1).await;
    // A launcher that reconnects says what it has open again.
    drop(bos);
    let mut bos = Launcher::open(&s, &bo, &bo_json).await;
    ok(&s, "PUT", &path, &ada, json!({"name": "E"})).await;
    bos.quiet(1).await;

    // The two play. Called, each hears of it; when their set changes they do too, page or no page.
    for (session, user) in [(&bo, &bo_json), (&cy, &cy_json)] {
        ok(&s, "POST", &format!("{path}/events/1/players/{}", user.uid), session, json!({"do": "enter"})).await;
    }
    let mut adas = Launcher::open(&s, &ada, &ada_json).await;
    ok(&s, "POST", &format!("{path}/events/1/state"), &ada, json!({"to": "running"})).await;
    bos.told("called").await;
    cys.told("called").await;
    // Neither comes: by time alone the set needs a TO, and the staff hear of that.
    let called = "UPDATE tournament_events SET run = replace(run::text, '\"since\": ' ||
                  (run->'live'->'0'->'seats'->0->>'since'), '\"since\": 1000')::jsonb";
    sqlx::query(called).execute(&s.pool).await.unwrap();
    let needs = adas.told("needs").await;
    assert_eq!((&needs["code"], &needs["event"]), (&json!(code), &json!(1)));
    // ada enters the result: the set is theirs no more.
    let result = json!({"do": "report", "winner": 0, "score": [2, 0]});
    let (status, answer) = call(&s, "POST", &format!("{path}/events/1/sets/0"), &ada, result).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(cys.told("changed").await["code"], json!(code));
    adas.told("needs").await;
    s.shutdown().await;
}
