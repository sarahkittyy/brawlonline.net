//! End-to-end: linked brackets (`docs/design/tournaments.md` §6, §7, §20;
//! `accounts/src/tournaments/follow.rs`), each a whole bracket against a stand-in that keeps a
//! bracket as the platform does (made by this repository's engine, given the platform's ids and
//! shapes) and takes the platform's writes: entrants and seeds read from it, players matched to
//! accounts, entering from the launcher (start.gg), the bracket started there (start.gg) or from
//! here (parry.gg), every set called, checked in, reported, corrected, forfeited and taken back
//! here written there, results entered and taken back there read back here, and a platform that
//! does not answer for a while.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use e2e::{Stack, StackOptions};
use serde_json::{json, Value};
use tournament::{Bracket, Format, How, SetId, Side, Source, Status};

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

async fn refused(s: &Stack, method: &str, path: &str, session: Option<&str>, body: Value, status: u16, code: &str) {
    let (got, answer) = match method {
        "POST" => s.post(path, session, body).await,
        "PUT" => s.put(path, session, body).await,
        _ => panic!("{method}"),
    };
    assert_eq!((got, answer["error"]["code"].as_str()), (status, Some(code)), "{method} {path}: {answer}");
}

/// Reads the platform now, as the launcher's button does (the ten seconds between two reads
/// taken away).
async fn check(s: &Stack, t: &str, session: &str) -> Value {
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    ok(s, "POST", &format!("{t}/platform/check"), Some(session), json!({})).await
}

/// Waits (10 s at most) for `done` to say yes.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never: {what}");
}

fn event(view: &Value) -> &Value {
    &view["events"][0]
}

fn sets(view: &Value) -> &Vec<Value> {
    event(view)["bracket"]["sets"].as_array().unwrap()
}

/// The called sets' ids.
fn called(view: &Value) -> Vec<u64> {
    sets(view).iter().filter(|set| !set["live"].is_null()).map(|set| set["id"].as_u64().unwrap()).collect()
}

/// Entry names in seed order, with the uid of each entry's one member (or none).
fn entries(view: &Value) -> Vec<(String, Option<String>)> {
    event(view)["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (e["name"].as_str().unwrap_or_default().to_string(), e["members"][0]["uid"].as_str().map(str::to_string))
        })
        .collect()
}

/// The slot of a set the better seed is in.
fn better(bracket: &Bracket, id: SetId) -> usize {
    (0..2).min_by_key(|&slot| bracket.player(id, slot).unwrap_or(u32::MAX)).unwrap()
}

/// The same, of a set here, as the view has it.
fn better_here(view: &Value, id: u64) -> usize {
    let seed_of = |entry: &Value| {
        event(view)["entries"].as_array().unwrap().iter().find(|e| e["id"] == *entry).and_then(|e| e["seed"].as_u64())
    };
    let set = &sets(view)[id as usize];
    (0..2).min_by_key(|&slot| seed_of(&set["entries"][slot]).unwrap_or(u64::MAX)).unwrap()
}

/// A set here's id on the platform.
fn there(view: &Value, id: u64) -> String {
    sets(view)[id as usize]["platformId"].as_str().unwrap().to_string()
}

/// A won set's score by its winner's slot.
fn won(w: usize, games: u8) -> [u8; 2] {
    if w == 0 {
        [games, 0]
    } else {
        [0, games]
    }
}

// ------------------------------------------------------------------ protobuf, as parry.gg's

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        out.push(byte | if n > 0 { 0x80 } else { 0 });
        if n == 0 {
            return;
        }
    }
}

fn bytes(field: u32, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    varint(u64::from(field) << 3 | 2, &mut out);
    varint(value.len() as u64, &mut out);
    out.extend_from_slice(value);
    out
}

fn number(field: u32, value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    varint(u64::from(field) << 3, &mut out);
    varint(value, &mut out);
    out
}

fn grpc_ok(message: &[u8]) -> Response {
    let mut body = vec![0u8];
    body.extend_from_slice(&(message.len() as u32).to_be_bytes());
    body.extend_from_slice(message);
    let trailers = b"grpc-status:0\r\n";
    body.push(0x80);
    body.extend_from_slice(&(trailers.len() as u32).to_be_bytes());
    body.extend_from_slice(trailers);
    ([("content-type", "application/grpc-web+proto")], body).into_response()
}

// ------------------------------------------------------------------ start.gg

#[derive(Clone)]
struct SgEntrant {
    id: u64,
    participant: u64,
    name: String,
    user: Option<u64>,
}

/// start.gg as far as a linked event goes: one tournament, `linked-1`, with one event; its
/// entrants in the order they signed up (their seeds), its bracket once started.
#[derive(Default)]
struct Sg {
    entrants: Vec<SgEntrant>,
    bracket: Option<Bracket>,
    called: HashSet<SetId>,
    playing: HashSet<SetId>,
    down: bool,
    /// Every write, as `<mutation> <set or user>`.
    log: Vec<String>,
    /// The games of each set's last report.
    games: BTreeMap<SetId, Value>,
}

type StartGg = Arc<Mutex<Sg>>;

const SG_EVENT: u64 = 1001;
const SG_SLUG: &str = "tournament/linked-1/event/project-singles";

fn sg_set(id: SetId) -> u64 {
    100_000 + u64::from(id)
}

impl Sg {
    fn sign_up(&mut self, name: &str, user: Option<u64>) {
        let n = self.entrants.len() as u64 + 1;
        self.entrants.push(SgEntrant { id: 5000 + n, participant: 60 + n, name: name.into(), user });
    }

    fn start(&mut self) {
        let format = Format::DoubleElimination { grand_final_reset: true };
        self.bracket = Some(Bracket::new(format, self.entrants.len() as u32).unwrap());
    }

