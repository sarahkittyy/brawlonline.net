//! End-to-end: tournaments over HTTP (`docs/design/tournaments.md`, `accounts/src/tournaments.rs`):
//! a singles event from draft to placings with who may do what, the list's three parts, a clock
//! that runs out, a banned account, and a doubles event beside a singles one with teams, a
//! substitute and a ban, where sets end by staff entering results; and a set played in its room in
//! mm (`a_set_is_played_in_its_room`). Postgres + accounts + mm.

use std::time::{Duration, Instant};

use common::chat::{identity_public, kx_public, random_secret, sign_kx};
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};

async fn make_admin(s: &Stack, email: &str) {
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = $1").bind(email).execute(&s.pool).await.unwrap();
}

/// A request that must succeed.
async fn ok(s: &Stack, method: &str, path: &str, session: Option<&str>, body: Value) -> Value {
    let (status, answer) = match method {
        "GET" => s.get(path, session).await,
        "POST" => s.post(path, session, body).await,
        "PUT" => s.put(path, session, body).await,
        "DELETE" => s.delete(path, session).await,
        _ => panic!("{method}"),
    };
    assert!(status == 200 || status == 201, "{method} {path}: {status} {answer}");
    answer
}

/// A request that must be refused with `status` and the error `code`.
async fn refused(s: &Stack, method: &str, path: &str, session: Option<&str>, body: Value, status: u16, code: &str) {
    let (got, answer) = match method {
        "GET" => s.get(path, session).await,
        "POST" => s.post(path, session, body).await,
        "PUT" => s.put(path, session, body).await,
        "DELETE" => s.delete(path, session).await,
        _ => panic!("{method}"),
    };
    assert_eq!((got, answer["error"]["code"].as_str()), (status, Some(code)), "{method} {path}: {answer}");
}

fn codes(list: &Value, part: &str) -> Vec<String> {
    list[part].as_array().unwrap().iter().map(|t| t["code"].as_str().unwrap().to_string()).collect()
}

/// Where a player stands in an event of the list's `mine`, as their launcher reads it on opening.
async fn standing(s: &Stack, session: &str, code: &str, event: usize) -> Value {
    let list = ok(s, "GET", "/v1/tournaments", Some(session), json!({})).await;
    let item = list["mine"].as_array().unwrap().iter().find(|t| t["code"] == code).cloned();
    item.map_or(Value::Null, |item| item["events"][event]["you"].clone())
}

/// A player's own action in an event.
async fn act(s: &Stack, code: &str, event: u32, session: &str, who: &UserJson, body: Value) -> Value {
    let path = format!("/v1/tournaments/{code}/events/{event}/players/{}", who.uid);
    ok(s, "POST", &path, Some(session), body).await
}

/// The entries of one of a view's events as their members' names, in the view's order.
fn sides(view: &Value, event: usize) -> Vec<Vec<String>> {
    view["events"][event]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            e["members"].as_array().unwrap().iter().map(|m| m["displayName"].as_str().unwrap().to_string()).collect()
        })
        .collect()
}

/// The id of the entry a player is in.
fn entry_of(view: &Value, event: usize, name: &str) -> Value {
    let entries = view["events"][event]["entries"].as_array().unwrap();
    let entry = entries.iter().find(|e| e["members"].as_array().unwrap().iter().any(|m| m["displayName"] == name));
    entry.unwrap_or_else(|| panic!("{name} is in no entry"))["id"].clone()
}

