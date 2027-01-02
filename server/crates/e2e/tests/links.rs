//! End-to-end: linking a start.gg account by OAuth (`accounts/src/links.rs`,
//! `docs/design/tournaments.md` §6.5), against a stand-in for start.gg: the launcher's request,
//! the browser's stops on accounts and its Approve, an organizer's tokens stored sealed and a
//! player's not at all, one start.gg account for one of ours, and a token renewed before it runs
//! out: a link is never forgotten for it.

use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use e2e::{Stack, StackOptions};
use serde_json::{json, Value};

/// start.gg, as far as linking goes. A code names who it is for: `amy` and `same` are start.gg
/// user 4242, `bo` is 77; anything else is refused.
async fn stand_in() -> String {
    async fn access_token(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
        let ours = body["grant_type"] == "authorization_code"
            && body["client_id"] == "e2e-app"
            && body["client_secret"] == "e2e-secret"
            && body["redirect_uri"].as_str().is_some_and(|uri| uri.ends_with("/v1/link/startgg/callback"))
            && body["scope"].as_str().is_some_and(|scope| scope.starts_with("user.identity"));
        match body["code"].as_str() {
            Some(code @ ("amy" | "same" | "bo")) if ours => (
                StatusCode::OK,
                Json(json!({
                    "access_token": format!("at-{code}"), "token_type": "Bearer", "expires_in": 604800,
                    "refresh_token": format!("rt-{code}"),
                })),
            ),
            _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))),
        }
    }
    async fn refresh(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
        // One renewal: `rt-amy` gives a new pair, and the new refresh token is good for nothing.
        if body["grant_type"] == "refresh_token"
            && body["refresh_token"] == "rt-amy"
            && body["client_secret"] == "e2e-secret"
        {
            let renewed = json!({"access_token": "at-amy-2", "token_type": "Bearer", "expires_in": 604800, "refresh_token": "rt-amy-2"});
            return (StatusCode::OK, Json(renewed));
        }
        (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"})))
    }
    async fn gql(headers: HeaderMap, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
        assert!(body["query"].as_str().is_some_and(|query| query.contains("currentUser")), "{body}");
        let user = match headers.get("authorization").and_then(|v| v.to_str().ok()) {
            Some("Bearer at-amy" | "Bearer at-same") => {
                json!({"id": 4242, "slug": "user/a1b2c3", "player": {"gamerTag": "Amy"}})
            }
            Some("Bearer at-bo") => json!({"id": 77, "slug": "user/d4e5f6", "player": {"gamerTag": "Bo"}}),
            _ => return (StatusCode::UNAUTHORIZED, Json(json!({"message": "Invalid authentication token"}))),
        };
        (StatusCode::OK, Json(json!({"data": {"currentUser": user}})))
    }
    let app = Router::new()
        .route("/oauth/access_token", post(access_token))
        .route("/oauth/refresh", post(refresh))
        .route("/gql/alpha", post(gql));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// The browser: follows nothing by itself, so each stop can be looked at.
fn browser() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

/// Asks for a link as the launcher does and makes the browser's first stop: (the ticket, where
/// it is sent, the cookie it is given).
async fn begin(s: &Stack, session: &str, body: Value) -> (String, reqwest::Url, String) {
    let (status, answer) = s.post("/v1/me/links/startgg", Some(session), body).await;
    assert_eq!(status, 200, "{answer}");
    let url = answer["url"].as_str().unwrap().to_string();
    let prefix = format!("{}/v1/link/startgg/start?t=", s.base);
    let ticket = url.strip_prefix(&prefix).unwrap_or_else(|| panic!("{url}")).to_string();
    let stop = browser().get(&url).send().await.unwrap();
    assert_eq!(stop.status(), 302);
    let to = reqwest::Url::parse(stop.headers()["location"].to_str().unwrap()).unwrap();
    let cookie = stop.headers()["set-cookie"].to_str().unwrap().to_string();
    assert!(cookie.starts_with(&format!("pp_link={ticket}; Path=/v1/link/startgg; Max-Age=600; HttpOnly")), "{cookie}");
    let carried = format!("pp_link={ticket}");
    (ticket, to, carried)
}

/// The browser coming back from start.gg: the status and the page.
async fn come_back(s: &Stack, query: &str, cookie: Option<&str>) -> (u16, String) {
    let mut request = browser().get(format!("{}/v1/link/startgg/callback?{query}", s.base));
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    let answer = request.send().await.unwrap();
    (answer.status().as_u16(), answer.text().await.unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn linking_is_off_without_an_app() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (amy, _) = s.create_player("amy@x.test", "amy", "amy").await;
    let (status, answer) = s.get("/v1/me/links", Some(&amy)).await;
    assert_eq!((status, &answer["available"], &answer["links"]), (200, &json!([]), &json!([])));
    assert_eq!((&answer["requests"], &answer["declined"]), (&json!([]), &json!(0)));
    let (status, answer) = s.post("/v1/me/links/startgg", Some(&amy), json!({})).await;
    assert_eq!((status, answer["error"]["code"].as_str()), (503, Some("link_unavailable")));
    assert_eq!(s.post("/v1/me/links/startgg", None, json!({})).await.0, 401);
    assert_eq!(come_back(&s, "code=amy", None).await.0, 503);
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_startgg_account_is_linked_by_oauth() {
    let startgg = stand_in().await;
    let s = Stack::start(StackOptions { startgg_url: Some(startgg.clone()), ..Default::default() }).await.unwrap();
    let (amy, amy_json) = s.create_player("amy@x.test", "amy", "amy").await;
    let (bo, _) = s.create_player("bo@x.test", "bo", "bo").await;
    let (_, answer) = s.get("/v1/me/links", Some(&amy)).await;
    assert_eq!((&answer["available"], &answer["links"]), (&json!(["startgg"]), &json!([])));

    // A player: who they are, nothing more. The browser is sent to start.gg's consent page.
    let (ticket, to, cookie) = begin(&s, &amy, json!({})).await;
    assert!(to.as_str().starts_with(&format!("{startgg}/oauth/authorize?")), "{to}");
    let asked: std::collections::HashMap<String, String> = to.query_pairs().into_owned().collect();
    assert_eq!(asked["response_type"], "code");
    assert_eq!((asked["client_id"].as_str(), asked["scope"].as_str()), ("e2e-app", "user.identity"));
    assert_eq!(asked["redirect_uri"], format!("{}/v1/link/startgg/callback", s.base));
    assert_eq!(asked["state"], ticket);
    // A code start.gg does not know, then coming back without one (they said no): not linked,
    // and each ticket is good for one return.
    let (status, page) = come_back(&s, "code=nobody", Some(&cookie)).await;
    assert!(status == 502 && page.contains("start.gg was not linked"), "{status} {page}");
    assert_eq!(come_back(&s, "code=amy", Some(&cookie)).await.0, 400, "the ticket is used");
    let (_, _, cookie) = begin(&s, &amy, json!({})).await;
    assert_eq!(come_back(&s, "error=access_denied", Some(&cookie)).await.0, 400);
    assert_eq!(come_back(&s, "code=amy", None).await.0, 400, "nobody's link");
    // Back with a code, known by the browser's cookie alone (start.gg's documentation does not
    // promise `state` comes back).
    let (_, _, cookie) = begin(&s, &amy, json!({})).await;
    assert_eq!(come_back(&s, "code=amy", Some(&cookie)).await.0, 302, "to the page that asks");
    let (_, answer) = s.get("/v1/me/links", Some(&amy)).await;
    assert_eq!(answer["links"], json!([]), "not before the Approve");
    s.link_startgg(&amy, "amy", false).await;
    let (_, answer) = s.get("/v1/me/links", Some(&amy)).await;
    let link = &answer["links"][0];
    assert_eq!(
        (
            link["platform"].as_str(),
            link["id"].as_str(),
            link["name"].as_str(),
            link["slug"].as_str(),
            link["manage"].as_bool()
        ),
        (Some("startgg"), Some("4242"), Some("Amy"), Some("user/a1b2c3"), Some(false))
    );
    // Her profile shows it, as a connected account; it can't be typed there. An admin's lock on her
    // socials takes it off the profile, and clearing them leaves the link alone.
    let profile = format!("/v1/profiles/{}", amy_json.uid);
    let on_profile = json!([{"platform": "startgg", "handle": "user/a1b2c3", "display": "Amy",
                             "url": "https://www.start.gg/user/a1b2c3"}]);
    assert_eq!(s.get(&profile, None).await.1["socials"], on_profile);
    let (status, answer) = s.put("/v1/me/profile", Some(&amy), json!({"socials": {"startgg": "user/x"}})).await;
    assert_eq!((status, answer["error"]["code"].as_str()), (400, Some("invalid_profile")), "{answer}");
    let amy_uid: uuid::Uuid = amy_json.uid.to_string().parse().unwrap();
    accounts::store::set_socials_locked(&s.pool, amy_uid, true).await.unwrap();
    assert_eq!(s.get(&profile, None).await.1["socials"], json!([]));
    let mut tx = s.pool.begin().await.unwrap();
    assert_eq!(accounts::profile::clear_socials(&mut tx, amy_uid).await.unwrap(), vec![]);
    tx.commit().await.unwrap();
    accounts::store::set_socials_locked(&s.pool, amy_uid, false).await.unwrap();
    assert_eq!(s.get(&profile, None).await.1["socials"], on_profile);
    // A player's tokens are not kept: who they are was all that was asked.
    let tokens = "SELECT access_token, refresh_token FROM platform_links WHERE name = $1";
    let stored = |name: &'static str| sqlx::query_as::<_, (String, String)>(tokens).bind(name).fetch_one(&s.pool);
    assert_eq!(stored("Amy").await.unwrap(), (String::new(), String::new()));

    // A start.gg account is one Brawl Online account's: bo cannot link amy's. Someone who runs
    // tournaments asks for seeding and reporting too; `state` alone says whose link it is.
    let (ticket, to, _) = begin(&s, &bo, json!({"manage": true})).await;
    let asked: std::collections::HashMap<String, String> = to.query_pairs().into_owned().collect();
    assert_eq!(asked["scope"], "user.identity tournament.manager tournament.reporter");
    assert_eq!(come_back(&s, &format!("code=same&state={ticket}"), None).await.0, 302);
    let key = s.startgg_waiting(&bo, "same", true).await;
    let (status, answer) = s.startgg_pending("POST", &key).await;
    assert_eq!((status, answer["error"]["code"].as_str()), (409, Some("taken")));
    s.link_startgg(&bo, "bo", true).await;
    // An organizer's are kept, and not readable in the database.
    let (access, refresh) = stored("Bo").await.unwrap();
    assert!(!access.contains("at-bo") && !refresh.contains("rt-bo") && access.len() > 40, "{access}");
    let (_, answer) = s.get("/v1/me/links", Some(&bo)).await;
    assert_eq!((answer["links"][0]["id"].as_str(), answer["links"][0]["manage"].as_bool()), (Some("77"), Some(true)));
    // Unlinked, the account can be linked again (by anyone).
    let (status, answer) = s.delete("/v1/me/links/startgg", Some(&bo)).await;
    assert_eq!((status, &answer["links"]), (200, &json!([])));

    // The token for start.gg's API: none for a player; for an organizer as stored while it has more
    // than a day left, renewed when it has less.
    let mut cfg = accounts::Config::for_tests("unused");
    cfg.public_base_url = s.base.clone();
    cfg.startgg = accounts::config::StartggConfig {
        startgg_client_id: Some("e2e-app".into()),
        startgg_client_secret: Some(accounts::config::Secret::new("e2e-secret")),
        startgg_authorize_url: format!("{startgg}/oauth/authorize"),
        startgg_token_url: format!("{startgg}/oauth/access_token"),
        startgg_refresh_url: format!("{startgg}/oauth/refresh"),
        startgg_api_url: format!("{startgg}/gql/alpha"),
        startgg_token: None,
    };
    let state = accounts::AppState::new(s.pool.clone(), cfg, Arc::new(s.mailer.clone())).unwrap();
    let uid: uuid::Uuid = amy_json.uid.to_string().parse().unwrap();
    assert_eq!(accounts::links::access_token(&state, uid).await.unwrap(), None);
    s.link_startgg(&amy, "amy", true).await;
    assert_eq!(accounts::links::access_token(&state, uid).await.unwrap().as_deref(), Some("at-amy"));
    // Linked again as a player, she still runs her tournaments.
    s.link_startgg(&amy, "amy", false).await;
    let (_, answer) = s.get("/v1/me/links", Some(&amy)).await;
    assert_eq!(answer["links"][0]["manage"], true);
    assert_eq!(accounts::links::access_token(&state, uid).await.unwrap().as_deref(), Some("at-amy"));
    let soon = "UPDATE platform_links SET expires_at = now() + interval '1 hour'";
    sqlx::query(soon).execute(&s.pool).await.unwrap();
    assert_eq!(accounts::links::access_token(&state, uid).await.unwrap().as_deref(), Some("at-amy-2"));
    assert_eq!(
        accounts::links::access_token(&state, uid).await.unwrap().as_deref(),
        Some("at-amy-2"),
        "stored, with its new week"
    );
    // start.gg will not renew it: it is used for as long as it lasts, and then there is none. The
    // link stays, and start.gg is asked again later.
    sqlx::query(soon).execute(&s.pool).await.unwrap();
    assert_eq!(accounts::links::access_token(&state, uid).await.unwrap().as_deref(), Some("at-amy-2"));
    sqlx::query("UPDATE platform_links SET expires_at = now() - interval '1 hour'").execute(&s.pool).await.unwrap();
    for again in ["renew_after", "NULL"] {
        let asked = format!("UPDATE platform_links SET renew_after = {again}");
        sqlx::query(&asked).execute(&s.pool).await.unwrap();
        assert_eq!(accounts::links::access_token(&state, uid).await.unwrap(), None);
        let (_, answer) = s.get("/v1/me/links", Some(&amy)).await;
        assert_eq!((answer["links"][0]["id"].as_str(), answer["links"].as_array().unwrap().len()), (Some("4242"), 1));
    }
    // Linked anew, it works again.
    s.link_startgg(&amy, "amy", true).await;
    assert_eq!(accounts::links::access_token(&state, uid).await.unwrap().as_deref(), Some("at-amy"));
    s.shutdown().await;
}