    fn bracket(&self) -> &Bracket {
        self.bracket.as_ref().unwrap()
    }

    fn entrant(&self, seed: u32) -> &SgEntrant {
        &self.entrants[seed as usize - 1]
    }

    fn slot_of(&self, id: SetId, entrant: &Value) -> Option<usize> {
        let entrant = entrant.as_u64().or_else(|| entrant.as_str()?.parse().ok())?;
        (0..2).find(|&slot| self.bracket().player(id, slot).map(|seed| self.entrant(seed).id) == Some(entrant))
    }

    fn set_of(&self, id: &Value) -> Option<SetId> {
        let id = id.as_u64().or_else(|| id.as_str()?.parse().ok())?;
        let set = id.checked_sub(100_000)? as SetId;
        ((set as usize) < self.bracket.as_ref()?.sets().len()).then_some(set)
    }

    fn participant(&self, e: &SgEntrant) -> Value {
        json!({"id": e.participant, "gamerTag": e.name, "user": e.user.map(|id| json!({"id": id}))})
    }

    fn seeds(&self) -> Value {
        let nodes: Vec<Value> = self
            .entrants
            .iter()
            .enumerate()
            .map(|(i, e)| {
                json!({"id": 9000 + i as u64 + 1, "seedNum": i + 1,
                       "entrant": {"id": e.id, "name": e.name, "participants": [self.participant(e)]}})
            })
            .collect();
        json!({"phase": {"seeds": {"pageInfo": {"totalPages": 1}, "nodes": nodes}}})
    }

    /// Every set as start.gg lists it: its grand final's slots the losers' side first, and its
    /// reset gone once the bracket finished without it.
    fn sets(&self) -> Value {
        let Some(bracket) = &self.bracket else {
            return json!({"phaseGroup": {"sets": {"pageInfo": {"totalPages": 1}, "nodes": []}}});
        };
        let winners = bracket.sets().iter().filter(|s| s.side == Side::Winners).map(|s| s.round).max().unwrap_or(1);
        let mut nodes = Vec::new();
        for set in bracket.sets() {
            let status = bracket.status(set.id).unwrap();
            if status == Status::Skipped {
                continue;
            }
            let round = match set.side {
                Side::Losers => -(set.round as i64),
                Side::GrandFinal => winners as i64 + 1,
                Side::GrandFinalReset => winners as i64 + 2,
                _ => set.round as i64,
            };
            let result = bracket.results()[set.id as usize];
            let slot = |slot: usize, index: usize| {
                let (kind, prereq, place) = match set.slots[slot] {
                    Source::Seed(seed) => ("seed", (9000 + seed as u64).to_string(), Value::Null),
                    Source::Winner(from) => ("set", sg_set(from).to_string(), json!(1)),
                    Source::Loser(from) => ("set", sg_set(from).to_string(), json!(2)),
                };
                let entrant = bracket.player(set.id, slot).map(|seed| json!({"id": self.entrant(seed).id}));
                let score = result.map(|r| {
                    if r.how != How::Played && r.winner as usize != slot {
                        -1
                    } else {
                        i64::from(r.score[slot])
                    }
                });
                json!({"slotIndex": index, "prereqType": kind, "prereqId": prereq, "prereqPlacement": place,
                       "entrant": entrant,
                       "standing": score.map(|v| json!({"stats": {"score": {"value": v}}}))})
            };
            let order = if set.side == Side::GrandFinal { [1, 0] } else { [0, 1] };
            let state = if result.is_some() {
                3
            } else if self.playing.contains(&set.id) {
                2
            } else if self.called.contains(&set.id) {
                6
            } else {
                1
            };
            nodes.push(json!({
                "id": sg_set(set.id), "identifier": format!("S{}", set.id), "round": round, "state": state,
                "winnerId": result.and_then(|r| bracket.player(set.id, r.winner as usize)).map(|seed| self.entrant(seed).id),
                "displayScore": result.filter(|r| r.how != How::Played).map(|_| "DQ"),
                "wPlacement": set.winner_place, "lPlacement": set.loser_place, "stream": null,
                "slots": [slot(order[0], 0), slot(order[1], 1)],
            }));
        }
        json!({"phaseGroup": {"sets": {"pageInfo": {"totalPages": 1}, "nodes": nodes}}})
    }

    fn event(&self) -> Value {
        let winners = self
            .bracket
            .as_ref()
            .and_then(|b| b.sets().iter().filter(|s| s.side == Side::Winners).map(|s| s.round).max())
            .unwrap_or(2);
        json!({"event": {
            "id": SG_EVENT, "name": "Project+ Singles", "slug": SG_SLUG, "state": "ACTIVE", "type": 1,
            "numEntrants": self.entrants.len(), "teamRosterSize": null,
            "tournament": {"id": 777, "name": "Linked 1", "slug": "tournament/linked-1", "admins": null},
            "phases": [{"id": 2001, "name": "Bracket", "bracketType": "DOUBLE_ELIMINATION", "state": "ACTIVE",
                        "groupCount": 1, "numSeeds": self.entrants.len(),
                        "phaseGroups": {"nodes": [{"id": 3001, "state": if self.bracket.is_some() { 2 } else { 1 },
                            // The grand final is a best of 5 on start.gg; the rest has no length there.
                            "rounds": [{"number": winners + 1, "bestOf": 5}, {"number": 1, "bestOf": null}]}]}}],
        }})
    }