/// Tournaments' switches (`accounts::tournaments::access`, `pp-admin tournament`) as on the first
/// push to prod: hidden from everyone but admin accounts and testers, as if there were none, and
/// only admin accounts create them; a tester can be handed an admin's tournament and run it. Then
/// shown to everyone, then created by anyone, each without a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tournaments_for_testers_then_everyone() {
    use accounts::tournaments::access::{self, List};
    let s = Stack::start(StackOptions { tournaments_first_push: true, ..Default::default() }).await.unwrap();
    let (sarah, _) = s.create_player("sarah@x.test", "sarah", "sara").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, _) = s.create_player("cy@x.test", "cy", "cy").await;
    make_admin(&s, "sarah@x.test").await;
    let hidden = json!({"visible": false, "canCreate": false, "mine": [], "featured": [], "others": []});

    // Hidden: an admin sees and creates them; to anyone else there are none.
    let made = ok(&s, "POST", "/v1/tournaments", Some(&sarah), json!({"name": "Test night"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/state"), Some(&sarah), json!({"to": "open"})).await;
    let list = ok(&s, "GET", "/v1/tournaments", Some(&sarah), json!({})).await;
    assert_eq!((&list["visible"], &list["canCreate"]), (&json!(true), &json!(true)));
    // The website's page of it is for anyone with its address; nothing else is.
    assert_eq!(ok(&s, "GET", &path, None, json!({})).await["code"], json!(code));
    assert_eq!(s.get(&format!("{path}/preview"), None).await.0, 200);
    refused(&s, "GET", &path, Some(&bo), json!({}), 404, "no_tournament").await;
    for who in [None, Some(bo.as_str())] {
        assert_eq!(ok(&s, "GET", "/v1/tournaments", who, json!({})).await, hidden);
        refused(&s, "GET", &format!("{path}/chat"), who, json!({}), 404, "no_tournament").await;
    }
    refused(&s, "POST", "/v1/tournaments", Some(&bo), json!({"name": "Bo's"}), 404, "no_tournament").await;
    let enter = format!("{path}/events/1/players/{}", bo_json.uid);
    refused(&s, "POST", &enter, Some(&bo), json!({"do": "enter"}), 404, "no_tournament").await;
    // A session that is no good is still told so.
    refused(&s, "GET", "/v1/tournaments", Some("nope"), json!({}), 401, "unauthorized").await;

    // A tester sees them and enters, but does not create one.
    let bo_uid = bo_json.uid.parse().unwrap();
    assert!(access::put(&s.pool, List::Testers, bo_uid, "e2e").await.unwrap());
    assert!(!access::put(&s.pool, List::Testers, bo_uid, "e2e").await.unwrap());
    let list = ok(&s, "GET", "/v1/tournaments", Some(&bo), json!({})).await;
    assert_eq!((&list["visible"], &list["canCreate"]), (&json!(true), &json!(false)));
    assert_eq!([codes(&list, "others"), codes(&list, "mine")], [vec![code.clone()], vec![]]);
    ok(&s, "POST", &enter, Some(&bo), json!({"do": "enter"})).await;
    refused(&s, "POST", "/v1/tournaments", Some(&bo), json!({"name": "Bo's"}), 403, "admins_only").await;
    // Handed the tournament, the tester runs it as its owner.
    ok(&s, "PUT", &format!("{path}/staff/{}", bo_json.uid), Some(&sarah), json!({"role": "owner"})).await;
    let renamed = ok(&s, "PUT", &path, Some(&bo), json!({"name": "Bo's night"})).await;
    assert_eq!((renamed["name"].as_str(), renamed["you"]["role"].as_str()), (Some("Bo's night"), Some("owner")));
    ok(&s, "POST", &format!("{path}/events"), Some(&bo), json!({"name": "Doubles"})).await;
    refused(&s, "POST", "/v1/tournaments", Some(&bo), json!({"name": "Bo's"}), 403, "admins_only").await;
    assert_eq!(ok(&s, "GET", "/v1/tournaments", Some(&cy), json!({})).await, hidden);
    // Off the list, even its owner is shown none.
    assert!(access::take(&s.pool, List::Testers, bo_uid).await.unwrap());
    refused(&s, "GET", &path, Some(&bo), json!({}), 404, "no_tournament").await;

    // Shown to everyone (logged out too), created by admin accounts still.
    let now = access::set(&s.pool, Some(false), None, "e2e").await.unwrap();
    assert_eq!(now, access::Access { testers_only: false, admins_create: true });
    let list = ok(&s, "GET", "/v1/tournaments", Some(&cy), json!({})).await;
    assert_eq!(
        (&list["visible"], &list["canCreate"], codes(&list, "others")),
        (&json!(true), &json!(false), vec![code])
    );
    assert_eq!(ok(&s, "GET", "/v1/tournaments", None, json!({})).await["visible"], true);
    ok(&s, "GET", &path, None, json!({})).await;
    refused(&s, "POST", "/v1/tournaments", Some(&cy), json!({"name": "Cy's"}), 403, "admins_only").await;

    // Created by anyone.
    access::set(&s.pool, None, Some(false), "e2e").await.unwrap();
    assert_eq!(ok(&s, "GET", "/v1/tournaments", Some(&cy), json!({})).await["canCreate"], true);
    ok(&s, "POST", "/v1/tournaments", Some(&cy), json!({"name": "Cy's"})).await;
    assert!(access::on(&s.pool, List::Testers).await.unwrap().is_empty());
    s.shutdown().await;
}

/// The website's page reads a tournament every 15 s for each of its viewers, without a session
/// (tournaments-ui.md §8: about eight viewers behind one address reached the per-IP limit). The
/// view is made at most once in a few seconds and shared, a shared read counts only against a
/// looser limit, and its `ETag` answers `If-None-Match` with `304`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tournament_read_without_a_session_is_shared() {
    let s = Stack::start(StackOptions { rate_limits: true, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "Shared night"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "open"})).await;
    let http = reqwest::Client::new();
    let url = format!("{}{path}", s.base);
    let first = http.get(&url).send().await.unwrap();
    assert_eq!(first.status(), 200);
    let etag = first.headers()["etag"].to_str().unwrap().to_string();
    assert_eq!(first.headers()["cache-control"], "no-cache");
    let view: Value = first.json().await.unwrap();
    assert_eq!(view["name"], "Shared night");
    // 200 reads from one address, more than the 120 a minute that make a view: every one answered,
    // the ones that name the tag with a 304 and no body.
    for n in 0..200 {
        let mut asked = http.get(&url);
        if n % 2 == 0 {
            asked = asked.header("if-none-match", &etag);
        }
        let answer = asked.send().await.unwrap();
        assert_eq!(answer.status(), if n % 2 == 0 { 304 } else { 200 }, "read {n}");
        assert_eq!(answer.headers()["etag"].to_str().unwrap(), etag);
        assert!(n % 2 == 1 || answer.bytes().await.unwrap().is_empty());
    }
    // A change shows within the few seconds, with another tag; the old one gets the view again.
    ok(&s, "PUT", &path, Some(&toa), json!({"name": "Renamed night"})).await;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let answer = http.get(&url).header("if-none-match", &etag).send().await.unwrap();
        if answer.status() == 200 {
            assert_ne!(answer.headers()["etag"].to_str().unwrap(), etag);
            let view: Value = answer.json().await.unwrap();
            assert_eq!(view["name"], "Renamed night");
            break;
        }
        assert_eq!(answer.status(), 304);
        assert!(Instant::now() < deadline, "the change never showed");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    // With a session every read is the caller's own, made then.
    let own = ok(&s, "GET", &path, Some(&toa), json!({})).await;
    assert_eq!(own["you"]["role"], "owner");
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_singles_event_from_draft_to_placings() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (sarah, _) = s.create_player("sarah@x.test", "sarah", "sara").await;
    let (toa, _toa_json) = s.create_player("toa@x.test", "toa", "toa").await;
    let (moda, moda_json) = s.create_player("moda@x.test", "moda", "moda").await;
    let (rex, rex_json) = s.create_player("rex@x.test", "rex", "rex").await;
    let mut players = Vec::new();
    for name in ["amy", "bo", "cy", "dee"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let (amy, amy_json) = players[0].clone();
    let (bo, bo_json) = players[1].clone();
    let (cy, cy_json) = players[2].clone();
    let (dee, dee_json) = players[3].clone();
    make_admin(&s, "sarah@x.test").await;

    // Creating: one singles event with the design's defaults, and what is sent is checked.
    refused(&s, "POST", "/v1/tournaments", None, json!({"name": "x"}), 401, "unauthorized").await;
    refused(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "  "}), 400, "invalid").await;
    // A set is as long as the game's sets can be: best of 3, 5 or 7.
    for length in [1, 2, 9] {
        let odd = json!({"name": "x", "events": [{"settings": {"bestOf": length}}]});
        refused(&s, "POST", "/v1/tournaments", Some(&toa), odd, 400, "invalid").await;
    }
    let finals = json!({"name": "x", "events": [{"settings": {"finalsBestOf": 9}}]});
    refused(&s, "POST", "/v1/tournaments", Some(&toa), finals, 400, "invalid").await;
    let unknown = json!({"name": "x", "events": [{"settings": {"ruleset": "BCDFGH"}}]});
    refused(&s, "POST", "/v1/tournaments", Some(&toa), unknown, 404, "no_ruleset").await;
    refused(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "x", "events": []}), 400, "invalid").await;
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "  Catfight 2 "})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    let ev = format!("{path}/events/1");
    assert_eq!(code.len(), 6);
    assert_eq!((made["name"].as_str(), made["state"].as_str()), (Some("Catfight 2"), Some("draft")));
    assert_eq!((made["you"]["role"].as_str(), made["phase"].as_str()), (Some("owner"), Some("draft")));
    assert_eq!(made["events"].as_array().unwrap().len(), 1);
    let event = &made["events"][0];
    assert_eq!(
        (event["event"].as_i64(), event["name"].as_str(), event["state"].as_str()),
        (Some(1), Some("Singles"), Some("registration"))
    );
    assert_eq!(
        event["settings"],
        json!({
            "players": 1, "format": {"type": "double-elimination", "grandFinalReset": true},
            "ruleset": null, "bestOf": 3, "finalsBestOf": 5, "finalsFrom": 8, "cap": 64,
            "absenceSeconds": 300, "absenceForfeits": false, "confirmSeconds": 60, "objectSeconds": 120,
        })
    );
    assert_eq!(event["bracket"], Value::Null);

    // A draft is its staff's only, and takes no entries.
    let me = |who: &UserJson| format!("{ev}/players/{}", who.uid);
    refused(&s, "GET", &path, None, json!({}), 404, "no_tournament").await;
    refused(&s, "GET", &path, Some(&amy), json!({}), 404, "no_tournament").await;
    refused(&s, "POST", &me(&amy_json), Some(&amy), json!({"do": "enter"}), 404, "no_tournament").await;
    refused(&s, "POST", &me(&amy_json), Some(&toa), json!({"do": "enter"}), 409, "state").await;
    assert_eq!(codes(&ok(&s, "GET", "/v1/tournaments", Some(&toa), json!({})).await, "mine"), vec![code.clone()]);
    let list = ok(&s, "GET", "/v1/tournaments", Some(&amy), json!({})).await;
    assert_eq!(
        list,
        json!({"visible": true, "canCreate": true, "mine": [], "featured": [], "promoted": [], "others": []})
    );
    refused(&s, "POST", &format!("{path}/state"), Some(&amy), json!({"to": "open"}), 403, "not_staff").await;
    refused(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "running"}), 409, "state").await;
    refused(&s, "POST", &format!("{path}/events/7/state"), Some(&toa), json!({"to": "running"}), 404, "no_event").await;

    // Published: anyone sees it, and it is in the list's last part.
    let open = ok(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "open"})).await;
    assert_eq!((open["state"].as_str(), open["phase"].as_str()), (Some("open"), Some("registration")));
    refused(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "open"}), 409, "state").await;
    let public = ok(&s, "GET", &path, None, json!({})).await;
    assert_eq!((public["name"].as_str(), &public["you"]), (Some("Catfight 2"), &Value::Null));
    assert_eq!(public["events"][0]["you"], Value::Null);
    let list = ok(&s, "GET", "/v1/tournaments", None, json!({})).await;
    assert_eq!((codes(&list, "featured"), codes(&list, "others")), (vec![], vec![code.clone()]));
    assert_eq!(
        list["others"][0]["events"],
        json!([{"event": 1, "name": "Singles", "state": "registration", "players": 1, "pluginGame": "", "game": null, "cap": 64,
                "entries": 0, "you": null}])
    );

    // Players enter themselves; only the tournament's admins enter someone else.
    for (session, who) in &players {
        act(&s, &code, 1, session, who, json!({"do": "enter"})).await;
    }
    let again = act(&s, &code, 1, &amy, &amy_json, json!({"do": "enter"})).await;
    assert_eq!(sides(&again, 0), [["amy"], ["bo"], ["cy"], ["dee"]]);
    assert_eq!(again["you"]["role"], Value::Null);
    assert_eq!(again["events"][0]["you"]["entry"], entry_of(&again, 0, "amy"));
    refused(&s, "POST", &me(&cy_json), Some(&bo), json!({"do": "enter"}), 403, "not_staff").await;
    refused(&s, "POST", &me(&cy_json), Some(&bo), json!({"do": "leave"}), 403, "not_staff").await;
    refused(&s, "POST", &me(&amy_json), Some(&amy), json!({"do": "enter", "partner": "BO#1"}), 404, "no_player").await;
    let with_partner = json!({"do": "enter", "partner": bo_json.uid});
    refused(&s, "POST", &me(&moda_json), Some(&moda), with_partner, 400, "invalid").await;
    // The cap.
    ok(&s, "PUT", &ev, Some(&toa), json!({"settings": {"cap": 4}})).await;
    refused(&s, "POST", &me(&moda_json), Some(&moda), json!({"do": "enter"}), 409, "full").await;
    // Leaving and coming back.
    let left = act(&s, &code, 1, &dee, &dee_json, json!({"do": "leave"})).await;
    assert_eq!(sides(&left, 0).len(), 3);
    refused(&s, "POST", &me(&dee_json), Some(&dee), json!({"do": "leave"}), 404, "no_entrant").await;
    act(&s, &code, 1, &dee, &dee_json, json!({"do": "enter"})).await;
    // The list puts a tournament the player is in first.
    assert_eq!(codes(&ok(&s, "GET", "/v1/tournaments", Some(&dee), json!({})).await, "mine"), vec![code.clone()]);

    // Staff: the owner and admins name them. An admin does everything but hand the tournament over
    // and delete it; a mod runs the brackets and nothing else.
    let staff_path = |who: &UserJson| format!("{path}/staff/{}", who.uid);
    refused(&s, "PUT", &staff_path(&moda_json), Some(&amy), json!({"role": "mod"}), 403, "not_staff").await;
    refused(&s, "PUT", &staff_path(&moda_json), Some(&toa), json!({"role": "boss"}), 400, "invalid").await;
    refused(&s, "PUT", &staff_path(&moda_json), Some(&toa), json!({"role": "reporter"}), 400, "invalid").await;
    ok(&s, "PUT", &staff_path(&rex_json), Some(&toa), json!({"role": "admin"})).await;
    let with_staff = ok(&s, "PUT", &staff_path(&moda_json), Some(&rex), json!({"role": "mod"})).await;
    let roles: Vec<&str> =
        with_staff["staff"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["owner", "admin", "mod"]);
    assert_eq!(with_staff["you"]["role"], "admin");
    let renamed = ok(&s, "PUT", &path, Some(&rex), json!({"description": "Bring a controller."})).await;
    assert_eq!(renamed["description"], "Bring a controller.");
    refused(&s, "PUT", &staff_path(&rex_json), Some(&rex), json!({"role": "owner"}), 403, "not_owner").await;
    refused(&s, "DELETE", &path, Some(&rex), json!({}), 403, "not_staff").await;
    refused(&s, "PUT", &staff_path(&amy_json), Some(&moda), json!({"role": "mod"}), 403, "not_staff").await;
    refused(&s, "PUT", &path, Some(&moda), json!({"name": "mine now"}), 403, "not_staff").await;
    refused(&s, "PUT", &ev, Some(&moda), json!({"name": "mine now"}), 403, "not_staff").await;
    refused(&s, "POST", &format!("{ev}/state"), Some(&moda), json!({"to": "check-in"}), 403, "not_staff").await;
    refused(&s, "DELETE", &path, Some(&moda), json!({}), 403, "not_staff").await;

    // Check-in is the event's: three of the four are here.
    refused(&s, "POST", &me(&amy_json), Some(&amy), json!({"do": "check-in"}), 409, "state").await;
    let checking = ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "check-in"})).await;
    assert_eq!(
        (checking["events"][0]["state"].as_str(), checking["phase"].as_str()),
        (Some("check-in"), Some("check-in"))
    );
    for (session, who) in &players[..3] {
        act(&s, &code, 1, session, who, json!({"do": "check-in"})).await;
    }
    // Seeds: staff's order first, by one player of each entry.
    let seeds = format!("{ev}/seeds");
    refused(&s, "PUT", &seeds, Some(&amy), json!({"order": []}), 403, "not_staff").await;
    refused(&s, "PUT", &seeds, Some(&toa), json!({"order": [moda_json.uid]}), 404, "no_entrant").await;
    let seeded = ok(&s, "PUT", &seeds, Some(&toa), json!({"order": [cy_json.uid, amy_json.uid]})).await;
    assert_eq!(sides(&seeded, 0)[..2], [["cy"], ["amy"]]);

    // The start: dee did not check in and is dropped; cy, amy, bo are seeds 1, 2, 3.
    let started = ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!((started["events"][0]["state"].as_str(), started["phase"].as_str()), (Some("running"), Some("running")));
    assert_eq!(sides(&started, 0), [["cy"], ["amy"], ["bo"]]);
    let seeds: Vec<i64> =
        started["events"][0]["entries"].as_array().unwrap().iter().map(|e| e["seed"].as_i64().unwrap()).collect();
    assert_eq!(seeds, [1, 2, 3]);
    let (cy_entry, amy_entry, bo_entry) =
        (entry_of(&started, 0, "cy"), entry_of(&started, 0, "amy"), entry_of(&started, 0, "bo"));
    let sets = |view: &Value| view["events"][0]["bracket"]["sets"].clone();
    let bracket = sets(&started);
    assert_eq!(bracket.as_array().unwrap().len(), 5);
    // Three entries are a bracket of four, all of it top 8: every set is the longer one.
    assert!(bracket.as_array().unwrap().iter().all(|set| set["bestOf"] == 5));
    assert_eq!(bracket[0]["entries"], json!([amy_entry, bo_entry]));
    assert_eq!((bracket[0]["status"].as_str(), bracket[1]["status"].as_str()), (Some("ready"), Some("waiting")));
    assert_eq!(bracket[0]["live"]["players"][0]["owed"], "answer");
    assert_eq!(bracket[1]["from"], json!([{"seed": 1}, {"winnerOf": 0}]));
    // Nobody enters or leaves now, and the bracket's settings are fixed; its clocks are not.
    refused(&s, "POST", &me(&dee_json), Some(&dee), json!({"do": "enter"}), 409, "state").await;
    // (Staff disqualify from here on; a player who leaves is out: tournament_games.rs.)
    refused(&s, "POST", &me(&amy_json), Some(&toa), json!({"do": "leave"}), 409, "state").await;
    refused(&s, "PUT", &ev, Some(&toa), json!({"settings": {"cap": 4, "bestOf": 5}}), 409, "state").await;
    let clocks = json!({"settings": {"cap": 4, "absenceSeconds": 600, "confirmSeconds": 30, "objectSeconds": 300}});
    let longer = ok(&s, "PUT", &ev, Some(&toa), clocks).await;
    assert_eq!(longer["events"][0]["settings"]["absenceSeconds"], 600);

    // A player sees the set they are called to, and answers it.
    let mine = ok(&s, "GET", &path, Some(&bo), json!({})).await;
    let set = &mine["events"][0]["you"]["set"];
    assert_eq!((set["id"].as_u64(), set["slot"].as_u64()), (Some(0), Some(1)));
    assert_eq!(mine["events"][0]["you"]["next"], json!({"id": 0, "slot": 1, "waitsFor": []}));
    // cy, with the bye, is not called yet: their next set is the winners' final, which waits for set 0.
    let waiting = ok(&s, "GET", &path, Some(&cy), json!({})).await;
    let you = &waiting["events"][0]["you"];
    assert_eq!((&you["set"], &you["next"]), (&Value::Null, &json!({"id": 1, "slot": 0, "waitsFor": [0]})));
    let set0 = format!("{ev}/sets/0");
    refused(&s, "POST", &set0, Some(&cy), json!({"do": "answer"}), 403, "not_yours").await;
    let answered = ok(&s, "POST", &set0, Some(&bo), json!({"do": "answer"})).await;
    let owed: Vec<Value> =
        sets(&answered)[0]["live"]["players"].as_array().unwrap().iter().map(|p| p["owed"].clone()).collect();
    assert_eq!(owed, [json!("answer"), json!("ready")]);

    // Mods hold it and release it, and enter its result.
    let held = ok(&s, "POST", &set0, Some(&moda), json!({"do": "hold"})).await;
    assert_eq!(sets(&held)[0]["held"], true);
    assert_eq!(sets(&held)[0]["live"]["players"][0]["deadline"], Value::Null);
    ok(&s, "POST", &set0, Some(&moda), json!({"do": "release"})).await;
    let report = json!({"do": "report", "winner": 0, "score": [3, 1]});
    refused(&s, "POST", &set0, Some(&amy), report.clone(), 403, "not_staff").await;
    refused(&s, "POST", &format!("{ev}/sets/1"), Some(&moda), report.clone(), 409, "bracket").await;
    let reported = ok(&s, "POST", &set0, Some(&moda), report.clone()).await;
    assert_eq!(sets(&reported)[0]["result"], json!({"winner": 0, "score": [3, 1], "how": "played"}));
    assert_eq!(sets(&reported)[1]["entries"], json!([cy_entry, amy_entry]));

    // The result stands at once. bo, who lost it, objects within the time for that: nothing
    // changes, the set says so with what a correction would take with it, and staff answer.
    refused(&s, "POST", &set0, Some(&cy), json!({"do": "object"}), 403, "not_yours").await;
    refused(&s, "POST", &format!("{ev}/sets/1"), Some(&cy), json!({"do": "object"}), 409, "bracket").await;
    let objected = ok(&s, "POST", &set0, Some(&bo), json!({"do": "object"})).await;
    let objection = &sets(&objected)[0]["objection"];
    assert_eq!((&objection["slot"], &objection["later"]), (&json!(1), &json!([1])));
    assert_eq!(sets(&objected)[1]["status"], "ready");
    refused(&s, "POST", &set0, Some(&amy), json!({"do": "dismiss"}), 403, "not_staff").await;
    let dismissed = ok(&s, "POST", &set0, Some(&moda), json!({"do": "dismiss"})).await;
    assert_eq!(sets(&dismissed)[0]["objection"], Value::Null);
    refused(&s, "POST", &set0, Some(&moda), json!({"do": "dismiss"}), 409, "bracket").await;

    // Mods correct what was entered: the games (the same winner), and the winner, which resets the
    // set.
    let fix = json!({"do": "report", "winner": 0, "score": [3, 2]});
    refused(&s, "POST", &set0, Some(&bo), fix.clone(), 403, "not_staff").await;
    let fixed = ok(&s, "POST", &set0, Some(&moda), fix).await;
    assert_eq!(sets(&fixed)[0]["result"]["score"], json!([3, 2]));
    let other = ok(&s, "POST", &set0, Some(&moda), json!({"do": "report", "winner": 1, "score": [0, 3]})).await;
    assert_eq!(sets(&other)[1]["entries"], json!([cy_entry, bo_entry]));
    let back = ok(&s, "POST", &set0, Some(&moda), json!({"do": "report", "winner": 0, "score": [3, 1]})).await;
    assert_eq!(sets(&back)[1]["entries"], json!([cy_entry, amy_entry]));
    assert_eq!(sets(&back)[0]["games"], Value::Null, "a score alone has no games");
    // Or game by game, as the launcher's line score sends it (tournaments-ui.md §7: a corrected
    // result lost the order of its games): the set keeps them, and they must make the score and
    // a set (nothing after the game that wins it).
    let bad = json!({"do": "report", "winner": 0, "score": [3, 1], "games": [0, 1, 0]});
    refused(&s, "POST", &set0, Some(&moda), bad, 400, "invalid").await;
    let bad = json!({"do": "report", "winner": 0, "score": [3, 1], "games": [0, 0, 0, 1]});
    refused(&s, "POST", &set0, Some(&moda), bad, 409, "bracket").await;
    let in_order = json!({"do": "report", "winner": 0, "score": [3, 1], "games": [1, 0, 0, 0]});
    refused(&s, "POST", &set0, Some(&bo), in_order.clone(), 403, "not_staff").await;
    let ordered = ok(&s, "POST", &set0, Some(&moda), in_order).await;
    let winners = |view: &Value| -> Vec<Value> {
        sets(view)[0]["games"].as_array().unwrap().iter().map(|game| game["winner"].clone()).collect()
    };
    assert_eq!(winners(&ordered), [json!(1), json!(0), json!(0), json!(0)]);
    assert_eq!(sets(&ordered)[0]["games"][0]["by"], "staff");
    assert_eq!(sets(&ordered)[1]["entries"], json!([cy_entry, amy_entry]), "the same winner: nothing else moves");

    // The winners' final is being played: a mod sets its games so far, whatever its room counted.
    let set1 = format!("{ev}/sets/1");
    refused(&s, "POST", &set1, Some(&amy), json!({"do": "score", "score": [1, 1]}), 403, "not_staff").await;
    refused(&s, "POST", &set1, Some(&moda), json!({"do": "score", "score": [3, 3]}), 409, "bracket").await;
    let counted = ok(&s, "POST", &set1, Some(&moda), json!({"do": "score", "score": [1, 1]})).await;
    assert_eq!(sets(&counted)[1]["live"]["score"], json!([1, 1]));
    // Nobody reports a game that was not played (one that was quit is reported in
    // `a_set_is_played_in_its_room`).
    refused(&s, "POST", &set1, Some(&bo), json!({"do": "game", "winner": 0}), 403, "not_yours").await;
    assert_eq!(sets(&counted)[1]["live"]["reportable"], false);
    refused(&s, "POST", &set1, Some(&cy), json!({"do": "game", "winner": 0}), 409, "bracket").await;
    refused(&s, "POST", &set1, Some(&cy), json!({"do": "game", "winner": 1}), 409, "bracket").await;
    let reported = ok(&s, "POST", &set1, Some(&moda), report.clone()).await;
    assert_eq!(sets(&reported)[1]["result"], json!({"winner": 0, "score": [3, 1], "how": "played"}));
    assert!(sets(&reported)[1]["endedAt"].as_u64().unwrap() >= sets(&reported)[0]["endedAt"].as_u64().unwrap());
    assert_eq!(sets(&reported)[2]["endedAt"], Value::Null);
    let wrong = json!({"do": "report", "winner": 1, "score": [1, 3]});
    refused(&s, "POST", &set0, Some(&moda), wrong, 409, "bracket").await;

    // The rest is played: slot 0 wins every set, so the grand final needs no second set.
    let mut view = reported;
    for _ in 0..10 {
        let next = sets(&view).as_array().unwrap().iter().find(|set| set["status"] == "ready").cloned();
        let Some(next) = next else { break };
        view = ok(&s, "POST", &format!("{ev}/sets/{}", next["id"]), Some(&moda), report.clone()).await;
    }
    assert_eq!((view["events"][0]["state"].as_str(), view["phase"].as_str()), (Some("complete"), Some("complete")));
    let places = |view: &Value| -> Vec<Value> {
        view["events"][0]["entries"].as_array().unwrap().iter().map(|e| e["place"].clone()).collect()
    };
    // amy lost to cy and then to bo in the losers' bracket; bo lost the grand final.
    assert_eq!(places(&view), [json!(1), json!(3), json!(2)]);
    assert_eq!(sets(&view)[4]["status"], "skipped");

    // A result that was wrong: the grand final is reset, the event runs again, and this time the
    // losers' side wins it, so the second set decides.
    let reset = ok(&s, "POST", &format!("{ev}/sets/3"), Some(&moda), json!({"do": "reset"})).await;
    assert_eq!(
        (reset["events"][0]["state"].as_str(), sets(&reset)[3]["status"].as_str()),
        (Some("running"), Some("ready"))
    );
    assert_eq!(places(&reset)[0], Value::Null);
    let again =
        ok(&s, "POST", &format!("{ev}/sets/3"), Some(&moda), json!({"do": "report", "winner": 1, "score": [1, 3]}))
            .await;
    assert_eq!(
        (again["events"][0]["state"].as_str(), sets(&again)[4]["status"].as_str()),
        (Some("running"), Some("ready"))
    );
    let done = ok(&s, "POST", &format!("{ev}/sets/4"), Some(&moda), report.clone()).await;
    assert_eq!(done["events"][0]["state"], "complete");
    assert_eq!(places(&done), [json!(2), json!(3), json!(1)]);

    // The list: featured is an admin account's choice.
    let featured = format!("/v1/admin/tournaments/{code}/featured");
    refused(&s, "PUT", &featured, Some(&toa), json!({"featured": true}), 403, "not_admin").await;
    ok(&s, "PUT", &featured, Some(&sarah), json!({"featured": true})).await;
    // A second tournament, by a player, taking entries; and one reached by its link only.
    let other = ok(&s, "POST", "/v1/tournaments", Some(&dee), json!({"name": "dee's weekly"})).await;
    let other_code = other["code"].as_str().unwrap().to_string();
    ok(&s, "POST", &format!("/v1/tournaments/{other_code}/state"), Some(&dee), json!({"to": "open"})).await;
    let hidden = ok(&s, "POST", "/v1/tournaments", Some(&dee), json!({"name": "friends only", "listed": false})).await;
    let hidden_code = hidden["code"].as_str().unwrap().to_string();
    ok(&s, "POST", &format!("/v1/tournaments/{hidden_code}/state"), Some(&dee), json!({"to": "open"})).await;
    // Someone in none of them: the featured one, then everyone's.
    let list = ok(&s, "GET", "/v1/tournaments", None, json!({})).await;
    assert_eq!(codes(&list, "mine"), Vec::<String>::new());
    assert_eq!((codes(&list, "featured"), codes(&list, "others")), (vec![code.clone()], vec![other_code.clone()]));
    assert_eq!(
        (list["featured"][0]["phase"].as_str(), list["featured"][0]["by"].as_str()),
        (Some("complete"), Some("toa"))
    );
    assert_eq!(list["featured"][0]["events"][0]["entries"], 3);
    // A player of the featured one has it in their own part, and only there.
    let list = ok(&s, "GET", "/v1/tournaments", Some(&amy), json!({})).await;
    assert_eq!((codes(&list, "mine"), codes(&list, "featured")), (vec![code.clone()], vec![]));
    // One held on another site (`pp-admin tournament promo`): for everyone, under its own name, until
    // its last day is over; the same link again changes it.
    use accounts::tournaments::promos;
    let today = chrono::Utc::now().date_naive();
    let (soon, later) = (today + chrono::Days::new(7), today + chrono::Days::new(8));
    let over = today - chrono::Days::new(3);
    let site = "https://catfight.example/4";
    let gg = "https://start.gg/catfight";
    promos::put(&s.pool, "Catfight 3", gg, over, over, "e2e").await.unwrap();
    let (four, new) = promos::put(&s.pool, "Catfight 4", site, later, later, "e2e").await.unwrap();
    assert!(new);
    for who in [None, Some(amy.as_str())] {
        let list = ok(&s, "GET", "/v1/tournaments", who, json!({})).await;
        assert_eq!(
            list["promoted"],
            json!([{"id": four.id, "name": "Catfight 4", "url": site, "startsOn": later, "endsOn": later}])
        );
    }
    let (_, new) = promos::put(&s.pool, "Catfight 5", gg, soon, later, "e2e").await.unwrap();
    assert!(!new);
    let list = ok(&s, "GET", "/v1/tournaments", None, json!({})).await;
    assert_eq!([&list["promoted"][0]["name"], &list["promoted"][1]["name"]], ["Catfight 5", "Catfight 4"]);
    assert_eq!((&list["promoted"][0]["startsOn"], &list["promoted"][0]["endsOn"]), (&json!(soon), &json!(later)));
    assert!(promos::remove(&s.pool, four.id).await.unwrap().is_some());
    assert!(promos::remove(&s.pool, four.id).await.unwrap().is_none());
    let list = ok(&s, "GET", "/v1/tournaments", None, json!({})).await;
    assert_eq!(list["promoted"].as_array().unwrap().len(), 1);
    // dee runs two: the ones taking entries, newest first. The unlisted one is theirs alone, and
    // opens by its link for anyone. The one whose check-in they missed stays theirs for a week.
    let list = ok(&s, "GET", "/v1/tournaments", Some(&dee), json!({})).await;
    assert_eq!(codes(&list, "mine"), [hidden_code.clone(), other_code.clone(), code.clone()]);
    assert_eq!(codes(&list, "featured"), Vec::<String>::new());
    assert_eq!(ok(&s, "GET", &format!("/v1/tournaments/{hidden_code}"), None, json!({})).await["name"], "friends only");

    // An admin account changes who runs a tournament: amy is made the owner of dee's, dee becomes
    // one of its admins.
    let roles = |view: &Value| -> Vec<(String, String)> {
        let staff = view["staff"].as_array().unwrap().iter();
        staff.map(|m| (m["displayName"].as_str().unwrap().into(), m["role"].as_str().unwrap().into())).collect()
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let owner = format!("/v1/tournaments/{other_code}/staff/{}", amy_json.uid);
    refused(&s, "PUT", &owner, Some(&bo), json!({"role": "owner"}), 403, "not_staff").await;
    let changed = ok(&s, "PUT", &owner, Some(&sarah), json!({"role": "owner"})).await;
    assert_eq!(roles(&changed), [pair("dee", "admin"), pair("amy", "owner")]);
    assert_eq!(changed["staffless"], false);
    refused(&s, "PUT", &owner, Some(&dee), json!({"role": "mod"}), 409, "owner").await;
    let own = format!("/v1/tournaments/{other_code}/staff/{}", dee_json.uid);
    refused(&s, "PUT", &own, Some(&dee), json!({"role": "owner"}), 403, "not_owner").await;
    // The owner passes the torch herself: amy hands it back to dee and is an admin of it again.
    let back = format!("/v1/tournaments/{other_code}/staff/{}", dee_json.uid);
    let handed = ok(&s, "PUT", &back, Some(&amy), json!({"role": "owner"})).await;
    assert_eq!(roles(&handed), [pair("dee", "owner"), pair("amy", "admin")]);
    assert_eq!(handed["you"]["role"], "admin");
    // An owner does not step down any other way.
    refused(&s, "PUT", &back, Some(&dee), json!({"role": "mod"}), 409, "owner").await;
    // A tournament whose only staff is banned runs on, and says that nobody on it can act.
    sqlx::query("UPDATE users SET banned_until = now() + interval '1 day' WHERE email = 'dee@x.test'")
        .execute(&s.pool)
        .await
        .unwrap();
    let orphan = ok(&s, "GET", &format!("/v1/tournaments/{hidden_code}"), None, json!({})).await;
    assert_eq!((orphan["staffless"].as_bool(), orphan["state"].as_str()), (Some(true), Some("open")));
    sqlx::query("UPDATE users SET banned_until = NULL WHERE email = 'dee@x.test'").execute(&s.pool).await.unwrap();
    // An admin account is owner of every tournament.
    let renamed =
        ok(&s, "PUT", &format!("/v1/tournaments/{other_code}"), Some(&sarah), json!({"name": "weekly"})).await;
    assert_eq!((renamed["name"].as_str(), renamed["you"]["role"].as_str()), (Some("weekly"), Some("owner")));

    // The owner takes the mod off the staff, and deletes the tournament.
    ok(&s, "DELETE", &staff_path(&moda_json), Some(&toa), json!({})).await;
    refused(&s, "POST", &format!("{ev}/sets/4"), Some(&moda), json!({"do": "reset"}), 403, "not_staff").await;
    let (status, _) = s.delete(&path, Some(&toa)).await;
    assert_eq!(status, 204);
    refused(&s, "GET", &path, None, json!({}), 404, "no_tournament").await;
    let left: (i64,) = sqlx::query_as("SELECT count(*) FROM tournament_entries WHERE code = $1")
        .bind(&code)
        .fetch_one(&s.pool)
        .await
        .unwrap();
    assert_eq!(left.0, 0);
    s.shutdown().await;
}

