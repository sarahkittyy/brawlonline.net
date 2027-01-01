//! End-to-end: connections (`docs/design/tournaments.md` §21, `accounts/src/links.rs`,
//! `accounts/src/tournaments/platform.rs`), against stand-ins for parry.gg and start.gg: a
//! tournament played from a parry.gg one (the staff's alerts, the sign-ups read, a typed connect
//! code asking its account, Yes and No, a reset, an unlink, a TO's match by hand), one played
//! from start.gg (the owner's token, participants with and without accounts), and the website's
//! connect page (start.gg's answer kept until the account approves it).

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use e2e::{Stack, StackOptions};
use serde_json::{json, Value};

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

/// A unary gRPC-web answer: the message's frame, then the trailers' frame.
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

/// A refusal: in the headers alone, as parry.gg sends it.
fn grpc_refused(status: &str, message: &str) -> Response {
    let headers = [
        ("content-type", "application/grpc-web+proto".to_string()),
        ("grpc-status", status.to_string()),
        ("grpc-message", message.replace(' ', "%20")),
    ];
    (headers, Vec::<u8>::new()).into_response()
}

// ------------------------------------------------------------------ parry.gg

#[derive(Clone, Default)]
struct SignUp {
    user: &'static str,
    tag: &'static str,
    anonymous: bool,
    /// What they typed for the connect code question, when they answered it.
    typed: Option<String>,
}

#[derive(Default)]
struct ParryState {
    /// 0 nothing, 1 admin, 2 manager, 3 reporter.
    bot: u64,
    /// The tournament is hidden: only its admins see it.
    hidden: bool,
    /// (id, label, type) of the sign-up's questions.
    questions: Vec<(String, String, &'static str)>,
    sign_ups: Vec<SignUp>,
    /// How many times the sign-ups were read.
    reads: usize,
}

type Parry = Arc<Mutex<ParryState>>;

const TOURNAMENT: &str = "01a1f586-0000-7000-8000-000000000001";

/// parry.gg, as far as a linked tournament goes: one tournament, `weekly-7`.
async fn parry_stand_in() -> (String, Parry) {
    async fn handler(
        State(state): State<Parry>,
        Path(path): Path<String>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let keyed = headers.get("x-api-key").and_then(|v| v.to_str().ok()) == Some("e2e-parry-key");
        let json_form = headers.get("content-type").and_then(|v| v.to_str().ok()) == Some("application/json");
        let mut state = state.lock().unwrap();
        let method = path.rsplit('/').next().unwrap_or_default();
        let sees = !state.hidden || (keyed && state.bot != 0);
        match (method, json_form) {
            ("GetTournament", true) => {
                let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
                if asked["tournamentSlug"] != "weekly-7" || !sees {
                    return (StatusCode::NOT_FOUND, Json(json!({"code": 5}))).into_response();
                }
                let fields: Vec<Value> = state
                    .questions
                    .iter()
                    .map(|(id, label, kind)| {
                        json!({"id": id, "label": label, "fieldType": kind, "required": true, "enabled": true})
                    })
                    .collect();
                Json(json!({"tournament": {"id": TOURNAMENT, "name": "Weekly 7", "registrationFormFields": fields}}))
                    .into_response()
            }
            ("GetTournamentAttendees", true) => {
                let attendees: Vec<Value> = state
                    .sign_ups
                    .iter()
                    .map(|s| json!({"user": {"id": s.user, "gamerTag": s.tag, "isAnonymous": s.anonymous}}))
                    .collect();
                Json(json!({ "attendees": attendees })).into_response()
            }
            // The calls of its own site: binary only (the JSON form has no such address).
            (_, true) => {
                (StatusCode::NOT_FOUND, "<html><body><h1>Resource not found</h1></body></html>").into_response()
            }
            ("GetTournamentPermission", false) => {
                if !keyed {
                    return grpc_refused("3", "No user identity provided.");
                }
                let level = state.bot;
                grpc_ok(&if level == 0 { Vec::new() } else { number(1, level) })
            }
            ("GetTournamentRegistrations", false) => {
                if !keyed || !matches!(state.bot, 1 | 2) {
                    return grpc_refused("7", "User lacks required permission is_manager on tournament");
                }
                state.reads += 1;
                let mut out = Vec::new();
                for sign_up in &state.sign_ups {
                    let mut user = bytes(1, sign_up.user.as_bytes());
                    user.extend(bytes(2, sign_up.tag.as_bytes()));
                    if sign_up.anonymous {
                        user.extend(number(13, 1));
                    }
                    let mut registration = bytes(1, TOURNAMENT.as_bytes());
                    registration.extend(bytes(5, &user));
                    // Every question answered, the code one with what they typed, as a string value.
                    if let Some(typed) = &sign_up.typed {
                        for (id, label, _) in &state.questions {
                            let value = if label.to_lowercase().contains("connect code") {
                                bytes(3, typed.as_bytes())
                            } else {
                                // A number: `google.protobuf.Value.number_value`, a double.
                                let mut value = vec![(2 << 3) | 1];
                                value.extend_from_slice(&11f64.to_le_bytes());
                                value
                            };
                            let mut answer = bytes(1, id.as_bytes());
                            answer.extend(bytes(2, label.as_bytes()));
                            answer.extend(bytes(4, &value));
                            registration.extend(bytes(8, &answer));
                        }
                    }
                    out.extend(bytes(1, &registration));
                }
                grpc_ok(&out)
            }
            ("CreateTournamentFormField", false) => {
                if !keyed || !matches!(state.bot, 1 | 2) {
                    return grpc_refused("7", "User lacks required permission is_manager on tournament");
                }
                // The label is the request's field 2 {1: label}: found by its text.
                let label = "Brawl Online connect code (CODE#123)";
                assert!(body.windows(label.len()).any(|w| w == label.as_bytes()), "the question's label");
                let id = format!("q{}", state.questions.len() + 1);
                state.questions.push((id.clone(), label.to_string(), "FORM_FIELD_TYPE_TEXT"));
                let mut field = bytes(1, id.as_bytes());
                field.extend(bytes(2, label.as_bytes()));
                grpc_ok(&bytes(1, &field))
            }
            _ => grpc_refused("12", "unimplemented"),
        }
    }
    let state = Parry::default();
    let app = Router::new().route("/{*path}", post(handler)).with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), state)
}