    /// A mutation, as start.gg takes it.
    fn mutate(&mut self, query: &str, v: &Value) -> Result<Value, String> {
        let name = [
            "markSetCalled",
            "markSetInProgress",
            "reportBracketSet",
            "updateBracketSet",
            "resetSet",
            "generateRegistrationToken",
            "registerForTournament",
        ]
        .into_iter()
        .find(|name| query.contains(&format!("{name}(")))
        .ok_or("an unknown mutation")?;
        if name == "generateRegistrationToken" {
            self.log.push(format!("{name} {}", v["user"]));
            return Ok(json!({ name: format!("reg-{}", v["user"]) }));
        }
        if name == "registerForTournament" {
            let user: u64 =
                v["t"].as_str().and_then(|t| t.strip_prefix("reg-")).and_then(|u| u.parse().ok()).ok_or("bad token")?;
            assert_eq!(v["reg"]["eventIds"], json!([SG_EVENT]));
            self.log.push(format!("{name} {user}"));
            if !self.entrants.iter().any(|e| e.user == Some(user)) {
                self.sign_up(&format!("user {user}"), Some(user));
            }
            return Ok(json!({ name: {"id": 1} }));
        }
        let id = self.set_of(&v["id"]).ok_or("Must start bracket before performing action")?;
        self.log.push(format!("{name} {id}"));
        let bracket = self.bracket.as_mut().unwrap();
        match name {
            "markSetCalled" => {
                self.called.insert(id);
            }
            "markSetInProgress" => {
                self.playing.insert(id);
            }
            "resetSet" => {
                bracket.reset(id, true).map_err(|e| e.to_string())?;
                self.playing.remove(&id);
            }
            _ => {
                let winner = self.slot_of(id, &v["w"]).ok_or("the winner is not in the set")?;
                let bracket = self.bracket.as_mut().unwrap();
                if name == "updateBracketSet"
                    && bracket.results()[id as usize].is_some_and(|r| r.winner as usize != winner)
                {
                    bracket.reset(id, true).map_err(|e| e.to_string())?;
                }
                if v["dq"] == true {
                    bracket.forfeit(id, 1 - winner).map_err(|e| e.to_string())?;
                } else {
                    let games = v["g"].as_array().ok_or("no games")?;
                    let mut score = [0u8; 2];
                    for game in games {
                        score[self.slot_of(id, &game["winnerId"]).ok_or("a game's winner is not in the set")?] += 1;
                    }
                    let bracket = self.bracket.as_mut().unwrap();
                    if bracket.results()[id as usize].is_some() {
                        bracket.rescore(id, score).map_err(|e| e.to_string())?;
                    } else {
                        bracket.report(id, winner, score).map_err(|e| e.to_string())?;
                    }
                    self.games.insert(id, v["g"].clone());
                }
            }
        }
        Ok(json!({ name: {"id": v["id"]} }))
    }
}