/// What a player's launcher tells them, from where they stand: what happened while it was closed too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_player_finds_out_what_they_missed() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    let made = ok(
        &s,
        "POST",
        "/v1/tournaments",
        Some(&toa),
        json!({"name": "news", "events": [{"settings": {"format": {"type": "single-elimination", "thirdPlace": false}}},
                                          {"settings": {"players": 2}}]}),
    )
    .await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "open"})).await;
    let doubles = |who: &UserJson| format!("{path}/events/2/players/{}", who.uid);

    // Doubles: bo asks amy, whose list says so; they are a team; bo leaves, and amy is told and is alone.
    ok(&s, "POST", &doubles(&bo_json), Some(&bo), json!({"do": "enter", "partner": amy_json.uid})).await;
    let asked = standing(&s, &amy, &code, 1).await;
    assert_eq!(asked["askedBy"], json!([{"uid": bo_json.uid, "displayName": "bo"}]));
    ok(&s, "POST", &doubles(&amy_json), Some(&amy), json!({"do": "enter", "partner": bo_json.uid})).await;
    let teamed = standing(&s, &bo, &code, 1).await["note"].clone();
    assert_eq!((&teamed["what"], &teamed["from"]), (&json!("teamed"), &json!(amy_json.uid)));
    assert_eq!(standing(&s, &amy, &code, 1).await["note"], Value::Null);
    let mut amys = Launcher::connect(&s, &amy, &amy_json).await;
    ok(&s, "POST", &doubles(&bo_json), Some(&bo), json!({"do": "leave"})).await;
    let told = amys.told("partner-left").await.expect("amy is told");
    assert_eq!((told["fromName"].as_str(), told["event"].as_i64()), (Some("bo"), Some(2)));
    let left = standing(&s, &amy, &code, 1).await["note"].clone();
    assert_eq!((&left["what"], &left["fromName"]), (&json!("partner-left"), &json!("bo")));
    assert_eq!(standing(&s, &bo, &code, 1).await["note"], Value::Null);

    // cy is made staff: told, and in the list while it is new.
    let mut cys = Launcher::connect(&s, &cy, &cy_json).await;
    ok(&s, "PUT", &format!("{path}/staff/{}", cy_json.uid), Some(&toa), json!({"role": "mod"})).await;
    assert!(cys.told("staff").await.is_some());
    let mine = |list: Value| list["mine"][0].clone();
    let list = mine(ok(&s, "GET", "/v1/tournaments", Some(&cy), json!({})).await);
    assert_eq!((list["role"].as_str(), list["newStaff"].as_bool()), (Some("mod"), Some(true)));
    let list = mine(ok(&s, "GET", "/v1/tournaments", Some(&toa), json!({})).await);
    assert_eq!((list["role"].as_str(), list["newStaff"].as_bool()), (Some("owner"), Some(false)));

    // Singles: check-in, and cy (entered by staff) misses it.
    ok(&s, "POST", &format!("{path}/events/1/players/{}", cy_json.uid), Some(&toa), json!({"do": "enter"})).await;
    assert_eq!(standing(&s, &cy, &code, 0).await["note"]["what"], "entered");
    for (session, who) in [(&amy, &amy_json), (&bo, &bo_json)] {
        act(&s, &code, 1, session, who, json!({"do": "enter"})).await;
    }
    let ev = format!("{path}/events/1");
    ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "check-in"})).await;
    assert_eq!(standing(&s, &cy, &code, 0).await["checkedIn"], false);
    for (session, who) in [(&amy, &amy_json), (&bo, &bo_json)] {
        act(&s, &code, 1, session, who, json!({"do": "check-in"})).await;
    }
    ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!(standing(&s, &cy, &code, 0).await["note"]["what"], "missed-check-in");

    // The final is called; called again, and let go from a hold, its players are told each time.
    let mut amys = Launcher::connect(&s, &amy, &amy_json).await;
    let set = format!("{ev}/sets/0");
    let called_at = |view: &Value| view["events"][0]["bracket"]["sets"][0]["live"]["calledAt"].as_u64().unwrap();
    let first = called_at(&ok(&s, "GET", &path, Some(&amy), json!({})).await);
    let again = called_at(&ok(&s, "POST", &set, Some(&toa), json!({"do": "call"})).await);
    assert!(again > first);
    assert_eq!(amys.told("called").await.expect("called again")["set"], 0);
    ok(&s, "POST", &set, Some(&toa), json!({"do": "hold"})).await;
    assert_eq!(amys.told("called").await.expect("held: their launchers show it")["set"], 0);
    let released = called_at(&ok(&s, "POST", &set, Some(&toa), json!({"do": "release"})).await);
    assert!(released > again);
    assert_eq!(amys.told("called").await.expect("released")["set"], 0);

    // bo is disqualified: nothing is next for them, and the event is over, with everyone's place.
    let bo_event = format!("{ev}/players/{}", bo_json.uid);
    ok(&s, "POST", &bo_event, Some(&toa), json!({"do": "disqualify"})).await;
    let bos = standing(&s, &bo, &code, 0).await;
    assert_eq!((bos["out"].as_bool(), bos["place"].as_i64()), (Some(true), Some(2)));
    assert_eq!(ok(&s, "GET", &path, Some(&bo), json!({})).await["events"][0]["you"]["next"], Value::Null);
    let amys = standing(&s, &amy, &code, 0).await;
    assert_eq!((amys["out"].as_bool(), amys["place"].as_i64()), (Some(false), Some(1)));
    // A week later none of it is news, and the tournament cy was taken out of is no more theirs than anyone's (but
    // for the staff they are on).
    for sql in [
        "UPDATE tournament_events SET completed_at = now() - interval '8 days' WHERE completed_at IS NOT NULL",
        "UPDATE tournament_notes SET at = now() - interval '8 days'",
        "DELETE FROM tournament_staff WHERE role = 'mod'",
    ] {
        sqlx::query(sql).execute(&s.pool).await.unwrap();
    }
    assert_eq!(standing(&s, &amy, &code, 0).await, Value::Null);
    let list = ok(&s, "GET", "/v1/tournaments", Some(&cy), json!({})).await;
    assert_eq!(list["mine"], json!([]));
    s.shutdown().await;
}