/// The tournament's people as (name, state), in the view's order.
fn people(view: &Value) -> Vec<(String, String)> {
    view["platform"]["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap().to_string(), p["state"].as_str().unwrap().to_string()))
        .collect()
}

fn person<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["platform"]["people"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap_or(&Value::Null)
}

fn alerts(view: &Value) -> Vec<String> {
    view["platform"]["alerts"].as_array().unwrap().iter().map(|a| a["kind"].as_str().unwrap().to_string()).collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tournament_played_from_parry() {
    let (parry, there) = parry_stand_in().await;
    let s = Stack::start(StackOptions { parry_url: Some(parry), ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let (moda, moda_json) = s.create_player("moda@x.test", "moda", "moda").await;
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let (bo, bo_json) = s.create_player("bo@x.test", "bo", "bo").await;
    let (cy, _) = s.create_player("cy@x.test", "cy", "cy").await;
    let amy_code = amy_json.connect_code.clone();
    let bo_code = bo_json.connect_code.clone();

    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "Weekly 7"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let t = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{t}/state"), Some(&toa), json!({"to": "open"})).await;
    ok(&s, "PUT", &format!("{t}/staff/{}", moda_json.uid), Some(&toa), json!({"role": "mod"})).await;
    assert_eq!(made["platform"], Value::Null);
    let list = ok(&s, "GET", "/v1/tournaments", Some(&amy), json!(null)).await;
    assert_eq!(list["others"][0]["platform"], Value::Null);

    // Which tournament: its admins say, by its address there. Hidden there and the bot not in
    // it, it cannot be seen: the one thing to do is add the bot.
    there.lock().unwrap().hidden = true;
    let platform = format!("{t}/platform");
    refused(&s, "PUT", &platform, Some(&amy), json!({"platform": "parry", "address": "weekly-7"}), 403, "not_staff")
        .await;
    refused(&s, "PUT", &platform, Some(&moda), json!({"platform": "parry", "address": "weekly-7"}), 403, "not_staff")
        .await;
    refused(&s, "PUT", &platform, Some(&toa), json!({"platform": "parry", "address": "parry.gg/"}), 400, "invalid")
        .await;
    refused(&s, "PUT", &platform, Some(&toa), json!({"platform": "challonge", "address": "x"}), 400, "invalid").await;
    let view = ok(
        &s,
        "PUT",
        &platform,
        Some(&toa),
        json!({"platform": "parry", "address": "https://parry.gg/weekly-7/singles"}),
    )
    .await;
    let p = &view["platform"];
    assert_eq!(
        (p["platform"].as_str(), p["ref"].as_str(), p["url"].as_str()),
        (Some("parry"), Some("weekly-7"), Some("https://parry.gg/weekly-7"))
    );
    assert_eq!(alerts(&view), ["bot"]);
    let list = ok(&s, "GET", "/v1/tournaments", Some(&amy), json!(null)).await;
    assert_eq!(list["others"][0]["platform"], "parry");
    // The alerts are the staff's; anyone sees which platform and who is in it.
    let theirs = ok(&s, "GET", &t, Some(&amy), json!(null)).await;
    assert_eq!(
        (theirs["platform"]["alerts"].clone(), theirs["platform"]["platform"].as_str()),
        (Value::Null, Some("parry"))
    );
    assert_eq!(theirs["platform"]["you"], json!({"linked": false, "entrant": null, "request": null}));
    assert_eq!(ok(&s, "GET", &t, None, json!(null)).await["platform"]["you"], Value::Null);

    // A reporter reads no sign-ups and adds no question. A manager can add the question for them.
    there.lock().unwrap().bot = 3;
    there.lock().unwrap().questions.push(("q0".into(), "code".into(), "FORM_FIELD_TYPE_NUMERIC"));
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let check = format!("{t}/platform/check");
    let view = ok(&s, "POST", &check, Some(&toa), json!({})).await;
    assert_eq!(view["platform"]["alerts"], json!([{"kind": "bot"}, {"kind": "question", "fix": false}]));
    assert_eq!(view["platform"]["name"], "Weekly 7");
    refused(&s, "POST", &format!("{t}/platform/fix"), Some(&toa), json!({"what": "question"}), 502, "platform").await;
    there.lock().unwrap().bot = 2;
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let view = ok(&s, "POST", &check, Some(&toa), json!({})).await;
    assert_eq!(view["platform"]["alerts"], json!([{"kind": "question", "fix": true}]));
    refused(&s, "POST", &format!("{t}/platform/fix"), Some(&moda), json!({"what": "question"}), 403, "not_staff").await;
    refused(&s, "POST", &format!("{t}/platform/fix"), Some(&toa), json!({"what": "seeds"}), 409, "cannot").await;
    let view = ok(&s, "POST", &format!("{t}/platform/fix"), Some(&toa), json!({"what": "question"})).await;
    assert_eq!(alerts(&view), Vec::<String>::new());
    assert_eq!(there.lock().unwrap().questions.len(), 2);

    // Five sign up there. Amy types her code loosely, Cy types Amy's too, Bo makes a typo, Dee
    // answers with no code at all, and someone was added by name.
    let loose = amy_code.to_lowercase().replace('#', " ");
    there.lock().unwrap().sign_ups = vec![
        SignUp { user: "p-amy", tag: "Amy on parry", typed: Some(loose), ..Default::default() },
        SignUp { user: "p-cy", tag: "Cy on parry", typed: Some(amy_code.clone()), ..Default::default() },
        SignUp { user: "p-bo", tag: "Bo on parry", typed: Some(format!("{bo_code}9")), ..Default::default() },
        SignUp { user: "p-dee", tag: "Dee on parry", typed: Some("dee".into()), ..Default::default() },
        SignUp { user: "p-name", tag: "Added by name", anonymous: true, ..Default::default() },
    ];
    // Asked again within ten seconds, the platform is not read again.
    let reads = there.lock().unwrap().reads;
    ok(&s, "POST", &check, Some(&amy), json!({})).await;
    assert_eq!(there.lock().unwrap().reads, reads);
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let view = ok(&s, "POST", &check, Some(&toa), json!({})).await;
    assert_eq!(
        people(&view),
        pairs(&[
            ("Added by name", "name"),
            ("Amy on parry", "asked"),
            ("Bo on parry", "typo"),
            ("Cy on parry", "asked"),
            ("Dee on parry", "typo"),
        ])
    );
    assert_eq!(view["platform"]["unlinked"], 5);
    // The staff see what was typed and whom it asked; nobody else does.
    assert_eq!(person(&view, "Bo on parry")["typed"], format!("{bo_code}9"));
    assert_eq!(person(&view, "Cy on parry")["asked"]["connectCode"], amy_code);
    assert_eq!(person(&view, "Amy on parry")["url"], "https://parry.gg/profile/p-amy");
    let theirs = ok(&s, "GET", &t, Some(&bo), json!(null)).await;
    assert_eq!(
        (person(&theirs, "Bo on parry")["typed"].clone(), person(&theirs, "Cy on parry")["asked"].clone()),
        (Value::Null, Value::Null)
    );
    // Nor why someone is not linked: to anyone but the staff they are not linked, or added by name.
    assert_eq!(
        people(&theirs),
        pairs(&[
            ("Added by name", "name"),
            ("Amy on parry", "unlinked"),
            ("Bo on parry", "unlinked"),
            ("Cy on parry", "unlinked"),
            ("Dee on parry", "unlinked"),
        ])
    );

    // Amy is asked twice: by her own parry.gg user and by Cy's. Each names the tournament.
    let links = ok(&s, "GET", "/v1/me/links", Some(&amy), json!(null)).await;
    let requests = links["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        (requests[0]["name"].as_str(), requests[0]["url"].as_str()),
        (Some("Amy on parry"), Some("https://parry.gg/profile/p-amy"))
    );
    assert_eq!(requests[0]["tournament"], json!({"code": code, "name": "Weekly 7"}));
    assert_eq!((links["declined"].as_u64(), links["links"].as_array().map(Vec::len)), (Some(0), Some(0)));
    let theirs = ok(&s, "GET", &t, Some(&amy), json!(null)).await;
    assert!(theirs["platform"]["you"]["request"].is_i64());
    // Reading again asks nobody twice.
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    ok(&s, "POST", &check, Some(&toa), json!({})).await;
    assert_eq!(ok(&s, "GET", "/v1/me/links", Some(&amy), json!(null)).await["requests"].as_array().unwrap().len(), 2);
    assert_eq!(ok(&s, "GET", "/v1/me/links", Some(&bo), json!(null)).await["requests"], json!([]));

    // No to Cy's: that user is not asked about again. Nobody answers another's request.
    let (own, cys) = (requests[0]["id"].as_i64().unwrap(), requests[1]["id"].as_i64().unwrap());
    refused(&s, "POST", &format!("/v1/me/links/requests/{cys}"), Some(&bo), json!({"yes": true}), 404, "no_request")
        .await;
    let links = ok(&s, "POST", &format!("/v1/me/links/requests/{cys}"), Some(&amy), json!({"yes": false})).await;
    assert_eq!((links["requests"].as_array().unwrap().len(), links["declined"].as_u64()), (1, Some(1)));
    refused(&s, "POST", &format!("/v1/me/links/requests/{cys}"), Some(&amy), json!({"yes": true}), 404, "no_request")
        .await;
    let view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
    assert_eq!(person(&view, "Cy on parry")["state"], "declined");
    // Yes to her own: linked for good.
    let links = ok(&s, "POST", &format!("/v1/me/links/requests/{own}"), Some(&amy), json!({"yes": true})).await;
    assert_eq!(links["requests"], json!([]));
    let link = &links["links"][0];
    assert_eq!(
        (link["platform"].as_str(), link["id"].as_str(), link["name"].as_str(), link["url"].as_str()),
        (Some("parry"), Some("p-amy"), Some("Amy on parry"), Some("https://parry.gg/profile/p-amy"))
    );
    let theirs = ok(&s, "GET", &t, Some(&amy), json!(null)).await;
    assert_eq!(theirs["platform"]["you"], json!({"linked": true, "entrant": "p-amy", "request": null}));
    assert_eq!(person(&theirs, "Amy on parry")["state"], "linked");
    assert_eq!(person(&theirs, "Amy on parry")["person"]["connectCode"], amy_code);
    assert_eq!(theirs["platform"]["unlinked"], 4);

    // Her declined requests reset: Cy's is open again, and has nothing to ask while she is linked
    // to another parry.gg user (a conflict, to the staff).
    let links = ok(&s, "POST", "/v1/me/links/parry/reset", Some(&amy), json!({})).await;
    assert_eq!((links["declined"].as_u64(), &links["requests"]), (Some(0), &json!([])));
    let view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
    assert_eq!(person(&view, "Cy on parry")["state"], "conflict");

    // A TO says who someone is, for this tournament: Bo's typo, and over a link too.
    let hand = format!("{t}/platform/match");
    refused(&s, "PUT", &hand, Some(&amy), json!({"id": "p-bo", "player": bo_code}), 403, "not_staff").await;
    refused(&s, "PUT", &hand, Some(&moda), json!({"id": "p-nobody", "player": bo_code}), 404, "no_entrant").await;
    refused(&s, "PUT", &hand, Some(&moda), json!({"id": "p-bo", "player": "ZZZZ#1"}), 404, "no_player").await;
    let view = ok(&s, "PUT", &hand, Some(&moda), json!({"id": "p-bo", "player": bo_code})).await;
    assert_eq!(
        (person(&view, "Bo on parry")["state"].as_str(), person(&view, "Bo on parry")["person"]["uid"].as_str()),
        (Some("matched"), Some(bo_json.uid.to_string().as_str()))
    );
    // An account is one person in a tournament: not Bo twice, and not Amy beside her own link.
    let twice = json!({"id": "p-amy", "player": bo_json.uid.to_string()});
    refused(&s, "PUT", &hand, Some(&moda), twice.clone(), 409, "taken").await;
    refused(&s, "PUT", &hand, Some(&moda), json!({"id": "p-dee", "player": amy_code}), 409, "taken").await;
    ok(&s, "PUT", &hand, Some(&moda), json!({"id": "p-bo", "player": null})).await;
    let view = ok(&s, "PUT", &hand, Some(&moda), twice).await;
    assert_eq!(person(&view, "Amy on parry")["person"]["connectCode"], bo_code);
    // It holds through a read, links nothing, and is taken back.
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let view = ok(&s, "POST", &check, Some(&bo), json!({})).await;
    assert_eq!(view["platform"]["you"], json!({"linked": false, "entrant": "p-amy", "request": null}));
    assert_eq!(ok(&s, "GET", "/v1/me/links", Some(&bo), json!(null)).await["links"], json!([]));
    let view = ok(&s, "PUT", &hand, Some(&moda), json!({"id": "p-amy", "player": null})).await;
    assert_eq!(person(&view, "Amy on parry")["person"]["connectCode"], amy_code);

    // Someone who leaves the tournament there is gone from here at the next read.
    there.lock().unwrap().sign_ups.retain(|sign_up| sign_up.user != "p-dee");
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let view = ok(&s, "POST", &check, Some(&toa), json!({})).await;
    assert_eq!(people(&view).len(), 4);

    // Unlinked, Amy is asked again at the next read: by her own user and by Cy's.
    let links = ok(&s, "DELETE", "/v1/me/links/parry", Some(&amy), json!(null)).await;
    assert_eq!(links["links"], json!([]));
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let view = ok(&s, "POST", &check, Some(&toa), json!({})).await;
    assert_eq!(person(&view, "Amy on parry")["state"], "asked");
    let links = ok(&s, "GET", "/v1/me/links", Some(&amy), json!(null)).await;
    assert_eq!(links["requests"].as_array().unwrap().len(), 2);
    // A parry.gg user is one account's: once Cy's user is Amy's (she says Yes to it), her own
    // parry.gg user's request can no longer be answered Yes.
    let id_of = |name: &str| {
        links["requests"].as_array().unwrap().iter().find(|r| r["name"] == name).unwrap()["id"].as_i64().unwrap()
    };
    ok(&s, "POST", &format!("/v1/me/links/requests/{}", id_of("Cy on parry")), Some(&amy), json!({"yes": true})).await;
    let view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
    assert_eq!(person(&view, "Cy on parry")["person"]["connectCode"], amy_code);
    assert_eq!(person(&view, "Amy on parry")["state"], "conflict");
    let _ = cy;

    // The tournament is Brawl Online's alone again: nobody from the platform is left.
    let view = ok(&s, "PUT", &platform, Some(&toa), json!({"platform": null})).await;
    assert_eq!(view["platform"], Value::Null);
    let left: (i64,) =
        sqlx::query_as("SELECT count(*) FROM tournament_platform_entrants").fetch_one(&s.pool).await.unwrap();
    assert_eq!(left.0, 0);
    s.shutdown().await;
}

// ------------------------------------------------------------------ start.gg

/// start.gg: OAuth for `amy` (user 4242, a player), `toa` (user 9, who runs tournaments), and one
/// tournament, `catfight-2`, with Amy, someone with an account who has not linked, and someone
/// added by name.
async fn startgg_stand_in() -> String {
    async fn access_token(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
        match body["code"].as_str() {
            Some(code @ ("amy" | "toa")) => (
                StatusCode::OK,
                Json(
                    json!({"access_token": format!("at-{code}"), "expires_in": 604800, "refresh_token": format!("rt-{code}")}),
                ),
            ),
            _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))),
        }
    }
    async fn gql(headers: HeaderMap, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
        let token = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let query = body["query"].as_str().unwrap_or_default();
        if query.contains("currentUser") {
            let user = match token.as_str() {
                "Bearer at-amy" => json!({"id": 4242, "slug": "user/a1b2c3", "player": {"gamerTag": "Amy"}}),
                "Bearer at-toa" => json!({"id": 9, "slug": "user/0f0f0f", "player": {"gamerTag": "TO A"}}),
                _ => return (StatusCode::BAD_REQUEST, Json(json!({"message": "Invalid authentication token"}))),
            };
            return (StatusCode::OK, Json(json!({"data": {"currentUser": user}})));
        }
        assert!(query.contains("participants"), "{body}");
        if token != "Bearer at-toa" {
            return (StatusCode::BAD_REQUEST, Json(json!({"message": "Invalid authentication token"})));
        }
        if body["variables"]["slug"] != "catfight-2" {
            return (StatusCode::OK, Json(json!({"data": {"tournament": null}})));
        }
        let nodes = json!([
            {"id": 1, "gamerTag": "Amy", "user": {"id": 4242}},
            {"id": 2, "gamerTag": "Not linked", "user": {"id": 555}},
            {"id": 3, "gamerTag": "By name", "user": null},
        ]);
        let tournament = json!({"id": 976565, "name": "Catfight 2", "participants": {"pageInfo": {"totalPages": 1}, "nodes": nodes}});
        (StatusCode::OK, Json(json!({"data": {"tournament": tournament}})))
    }
    let app = Router::new().route("/oauth/access_token", post(access_token)).route("/gql/alpha", post(gql));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tournament_played_from_startgg_and_the_websites_connect_page() {
    let startgg = startgg_stand_in().await;
    let s = Stack::start(StackOptions { startgg_url: Some(startgg), ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "Catfight 2"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let t = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{t}/state"), Some(&toa), json!({"to": "open"})).await;

    // The owner has not linked start.gg: nothing of it can be read.
    let address = "https://www.start.gg/tournament/catfight-2/event/project-singles";
    let view =
        ok(&s, "PUT", &format!("{t}/platform"), Some(&toa), json!({"platform": "startgg", "address": address})).await;
    assert_eq!(view["platform"]["url"], "https://www.start.gg/tournament/catfight-2");
    assert_eq!(
        (view["platform"]["alerts"].clone(), view["platform"]["people"].clone()),
        (json!([{"kind": "token"}]), json!([]))
    );
    // Linked as a player only, it still cannot; with what running a tournament needs, it can.
    s.link_startgg(&toa, "toa", false).await;
    sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
    let check = format!("{t}/platform/check");
    assert_eq!(ok(&s, "POST", &check, Some(&toa), json!({})).await["platform"]["alerts"], json!([{"kind": "token"}]));
    s.link_startgg(&toa, "toa", true).await;
    // It is read at once: the alert goes with nobody asking for a check.
    let mut view = json!(null);
    for _ in 0..50 {
        view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
        if view["platform"]["alerts"] == json!([]) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(view["platform"]["alerts"], json!([]));
    assert_eq!(view["platform"]["name"], "Catfight 2");
    assert_eq!(people(&view), pairs(&[("Amy", "unlinked"), ("By name", "name"), ("Not linked", "unlinked")]));
    let theirs = ok(&s, "GET", &t, Some(&amy), json!(null)).await;
    assert_eq!(theirs["platform"]["you"], json!({"linked": false, "entrant": null, "request": null}));

    // The website's page. start.gg sends Amy's browser there, and nothing is linked until she approves
    // what the page shows her: both accounts, by the key only her browser has.
    let key = s.startgg_waiting(&amy, "amy", false).await;
    let both = json!({
        "startgg": {"id": "4242", "name": "Amy", "url": "https://www.start.gg/user/a1b2c3"},
        "account": {"displayName": "amy", "connectCode": amy_json.connect_code},
    });
    assert_eq!(s.startgg_pending("GET", &key).await, (200, both.clone()));
    for key in ["", "pp_link_key=", "pp_link_key=0000", "pp_link=0000"] {
        for method in ["GET", "POST"] {
            let (status, answer) = s.startgg_pending(method, key).await;
            assert_eq!((status, answer["error"]["code"].as_str()), (404, Some("no_pending")), "{method} {key}");
        }
    }
    assert_eq!(ok(&s, "GET", "/v1/me/links", Some(&amy), json!(null)).await["links"], json!([]));
    assert_eq!(ok(&s, "GET", &t, Some(&amy), json!(null)).await["platform"]["you"]["linked"], false);
    // Cancel: nothing is kept, and there is nothing left to approve.
    assert_eq!(s.startgg_pending("DELETE", &key).await.0, 204);
    assert_eq!(s.startgg_pending("POST", &key).await.0, 404);
    // Again, and Approve.
    let key = s.startgg_waiting(&amy, "amy", false).await;
    assert_eq!(s.startgg_pending("POST", &key).await, (200, both));
    assert_eq!(s.startgg_pending("POST", &key).await.0, 404, "once");
    let links = ok(&s, "GET", "/v1/me/links", Some(&amy), json!(null)).await;
    assert_eq!(
        (links["links"][0]["id"].as_str(), links["links"][0]["url"].as_str()),
        (Some("4242"), Some("https://www.start.gg/user/a1b2c3"))
    );
    // She is the tournament's Amy from that moment, with nothing read again.
    let theirs = ok(&s, "GET", &t, Some(&amy), json!(null)).await;
    assert_eq!(theirs["platform"]["you"], json!({"linked": true, "entrant": "4242", "request": null}));
    assert_eq!(person(&theirs, "Amy")["person"]["uid"], amy_json.uid.to_string());
    assert_eq!(theirs["platform"]["unlinked"], 2);
    // Unlinked, she is not.
    ok(&s, "DELETE", "/v1/me/links/startgg", Some(&amy), json!(null)).await;
    assert_eq!(person(&ok(&s, "GET", &t, Some(&amy), json!(null)).await, "Amy")["state"], "unlinked");
    s.shutdown().await;
}