/// start.gg: OAuth for `toa` (user 9, who runs tournaments) and the players, and `linked-1`.
async fn startgg_stand_in() -> (String, StartGg) {
    async fn access_token(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
        let code = body["code"].as_str().unwrap_or_default();
        (
            StatusCode::OK,
            Json(
                json!({"access_token": format!("at-{code}"), "expires_in": 604800, "refresh_token": format!("rt-{code}")}),
            ),
        )
    }
    async fn gql(State(sg): State<StartGg>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
        let token = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let query = body["query"].as_str().unwrap_or_default();
        let users: [(&str, u64); 5] = [("toa", 9), ("amy", 101), ("bob", 102), ("dan", 104), ("fay", 106)];
        if query.contains("currentUser") {
            let Some((name, id)) = users.iter().find(|(name, _)| token == format!("Bearer at-{name}")) else {
                return (StatusCode::BAD_REQUEST, Json(json!({"message": "Invalid authentication token"})))
                    .into_response();
            };
            let user = json!({"id": id, "slug": format!("user/{name}"), "player": {"gamerTag": name}});
            return Json(json!({"data": {"currentUser": user}})).into_response();
        }
        let mut sg = sg.lock().unwrap();
        if sg.down {
            return (StatusCode::SERVICE_UNAVAILABLE, "down").into_response();
        }
        // Only the TO's token runs the tournament.
        if token != "Bearer at-toa" {
            return (StatusCode::BAD_REQUEST, Json(json!({"message": "Invalid authentication token"}))).into_response();
        }
        let v = &body["variables"];
        let data = if query.trim_start().starts_with("mutation") {
            match sg.mutate(query, v) {
                Ok(data) => data,
                Err(why) => return Json(json!({"data": null, "errors": [{"message": why}]})).into_response(),
            }
        } else if query.contains("phaseGroup(") {
            sg.sets()
        } else if query.contains("phase(id") {
            sg.seeds()
        } else if query.contains("event(id") {
            let nodes: Vec<Value> = sg
                .entrants
                .iter()
                .map(|e| json!({"id": e.id, "name": e.name, "participants": [sg.participant(e)]}))
                .collect();
            json!({"event": {"entrants": {"pageInfo": {"totalPages": 1}, "nodes": nodes}}})
        } else if query.contains("event(slug") {
            if v["slug"] != SG_SLUG {
                json!({ "event": null })
            } else {
                sg.event()
            }
        } else if query.contains("events {") {
            json!({"tournament": {"events": [{"id": SG_EVENT, "slug": SG_SLUG, "name": "Project+ Singles",
                                              "state": "ACTIVE", "videogame": {"id": 33602}}]}})
        } else if query.contains("participants(query") {
            let nodes: Vec<Value> = sg.entrants.iter().map(|e| sg.participant(e)).collect();
            json!({"tournament": {"id": 777, "name": "Linked 1",
                                  "participants": {"pageInfo": {"totalPages": 1}, "nodes": nodes}}})
        } else {
            panic!("a query the stand-in does not know: {query}");
        };
        Json(json!({ "data": data })).into_response()
    }
    let sg = StartGg::default();
    let app = Router::new()
        .route("/oauth/access_token", post(access_token))
        .route("/gql/alpha", post(gql))
        .with_state(sg.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), sg)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bracket_played_from_startgg() {
    let (url, sg) = startgg_stand_in().await;
    let s = Stack::start(StackOptions { startgg_url: Some(url), ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let (bob, bob_json) = s.create_player("bob@x.test", "bob", "bob").await;
    let (_cat, cat_json) = s.create_player("cat@x.test", "cat", "cat").await;
    let (dan, dan_json) = s.create_player("dan@x.test", "dan", "dan").await;
    let (fay, fay_json) = s.create_player("fay@x.test", "fay", "fay").await;
    s.link_startgg(&toa, "toa", true).await;
    for (session, who) in [(&amy, "amy"), (&bob, "bob"), (&dan, "dan")] {
        s.link_startgg(session, who, false).await;
    }
    // On start.gg: Amy and Bob signed up, and the TO added Cat by name.
    {
        let mut sg = sg.lock().unwrap();
        sg.sign_up("Amy", Some(101));
        sg.sign_up("Bob", Some(102));
        sg.sign_up("Cat", None);
    }
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "Linked 1"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let t = format!("/v1/tournaments/{code}");
    let e = format!("{t}/events/1");
    ok(&s, "POST", &format!("{t}/state"), Some(&toa), json!({"to": "open"})).await;
    // Every set a best of 3 here, so start.gg's lengths show.
    ok(&s, "PUT", &e, Some(&toa), json!({"settings": {"finalsFrom": 0}})).await;

    // Linked: its one event follows the one event there, and its entries are start.gg's.
    let view = ok(
        &s,
        "PUT",
        &format!("{t}/platform"),
        Some(&toa),
        json!({"platform": "startgg", "address": "https://www.start.gg/tournament/linked-1"}),
    )
    .await;
    assert_eq!(event(&view)["platform"]["event"], SG_SLUG);
    assert_eq!(event(&view)["platform"]["url"], format!("https://www.start.gg/{SG_SLUG}"));
    assert_eq!(event(&view)["platform"]["started"], false);
    let amy_uid = amy_json.uid.to_string();
    let bob_uid = bob_json.uid.to_string();
    assert_eq!(
        entries(&view),
        vec![("Amy".into(), Some(amy_uid.clone())), ("Bob".into(), Some(bob_uid.clone())), ("Cat".into(), None)]
    );
    // Each a whole side, whoever of it is known here.
    assert!(event(&view)["entries"].as_array().unwrap().iter().all(|e| e["whole"] == true));
    assert_eq!(view["platform"]["events"][0]["slug"], SG_SLUG, "its events there, for the staff");
    // The list counts them.
    let list = ok(&s, "GET", "/v1/tournaments", Some(&toa), json!(null)).await;
    assert_eq!(list["mine"][0]["events"][0]["entries"], 3);

    // The TO says which account Cat is.
    let view = ok(
        &s,
        "PUT",
        &format!("{t}/platform/match"),
        Some(&toa),
        json!({"id": "p:63", "player": cat_json.connect_code}),
    )
    .await;
    assert_eq!(entries(&view)[2], ("Cat".into(), Some(cat_json.uid.to_string())));

    // Dan enters from the launcher: start.gg enters him, with the TO's token.
    let view = ok(&s, "POST", &format!("{e}/players/{}", dan_json.uid), Some(&dan), json!({"do": "enter"})).await;
    assert_eq!(entries(&view)[3].1.as_deref(), Some(dan_json.uid.to_string().as_str()));
    assert!(event(&view)["you"]["entry"].is_number(), "{}", event(&view)["you"]);
    assert_eq!(&sg.lock().unwrap().log[..], ["generateRegistrationToken 104", "registerForTournament 104"]);
    // Fay has not linked start.gg; leaving, seeding and starting are done there.
    refused(
        &s,
        "POST",
        &format!("{e}/players/{}", fay_json.uid),
        Some(&fay),
        json!({"do": "enter"}),
        409,
        "link_first",
    )
    .await;
    refused(
        &s,
        "POST",
        &format!("{e}/players/{}", amy_json.uid),
        Some(&amy),
        json!({"do": "leave"}),
        409,
        "on_platform",
    )
    .await;
    refused(&s, "PUT", &format!("{e}/seeds"), Some(&toa), json!({"order": []}), 409, "on_platform").await;
    refused(&s, "POST", &format!("{e}/state"), Some(&toa), json!({"to": "running"}), 409, "on_platform").await;

    // The TO starts the bracket on start.gg: it runs here, its first sets called there too.
    sg.lock().unwrap().start();
    let view = check(&s, &t, &toa).await;
    assert_eq!(event(&view)["state"], "running");
    assert_eq!(sets(&view).len(), 7, "four entrants, double elimination with its reset");
    let first = called(&view);
    assert_eq!(first.len(), 2);
    until("the first sets called there", || sg.lock().unwrap().called.len() == 2).await;
    let grand = sets(&view).iter().find(|set| set["side"] == "grand-final").unwrap();
    assert_eq!(grand["bestOf"], 5, "start.gg's round");
    assert_eq!(sets(&view)[0]["bestOf"], 3, "the event's settings");

    // A set played here (its games in order) is reported there with them.
    let set = |id: u64| format!("{e}/sets/{id}");
    let sg_id = |platform: &str| (platform.parse::<u64>().unwrap() - 100_000) as SetId;
    let a = first[0];
    let w = better_here(&view, a);
    let games = if w == 0 { json!([0, 1, 0]) } else { json!([1, 0, 1]) };
    let score = if w == 0 { json!([2, 1]) } else { json!([1, 2]) };
    ok(&s, "POST", &set(a), Some(&toa), json!({"do": "score", "score": score, "games": games})).await;
    let pa = sg_id(&there(&view, a));
    until("the report there", || sg.lock().unwrap().bracket().results()[pa as usize].is_some()).await;
    {
        let sg = sg.lock().unwrap();
        let result = sg.bracket().results()[pa as usize].unwrap();
        assert_eq!((result.winner as usize, result.score[w], result.score[1 - w]), (w, 2, 1));
        assert_eq!(sg.games[&pa].as_array().unwrap().len(), 3);
    }
    // A forfeit is a DQ there.
    let b = first[1];
    let pb = sg_id(&there(&view, b));
    ok(&s, "POST", &set(b), Some(&toa), json!({"do": "forfeit", "loser": 1})).await;
    until("the DQ there", || sg.lock().unwrap().bracket().results()[pb as usize].is_some()).await;
    assert_eq!(sg.lock().unwrap().bracket().results()[pb as usize].unwrap().how, How::Forfeit);
    let view = check(&s, &t, &toa).await;
    let next = called(&view);
    assert_eq!(next.len(), 2, "the winners' and the losers' sets");
    let pc = sg_id(&there(&view, next[0]));
    until("called there", || sg.lock().unwrap().log.iter().any(|w| *w == format!("markSetCalled {pc}"))).await;

    // A result entered on start.gg itself is the result here.
    let c = next[0];
    {
        let mut sg = sg.lock().unwrap();
        let bracket = sg.bracket.as_mut().unwrap();
        let w = better(bracket, pc);
        bracket.report(pc, w, won(w, 2)).unwrap();
    }
    let view = check(&s, &t, &toa).await;
    assert_eq!(sets(&view)[c as usize]["status"], "done");
    assert_eq!(sets(&view)[c as usize]["result"], json!(sg.lock().unwrap().bracket().results()[pc as usize]));
    // Taken back there: taken back here, and called again.
    sg.lock().unwrap().bracket.as_mut().unwrap().reset(pc, true).unwrap();
    let view = check(&s, &t, &toa).await;
    assert!(sets(&view)[c as usize]["result"].is_null());
    assert!(called(&view).contains(&c));

    // start.gg does not answer: the results here wait, and the set they call is held.
    sg.lock().unwrap().down = true;
    let d = next[1];
    let pd = sg_id(&there(&view, d));
    for id in [c, d] {
        let w = better_here(&view, id);
        ok(&s, "POST", &set(id), Some(&toa), json!({"do": "report", "winner": w, "score": won(w, 2)})).await;
    }
    let mut view = Value::Null;
    for _ in 0..100 {
        view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
        if event(&view)["platform"]["down"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let link = &event(&view)["platform"];
    assert_eq!((link["down"].clone(), link["problem"].clone()), (json!(true), json!("down")), "{link}");
    assert!(link["queued"].as_i64().unwrap() >= 1, "{link}");
    let held: Vec<&Value> = sets(&view).iter().filter(|set| set["linkHeld"] == true).collect();
    assert!(!held.is_empty() && held.iter().all(|set| set["held"] == true), "the set called meanwhile is held");
    assert!(sg.lock().unwrap().bracket().results()[pc as usize].is_none());
    // It answers again: written, and the held set goes on.
    sg.lock().unwrap().down = false;
    let view = check(&s, &t, &toa).await;
    assert!(sg.lock().unwrap().bracket().results()[pc as usize].is_some());
    assert!(sg.lock().unwrap().bracket().results()[pd as usize].is_some());
    let link = &event(&view)["platform"];
    assert_eq!((link["down"].clone(), link["queued"].clone()), (json!(false), json!(0)), "{link}");
    assert!(sets(&view).iter().all(|set| set["linkHeld"] == false && set["held"] == false));

    // The rest, the better seed winning: every result there, the bracket complete in both.
    for _ in 0..10 {
        let view = check(&s, &t, &toa).await;
        let Some(&id) = called(&view).first() else { break };
        let w = better_here(&view, id);
        let p = sg_id(&there(&view, id));
        ok(&s, "POST", &set(id), Some(&toa), json!({"do": "report", "winner": w, "score": won(w, 2)})).await;
        until("the report there", || sg.lock().unwrap().bracket().results()[p as usize].is_some()).await;
    }
    let view = check(&s, &t, &toa).await;
    assert_eq!(event(&view)["state"], "complete");
    let theirs = sg.lock().unwrap().bracket().clone();
    assert!(theirs.is_complete());
    let mut places: Vec<(i64, i64)> = event(&view)["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["seed"].as_i64().unwrap(), e["place"].as_i64().unwrap()))
        .collect();
    let mut expected: Vec<(i64, i64)> =
        theirs.placements().iter().map(|p| (i64::from(p.seed), i64::from(p.place))).collect();
    expected.sort();
    places.sort();
    assert_eq!(places, expected, "start.gg's standings");
    assert_eq!(event(&view)["platform"]["failed"], 0);
    s.shutdown().await;
}

// ------------------------------------------------------------------ parry.gg

/// parry.gg as far as a linked event goes: one tournament, `weekly-9`, with one event,
/// `p-singles`; its bracket once started (from here: `StartBracket`).
#[derive(Default)]
struct Pg {
    users: Vec<(String, String)>,
    bracket: Option<Bracket>,
    started: bool,
    called: HashSet<SetId>,
    playing: HashSet<SetId>,
    checked_in: HashSet<(SetId, u64)>,
    /// The games reported of a match not finished yet.
    games: BTreeMap<SetId, usize>,
    log: Vec<String>,
}

type ParryGg = Arc<Mutex<Pg>>;

const PG_TOURNAMENT: &str = "01a1f586-0000-7000-8000-000000000009";

fn pg_match(id: SetId) -> String {
    format!("m-{id:04}")
}

impl Pg {
    fn set_of(&self, id: &Value) -> Option<SetId> {
        id.as_str()?.strip_prefix("m-")?.parse().ok()
    }

    fn bracket_json(&self) -> Value {
        let bracket = self.bracket.as_ref().unwrap();
        let mut feeds: BTreeMap<SetId, (Option<SetId>, Option<SetId>)> = BTreeMap::new();
        for set in bracket.sets() {
            for source in set.slots {
                match source {
                    Source::Winner(from) => feeds.entry(from).or_default().0 = Some(set.id),
                    Source::Loser(from) => feeds.entry(from).or_default().1 = Some(set.id),
                    Source::Seed(_) => {}
                }
            }
        }
        let matches: Vec<Value> = bracket
            .sets()
            .iter()
            .map(|set| {
                let result = bracket.results()[set.id as usize];
                let status = bracket.status(set.id).unwrap();
                let prev = |slot: usize| match set.slots[slot] {
                    Source::Winner(from) | Source::Loser(from) => json!(pg_match(from)),
                    Source::Seed(_) => Value::Null,
                };
                let slot = |slot: usize| {
                    let mut row = json!({"slot": slot});
                    if let Some(seed) = bracket.player(set.id, slot) {
                        row["seedId"] = json!(format!("s-{seed}"));
                    }
                    if let Some(r) = result {
                        let won = r.winner as usize == slot;
                        row["placement"] = json!(if won { 0 } else { 1 });
                        row["score"] = json!(r.score[slot]);
                        row["state"] =
                            json!(if r.how != How::Played && !won { "SLOT_STATE_DQ" } else { "SLOT_STATE_NUMERIC" });
                    }
                    row
                };
                let state = match (result, status) {
                    (Some(_), _) => "MATCH_STATE_COMPLETED",
                    _ if self.playing.contains(&set.id) => "MATCH_STATE_IN_PROGRESS",
                    _ if self.called.contains(&set.id) => "MATCH_STATE_CALLED",
                    (_, Status::Ready) => "MATCH_STATE_READY",
                    _ => "MATCH_STATE_PENDING",
                };
                let (to_winner, to_loser) = feeds.get(&set.id).copied().unwrap_or_default();
                json!({
                    "id": pg_match(set.id), "identifier": format!("M{}", set.id), "round": set.round,
                    "winnersSide": set.side != Side::Losers,
                    "grandFinals": matches!(set.side, Side::GrandFinal | Side::GrandFinalReset),
                    "prevMatchId1": prev(0), "prevMatchId2": prev(1),
                    "winnersMatchId": to_winner.map(pg_match), "losersMatchId": to_loser.map(pg_match),
                    "state": state, "slots": [slot(0), slot(1)],
                    "winnersPlacement": set.winner_place.unwrap_or(0), "losersPlacement": set.loser_place.unwrap_or(0),
                })
            })
            .collect();
        let state = if bracket.is_complete() {
            "BRACKET_STATE_COMPLETED"
        } else if self.started {
            "BRACKET_STATE_IN_PROGRESS"
        } else {
            "BRACKET_STATE_READY"
        };
        json!({"id": "br-1", "state": state, "type": "BRACKET_TYPE_DOUBLE_ELIMINATION", "matches": matches,
               "seeds": self.seeds()})
    }

    fn seeds(&self) -> Vec<Value> {
        self.users
            .iter()
            .enumerate()
            .map(|(i, (user, tag))| {
                let n = i + 1;
                json!({"id": format!("s-{n}"), "seed": n, "eventEntrant": {
                    "id": format!("ee-{n}"), "eventId": "ev-1", "name": tag, "seed": n,
                    "entrant": {"id": format!("en-{n}"), "users": [{"id": user, "gamerTag": tag}]}}})
            })
            .collect()
    }
}

async fn parry_stand_in() -> (String, ParryGg) {
    async fn handler(State(pg): State<ParryGg>, Path(path): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
        let keyed = headers.get("x-api-key").and_then(|v| v.to_str().ok()) == Some("e2e-parry-key");
        let json_form = headers.get("content-type").and_then(|v| v.to_str().ok()) == Some("application/json");
        let method = path.rsplit('/').next().unwrap_or_default().to_string();
        let mut pg = pg.lock().unwrap();
        if !json_form {
            return match method.as_str() {
                // The bot is a manager of the tournament.
                "GetTournamentPermission" => grpc_ok(&number(1, 2)),
                "GetTournamentRegistrations" => {
                    let mut out = Vec::new();
                    for (user, tag) in &pg.users {
                        let mut u = bytes(1, user.as_bytes());
                        u.extend(bytes(2, tag.as_bytes()));
                        let mut registration = bytes(1, PG_TOURNAMENT.as_bytes());
                        registration.extend(bytes(5, &u));
                        out.extend(bytes(1, &registration));
                    }
                    grpc_ok(&out)
                }
                _ => (StatusCode::NOT_FOUND, "no").into_response(),
            };
        }
        let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
        let writes = [
            "StartBracket",
            "CallMatch",
            "SetMatchCheckIn",
            "StartMatch",
            "BatchReportMatchGames",
            "SetMatchResult",
            "ResetMatch",
        ];
        if writes.contains(&method.as_str()) {
            if !keyed {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({"code": 7, "message": "User lacks required permission is_reporter on tournament"})),
                )
                    .into_response();
            }
            let id = pg.set_of(&asked["id"]).or_else(|| pg.set_of(&asked["matchId"]));
            pg.log.push(format!("{method} {}", id.map_or("-".to_string(), |id| id.to_string())));
        }
        let refuse = |why: &str| (StatusCode::BAD_REQUEST, Json(json!({"code": 9, "message": why}))).into_response();
        let answer = match method.as_str() {
            "GetTournament" => {
                if asked["tournamentSlug"] != "weekly-9" {
                    return (StatusCode::NOT_FOUND, Json(json!({"code": 5}))).into_response();
                }
                json!({"tournament": {"id": PG_TOURNAMENT, "name": "Weekly 9",
                    "events": [{"id": "ev-1", "slug": "p-singles", "name": "P+ Singles"}],
                    "registrationFormFields": [{"id": "q1", "label": "Brawl Online connect code (CODE#123)",
                                                "fieldType": "FORM_FIELD_TYPE_TEXT"}]}})
            }
            "GetEvent" => {
                let path = &asked["identifier"]["eventSlugPath"];
                if path["tournamentSlug"] != "weekly-9" || path["eventSlug"] != "p-singles" {
                    return (StatusCode::NOT_FOUND, Json(json!({"code": 5}))).into_response();
                }
                let bracket = if pg.bracket.is_some() {
                    pg.bracket_json()
                } else {
                    json!({"id": "br-1", "state": "BRACKET_STATE_PENDING"})
                };
                json!({"event": {"id": "ev-1", "tournamentId": PG_TOURNAMENT, "name": "P+ Singles", "slug": "p-singles",
                    "entrantSize": 1, "entrantCount": pg.users.len(),
                    "phases": [{"id": "ph-1", "name": "main", "bracketType": "BRACKET_TYPE_DOUBLE_ELIMINATION",
                                "numBrackets": 1, "brackets": [bracket]}]}})
            }
            "GetBracket" => match pg.bracket {
                Some(_) => json!({"bracket": pg.bracket_json()}),
                None => json!({"bracket": {"id": "br-1", "state": "BRACKET_STATE_PENDING", "seeds": pg.seeds()}}),
            },
            "GetEventEntrants" => {
                let entrants: Vec<Value> = pg.seeds().into_iter().map(|seed| seed["eventEntrant"].clone()).collect();
                json!({ "eventEntrants": entrants })
            }
            "StartBracket" => {
                let n = pg.users.len() as u32;
                pg.bracket = Some(Bracket::new(Format::DoubleElimination { grand_final_reset: true }, n).unwrap());
                pg.started = true;
                json!({"bracket": pg.bracket_json()})
            }
            _ => {
                let Some(id) = pg.set_of(&asked["id"]).or_else(|| pg.set_of(&asked["matchId"])) else {
                    return refuse("no such match");
                };
                let ready = pg.bracket.as_ref().and_then(|b| b.status(id).ok()) == Some(Status::Ready);
                match method.as_str() {
                    "CallMatch" if ready => {
                        pg.called.insert(id);
                    }
                    "SetMatchCheckIn" if ready => {
                        let slot = asked["slot"].as_u64().unwrap_or(0);
                        pg.checked_in.insert((id, slot));
                    }
                    "StartMatch" if ready => {
                        pg.playing.insert(id);
                    }
                    "BatchReportMatchGames" => {
                        let games = asked["matchGames"].as_array().cloned().unwrap_or_default();
                        let mut score = [0u8; 2];
                        for game in &games {
                            for slot in game["slots"].as_array().unwrap() {
                                if slot["score"] == 1 {
                                    score[slot["slot"].as_u64().unwrap() as usize] += 1;
                                }
                            }
                        }
                        let bracket = pg.bracket.as_mut().unwrap();
                        if asked["finalize"] == true {
                            let winner = if score[0] > score[1] { 0 } else { 1 };
                            let done = if bracket.results()[id as usize].is_some() {
                                if bracket.results()[id as usize].unwrap().winner as usize != winner {
                                    return refuse("the match has a result");
                                }
                                bracket.rescore(id, score)
                            } else {
                                bracket.report(id, winner, score).map(drop)
                            };
                            if let Err(e) = done {
                                return refuse(&e.to_string());
                            }
                            pg.games.remove(&id);
                        } else {
                            pg.games.insert(id, games.len());
                        }
                    }
                    "SetMatchResult" => {
                        let slots = asked["result"]["slots"].as_array().unwrap();
                        let loser = slots
                            .iter()
                            .find(|s| s["state"] == "SLOT_STATE_DQ")
                            .map(|s| s["slot"].as_u64().unwrap_or(0) as usize);
                        let Some(loser) = loser else { return refuse("a result without a DQ") };
                        if let Err(e) = pg.bracket.as_mut().unwrap().forfeit(id, loser) {
                            return refuse(&e.to_string());
                        }
                    }
                    "ResetMatch" => {
                        if let Err(e) = pg.bracket.as_mut().unwrap().reset(id, true) {
                            return refuse(&e.to_string());
                        }
                        pg.playing.remove(&id);
                    }
                    _ => return refuse("the match is not ready"),
                }
                json!({})
            }
        };
        Json(answer).into_response()
    }
    let pg = ParryGg::default();
    let app = Router::new().route("/{*path}", post(handler)).with_state(pg.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), pg)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bracket_played_from_parry() {
    let (url, pg) = parry_stand_in().await;
    let s = Stack::start(StackOptions { parry_url: Some(url), ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = Vec::new();
    for name in ["ann", "ben", "cid", "dee"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    pg.lock().unwrap().users = ["Ann", "Ben", "Cid", "Dee"]
        .iter()
        .enumerate()
        .map(|(i, tag)| (format!("pu-{}", i + 1), tag.to_string()))
        .collect();
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "Weekly 9"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let t = format!("/v1/tournaments/{code}");
    let e = format!("{t}/events/1");
    ok(&s, "POST", &format!("{t}/state"), Some(&toa), json!({"to": "open"})).await;
    ok(&s, "PUT", &e, Some(&toa), json!({"settings": {"finalsFrom": 0}})).await;
    let view = ok(
        &s,
        "PUT",
        &format!("{t}/platform"),
        Some(&toa),
        json!({"platform": "parry", "address": "parry.gg/weekly-9"}),
    )
    .await;
    assert_eq!(event(&view)["platform"]["event"], "weekly-9/p-singles");
    assert_eq!(entries(&view).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Ann", "Ben", "Cid", "Dee"]);
    // Nobody here is anybody there yet: the TO matches each.
    for (i, (_, json)) in players.iter().enumerate() {
        ok(
            &s,
            "PUT",
            &format!("{t}/platform/match"),
            Some(&toa),
            json!({"id": format!("pu-{}", i + 1), "player": json.connect_code}),
        )
        .await;
    }
    let view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
    assert!(entries(&view)
        .iter()
        .zip(&players)
        .all(|((_, uid), (_, json))| uid.as_deref() == Some(json.uid.to_string().as_str())));
    // Entering is on parry.gg; the bracket is started from here.
    let (ann, ann_json) = &players[0];
    refused(
        &s,
        "POST",
        &format!("{e}/players/{}", ann_json.uid),
        Some(ann),
        json!({"do": "enter"}),
        409,
        "on_platform",
    )
    .await;
    let view = ok(&s, "POST", &format!("{e}/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!(event(&view)["state"], "running");
    assert_eq!(sets(&view).len(), 7);
    let first = called(&view);
    until("called there", || pg.lock().unwrap().called.len() == 2).await;
    // parry.gg has no set lengths: the event's.
    assert!(sets(&view).iter().all(|set| set["bestOf"] == 3));

    // A player answers: checked in there.
    let set = |id: u64| format!("{e}/sets/{id}");
    let pg_id = |platform: &str| platform.strip_prefix("m-").unwrap().parse::<SetId>().unwrap();
    let a = first[0];
    let pa = pg_id(&there(&view, a));
    let seed_of = |entry: &Value| {
        event(&view)["entries"].as_array().unwrap().iter().find(|e| e["id"] == *entry).and_then(|e| e["seed"].as_u64())
    };
    let seed = seed_of(&sets(&view)[a as usize]["entries"][0]).unwrap();
    let (session, _) = &players[seed as usize - 1];
    ok(&s, "POST", &set(a), Some(session), json!({"do": "answer"})).await;
    until("checked in there", || pg.lock().unwrap().checked_in.contains(&(pa, 0))).await;
    // The games as they come, then the result.
    ok(&s, "POST", &set(a), Some(&toa), json!({"do": "score", "score": [1, 0], "games": [0]})).await;
    until("the first game there", || pg.lock().unwrap().games.get(&pa) == Some(&1)).await;
    ok(&s, "POST", &set(a), Some(&toa), json!({"do": "score", "score": [1, 1], "games": [0, 1]})).await;
    until("the second game there", || pg.lock().unwrap().games.get(&pa) == Some(&2)).await;
    ok(&s, "POST", &set(a), Some(&toa), json!({"do": "score", "score": [2, 1], "games": [0, 1, 0]})).await;
    until("the result there", || pg.lock().unwrap().bracket.as_ref().unwrap().results()[pa as usize].is_some()).await;
    assert_eq!(pg.lock().unwrap().bracket.as_ref().unwrap().results()[pa as usize].unwrap().score, [2, 1]);
    // Corrected here (the same winner): corrected there.
    ok(&s, "POST", &set(a), Some(&toa), json!({"do": "report", "winner": 0, "score": [2, 0]})).await;
    until("the correction there", || {
        pg.lock().unwrap().bracket.as_ref().unwrap().results()[pa as usize].is_some_and(|r| r.score == [2, 0])
    })
    .await;
    // A forfeit: the loser disqualified there.
    let b = first[1];
    let pb = pg_id(&there(&view, b));
    ok(&s, "POST", &set(b), Some(&toa), json!({"do": "forfeit", "loser": 0})).await;
    until("the DQ there", || pg.lock().unwrap().bracket.as_ref().unwrap().results()[pb as usize].is_some()).await;
    assert_eq!(pg.lock().unwrap().bracket.as_ref().unwrap().results()[pb as usize].unwrap().how, How::Forfeit);
    // Taken back here: taken back there.
    ok(&s, "POST", &set(b), Some(&toa), json!({"do": "reset", "withLater": true})).await;
    until("the reset there", || pg.lock().unwrap().bracket.as_ref().unwrap().results()[pb as usize].is_none()).await;
    // A result entered on parry.gg itself is the result here.
    pg.lock().unwrap().bracket.as_mut().unwrap().report(pb, 1, [0, 2]).unwrap();
    let view = check(&s, &t, &toa).await;
    assert_eq!(sets(&view)[b as usize]["result"]["winner"], 1);

    // The rest, the better seed winning.
    for _ in 0..10 {
        let view = check(&s, &t, &toa).await;
        let Some(&id) = called(&view).first() else { break };
        let w = better_here(&view, id);
        let p = pg_id(&there(&view, id));
        ok(&s, "POST", &set(id), Some(&toa), json!({"do": "report", "winner": w, "score": won(w, 2)})).await;
        until("the report there", || pg.lock().unwrap().bracket.as_ref().unwrap().results()[p as usize].is_some())
            .await;
    }
    let view = check(&s, &t, &toa).await;
    assert_eq!(event(&view)["state"], "complete");
    let theirs = pg.lock().unwrap().bracket.clone().unwrap();
    assert!(theirs.is_complete());
    let mut places: Vec<(i64, i64)> = event(&view)["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["seed"].as_i64().unwrap(), e["place"].as_i64().unwrap()))
        .collect();
    let mut expected: Vec<(i64, i64)> =
        theirs.placements().iter().map(|p| (i64::from(p.seed), i64::from(p.place))).collect();
    places.sort();
    expected.sort();
    assert_eq!(places, expected, "parry.gg's standings");
    assert_eq!(event(&view)["platform"]["failed"], 0, "{}", event(&view)["platform"]);
    let log = pg.lock().unwrap().log.clone();
    assert!(log.iter().any(|w| w.starts_with("StartBracket")) && log.iter().any(|w| w.starts_with("SetMatchResult")));
    s.shutdown().await;
}