/// A published tournament with one singles event taking entries, and the players entered.
async fn open_singles(s: &Stack, toa: &str, name: &str, settings: Value, players: &[(String, UserJson)]) -> String {
    let made =
        ok(s, "POST", "/v1/tournaments", Some(toa), json!({"name": name, "events": [{"settings": settings}]})).await;
    let code = made["code"].as_str().unwrap().to_string();
    ok(s, "POST", &format!("/v1/tournaments/{code}/state"), Some(toa), json!({"to": "open"})).await;
    for (session, who) in players {
        act(s, &code, 1, session, who, json!({"do": "enter"})).await;
    }
    code
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_absent_player_forfeits_by_the_clock() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    // The API takes 30 s at least: a test's 3 s go in beside it.
    let settings = json!({"absenceSeconds": 30, "absenceForfeits": true});
    let code = open_singles(&s, &toa, "clock", settings, &[amy.clone(), bo.clone()]).await;
    let path = format!("/v1/tournaments/{code}");
    let ev = format!("{path}/events/1");
    refused(&s, "PUT", &ev, Some(&toa), json!({"settings": {"absenceSeconds": 3}}), 400, "invalid").await;
    sqlx::query("UPDATE tournament_events SET settings = jsonb_set(settings, '{absenceSeconds}', '3') WHERE code = $1")
        .bind(&code)
        .execute(&s.pool)
        .await
        .unwrap();
    let started = ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "running"})).await;
    let bo_entry = entry_of(&started, 0, "bo");
    let entries = started["events"][0]["bracket"]["sets"][0]["entries"].clone();
    let bo_slot = entries.as_array().unwrap().iter().position(|entry| entry == &bo_entry).unwrap();

    // bo answers after 2 s, which starts a new clock for them; amy never does.
    tokio::time::sleep(Duration::from_millis(2000)).await;
    let answered = ok(&s, "POST", &format!("{ev}/sets/0"), Some(&bo.0), json!({"do": "answer"})).await;
    assert_eq!(answered["events"][0]["bracket"]["sets"][0]["result"], Value::Null);
    // Past amy's 3 s and inside bo's: reading the tournament finds the set forfeited by amy.
    tokio::time::sleep(Duration::from_millis(1600)).await;
    let view = ok(&s, "GET", &path, None, json!({})).await;
    let sets = &view["events"][0]["bracket"]["sets"];
    assert_eq!(sets[0]["result"], json!({"winner": bo_slot, "score": [0, 0], "how": "forfeit"}));
    assert_eq!(view["events"][0]["state"], "running");
    // The grand final between the same two was called at that moment.
    assert_eq!(sets[1]["status"], "ready");
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_banned_account_is_out_of_its_tournaments() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = Vec::new();
    for name in ["amy", "bo", "cy"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    // One tournament being played and one still taking entries, bo in both.
    let playing = open_singles(&s, &toa, "playing", json!({}), &players).await;
    let open = open_singles(&s, &toa, "open", json!({}), &players).await;
    let playing = format!("/v1/tournaments/{playing}");
    let open = format!("/v1/tournaments/{open}");
    let started = ok(&s, "POST", &format!("{playing}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    // amy, bo, cy are seeds 1, 2, 3: bo plays cy in set 0.
    let set0 = started["events"][0]["bracket"]["sets"][0]["entries"].clone();
    assert_eq!(set0, json!([entry_of(&started, 0, "bo"), entry_of(&started, 0, "cy")]));

    // bo is banned, as pp-admin does it: the database only.
    sqlx::query("UPDATE users SET banned_until = now() + interval '1 day' WHERE email = 'bo@x.test'")
        .execute(&s.pool)
        .await
        .unwrap();
    let mut view = Value::Null;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        view = ok(&s, "GET", &playing, None, json!({})).await;
        if view["events"][0]["bracket"]["sets"][0]["result"] != Value::Null {
            break;
        }
    }
    // Disqualified from the one being played: the set they were in is cy's by forfeit.
    let result = &view["events"][0]["bracket"]["sets"][0]["result"];
    assert_eq!(result, &json!({"winner": 1, "score": [0, 0], "how": "forfeit"}));
    let out: Vec<bool> =
        view["events"][0]["entries"].as_array().unwrap().iter().map(|e| e["out"].as_bool().unwrap()).collect();
    assert_eq!(out, [false, true, false]);
    // And off the entries of the one that has not started (the same sweep's, a moment later).
    let mut left = Vec::new();
    for _ in 0..20 {
        left = sides(&ok(&s, "GET", &open, None, json!({})).await, 0);
        if left.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(left, [["amy"], ["cy"]]);
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_doubles_event_beside_a_singles_one() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut people = std::collections::HashMap::new();
    for name in ["amy", "bo", "cy", "dee", "eve", "fay", "gus", "hal", "ivy", "jo"] {
        people.insert(name, s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let session = |name: &str| people[name].0.clone();
    let json_of = |name: &str| people[name].1.clone();
    let uid = |name: &str| people[name].1.uid.clone();

    // A tournament with a singles and a doubles event.
    let events = json!([{}, {"settings": {"players": 2}}, {"name": "Crews", "settings": {"players": 2}}]);
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "Catfight 3", "events": events})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    let names: Vec<&str> = made["events"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Singles", "Doubles", "Crews"]);
    // Events come and go while they have not started; a tournament keeps one.
    let fewer = ok(&s, "DELETE", &format!("{path}/events/3"), Some(&toa), json!({})).await;
    assert_eq!(fewer["events"].as_array().unwrap().len(), 2);
    refused(&s, "DELETE", &format!("{path}/events/3"), Some(&toa), json!({}), 404, "no_event").await;
    let (status, more) = s.post(&format!("{path}/events"), Some(&toa), json!({"name": "Side bracket"})).await;
    assert_eq!(
        (status, more["events"][2]["event"].as_i64(), more["events"][2]["name"].as_str()),
        (201, Some(3), Some("Side bracket"))
    );
    ok(&s, "DELETE", &format!("{path}/events/3"), Some(&toa), json!({})).await;
    refused(&s, "POST", &format!("{path}/events"), Some(&session("amy")), json!({}), 403, "not_staff").await;
    ok(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "open"})).await;

    // Doubles: a player is entered as one person, and asks a partner, who accepts by asking back.
    let me = |name: &str| format!("{path}/events/2/players/{}", uid(name));
    let alone = act(&s, &code, 2, &session("amy"), &json_of("amy"), json!({"do": "enter"})).await;
    assert_eq!(
        (sides(&alone, 1), alone["events"][1]["entries"][0]["whole"].as_bool()),
        (vec![vec!["amy".to_string()]], Some(false))
    );
    let own = json!({"do": "enter", "partner": uid("amy")});
    refused(&s, "POST", &me("amy"), Some(&session("amy")), own, 400, "invalid").await;
    // By connect code, as a player types it.
    let bo_code = json_of("bo").connect_code.clone();
    let asked = act(&s, &code, 2, &session("amy"), &json_of("amy"), json!({"do": "enter", "partner": bo_code})).await;
    assert_eq!(sides(&asked, 1), [["amy"]]);
    assert_eq!(asked["events"][1]["you"]["asking"], json!([uid("bo")]));
    // Several players can ask the same one: cy asks bo too, and is entered alone meanwhile.
    act(&s, &code, 2, &session("cy"), &json_of("cy"), json!({"do": "enter", "partner": uid("bo")})).await;
    // bo sees who asked, without being entered, and the tournament is in their own part of the list.
    let theirs = ok(&s, "GET", &path, Some(&session("bo")), json!({})).await;
    let you = &theirs["events"][1]["you"];
    assert_eq!((&you["entry"], &you["askedBy"]), (&Value::Null, &json!([uid("amy"), uid("cy")])));
    assert_eq!(
        codes(&ok(&s, "GET", "/v1/tournaments", Some(&session("bo")), json!({})).await, "mine"),
        vec![code.clone()]
    );
    // Nobody else sees who asked whom.
    assert_eq!(ok(&s, "GET", &path, Some(&session("dee")), json!({})).await["events"][1]["you"]["askedBy"], json!([]));
    // bo accepts amy by naming her back: a team, and what cy asked is over.
    let team = act(&s, &code, 2, &session("bo"), &json_of("bo"), json!({"do": "enter", "partner": uid("amy")})).await;
    assert_eq!(sides(&team, 1), [vec!["amy", "bo"], vec!["cy"]]);
    assert_eq!(
        (team["events"][1]["entries"][0]["whole"].as_bool(), &team["events"][1]["you"]["askedBy"]),
        (Some(true), &json!([]))
    );
    assert_eq!(ok(&s, "GET", &path, Some(&session("cy")), json!({})).await["events"][1]["you"]["asking"], json!([]));
    // A player in a team is asked by nobody and asks nobody.
    let with_bo = json!({"do": "enter", "partner": uid("bo")});
    refused(&s, "POST", &me("cy"), Some(&session("cy")), with_bo, 409, "partner_taken").await;
    let with_cy = json!({"do": "enter", "partner": uid("cy")});
    refused(&s, "POST", &me("amy"), Some(&session("amy")), with_cy, 409, "entered").await;
    // dee asks cy, cy names dee back: dee's own entry goes into cy's.
    act(&s, &code, 2, &session("dee"), &json_of("dee"), json!({"do": "enter", "partner": uid("cy")})).await;
    let both = act(&s, &code, 2, &session("cy"), &json_of("cy"), json!({"do": "enter", "partner": uid("dee")})).await;
    assert_eq!(sides(&both, 1), [["amy", "bo"], ["cy", "dee"]]);
    // fay turns eve down: eve stays entered, alone, asking nobody.
    act(&s, &code, 2, &session("eve"), &json_of("eve"), json!({"do": "enter", "partner": uid("fay")})).await;
    let turned_down = json!({"do": "decline", "partner": uid("eve")});
    ok(&s, "POST", &me("fay"), Some(&session("fay")), turned_down).await;
    let declined = ok(&s, "GET", &path, Some(&session("eve")), json!({})).await;
    assert_eq!(sides(&declined, 1), [vec!["amy", "bo"], vec!["cy", "dee"], vec!["eve"]]);
    assert_eq!(declined["events"][1]["you"]["asking"], json!([]));
    // Staff pair players: two who are not entered, and two who are entered alone.
    let by_staff = format!("{path}/events/2/players/{}", uid("gus"));
    let entered = ok(&s, "POST", &by_staff, Some(&toa), json!({"do": "enter", "partner": uid("hal")})).await;
    assert_eq!(sides(&entered, 1)[3], ["gus", "hal"]);
    act(&s, &code, 2, &session("fay"), &json_of("fay"), json!({"do": "enter"})).await;
    let paired = ok(&s, "POST", &me("eve"), Some(&toa), json!({"do": "enter", "partner": uid("fay")})).await;
    assert_eq!(sides(&paired, 1), [["amy", "bo"], ["cy", "dee"], ["eve", "fay"], ["gus", "hal"]]);
    // ivy is entered alone, and finds no partner.
    act(&s, &code, 2, &session("ivy"), &json_of("ivy"), json!({"do": "enter"})).await;
    // amy plays singles too: a player is in as many of a tournament's events as they enter.
    let two = act(&s, &code, 1, &session("amy"), &json_of("amy"), json!({"do": "enter"})).await;
    assert_eq!((sides(&two, 0), sides(&two, 1).len()), (vec![vec!["amy".to_string()]], 5));

    // Check-in is the event's, and each member's own: a team is checked in when both are.
    let ev = format!("{path}/events/2");
    ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "check-in"})).await;
    refused(
        &s,
        "POST",
        &format!("{path}/events/1/players/{}", uid("amy")),
        Some(&session("amy")),
        json!({"do": "check-in"}),
        409,
        "state",
    )
    .await;
    let half = act(&s, &code, 2, &session("amy"), &json_of("amy"), json!({"do": "check-in"})).await;
    assert_eq!(
        (half["events"][1]["you"]["checkedIn"].as_bool(), half["events"][1]["entries"][0]["checkedIn"].as_bool()),
        (Some(true), Some(false))
    );
    let whole = act(&s, &code, 2, &session("bo"), &json_of("bo"), json!({"do": "check-in"})).await;
    assert_eq!(whole["events"][1]["entries"][0]["checkedIn"], true);
    // eve checks in and fay does not; ivy checks in, alone.
    for name in ["cy", "dee", "gus", "hal", "eve", "ivy"] {
        act(&s, &code, 2, &session(name), &json_of(name), json!({"do": "check-in"})).await;
    }
    // The start: eve and fay are dropped (fay did not check in), and so is ivy (no partner). Three
    // teams, seeded in the order they entered.
    let started = ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!(sides(&started, 1), [["amy", "bo"], ["cy", "dee"], ["gus", "hal"]]);
    // Whoever it took out finds why, whenever their launcher is next open: in the list, where the tournament
    // stays theirs, and on its page.
    for (name, what, from) in [
        ("fay", "missed-check-in", Value::Null),
        ("eve", "partner-missed-check-in", json!("fay")),
        ("ivy", "no-partner", Value::Null),
    ] {
        let you = standing(&s, &session(name), &code, 1).await;
        assert_eq!((you["entered"].as_bool(), &you["note"]["what"]), (Some(false), &json!(what)), "{name}");
        assert_eq!(you["note"]["fromName"], from, "{name}");
        let page = ok(&s, "GET", &path, Some(&session(name)), json!({})).await;
        assert_eq!(page["events"][1]["you"]["note"]["what"], what, "{name}");
    }
    let playing = standing(&s, &session("amy"), &code, 1).await;
    assert_eq!((playing["entered"].as_bool(), &playing["note"]["what"]), (Some(true), &json!("teamed")));
    assert_eq!(
        (started["events"][0]["state"].as_str(), started["phase"].as_str()),
        (Some("registration"), Some("running"))
    );
    refused(&s, "DELETE", &ev, Some(&toa), json!({}), 409, "state").await;
    let sets = |view: &Value| view["events"][1]["bracket"]["sets"].clone();
    let (cy_dee, gus_hal) = (entry_of(&started, 1, "cy"), entry_of(&started, 1, "gus"));
    assert_eq!(sets(&started)[0]["entries"], json!([cy_dee, gus_hal]));

    // Either teammate speaks for the team; a team that is not in the set does not.
    let set0 = format!("{ev}/sets/0");
    refused(&s, "POST", &set0, Some(&session("amy")), json!({"do": "answer"}), 403, "not_yours").await;
    let answered = ok(&s, "POST", &set0, Some(&session("dee")), json!({"do": "answer"})).await;
    assert_eq!(sets(&answered)[0]["live"]["players"][0]["owed"], "ready");
    let theirs = ok(&s, "GET", &path, Some(&session("cy")), json!({})).await;
    let set = &theirs["events"][1]["you"]["set"];
    assert_eq!((set["id"].as_u64(), set["slot"].as_u64()), (Some(0), Some(0)));

    // hal cannot make it: staff put ivy in their place, in the middle of the event. ivy speaks for
    // the team from then on, hal does not.
    let sub = format!("{ev}/players/{}", uid("ivy"));
    refused(&s, "POST", &sub, Some(&session("gus")), json!({"do": "substitute", "for": uid("hal")}), 403, "not_staff")
        .await;
    refused(&s, "POST", &sub, Some(&toa), json!({"do": "substitute", "for": uid("jo")}), 404, "no_entrant").await;
    let taken = format!("{ev}/players/{}", uid("amy"));
    refused(&s, "POST", &taken, Some(&toa), json!({"do": "substitute", "for": uid("hal")}), 409, "entered").await;
    let swapped = ok(&s, "POST", &sub, Some(&toa), json!({"do": "substitute", "for": uid("hal")})).await;
    assert_eq!(sides(&swapped, 1)[2], ["gus", "ivy"]);
    for (name, what, from) in
        [("hal", "removed", Value::Null), ("ivy", "entered", Value::Null), ("gus", "teamed", json!("ivy"))]
    {
        let you = standing(&s, &session(name), &code, 1).await;
        assert_eq!((&you["note"]["what"], &you["note"]["fromName"]), (&json!(what), &from), "{name}");
    }
    ok(&s, "POST", &set0, Some(&session("ivy")), json!({"do": "answer"})).await;
    refused(&s, "POST", &set0, Some(&session("hal")), json!({"do": "answer"}), 403, "not_yours").await;

    // dee is banned: their team is out within the ticker's 5 s, and the set is the other team's.
    sqlx::query("UPDATE users SET banned_until = now() + interval '1 day' WHERE email = 'dee@x.test'")
        .execute(&s.pool)
        .await
        .unwrap();
    let mut view = Value::Null;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        view = ok(&s, "GET", &path, None, json!({})).await;
        if sets(&view)[0]["result"] != Value::Null {
            break;
        }
    }
    assert_eq!(sets(&view)[0]["result"], json!({"winner": 1, "score": [0, 0], "how": "forfeit"}));
    assert_eq!(view["events"][1]["entries"][1]["out"], true);
    // Staff put jo in dee's place, the team back in, and the forfeited set back: it is cy and jo's to play.
    let jo = format!("{ev}/players/{}", uid("jo"));
    ok(&s, "POST", &jo, Some(&toa), json!({"do": "substitute", "for": uid("dee")})).await;
    ok(&s, "POST", &jo, Some(&toa), json!({"do": "reinstate"})).await;
    let back = ok(&s, "POST", &set0, Some(&toa), json!({"do": "reset"})).await;
    assert_eq!(
        (sets(&back)[0]["status"].as_str(), back["events"][1]["entries"][1]["out"].as_bool()),
        (Some("ready"), Some(false))
    );
    assert_eq!(sides(&back, 1)[1], ["cy", "jo"]);
    // The ticker leaves them in: nobody on the team is banned any more.
    tokio::time::sleep(Duration::from_millis(5500)).await;
    let later = ok(&s, "POST", &set0, Some(&session("jo")), json!({"do": "answer"})).await;
    assert_eq!(
        (sets(&later)[0]["result"].clone(), later["events"][1]["entries"][1]["out"].as_bool()),
        (Value::Null, Some(false))
    );

    // The event is played to its end by staff's results; the singles event beside it is untouched.
    let mut view = later;
    for _ in 0..10 {
        let next = sets(&view).as_array().unwrap().iter().find(|set| set["status"] == "ready").cloned();
        let Some(next) = next else { break };
        let report = json!({"do": "report", "winner": 0, "score": [3, 0]});
        view = ok(&s, "POST", &format!("{ev}/sets/{}", next["id"]), Some(&toa), report).await;
    }
    assert_eq!(
        (view["events"][1]["state"].as_str(), view["events"][0]["state"].as_str()),
        (Some("complete"), Some("registration"))
    );
    assert_eq!(view["phase"], "registration");
    let places: Vec<i64> =
        view["events"][1]["entries"].as_array().unwrap().iter().map(|e| e["place"].as_i64().unwrap()).collect();
    assert_eq!(places.iter().copied().collect::<std::collections::BTreeSet<_>>(), [1, 2, 3].into());
    s.shutdown().await;
}

/// A launcher's social stream, where a tournament tells its players and staff what happens.
struct Launcher {
    resp: reqwest::Response,
    buf: String,
}

impl Launcher {
    async fn connect(stack: &Stack, session: &str, user: &UserJson) -> Launcher {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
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

    /// The next event about a tournament within a few seconds.
    async fn tournament(&mut self) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
                match serde_json::from_str::<Value>(&data) {
                    Ok(event) if event["type"] == "tournament" => return Some(event),
                    _ => continue,
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.ok()?.ok()??;
            self.buf.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    /// The next event about a tournament with that `change`, past any others.
    async fn told(&mut self, change: &str) -> Option<Value> {
        loop {
            let event = self.tournament().await?;
            if event["change"] == change {
                return Some(event);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tournaments_chat() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (sarah, _) = s.create_player("sarah@x.test", "sarah", "sara").await;
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let (moda, moda_json) = s.create_player("moda@x.test", "moda", "moda").await;
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    make_admin(&s, "sarah@x.test").await;
    let players = [(amy.clone(), amy_json.clone()), (bo.clone(), bo_json.clone())];
    let code = open_singles(&s, &toa, "chatty", json!({}), &players).await;
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "PUT", &format!("{path}/staff/{}", moda_json.uid), Some(&toa), json!({"role": "mod"})).await;
    let chat = format!("{path}/chat");
    let texts = |view: &Value| -> Vec<String> {
        view["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string()).collect()
    };

    // The room: anyone reads it; its entrants and staff write in it.
    assert_eq!(ok(&s, "GET", &chat, None, json!({})).await, json!({"messages": [], "pinned": []}));
    refused(&s, "POST", &chat, None, json!({"text": "hi"}), 401, "unauthorized").await;
    refused(&s, "POST", &chat, Some(&cy), json!({"text": "hi"}), 403, "not_entered").await;
    refused(&s, "POST", &chat, Some(&amy), json!({"text": "  \u{200b} "}), 400, "invalid").await;
    // amy's launcher is open: she hears what the others say as they say it.
    let mut amys = Launcher::connect(&s, &amy, &amy_json).await;
    let first = ok(&s, "POST", &chat, Some(&amy), json!({"text": "  good   luck all "})).await;
    assert_eq!(
        (first["text"].as_str(), first["from"]["displayName"].as_str(), &first["from"]["role"]),
        (Some("good luck all"), Some("amy"), &Value::Null)
    );
    let long = ok(&s, "POST", &chat, Some(&bo), json!({"text": "a".repeat(150)})).await;
    assert_eq!(long["text"].as_str().unwrap().len(), 100);
    let heard = amys.tournament().await.expect("bo's line on amy's stream");
    assert_eq!(
        (heard["change"].as_str(), heard["code"].as_str(), &heard["thread"]),
        (Some("chat"), Some(code.as_str()), &Value::Null)
    );
    assert_eq!(heard["message"]["id"], long["id"]);
    let rules = ok(&s, "POST", &chat, Some(&toa), json!({"text": "Top 8 is on stream."})).await;
    assert_eq!(rules["from"]["role"], "owner");
    assert_eq!(amys.tournament().await.unwrap()["message"]["id"], rules["id"]);
    // sarah, an admin account, writes anywhere.
    ok(&s, "POST", &chat, Some(&sarah), json!({"text": "hello from the admins"})).await;
    assert_eq!(amys.tournament().await.unwrap()["message"]["text"], "hello from the admins");
    let read = ok(&s, "GET", &chat, None, json!({})).await;
    assert_eq!(texts(&read).len(), 4);
    assert_eq!((texts(&read)[0].as_str(), texts(&read)[2].as_str()), ("good luck all", "Top 8 is on stream."));
    // Older lines by page.
    let older = ok(&s, "GET", &format!("{chat}?before={}", long["id"]), None, json!({})).await;
    assert_eq!(texts(&older), ["good luck all"]);

    // Staff pin a line to the top and take lines out; a player takes out their own.
    let line = |m: &Value| format!("{chat}/{}", m["id"]);
    refused(&s, "PUT", &line(&rules), Some(&amy), json!({"pinned": true}), 403, "not_staff").await;
    ok(&s, "PUT", &line(&rules), Some(&moda), json!({"pinned": true})).await;
    let pinned = ok(&s, "GET", &chat, Some(&cy), json!({})).await;
    assert_eq!(
        (pinned["pinned"][0]["text"].as_str(), pinned["messages"][2]["pinned"].as_bool()),
        (Some("Top 8 is on stream."), Some(true))
    );
    refused(&s, "DELETE", &line(&rules), Some(&bo), json!({}), 404, "not_found").await;
    let (status, _) = s.delete(&line(&first), Some(&amy)).await;
    assert_eq!(status, 204);
    let (status, _) = s.delete(&line(&long), Some(&moda)).await;
    assert_eq!(status, 204);
    // Their launchers take the lines out as it happens.
    for gone in [&first, &long] {
        let heard = amys.tournament().await.expect("a line taken down, on amy's stream");
        assert_eq!((heard["chat"].as_str(), &heard["removed"]), (Some("room"), &gone["id"]));
    }
    assert_eq!(texts(&ok(&s, "GET", &chat, None, json!({})).await), ["Top 8 is on stream.", "hello from the admins"]);

    // A muted account's lines are theirs alone.
    sqlx::query("UPDATE users SET chat_muted_at = now() WHERE email = 'bo@x.test'").execute(&s.pool).await.unwrap();
    ok(&s, "POST", &chat, Some(&bo), json!({"text": "can anyone hear me"})).await;
    assert_eq!(texts(&ok(&s, "GET", &chat, Some(&amy), json!({})).await).len(), 2);
    assert_eq!(texts(&ok(&s, "GET", &chat, Some(&bo), json!({})).await)[2], "can anyone hear me");

    // A player's thread with the staff: the player and every member of the staff, nobody else.
    let thread = |who: &UserJson| format!("{path}/threads/{}", who.uid);
    let about = json!({"text": "bo quit game 2 at the last stock", "event": 1, "set": 0});
    let asked = ok(&s, "POST", &thread(&amy_json), Some(&amy), about).await;
    assert_eq!((asked["event"].as_i64(), asked["set"].as_i64()), (Some(1), Some(0)));
    let half = json!({"text": "which set", "set": 0});
    refused(&s, "POST", &thread(&amy_json), Some(&amy), half, 400, "invalid").await;
    let nowhere = json!({"text": "which set", "event": 9, "set": 0});
    refused(&s, "POST", &thread(&amy_json), Some(&amy), nowhere, 404, "no_event").await;
    refused(&s, "GET", &thread(&amy_json), Some(&bo), json!({}), 403, "not_yours").await;
    refused(&s, "POST", &thread(&amy_json), Some(&bo), json!({"text": "not true"}), 403, "not_yours").await;
    // Someone who has not entered asks the staff too.
    ok(&s, "POST", &thread(&cy_json), Some(&cy), json!({"text": "can i still enter?"})).await;
    // The staff see who wrote, the latest first, and answer; the player hears the answer.
    refused(&s, "GET", &format!("{path}/threads"), Some(&amy), json!({}), 403, "not_staff").await;
    let threads = ok(&s, "GET", &format!("{path}/threads"), Some(&moda), json!({})).await;
    let who: Vec<(&str, &str)> = threads["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["displayName"].as_str().unwrap(), t["last"]["text"].as_str().unwrap()))
        .collect();
    assert_eq!(who, [("cy", "can i still enter?"), ("amy", "bo quit game 2 at the last stock")]);
    let reply = ok(&s, "POST", &thread(&amy_json), Some(&moda), json!({"text": "looking at it"})).await;
    let heard = amys.tournament().await.expect("the staff's answer on amy's stream");
    assert_eq!((heard["thread"].as_str(), &heard["message"]["id"]), (Some(amy_json.uid.as_str()), &reply["id"]));
    let both = ok(&s, "GET", &thread(&amy_json), Some(&amy), json!({})).await;
    assert_eq!(texts(&both), ["bo quit game 2 at the last stock", "looking at it"]);
    assert_eq!(both["messages"][1]["from"]["role"], "mod");
    // An admin account reads every tournament's threads.
    let all = ok(&s, "GET", &format!("{path}/threads"), Some(&sarah), json!({})).await;
    assert_eq!(all["threads"].as_array().unwrap().len(), 2);
    assert_eq!(texts(&ok(&s, "GET", &thread(&cy_json), Some(&sarah), json!({})).await), ["can i still enter?"]);

    // The start is told to the players of the sets it calls.
    ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    let called = amys.tournament().await.expect("amy is called");
    assert_eq!(
        (called["change"].as_str(), called["event"].as_i64(), called["set"].as_i64()),
        (Some("called"), Some(1), Some(0))
    );

    // Lines are kept a year.
    sqlx::query("UPDATE tournament_messages SET created_at = now() - interval '366 days' WHERE body = 'looking at it'")
        .execute(&s.pool)
        .await
        .unwrap();
    assert_eq!(accounts::tournaments::chat::sweep_old(&s.pool).await.ok(), Some(1));
    assert_eq!(
        texts(&ok(&s, "GET", &thread(&amy_json), Some(&amy), json!({})).await),
        ["bo quit game 2 at the last stock"]
    );
    s.shutdown().await;
}

// ---- a set's room (`accounts/src/tournaments/set_rooms.rs`, mm's rooms)

const WAIT: Duration = Duration::from_secs(5);

/// A game that is running and logged in.
fn online(s: &Stack, user: &UserJson) -> mmclient::room::OnlineClient {
    let (client, _) = mmclient::room::OnlineClient::connect(s.mm_addr, &e2e::creds(user), "0.1.0").expect("connect");
    client
}

/// The tournament as `session` sees it, read until `pred` holds (accounts looks at the sets' rooms
/// once a second, and mm publishes twice a second).
async fn view_until(s: &Stack, path: &str, session: Option<&str>, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let view = ok(s, "GET", path, session, json!({})).await;
        if pred(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "the tournament never got there: {}",
            view["events"][0]["bracket"]["sets"][0]
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Both games send their room ticket, as they do when the room starts.
async fn tickets(s: &Stack, players: [&UserJson; 2], room: &str) {
    let sent: Vec<_> = players
        .into_iter()
        .map(|user| {
            let (server, creds, room) = (s.mm_addr, e2e::creds(user), room.to_string());
            tokio::task::spawn_blocking(move || mmclient::room::room_ticket(server, creds, &room))
        })
        .collect();
    for ticket in sent {
        let result = ticket.await.unwrap().unwrap();
        assert_eq!(result.status, mmclient::Status::Matched, "{result:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_is_played_in_its_room() {
    use common::rooms::RoomRequest;
    let ready = RoomRequest::Ready { ready: true, character: Some(7), costume: Some(0), skin: None, stocks: None, hp: None };
    // Rooms play with Direct's ruleset (its stage list goes with the game).
    let engine =
        mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let s = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    // One set, best of 3, started held (as for a stream).
    let settings = json!({"format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3, "finalsFrom": 0});
    let code = open_singles(&s, &toa, "rooms", settings, &[amy.clone(), bo.clone()]).await;
    let path = format!("/v1/tournaments/{code}");
    let set0 = format!("{path}/events/1/sets/0");
    let started = ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!(started["events"][0]["bracket"]["sets"].as_array().unwrap().len(), 1);
    ok(&s, "POST", &set0, Some(&toa), json!({"do": "hold"})).await;

    // mm makes the set's room: its code is in the view of its two players, and of nobody else.
    let mine = |view: &Value| view["events"][0]["you"]["set"]["room"].as_str().map(str::to_string);
    let room = mine(&view_until(&s, &path, Some(&amy.0), |view| mine(view).is_some()).await).unwrap();
    let live = |view: &Value| view["events"][0]["bracket"]["sets"][0]["live"].clone();
    assert_eq!(mine(&ok(&s, "GET", &path, Some(&bo.0), json!({})).await), Some(room.clone()));
    for other in [Some(cy.as_str()), Some(toa.as_str()), None] {
        let view = ok(&s, "GET", &path, other, json!({})).await;
        assert!(!view.to_string().contains(&room), "the room's code is its players' only");
    }
    // The list of rooms stays as it was: nothing of the tournament's in it.
    let rooms = ok(&s, "GET", "/v1/rooms", Some(&cy), json!({})).await;
    assert!(rooms.get("tournamentRooms").is_none() && rooms["rooms"].as_array().unwrap().is_empty(), "{rooms}");

    // Only its players get in, each in their own slot; it says what it is.
    let (mut a, mut b, mut c) = (online(&s, &amy.1), online(&s, &bo.1), online(&s, &cy_json));
    c.send(&RoomRequest::Join { code: room.clone() });
    let no_room = c.wait_for(WAIT, |m| m["type"] == "room-error").unwrap();
    assert_eq!(no_room["error"], mm::messages::ROOM_NOT_FOUND);
    c.close();
    b.send(&RoomRequest::Join { code: room.clone() });
    let state = b.wait_for(WAIT, |m| m["type"] == "room-state").unwrap();
    assert_eq!(
        (state["you"].as_u64(), state["host"].as_u64(), state["kind"].as_str()),
        (Some(2), Some(2), Some("tournament"))
    );
    assert_eq!(
        (state["ruleset"]["name"].as_str(), state["ruleset"]["bestOf"].as_u64()),
        (Some("Tournament Ruleset"), Some(3))
    );
    a.send(&RoomRequest::Join { code: room.clone() });
    assert_eq!(a.wait_for(WAIT, |m| m["type"] == "room-state").unwrap()["you"], 1);
    a.send(&RoomRequest::Slot { slot: 3, open: true });
    assert_eq!(a.wait_for(WAIT, |m| m["type"] == "room-error").unwrap()["error"], mm::messages::TOURNAMENT_SET);
    // Its host changes a rule: the room says so, and so does the set for everyone.
    assert_eq!(live(&ok(&s, "GET", &path, None, json!({})).await)["alteredRules"], false);
    let rules = common::rules::MatchRules { stock_control: true, ..Default::default() };
    b.send(&RoomRequest::Rules { rules });
    let altered = |m: &Value| m["type"] == "room-state" && m["ruleset"]["name"] == "Altered Ruleset";
    assert_eq!(a.wait_for(WAIT, altered).unwrap()["ruleset"]["bestOf"], 3);
    view_until(&s, &path, None, |view| live(view)["alteredRules"] == true).await;

    // Being in the room is the answer. In the hold nothing starts though both lock in, and no
    // clock runs.
    a.send(&ready);
    b.send(&ready);
    let view = view_until(&s, &path, None, |view| {
        live(view)["players"]
            == json!([
                {"owed": null, "deadline": null, "absent": false}, {"owed": null, "deadline": null, "absent": false},
            ])
    })
    .await;
    assert_eq!(
        (live(&view)["phase"].as_str(), view["events"][0]["bracket"]["sets"][0]["held"].as_bool()),
        (Some("setup"), Some(true))
    );
    assert!(a.wait_for(Duration::from_millis(1500), |m| m["type"] == "room-start").is_err());
    // The room's status line says why, in the game.
    b.send(&ready);
    let line = a.wait_for(WAIT, |m| m["type"] == "room-state" && m["slots"][1]["player"]["ready"] == true);
    assert_eq!(line.unwrap()["statusText"], "Wait for stream");
    // Released: the room starts by itself, and the set is being played.
    ok(&s, "POST", &set0, Some(&toa), json!({"do": "release"})).await;
    for client in [&mut a, &mut b] {
        client.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    }
    tickets(&s, [&amy.1, &bo.1], &room).await;
    view_until(&s, &path, None, |view| live(view)["phase"] == "playing").await;

    // Game 1 is quit from the pause screen: it did not happen. bo gives it to amy in the launcher,
    // and the room's set goes on from 1-0.
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Result { game: 1, winner_side: common::rooms::SIDE_VOID, stage: 0x2E });
    }
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Back { pickers: None, wins: None });
    }
    let view = view_until(&s, &path, None, |view| live(view)["phase"] == "setup").await;
    assert_eq!((live(&view)["score"].clone(), live(&view)["game"].as_u64()), (json!([0, 0]), Some(1)));
    assert_eq!(live(&view)["players"][0]["owed"], "ready");
    // Each of them says they won it, as on start.gg: the other hears of the report, and the set
    // waits for its staff.
    assert_eq!(live(&view)["reportable"], true);
    let mut bos = Launcher::connect(&s, &bo.0, &bo.1).await;
    let claimed = ok(&s, "POST", &set0, Some(&amy.0), json!({"do": "game", "winner": 0})).await;
    assert_eq!(
        (&live(&claimed)["claims"], &live(&claimed)["disputed"], &live(&claimed)["score"]),
        (&json!([0, null]), &json!(false), &json!([0, 0]))
    );
    assert_eq!(bos.told("reported").await.expect("bo hears of it")["set"], 0);
    // It would count by itself once the confirm time has passed without bo's answer.
    assert!(live(&claimed)["confirmBy"].as_u64().unwrap() > claimed["now"].as_u64().unwrap());
    let disputed = ok(&s, "POST", &set0, Some(&bo.0), json!({"do": "game", "winner": 1})).await;
    assert_eq!(
        (&live(&disputed)["claims"], &live(&disputed)["disputed"], &live(&disputed)["confirmBy"]),
        (&json!([0, 1]), &json!(true), &Value::Null)
    );
    assert_eq!(disputed["events"][0]["bracket"]["sets"][0]["held"], true);
    refused(&s, "POST", &set0, Some(&toa), json!({"do": "release"}), 409, "bracket").await;
    refused(&s, "POST", &set0, Some(&bo.0), json!({"do": "dismiss"}), 403, "not_staff").await;
    // Staff say it counts for nobody.
    let dismissed = ok(&s, "POST", &set0, Some(&toa), json!({"do": "dismiss"})).await;
    assert_eq!(
        (&live(&dismissed)["claims"], &live(&dismissed)["disputed"]),
        (&json!([null, null]), &json!(false))
    );
    assert_eq!(dismissed["events"][0]["bracket"]["sets"][0]["held"], false);
    // A TO stops the set's clocks (a player needs more time): nobody has a deadline until they
    // are started again.
    refused(&s, "POST", &set0, Some(&amy.0), json!({"do": "stop-clock"}), 403, "not_staff").await;
    let stopped = ok(&s, "POST", &set0, Some(&toa), json!({"do": "stop-clock"})).await;
    assert_eq!(
        (&live(&stopped)["clockStopped"], &live(&stopped)["players"][0]["deadline"]),
        (&json!(true), &Value::Null)
    );
    let started = ok(&s, "POST", &set0, Some(&toa), json!({"do": "start-clock"})).await;
    assert_eq!(live(&started)["clockStopped"], false);
    assert!(live(&started)["players"][0]["deadline"].is_u64(), "{}", live(&started));
    ok(&s, "POST", &set0, Some(&bo.0), json!({"do": "game", "winner": 0})).await;
    let state = a.wait_for(WAIT, |m| m["type"] == "room-state" && m["set"]["score"] == json!([1, 0])).unwrap();
    assert_eq!(state["set"]["game"], 2);

    // Game 2: its match starts and bo's game is gone (a crash). As in any set room that game is
    // lost: amy has the set 2-0 and the event is complete, with its games in order.
    a.send(&ready);
    b.send(&ready);
    for client in [&mut a, &mut b] {
        client.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    }
    tickets(&s, [&amy.1, &bo.1], &room).await;
    a.send(&RoomRequest::Step { game: 2, actions: [vec![0x02], vec![0x21]], match_started: true });
    a.wait_for(WAIT, |m| m["type"] == "room-state" && m["status"] == "in-game").unwrap();
    b.close();
    let set = |view: &Value| view["events"][0]["bracket"]["sets"][0].clone();
    let view = view_until(&s, &path, Some(&amy.0), |view| !set(view)["result"].is_null()).await;
    assert_eq!(set(&view)["result"], json!({"winner": 0, "score": [2, 0], "how": "played"}));
    let first = json!({"winner": 0, "stage": 0x2E, "by": "players"});
    assert_eq!(set(&view)["games"], json!([first, {"winner": 0, "characters": [[7], [7]], "by": "room"}]));
    assert_eq!((view["events"][0]["state"].as_str(), mine(&view)), (Some("complete"), None));
    // The room shows the result from then on. bo comes back into it, and both ready start nothing.
    a.send(&RoomRequest::Back { pickers: None, wins: None });
    let over = |m: &Value| {
        m["type"] == "room-state" && m["status"] == "waiting" && m["statusText"] == "amy wins the set 2-0"
    };
    a.wait_for(WAIT, over).unwrap();
    let mut b = online(&s, &bo.1);
    b.send(&RoomRequest::Join { code: room.clone() });
    assert_eq!(b.wait_for(WAIT, over).unwrap()["you"], 2);
    a.send(&ready);
    b.send(&ready);
    assert!(a.wait_for(Duration::from_millis(1500), |m| m["type"] == "room-start").is_err());

    // They agree it was a crash and to play that game again: a TO opens the set again at 1-0.
    // The room they are in is the set's again, and its set goes on from 1-0.
    refused(&s, "POST", &set0, Some(&amy.0), json!({"do": "score", "score": [1, 0]}), 403, "not_staff").await;
    refused(&s, "POST", &set0, Some(&toa), json!({"do": "score", "score": [1, 0], "games": [1]}), 400, "invalid").await;
    let opened = ok(&s, "POST", &set0, Some(&toa), json!({"do": "score", "score": [1, 0]})).await;
    assert_eq!((set(&opened)["result"].clone(), live(&opened)["score"].clone()), (Value::Null, json!([1, 0])));
    assert_eq!(
        (set(&opened)["games"].clone(), opened["events"][0]["state"].as_str()),
        (json!([first]), Some("running"))
    );
    let again = |m: &Value| {
        m["type"] == "room-state" && m["kind"] == "tournament" && m["statusText"] != "amy wins the set 2-0"
    };
    assert_eq!(a.wait_for(WAIT, again).unwrap()["ruleset"]["name"], "Altered Ruleset");
    let view = view_until(&s, &path, Some(&bo.0), |view| mine(view).is_some()).await;
    assert_eq!(mine(&view), Some(room.clone()));
    a.send(&ready);
    b.send(&ready);
    for client in [&mut a, &mut b] {
        client.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    }
    tickets(&s, [&amy.1, &bo.1], &room).await;
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Result { game: 2, winner_side: 1, stage: 0x21 });
    }
    // bo wins it this time: 1-1, and the room counted one game of this call of the set.
    let view = view_until(&s, &path, None, |view| live(view)["score"] == json!([1, 1])).await;
    let second = json!({"winner": 1, "stage": 0x21, "characters": [[7], [7]], "by": "room"});
    assert_eq!(set(&view)["games"], json!([first, second]));
    // A TO enters the rest by hand, game by game: amy has it 2-1, and the event is complete again.
    let said = json!({"do": "score", "score": [2, 1], "games": [0, 1, 0]});
    let view = ok(&s, "POST", &set0, Some(&toa), said).await;
    assert_eq!(set(&view)["result"], json!({"winner": 0, "score": [2, 1], "how": "played"}));
    assert_eq!(set(&view)["games"], json!([first, second, {"winner": 0, "by": "staff"}]));
    assert_eq!(view["events"][0]["state"], "complete");
    let places: Vec<(Option<&str>, Option<i64>)> = view["events"][0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["members"][0]["displayName"].as_str(), entry["place"].as_i64()))
        .collect();
    assert_eq!(places, vec![(Some("amy"), Some(1)), (Some("bo"), Some(2))]);
    // Over again: nothing is left of the set the TO ended (the first time, its result stayed).
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Back { pickers: None, wins: None });
    }
    a.wait_for(WAIT, |m| m["type"] == "room-state" && m["statusText"] == mm::messages::SET_OVER).unwrap();
    // Each game the room started is in mm's records as that set's (the match history names the
    // tournament from it): the quit game, the crash, and the one played after the set was opened
    // again.
    let (games,): (i64,) = sqlx::query_as("SELECT count(*) FROM mm_matches WHERE mode = 3 AND tournament = $1")
        .bind(format!("{code}/1/0"))
        .fetch_one(&s.pool)
        .await
        .unwrap();
    assert_eq!(games, 3);
    a.close();
    b.close();
    s.shutdown().await;
}

/// Two of a slice, both to change.
fn two<T>(all: &mut [T], a: usize, b: usize) -> (&mut T, &mut T) {
    assert_ne!(a, b);
    if a < b {
        let (left, right) = all.split_at_mut(b);
        (&mut left[a], &mut right[0])
    } else {
        let (left, right) = all.split_at_mut(a);
        (&mut right[0], &mut left[b])
    }
}

/// A whole double elimination bracket of four, every set played in its own room by headless
/// games: each set's room is made when the set is called, its players go from room to room, the
/// better seed wins every set 2-0, and the placings come out by themselves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bracket_is_played_through_its_rooms() {
    use common::rooms::RoomRequest;
    let ready = RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None };
    let engine =
        mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let s = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let names = ["amy", "bo", "cy", "dee"];
    let mut players = Vec::new();
    for name in names {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let settings = json!({
        "format": {"type": "double-elimination", "grandFinalReset": false}, "bestOf": 3, "finalsFrom": 0,
    });
    let code = open_singles(&s, &toa, "bracket", settings, &players).await;
    let path = format!("/v1/tournaments/{code}");
    let started = ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    let total = started["events"][0]["bracket"]["sets"].as_array().unwrap().len();
    assert_eq!(total, 6, "winners' two rounds, losers' two, the grand final");
    // Each entry's player (their index is their seed's: amy is the best).
    let who: std::collections::HashMap<i64, usize> = started["events"][0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let name = entry["members"][0]["displayName"].as_str().unwrap();
            (entry["id"].as_i64().unwrap(), names.iter().position(|n| *n == name).unwrap())
        })
        .collect();
    let mut games: Vec<_> = players.iter().map(|(_, user)| online(&s, user)).collect();

    let mut played = Vec::new();
    for _ in 0..total {
        // The sets that are called and not played yet, lowest first.
        let view = ok(&s, "GET", &path, Some(&toa), json!({})).await;
        let sets = view["events"][0]["bracket"]["sets"].as_array().unwrap().clone();
        let Some(set) = sets.iter().find(|set| !set["live"].is_null() && !played.contains(&set["id"])) else { break };
        let id = set["id"].clone();
        played.push(id.clone());
        let sides = [0, 1].map(|slot| who[&set["entries"][slot].as_i64().unwrap()]);
        // The better seed wins it: as the set's slot.
        let winner = if sides[0] < sides[1] { 0u8 } else { 1 };
        // Its room is in both players' own views.
        let mine = |view: &Value| {
            let own = &view["events"][0]["you"]["set"];
            (own["id"] == id).then(|| own["room"].as_str().map(str::to_string)).flatten()
        };
        let session = players[sides[0]].0.clone();
        let room = mine(&view_until(&s, &path, Some(&session), |view| mine(view).is_some()).await).unwrap();
        let other = ok(&s, "GET", &path, Some(&players[sides[1]].0), json!({})).await;
        assert_eq!(mine(&other), Some(room.clone()));
        let (a, b) = two(&mut games, sides[0], sides[1]);
        // Each goes from wherever they are (the room of their last set)
        // into this one, on their own slot.
        for (client, slot) in [(&mut *a, 1), (&mut *b, 2)] {
            client.send(&RoomRequest::Join { code: room.clone() });
            let here = |m: &Value| m["type"] == "room-state" && m["code"] == room.as_str() && m["you"] == slot;
            assert_eq!(client.wait_for(WAIT, here).unwrap()["kind"], "tournament");
        }
        for game in 1..=2u32 {
            a.send(&ready);
            b.send(&ready);
            for client in [&mut *a, &mut *b] {
                let start = |m: &Value| m["type"] == "room-start" && m["code"] == room.as_str();
                client.wait_for(WAIT, start).expect("room-start");
            }
            tickets(&s, [&players[sides[0]].1, &players[sides[1]].1], &room).await;
            for client in [&mut *a, &mut *b] {
                client.send(&RoomRequest::Result { game, winner_side: winner, stage: 0x21 });
            }
            for client in [&mut *a, &mut *b] {
                client.send(&RoomRequest::Back { pickers: None, wins: None });
            }
            // Back in the room with the game counted, before the next is readied for.
            let counted = |m: &Value| {
                m["type"] == "room-state"
                    && m["code"] == room.as_str()
                    && m["status"] == "waiting"
                    && m["set"]["score"][winner as usize] == game
            };
            a.wait_for(WAIT, counted).expect("the game counted");
        }
        let done = |view: &Value| view["events"][0]["bracket"]["sets"][id.as_u64().unwrap() as usize].clone();
        let view = view_until(&s, &path, None, |view| !done(view)["result"].is_null()).await;
        let mut score = [0, 0];
        score[winner as usize] = 2;
        assert_eq!(done(&view)["result"], json!({"winner": winner, "score": score, "how": "played"}));
        let finished = done(&view);
        let by: Vec<&str> = finished["games"].as_array().unwrap().iter().map(|g| g["by"].as_str().unwrap()).collect();
        assert_eq!(by, vec!["room", "room"]);
    }
    assert_eq!(played.len(), total);
    let view = ok(&s, "GET", &path, None, json!({})).await;
    assert_eq!(view["events"][0]["state"], "complete");
    let mut places: Vec<(i64, &str)> = view["events"][0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["place"].as_i64().unwrap(), entry["members"][0]["displayName"].as_str().unwrap()))
        .collect();
    places.sort();
    assert_eq!(places, vec![(1, "amy"), (2, "bo"), (3, "cy"), (4, "dee")]);
    // Twelve games, each recorded as its set's.
    let (recorded,): (i64,) = sqlx::query_as("SELECT count(*) FROM mm_matches WHERE tournament LIKE $1")
        .bind(format!("{code}/1/%"))
        .fetch_one(&s.pool)
        .await
        .unwrap();
    assert_eq!(recorded, 12);
    for game in games {
        game.close();
    }
    s.shutdown().await;
}

/// A doubles set in its room: four headless games, each team on its side, every player's result
/// counted, and the set followed as a singles set is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_doubles_set_is_played_in_its_room() {
    use common::rooms::RoomRequest;
    let ready = RoomRequest::Ready { ready: true, character: Some(5), costume: Some(0), skin: None, stocks: None, hp: None };
    let engine =
        mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let s = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = Vec::new();
    for name in ["amy", "bo", "cy", "dee"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let settings = json!({
        "players": 2, "format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3, "finalsFrom": 0,
    });
    let made = json!({"name": "doubles", "events": [{"settings": settings}]});
    let code = ok(&s, "POST", "/v1/tournaments", Some(&toa), made).await["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "open"})).await;
    // amy with bo, cy with dee: each asks the other.
    for (a, b) in [(0, 1), (1, 0), (2, 3), (3, 2)] {
        let (session, who) = &players[a];
        act(&s, &code, 1, session, who, json!({"do": "enter", "partner": players[b].1.uid})).await;
    }
    let started = ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!(started["events"][0]["bracket"]["sets"].as_array().unwrap().len(), 1);
    let mine = |view: &Value| view["events"][0]["you"]["set"]["room"].as_str().map(str::to_string);
    let room = mine(&view_until(&s, &path, Some(&players[0].0), |view| mine(view).is_some()).await).unwrap();
    let mut games: Vec<_> = players.iter().map(|(_, user)| online(&s, user)).collect();
    // Everyone in: Teams on, partners on one team, the two teams apart.
    let mut seats = Vec::new();
    for game in games.iter_mut() {
        game.send(&RoomRequest::Join { code: room.clone() });
        let state = game.wait_for(WAIT, |m| m["type"] == "room-state" && m["code"] == room.as_str()).unwrap();
        assert_eq!((state["kind"].as_str(), state["teams"].as_bool()), (Some("tournament"), Some(true)));
        let you = state["you"].as_u64().unwrap() as usize;
        seats.push((you, state["slots"][you - 1]["player"]["team"].as_u64().unwrap()));
    }
    assert_eq!((seats[0].1, seats[2].1), (seats[1].1, seats[3].1), "partners share a team: {seats:?}");
    assert_ne!(seats[0].1, seats[2].1);
    let mut slots: Vec<usize> = seats.iter().map(|(you, _)| *you).collect();
    slots.sort();
    assert_eq!(slots, vec![1, 2, 3, 4]);
    // Three of four in the room is not the team: the set still asks the other side's answer.
    let live = |view: &Value| view["events"][0]["bracket"]["sets"][0]["live"].clone();
    view_until(&s, &path, None, |view| {
        live(view)["players"][0]["owed"] == "ready" && live(view)["players"][1]["owed"] == "ready"
    })
    .await;
    // The team of the first entry is the room's first side; it wins both games.
    for game_number in 1..=2u32 {
        for game in games.iter_mut() {
            game.send(&ready);
        }
        for game in games.iter_mut() {
            game.wait_for(WAIT, |m| m["type"] == "room-start" && m["code"] == room.as_str()).expect("room-start");
        }
        let sent: Vec<_> = players
            .iter()
            .map(|(_, user)| {
                let (server, creds, room) = (s.mm_addr, e2e::creds(user), room.clone());
                tokio::task::spawn_blocking(move || mmclient::room::room_ticket(server, creds, &room))
            })
            .collect();
        for ticket in sent {
            assert_eq!(ticket.await.unwrap().unwrap().status, mmclient::Status::Matched);
        }
        for game in games.iter_mut() {
            game.send(&RoomRequest::Result { game: game_number, winner_side: 0, stage: 0x21 });
        }
        for game in games.iter_mut() {
            game.send(&RoomRequest::Back { pickers: None, wins: None });
        }
        let counted =
            |m: &Value| m["type"] == "room-state" && m["status"] == "waiting" && m["set"]["score"][0] == game_number;
        games[0].wait_for(WAIT, counted).expect("the game counted");
    }
    let set = |view: &Value| view["events"][0]["bracket"]["sets"][0].clone();
    let view = view_until(&s, &path, None, |view| !set(view)["result"].is_null()).await;
    assert_eq!(set(&view)["result"], json!({"winner": 0, "score": [2, 0], "how": "played"}));
    // Each game with both teams' characters.
    assert_eq!(set(&view)["games"][0]["characters"], json!([[5, 5], [5, 5]]));
    assert_eq!(view["events"][0]["state"], "complete");
    for game in games {
        game.close();
    }
    s.shutdown().await;
}

/// mm restarts (every deploy) in the middle of a tournament's set: its room, with its players in
/// it, is put back as the set's, and the set goes on from its score.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tournaments_set_goes_on_after_mm_restarts() {
    use common::rooms::RoomRequest;
    let ready = RoomRequest::Ready { ready: true, character: Some(9), costume: Some(0), skin: None, stocks: None, hp: None };
    let engine =
        || mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() };
    let mut s = Stack::start(StackOptions { engine: engine(), ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    let settings = json!({"format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3, "finalsFrom": 0});
    let code = open_singles(&s, &toa, "restart", settings, &[amy.clone(), bo.clone()]).await;
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    let mine = |view: &Value| view["events"][0]["you"]["set"]["room"].as_str().map(str::to_string);
    let live = |view: &Value| view["events"][0]["bracket"]["sets"][0]["live"].clone();
    let room = mine(&view_until(&s, &path, Some(&amy.0), |view| mine(view).is_some()).await).unwrap();

    // Game 1 is played: 1-0 for amy, and both are back in the room.
    let (mut a, mut b) = (online(&s, &amy.1), online(&s, &bo.1));
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Join { code: room.clone() });
        client.wait_for(WAIT, |m| m["type"] == "room-state" && m["code"] == room.as_str()).unwrap();
        client.send(&ready);
    }
    for client in [&mut a, &mut b] {
        client.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    }
    tickets(&s, [&amy.1, &bo.1], &room).await;
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        client.send(&RoomRequest::Back { pickers: None, wins: None });
    }
    view_until(&s, &path, None, |view| live(view)["score"] == json!([1, 0]) && live(view)["phase"] == "setup").await;

    // systemd stops mm, which saves its rooms; the next mm listens where accounts looks for it.
    let old = s.mm.take().unwrap();
    let status = old.status_addr.unwrap();
    tokio::task::spawn_blocking(move || {
        old.stop_switch().stop_keeping_rooms();
        old.join();
    })
    .await
    .unwrap();
    drop((a, b));
    let secret = common::playkey::PlayKeySecret::parse(e2e::TEST_SECRET).unwrap();
    let handle = tokio::runtime::Handle::current();
    let mm =
        mm::start("127.0.0.1:0".parse().unwrap(), Some(status), 64, engine(), secret, s.pool.clone(), handle).unwrap();
    s.mm_addr = mm.addr;
    s.mm = Some(mm);

    // The games connect again and join the room they were in: the set's room still, with their
    // slots and the score. The tournament still names that room, and still counts 1-0.
    let (mut a, mut b) = (online(&s, &amy.1), online(&s, &bo.1));
    for (client, slot) in [(&mut a, 1), (&mut b, 2)] {
        client.send(&RoomRequest::Join { code: room.clone() });
        let state = client.wait_for(WAIT, |m| m["type"] == "room-state" && m["you"] == slot).unwrap();
        assert_eq!(
            (state["kind"].as_str(), state["set"]["score"].clone()),
            (Some("tournament"), json!([1, 0])),
            "{state}"
        );
    }
    let view = view_until(&s, &path, Some(&bo.0), |view| mine(view).is_some()).await;
    assert_eq!((mine(&view), live(&view)["score"].clone()), (Some(room.clone()), json!([1, 0])));
    // Game 2: amy has the set, with both games in order.
    a.send(&ready);
    b.send(&ready);
    for client in [&mut a, &mut b] {
        client.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    }
    tickets(&s, [&amy.1, &bo.1], &room).await;
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Result { game: 2, winner_side: 0, stage: 0x02 });
    }
    let set = |view: &Value| view["events"][0]["bracket"]["sets"][0].clone();
    let view = view_until(&s, &path, None, |view| !set(view)["result"].is_null()).await;
    assert_eq!(set(&view)["result"], json!({"winner": 0, "score": [2, 0], "how": "played"}));
    assert_eq!(set(&view)["games"].as_array().map(Vec::len), Some(2));
    a.close();
    b.close();
    s.shutdown().await;
}

/// An event of an Other Games mod (`docs/design/tournaments.md` §19): named by its build and its
/// codes, sets of any odd length, none of mm's P+ rooms, and a player's report the result at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_of_another_game() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, _) = s.create_player("cy@x.test", "cy", "cy").await;
    let build = json!({
        "hash": "ab".repeat(32), "name": "REX 0.5", "disc": "cd".repeat(20), "discLabel": "RSBE01 Rev 1",
        "sd": "ef".repeat(32),
    });
    let codes = json!([{"name": "Unlock everything", "kind": "gecko", "lines": ["04000000 00000000"]}]);
    let event = |game: Value| json!({"name": "x", "events": [{"settings": {"bestOf": 1, "game": game}}]});
    // What is no game of Other Games, and codes that are none.
    let no_hash = json!({"build": {"hash": "rex", "name": "REX"}});
    refused(&s, "POST", "/v1/tournaments", Some(&toa), event(no_hash), 400, "invalid").await;
    let no_name = json!({"build": {"hash": "ab".repeat(32), "name": " "}});
    refused(&s, "POST", "/v1/tournaments", Some(&toa), event(no_name), 400, "invalid").await;
    let lua = json!({"build": build, "codes": [{"name": "x", "kind": "lua", "lines": []}]});
    refused(&s, "POST", "/v1/tournaments", Some(&toa), event(lua), 400, "invalid").await;
    // A P+ event's sets are as long as its rooms' sets can be; this one's are any odd length.
    let pplus = json!({"name": "x", "events": [{"settings": {"bestOf": 1}}]});
    refused(&s, "POST", "/v1/tournaments", Some(&toa), pplus, 400, "invalid").await;
    let settings = json!({
        "format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 1, "finalsBestOf": 9, "finalsFrom": 2,
        "game": {"build": build, "codes": codes},
    });
    let code = open_singles(&s, &toa, "rex weekly", settings, &[amy.clone(), bo.clone()]).await;
    let path = format!("/v1/tournaments/{code}");
    let set0 = format!("{path}/events/1/sets/0");
    let started = ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    // Anyone reads what it is played with; its one set is the final, best of 9.
    let game = &started["events"][0]["settings"]["game"];
    assert_eq!(
        (game["build"]["name"].as_str(), game["build"]["sd"].as_str()),
        (Some("REX 0.5"), Some("ef".repeat(32).as_str()))
    );
    assert_eq!(game["codes"], codes);
    assert_eq!(started["events"][0]["bracket"]["sets"][0]["bestOf"], 9);
    // mm keeps no P+ room for it.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let mine = ok(&s, "GET", &path, Some(&amy.0), json!({})).await;
    assert_eq!(
        (mine["events"][0]["you"]["set"]["id"].as_u64(), &mine["events"][0]["you"]["set"]["room"]),
        (Some(0), &Value::Null)
    );
    // Its players report it: not someone else, not a score that is no set, and not before they
    // were in its room together, which this test's never are: a TO enters it for them.
    refused(&s, "POST", &set0, Some(&cy), json!({"do": "result", "score": [5, 3]}), 403, "not_yours").await;
    refused(&s, "POST", &set0, Some(&amy.0), json!({"do": "result", "score": [4, 4]}), 409, "bracket").await;
    refused(&s, "POST", &set0, Some(&amy.0), json!({"do": "result", "score": [5, 3]}), 409, "bracket").await;
    let done = ok(&s, "POST", &set0, Some(&toa), json!({"do": "report", "winner": 0, "score": [5, 3]})).await;
    let set = &done["events"][0]["bracket"]["sets"][0];
    assert_eq!(set["result"], json!({"winner": 0, "score": [5, 3], "how": "played"}));
    assert_eq!(done["events"][0]["state"], "complete");
    // bo says it was not so: the result stands, with his objection on it for staff, who enter
    // what it was.
    let objected = ok(&s, "POST", &set0, Some(&bo.0), json!({"do": "object"})).await;
    assert_eq!(objected["events"][0]["bracket"]["sets"][0]["objection"]["slot"], 1);
    let fixed = ok(&s, "POST", &set0, Some(&toa), json!({"do": "report", "winner": 1, "score": [4, 5]})).await;
    let set = &fixed["events"][0]["bracket"]["sets"][0];
    assert_eq!((set["result"]["winner"].as_u64(), &set["objection"]), (Some(1), &Value::Null));
    // A P+ event's sets are counted by their rooms: a player's report of one is refused.
    let other = open_singles(&s, &toa, "p+ weekly", json!({}), &[amy.clone(), bo.clone()]).await;
    ok(&s, "POST", &format!("/v1/tournaments/{other}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    let theirs = format!("/v1/tournaments/{other}/events/1/sets/0");
    refused(&s, "POST", &theirs, Some(&amy.0), json!({"do": "result", "score": [2, 0]}), 409, "bracket").await;
    s.shutdown().await;
}

/// A set of an Other Games event, start to end on the servers (`docs/design/tournaments.md` §19):
/// one of its players opens its room, the other and a TO come in, nobody else does; the set
/// follows who is in the room; a player's report ends it, and the room is anyone's from then on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_other_games_set_in_its_room() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, toa_json) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    let (_, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    let (hash, disc, card) = ("ab".repeat(32), "cd".repeat(20), "ef".repeat(32));
    // amy's card is not quite the event's, and so not her game's hash either.
    let (hers, her_card) = ("ac".repeat(32), "0f".repeat(32));
    let build = json!({"hash": hash, "name": "Brawl", "disc": disc, "discLabel": "RSBE01 Rev 1", "sd": card});
    let settings = json!({
        "format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3, "finalsFrom": 0,
        "game": {"build": build, "codes": [{"name": "Unlock everything", "kind": "gecko", "lines": ["04000000 00000000"]}]},
    });
    let code = open_singles(&s, &toa, "vbrawl", settings, &[amy.clone(), bo.clone()]).await;
    let path = format!("/v1/tournaments/{code}");
    let set0 = format!("{path}/events/1/sets/0");
    ok(&s, "POST", &format!("{path}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    let key = format!("{code}/1/0");
    let live = |view: &Value| view["events"][0]["bracket"]["sets"][0]["live"].clone();
    // The set is called and has no room: both owe coming to one.
    let view = view_until(&s, &path, Some(&amy.0), |view| live(view)["players"][0]["owed"] == "answer").await;
    assert_eq!(view["events"][0]["you"]["set"]["room"], Value::Null);

    // A game opens the set's room as the launcher has it do: its player's own game of that disc,
    // with the event's codes.
    let host = |codes: Value| {
        json!({
            "type": "mods-create", "public": true, "controller": "gc", "tournament": key,
            "build": {"hash": hers, "name": "Brawl", "disc": disc, "discLabel": "RSBE01 Rev 1", "sd": her_card, "codes": codes},
        })
    };
    // A joiner has the room's card by then (its game got what differs from the host).
    let join = |room: &str| json!({"type": "mods-join", "code": room, "controller": "gc", "build": {"hash": hers, "disc": disc, "sd": her_card}});
    let error = |client: &mut mmclient::room::OnlineClient| {
        client.wait_for(WAIT, |m| m["type"] == "mods-error").unwrap()["error"].as_str().unwrap().to_string()
    };
    let (mut a, mut b, mut c, mut t) =
        (online(&s, &amy.1), online(&s, &bo.1), online(&s, &cy_json), online(&s, &toa_json));
    // Not someone who is not in the set, not without the event's codes. (mm has the list of sets
    // from accounts within a second.)
    tokio::time::sleep(Duration::from_millis(1500)).await;
    c.send_json(&host(json!(["Unlock everything"])));
    assert_eq!(error(&mut c), mm::mod_rooms::NOT_FOUND);
    a.send_json(&host(json!([])));
    assert_eq!(error(&mut a), mm::mod_rooms::SET_CODES);
    a.send_json(&host(json!(["Unlock everything"])));
    let state = a.wait_for(WAIT, |m| m["type"] == "mods-state").unwrap();
    let room = state["code"].as_str().unwrap().to_string();
    assert_eq!((state["public"].as_bool(), state["you"].as_u64()), (Some(false), Some(1)));
    // The room is in amy's and bo's view, and in the staff's, who may come in; nobody else's.
    let mine = |view: &Value| view["events"][0]["you"]["set"]["room"].as_str().map(str::to_string);
    let view = view_until(&s, &path, Some(&amy.0), |view| mine(view).is_some()).await;
    assert_eq!((mine(&view), live(&view)["room"].clone()), (Some(room.clone()), Value::Null));
    assert_eq!(mine(&ok(&s, "GET", &path, Some(&bo.0), json!({})).await), Some(room.clone()));
    assert_eq!(live(&ok(&s, "GET", &path, Some(&toa), json!({})).await)["room"], room.as_str());
    let anyone = ok(&s, "GET", &path, None, json!({})).await;
    assert!(!anyone.to_string().contains(&room));
    // Its card is its host's, which is not the event's: said to everyone, and it keeps nobody out.
    assert_eq!(live(&anyone)["otherCard"], true);
    // amy is in it: nothing more is owed of her. bo still owes coming.
    let view = view_until(&s, &path, None, |view| live(view)["players"][0]["owed"].is_null()).await;
    assert_eq!(
        (live(&view)["players"][1]["owed"].as_str(), live(&view)["phase"].as_str()),
        (Some("answer"), Some("setup"))
    );
    // bo's game finds the room open and joins it; the TO comes in as a third player; cy does not.
    b.send_json(&host(json!(["Unlock everything"])));
    assert_eq!(error(&mut b), mm::mod_rooms::SET_ROOM_OPEN);
    b.send_json(&join(&room));
    assert_eq!(b.wait_for(WAIT, |m| m["type"] == "mods-state").unwrap()["you"], 2);
    t.send_json(&join(&room));
    assert_eq!(t.wait_for(WAIT, |m| m["type"] == "mods-state").unwrap()["you"], 3);
    c.send_json(&join(&room));
    assert_eq!(error(&mut c), mm::mod_rooms::NOT_FOUND);
    view_until(&s, &path, None, |view| live(view)["phase"] == "playing").await;
    // bo's game is gone: he owes coming back, on a clock; amy owes nothing.
    b.close();
    let view = view_until(&s, &path, None, |view| live(view)["players"][1]["owed"] == "answer").await;
    assert!(live(&view)["players"][1]["deadline"].is_u64() && live(&view)["players"][0]["owed"].is_null());
    // amy reports the set: 2-1, the result at once.
    let done = ok(&s, "POST", &set0, Some(&amy.0), json!({"do": "result", "score": [2, 1]})).await;
    assert_eq!(
        done["events"][0]["bracket"]["sets"][0]["result"],
        json!({"winner": 0, "score": [2, 1], "how": "played"})
    );
    assert_eq!(done["events"][0]["state"], "complete");
    // The room is an ordinary private room from then on: anyone with its code gets in.
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        c.send_json(&join(&room));
        let answer = c.wait_for(WAIT, |m| m["type"] == "mods-state" || m["type"] == "mods-error").unwrap();
        if answer["type"] == "mods-state" {
            break;
        }
        assert!(Instant::now() < deadline, "the room never became an ordinary one: {answer}");
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    // The TO opens the set again: amy is still in the room, so it is the set's again and cy is
    // taken out of it.
    ok(&s, "POST", &set0, Some(&toa), json!({"do": "reset", "withLater": false})).await;
    c.wait_for(WAIT, |m| m["type"] == "mods-left").unwrap();
    let view = view_until(&s, &path, Some(&amy.0), |view| mine(view).is_some()).await;
    assert_eq!((mine(&view), view["events"][0]["state"].as_str()), (Some(room.clone()), Some("running")));
    c.send_json(&join(&room));
    assert_eq!(error(&mut c), mm::mod_rooms::NOT_FOUND);
    for client in [a, c, t] {
        client.close();
    }
    s.shutdown().await;
}

/// What the launcher shows before the start and tells a player in its corner: the entries in the
/// order the start will seed them, the bracket that order gives (staff always, everyone once it is
/// published), the owner in the list, and the notices of what happens to a player.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bracket_before_the_start_and_what_a_player_is_told() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, toa_json) = s.create_player("toa@x.test", "toa", "toa").await;
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, cy_json) = s.create_player("cy@x.test", "cy", "cy").await;
    let (dee, dee_json) = s.create_player("dee@x.test", "dee", "dee").await;
    let players = [(amy.clone(), amy_json.clone()), (bo.clone(), bo_json.clone()), (cy.clone(), cy_json.clone())];
    let code = open_singles(&s, &toa, "preview", json!({}), &players).await;
    let path = format!("/v1/tournaments/{code}");
    let ev = format!("{path}/events/1");
    let player = |who: &UserJson| format!("{ev}/players/{}", who.uid);

    // What a link preview gets of the website's page (nginx sends Discord and the like here): the name and
    // one line. A draft has none, as it has no page.
    let preview = s.http.get(s.url(&format!("{path}/preview"))).send().await.unwrap();
    assert_eq!(preview.status(), 200);
    let html = preview.text().await.unwrap();
    assert!(html.contains("<meta property=\"og:title\" content=\"preview\">"), "{html}");
    assert!(html.contains("content=\"Registration. Singles 3/"), "{html}");
    let draft = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "not yet"})).await;
    let draft_preview = format!("/v1/tournaments/{}/preview", draft["code"].as_str().unwrap());
    assert_eq!(s.http.get(s.url(&draft_preview)).send().await.unwrap().status(), 404);
    assert_eq!(s.http.get(s.url("/v1/tournaments/BCDFGH/preview")).send().await.unwrap().status(), 404);
    // While tournaments are hidden from everyone but testers, the website's page and its link preview are
    // there still, and a draft's are not.
    sqlx::query("UPDATE tournament_access SET testers_only = true").execute(&s.pool).await.unwrap();
    assert_eq!(s.http.get(s.url(&format!("{path}/preview"))).send().await.unwrap().status(), 200);
    assert_eq!(s.http.get(s.url(&draft_preview)).send().await.unwrap().status(), 404);
    sqlx::query("UPDATE tournament_access SET testers_only = false").execute(&s.pool).await.unwrap();
    assert_eq!(s.http.get(s.url(&format!("{path}/preview"))).send().await.unwrap().status(), 200);

    // The list names the owner as a player (their profile opens from it).
    let list = ok(&s, "GET", "/v1/tournaments", Some(&amy), json!({})).await;
    let mine = &list["mine"][0];
    assert_eq!(
        (mine["owner"]["uid"].as_str(), mine["owner"]["displayName"].as_str(), mine["by"].as_str()),
        (Some(toa_json.uid.as_str()), Some("toa"), Some("toa"))
    );

    // Seeds: bo first; the others follow as the start would put them. The view lists the entries so.
    let seeded = ok(&s, "PUT", &format!("{ev}/seeds"), Some(&toa), json!({"order": [bo_json.uid]})).await;
    assert_eq!(sides(&seeded, 0)[0], ["bo"]);
    // Staff see the bracket those seeds give; the players do not until it is published.
    let preview = &seeded["events"][0]["preview"];
    let order: Vec<i64> = preview["order"].as_array().unwrap().iter().map(|id| id.as_i64().unwrap()).collect();
    let listed: Vec<i64> =
        seeded["events"][0]["entries"].as_array().unwrap().iter().map(|n| n["id"].as_i64().unwrap()).collect();
    assert_eq!(order, listed);
    let sets = preview["sets"].as_array().unwrap();
    assert!(sets.len() >= 4, "three entries, double elimination: {sets:?}");
    assert!(sets.iter().all(|set| set["live"].is_null() && set["result"].is_null()));
    assert_eq!(seeded["events"][0]["bracket"], Value::Null);
    let as_amy = ok(&s, "GET", &path, Some(&amy), json!({})).await;
    assert_eq!(as_amy["events"][0]["preview"], Value::Null);
    assert_eq!(as_amy["events"][0]["settings"].get("bracketPublished"), None);
    let mut settings = seeded["events"][0]["settings"].clone();
    settings["bracketPublished"] = json!(true);
    ok(&s, "PUT", &ev, Some(&toa), json!({"settings": settings})).await;
    let as_amy = ok(&s, "GET", &path, Some(&amy), json!({})).await;
    assert_eq!(as_amy["events"][0]["settings"]["bracketPublished"], true);
    assert_eq!(as_amy["events"][0]["preview"]["order"], preview["order"]);
    assert_eq!(ok(&s, "GET", &path, None, json!({})).await["events"][0]["preview"]["sets"], preview["sets"]);

    // What a player is told. cy's launcher is open.
    let mut cys = Launcher::connect(&s, &cy, &cy_json).await;
    let told = |change: &'static str, heard: Option<Value>| {
        let heard = heard.unwrap_or_else(|| panic!("told: {change}"));
        assert_eq!(
            (heard["change"].as_str(), heard["code"].as_str(), heard["name"].as_str(), heard["event"].as_i64()),
            (Some(change), Some(code.as_str()), Some("preview"), Some(1))
        );
    };
    // Staff take cy out and enter them again; what cy does themselves is not told to them.
    ok(&s, "POST", &player(&cy_json), Some(&toa), json!({"do": "leave"})).await;
    told("removed", cys.tournament().await);
    ok(&s, "POST", &player(&cy_json), Some(&toa), json!({"do": "enter"})).await;
    told("entered", cys.tournament().await);
    // Check-in opens: every entrant is told. dee enters late and is not checked in at the start.
    ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "check-in"})).await;
    told("check-in", cys.tournament().await);
    act(&s, &code, 1, &dee, &dee_json, json!({"do": "enter"})).await;
    let mut dees = Launcher::connect(&s, &dee, &dee_json).await;
    for (session, who) in &players {
        ok(&s, "POST", &player(who), Some(session), json!({"do": "check-in"})).await;
    }
    // The start: the players in it are told (and called), the one it dropped is told that.
    ok(&s, "POST", &format!("{ev}/state"), Some(&toa), json!({"to": "running"})).await;
    told("started", cys.told("started").await);
    told("removed", dees.tournament().await);
    // Disqualified and put back.
    ok(&s, "POST", &player(&cy_json), Some(&toa), json!({"do": "disqualify"})).await;
    told("disqualified", cys.told("disqualified").await);
    ok(&s, "POST", &player(&cy_json), Some(&toa), json!({"do": "reinstate"})).await;
    told("reinstated", cys.told("reinstated").await);
    // Cancelled: everyone entered is told (event 0: the whole tournament).
    ok(&s, "POST", &format!("{path}/state"), Some(&toa), json!({"to": "cancelled"})).await;
    assert_eq!(cys.told("cancelled").await.expect("cy is told of the cancellation")["event"], 0);
    let _ = bo;
    s.shutdown().await;
}
