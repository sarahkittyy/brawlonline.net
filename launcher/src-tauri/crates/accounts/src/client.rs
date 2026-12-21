//! The HTTP client of the accounts API: one method per request, its path, query string and body,
//! and the errors it answers.

use crate::fetch::{self, Body, Fetch};
use ppo_http::HttpError;
use crate::types::{AccountsErrorBody, BrowseRulesetsQuery, ChangelogPageQuery, Js, LauncherSearchStatus, LeaderboardQuery, MatchHistoryQuery};
use ppo_common::js;
use ppo_common::rulesets::ruleset_for_server;
use ppo_social::search_found::parse_search_found;
use serde_json::{Map, Value};
use std::sync::Arc;

/// An error answer from the accounts API (or a transport failure, code `network`).
#[derive(Debug, Clone, PartialEq)]
pub struct AccountsHttpError {
    pub code: String,
    pub message: String,
    pub status: Option<u16>,
    /// Seconds, from a 429's `Retry-After` header.
    pub retry_after: Option<f64>,
}

impl AccountsHttpError {
    pub fn new(code: impl Into<String>, message: impl Into<String>, status: Option<u16>, retry_after: Option<f64>) -> Self {
        Self { code: code.into(), message: message.into(), status, retry_after }
    }

    pub fn to_body(&self) -> AccountsErrorBody {
        AccountsErrorBody { code: self.code.clone(), message: self.message.clone(), status: Some(self.status), retry_after: self.retry_after }
    }
}

/// What a call of the client threw: an [`AccountsHttpError`], or any other error (a TypeError
/// about an answer of another shape, a body that stopped arriving), of which the launcher reads
/// the `message`.
#[derive(Debug, Clone, PartialEq)]
pub enum Thrown {
    Http(AccountsHttpError),
    Other(String),
}

impl Thrown {
    /// `err instanceof Error ? err.message : String(err)`.
    pub fn message(&self) -> &str {
        match self {
            Thrown::Http(err) => &err.message,
            Thrown::Other(message) => message,
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            Thrown::Http(err) => err.status,
            Thrown::Other(_) => None,
        }
    }
}

impl From<AccountsHttpError> for Thrown {
    fn from(err: AccountsHttpError) -> Self {
        Thrown::Http(err)
    }
}

impl From<HttpError> for Thrown {
    fn from(err: HttpError) -> Self {
        Thrown::Other(err.message)
    }
}

impl From<String> for Thrown {
    fn from(message: String) -> Self {
        Thrown::Other(message)
    }
}

const REQUEST_TIMEOUT_MS: f64 = 15000.0;
/// A bug report's logs zip can be tens of MB on a slow uplink.
const UPLOAD_TIMEOUT_MS: f64 = 5.0 * 60.0 * 1000.0;

#[derive(Default)]
struct Opts<'a> {
    token: Option<&'a str>,
    /// `undefined`: no JSON body.
    body: Js,
    raw: Option<(Vec<u8>, &'static str)>,
    headers: Vec<(String, String)>,
    timeout_ms: Option<f64>,
    /// The answer's bytes instead of its JSON.
    binary: bool,
}

enum Got {
    Json(Js),
    Bytes(Vec<u8>),
}

struct Inner {
    base_url: String,
    user_agent: String,
    /// None: the process's shared fetch (`ppo_common::node_fetch::global()`).
    http: Option<Arc<Fetch>>,
}

/// Minimal HTTP client for the accounts service. Stateless: callers pass the session token for
/// authenticated endpoints.
#[derive(Clone)]
pub struct AccountsHttpClient(Arc<Inner>);

/// `{ key: value, ... }` of the values that are not `undefined` (JSON.stringify leaves those out).
fn object(fields: &[(&str, &Js)]) -> Js {
    let mut out = Map::new();
    for (key, value) in fields {
        if let Some(value) = &value.0 {
            out.insert((*key).to_owned(), value.clone());
        }
    }
    Js::of(Value::Object(out))
}

/// `{ ...req, ruleset: rulesetForServer(req.ruleset) }`.
fn with_ruleset_for_server(req: &Js) -> Result<Js, Thrown> {
    let ruleset = req.get("ruleset")?;
    let Some(ruleset) = &ruleset.0 else {
        return Err(Thrown::Other("Cannot read properties of undefined (reading 'rules')".to_owned()));
    };
    let for_server = ruleset_for_server(ruleset).map_err(|err| Thrown::Other(err.message))?;
    let mut out = req.0.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();
    out.insert("ruleset".to_owned(), for_server);
    Ok(Js::of(Value::Object(out)))
}

impl AccountsHttpClient {
    pub fn new(base_url: impl Into<String>, user_agent: impl Into<String>) -> Self {
        Self(Arc::new(Inner { base_url: base_url.into(), user_agent: user_agent.into(), http: None }))
    }

    /// With the fetch the requests are made with.
    pub fn with_http(base_url: impl Into<String>, user_agent: impl Into<String>, http: Arc<Fetch>) -> Self {
        Self(Arc::new(Inner { base_url: base_url.into(), user_agent: user_agent.into(), http: Some(http) }))
    }

    pub async fn sign_up(&self, req: &Js) -> Result<Js, Thrown> {
        let body = object(&[("email", &req.get("email")?), ("password", &req.get("password")?), ("displayName", &req.get("displayName")?)]);
        self.json("POST", "/v1/auth/signup", Opts { body, ..Opts::default() }).await
    }

    pub async fn login(&self, email: &Js, password: &Js) -> Result<Js, Thrown> {
        self.json("POST", "/v1/auth/login", Opts { body: object(&[("email", email), ("password", password)]), ..Opts::default() }).await
    }

    pub async fn logout(&self, token: &str) -> Result<(), Thrown> {
        self.json("POST", "/v1/auth/logout", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(())
    }

    pub async fn me(&self, token: &str) -> Result<Js, Thrown> {
        self.json("GET", "/v1/me", Opts { token: Some(token), ..Opts::default() }).await
    }

    pub async fn resend_verification(&self, token: &str) -> Result<(), Thrown> {
        self.json("POST", "/v1/auth/verify-email/resend", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(())
    }

    /// `POST /v1/auth/change-email`: a new email for an account that has not verified its own.
    pub async fn change_email(&self, token: &str, email: &Js) -> Result<Js, Thrown> {
        self.json("POST", "/v1/auth/change-email", Opts { token: Some(token), body: object(&[("email", email)]), ..Opts::default() }).await
    }

    pub async fn request_password_reset(&self, email: &Js) -> Result<(), Thrown> {
        self.json("POST", "/v1/auth/password-reset/request", Opts { body: object(&[("email", email)]), ..Opts::default() }).await?;
        Ok(())
    }

    pub async fn init_netplay(&self, token: &str, code_start: &Js) -> Result<Js, Thrown> {
        self.json("POST", "/v1/me/netplay", Opts { token: Some(token), body: object(&[("codeStart", code_start)]), ..Opts::default() }).await
    }

    pub async fn rename(&self, token: &str, display_name: &Js) -> Result<Js, Thrown> {
        self.json("POST", "/v1/me/rename", Opts { token: Some(token), body: object(&[("displayName", display_name)]), ..Opts::default() }).await
    }

    pub async fn user_json(&self, token: &str) -> Result<Js, Thrown> {
        self.json("GET", "/v1/me/user-json", Opts { token: Some(token), ..Opts::default() }).await
    }

    /// `game`: a mod's Ranked (mm's id; ppo_common::online_games), P+'s without it.
    pub async fn public_user(&self, uid: &str, game: &Js) -> Result<Js, Thrown> {
        let g = if game.truthy() { format!("&game={}", encode_uri_component(&game.to_js_string())) } else { String::new() };
        self.json("GET", &format!("/user/{}?additionalFields=chatMessages,rank{g}", encode_uri_component(uid)), Opts::default()).await
    }

    pub async fn update_profile(&self, token: &str, update: &Js) -> Result<Js, Thrown> {
        self.json("PUT", "/v1/me/profile", Opts { token: Some(token), body: update.clone(), ..Opts::default() }).await
    }

    /// `game`: the profile's `ranked` of a mod's Ranked, P+'s without it.
    pub async fn profile(&self, id: &str, game: &Js) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/profiles/{}{}", encode_uri_component(id), query_string(&[("game", game)])), Opts::default()).await
    }

    pub async fn cooldown_notice(&self, token: &str) -> Result<Js, Thrown> {
        let body = self.json("GET", "/v1/me/cooldown", Opts { token: Some(token), ..Opts::default() }).await?;
        let notice = body.get("notice")?;
        Ok(if notice.is_nullish() { Js::null() } else { notice })
    }

    pub async fn dismiss_cooldown_notice(&self, token: &str) -> Result<(), Thrown> {
        self.json("POST", "/v1/me/cooldown/dismiss", Opts { token: Some(token), body: object(&[]), ..Opts::default() }).await?;
        Ok(())
    }

    pub async fn twitch_link(&self, token: &str) -> Result<Js, Thrown> {
        self.json("GET", "/v1/me/twitch", Opts { token: Some(token), ..Opts::default() }).await
    }

    pub async fn twitch_connect(&self, token: &str) -> Result<Js, Thrown> {
        self.json("POST", "/v1/me/twitch/connect", Opts { token: Some(token), body: object(&[]), ..Opts::default() }).await
    }

    pub async fn twitch_disconnect(&self, token: &str) -> Result<(), Thrown> {
        self.json("DELETE", "/v1/me/twitch", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(())
    }

    pub async fn twitch_streams(&self, token: &str) -> Result<Js, Thrown> {
        let body = self.json("GET", "/v1/twitch/streams", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(body.get("streams")?)
    }

    pub async fn launcher_settings(&self) -> Result<Js, Thrown> {
        self.json("GET", "/v1/launcher", Opts::default()).await
    }

    /// mm's games table (`GET /v1/games`), as the server sent it: [`crate::games_table`] checks it.
    pub async fn games_table(&self) -> Result<Vec<u8>, Thrown> {
        self.bytes("GET", "/v1/games", Opts { binary: true, ..Opts::default() }).await
    }

    pub async fn leaderboard(&self, query: &LeaderboardQuery) -> Result<Js, Thrown> {
        let q = query_string(&[("limit", &query.limit), ("after", &query.after), ("q", &query.q), ("game", &query.game)]);
        self.json("GET", &format!("/v1/ranked/leaderboard{q}"), Opts::default()).await
    }

    pub async fn match_history(&self, token: &str, query: &MatchHistoryQuery) -> Result<Js, Thrown> {
        let q = query_string(&[("mode", &query.mode), ("limit", &query.limit), ("before", &query.before), ("opponent", &query.opponent)]);
        self.json("GET", &format!("/v1/me/matches{q}"), Opts { token: Some(token), ..Opts::default() }).await
    }

    /// `GET /v1/me/opponents?q=`: players the account has played with, for Match history's filter.
    pub async fn opponents(&self, token: &str, q: &Js) -> Result<Js, Thrown> {
        let res = self.json("GET", &format!("/v1/me/opponents{}", query_string(&[("q", q)])), Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(res.get("players")?)
    }

    /// `GET /v1/me/friends/leaderboard`: the account's and its friends' leaderboard rows.
    pub async fn friends_leaderboard(&self, token: &str, game: &Js) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/me/friends/leaderboard{}", query_string(&[("game", game)])), Opts { token: Some(token), ..Opts::default() }).await
    }

    /// `GET /v1/ranked/ranks?game=`: every rank with its floor and the placed players holding it.
    pub async fn rank_counts(&self, game: &Js) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/ranked/ranks{}", query_string(&[("game", game)])), Opts::default()).await
    }

    pub async fn rooms(&self, token: &str) -> Result<Js, Thrown> {
        self.json("GET", "/v1/rooms", Opts { token: Some(token), ..Opts::default() }).await
    }

    /// `POST /v1/me/search`: a search of several games from the launcher (docs/design/every-game.md).
    pub async fn start_search(&self, token: &str, mode: &Js, games: &Js) -> Result<(), Thrown> {
        self.json("POST", "/v1/me/search", Opts { token: Some(token), body: object(&[("mode", mode), ("games", games)]), ..Opts::default() }).await?;
        Ok(())
    }

    /// `DELETE /v1/me/search`: ends the search, and the pair it made if that still holds on mm.
    pub async fn cancel_search(&self, token: &str) -> Result<(), Thrown> {
        self.json("DELETE", "/v1/me/search", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(())
    }

    /// `GET /v1/me/search`: the search as the server has it (a match or an end the social stream missed).
    pub async fn search_status(&self, token: &str) -> Result<LauncherSearchStatus, Thrown> {
        let res = self.json("GET", "/v1/me/search", Opts { token: Some(token), ..Opts::default() }).await?;
        let state = res.get("state")?;
        if state.as_str() == Some("searching") {
            return Ok(LauncherSearchStatus::Searching);
        }
        let found = if state.as_str() == Some("found") { res.get("found")?.0.as_ref().and_then(parse_search_found) } else { None };
        Ok(match found {
            Some(found) => LauncherSearchStatus::Found(found),
            None => LauncherSearchStatus::None,
        })
    }

    /// `PUT /v1/me/room-name`: what was stored.
    pub async fn set_room_name(&self, token: &str, kind: &Js, name: &Js) -> Result<Js, Thrown> {
        let res = self.json("PUT", "/v1/me/room-name", Opts { token: Some(token), body: object(&[("kind", kind), ("name", name)]), ..Opts::default() }).await?;
        Ok(res.get("name")?)
    }

    /// `GET /v1/admin/players` (admins only).
    pub async fn admin_players(&self, token: &str, q: &Js) -> Result<Js, Thrown> {
        let res = self.json("GET", &format!("/v1/admin/players{}", query_string(&[("q", q)])), Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(res.get("players")?)
    }

    pub async fn admin_user(&self, token: &str, target: &str) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/admin/users/{}", encode_uri_component(target)), Opts { token: Some(token), ..Opts::default() }).await
    }

    pub async fn admin_set_muted(&self, token: &str, target: &str, muted: &Js) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/users/{}/muted", encode_uri_component(target));
        self.json("PUT", &path, Opts { token: Some(token), body: object(&[("muted", muted)]), ..Opts::default() }).await
    }

    pub async fn admin_set_banned(&self, token: &str, target: &str, banned: &Js) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/users/{}/banned", encode_uri_component(target));
        self.json("PUT", &path, Opts { token: Some(token), body: object(&[("banned", banned)]), ..Opts::default() }).await
    }

    pub async fn admin_update_user(&self, token: &str, target: &str, update: &Js) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/users/{}", encode_uri_component(target));
        self.json("PUT", &path, Opts { token: Some(token), body: update.clone(), ..Opts::default() }).await
    }

    pub async fn admin_code_owner(&self, token: &str, code: &Js) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/admin/codes{}", query_string(&[("code", code)])), Opts { token: Some(token), ..Opts::default() }).await
    }

    /// `PUT /v1/admin/rooms/<code>/name`: what was stored.
    pub async fn admin_rename_room(&self, token: &str, code: &str, name: &Js) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/rooms/{}/name", encode_uri_component(code));
        let res = self.json("PUT", &path, Opts { token: Some(token), body: object(&[("name", name)]), ..Opts::default() }).await?;
        Ok(res.get("name")?)
    }

    /// The Other Games room with this exact code, private ones too (which game it needs).
    pub async fn mod_room(&self, token: &str, code: &str) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/mod-rooms/{}", encode_uri_component(code)), Opts { token: Some(token), ..Opts::default() }).await
    }

    pub async fn ruleset(&self, code: &str) -> Result<Js, Thrown> {
        self.json("GET", &format!("/v1/rulesets/{}", encode_uri_component(code)), Opts::default()).await
    }

    pub async fn latest_changelog(&self) -> Result<Js, Thrown> {
        let res = self.json("GET", "/v1/changelogs/latest", Opts::default()).await?;
        let changelog = res.get("changelog")?;
        Ok(if changelog.is_nullish() { Js::null() } else { changelog })
    }

    pub async fn changelogs(&self, query: &ChangelogPageQuery) -> Result<Js, Thrown> {
        let q = query_string(&[("limit", &query.limit), ("before", &query.before), ("after", &query.after), ("emissary", &query.emissary)]);
        self.json("GET", &format!("/v1/changelogs{q}"), Opts::default()).await
    }

    pub async fn browse_rulesets(&self, query: &BrowseRulesetsQuery) -> Result<Js, Thrown> {
        let q = query_string(&[("q", &query.q), ("game", &query.game), ("limit", &query.limit), ("after", &query.after)]);
        self.json("GET", &format!("/v1/rulesets{q}"), Opts::default()).await
    }

    pub async fn my_rulesets(&self, token: &str) -> Result<Js, Thrown> {
        self.json("GET", "/v1/me/rulesets", Opts { token: Some(token), ..Opts::default() }).await
    }

    pub async fn recent_rulesets(&self, token: &str) -> Result<Js, Thrown> {
        let res = self.json("GET", "/v1/me/rulesets/recent", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(res.get("rulesets")?)
    }

    pub async fn publish_ruleset(&self, token: &str, req: &Js) -> Result<Js, Thrown> {
        // "ruleset" in req ? { ...req, ruleset: rulesetForServer(req.ruleset) } : req
        let body = match &req.0 {
            Some(Value::Object(object)) if object.contains_key("ruleset") => with_ruleset_for_server(req)?,
            Some(Value::Object(_) | Value::Array(_)) => req.clone(),
            _ => return Err(Thrown::Other(format!("Cannot use 'in' operator to search for 'ruleset' in {}", req.to_js_string()))),
        };
        self.json("POST", "/v1/rulesets", Opts { token: Some(token), body, ..Opts::default() }).await
    }

    pub async fn set_ruleset_hidden(&self, token: &str, code: &str, hidden: &Js) -> Result<(), Thrown> {
        let path = format!("/v1/me/rulesets/{}/hidden", encode_uri_component(code));
        self.json("PUT", &path, Opts { token: Some(token), body: object(&[("hidden", hidden)]), ..Opts::default() }).await?;
        Ok(())
    }

    pub async fn create_ruleset_draft(&self, token: &str, req: &Js) -> Result<Js, Thrown> {
        let body = with_ruleset_for_server(req)?;
        self.json("POST", "/v1/me/ruleset-drafts", Opts { token: Some(token), body, ..Opts::default() }).await
    }

    pub async fn update_ruleset_draft(&self, token: &str, id: &str, req: &Js) -> Result<Js, Thrown> {
        let body = with_ruleset_for_server(req)?;
        self.json("PUT", &format!("/v1/me/ruleset-drafts/{}", encode_uri_component(id)), Opts { token: Some(token), body, ..Opts::default() }).await
    }

    pub async fn delete_ruleset_draft(&self, token: &str, id: &str) -> Result<(), Thrown> {
        self.json("DELETE", &format!("/v1/me/ruleset-drafts/{}", encode_uri_component(id)), Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(())
    }

    pub async fn remembered_ruleset(&self, token: &str) -> Result<Js, Thrown> {
        let res = self.json("GET", "/v1/me/ruleset", Opts { token: Some(token), ..Opts::default() }).await?;
        Ok(res.get("ruleset")?)
    }

    pub async fn set_remembered_ruleset(&self, token: &str, code: &Js) -> Result<Js, Thrown> {
        let res = self.json("PUT", "/v1/me/ruleset", Opts { token: Some(token), body: object(&[("code", code)]), ..Opts::default() }).await?;
        Ok(res.get("ruleset")?)
    }

    /// A bug report's text. With a session token it carries the account; without one it is anonymous.
    pub async fn create_bug_report(&self, token: Option<&str>, req: &Js) -> Result<Js, Thrown> {
        self.json("POST", "/v1/bug-reports", Opts { token, body: req.clone(), ..Opts::default() }).await
    }

    /// The report's logs zip, with the token `createBugReport` answered (once, within an hour).
    /// (`id` and `upload_token` as that answer had them: a number and a text.)
    pub async fn upload_bug_report_logs(&self, id: &Js, upload_token: &Js, zip: Vec<u8>) -> Result<(), Thrown> {
        let opts = Opts {
            raw: Some((zip, "application/zip")),
            headers: vec![("x-upload-token".to_owned(), upload_token.to_js_string())],
            timeout_ms: Some(UPLOAD_TIMEOUT_MS),
            ..Opts::default()
        };
        self.json("PUT", &format!("/v1/bug-reports/{}/logs", id.to_js_string()), opts).await?;
        Ok(())
    }

    /// An Other Games room's SD card listing (accounts `sd_cards.rs`): the host's launcher, when it
    /// hosts a game with a card, so joiners see what differs before Dolphin starts.
    pub async fn upload_sd_listing(&self, token: &str, root: &str, listing: Vec<u8>) -> Result<(), Thrown> {
        let opts = Opts { token: Some(token), raw: Some((listing, "application/octet-stream")), timeout_ms: Some(UPLOAD_TIMEOUT_MS), ..Opts::default() };
        self.json("PUT", &format!("/v1/sd-cards/{}/listing", encode_uri_component(root)), opts).await?;
        Ok(())
    }

    /// The listing of the room card `root` (a 404 `AccountsHttpError` when the server has none).
    pub async fn sd_listing(&self, token: &str, root: &str) -> Result<Vec<u8>, Thrown> {
        let opts = Opts { token: Some(token), binary: true, timeout_ms: Some(UPLOAD_TIMEOUT_MS), ..Opts::default() };
        self.bytes("GET", &format!("/v1/sd-cards/{}/listing", encode_uri_component(root)), opts).await
    }

    /// A lobby's save (accounts `room_saves.rs`, ppo-dolphin-mods' room_save): the host's launcher,
    /// when it hosts a Brawl game, so the lobby's starters start from it.
    pub async fn upload_room_save(&self, token: &str, key: &str, pack: Vec<u8>) -> Result<(), Thrown> {
        let opts = Opts { token: Some(token), raw: Some((pack, "application/octet-stream")), timeout_ms: Some(UPLOAD_TIMEOUT_MS), ..Opts::default() };
        self.json("PUT", &format!("/v1/room-saves/{}", encode_uri_component(key)), opts).await?;
        Ok(())
    }

    /// The lobby save `key` (a 404 `AccountsHttpError` when the server has none).
    pub async fn room_save(&self, token: &str, key: &str) -> Result<Vec<u8>, Thrown> {
        let opts = Opts { token: Some(token), binary: true, timeout_ms: Some(UPLOAD_TIMEOUT_MS), ..Opts::default() };
        self.bytes("GET", &format!("/v1/room-saves/{}", encode_uri_component(key)), opts).await
    }

    /// A page of the skin catalog (accounts `skins.rs`, docs/design/skins-sync.md):
    /// `{ items: [CatalogItem], more }`.
    pub async fn skin_catalog(&self, token: &str, build: &str, fighter: Option<u8>, page: u32) -> Result<Js, Thrown> {
        let mut path = format!("/v1/skins/catalog?build={}&page={page}", encode_uri_component(build));
        if let Some(f) = fighter {
            path.push_str(&format!("&fighter={f}"));
        }
        self.json("GET", &path, Opts { token: Some(token), ..Opts::default() }).await
    }

    /// A catalog file (a costume or a picture) by its SHA-256 (404 unknown, 410 off the catalog).
    pub async fn skin_file(&self, token: &str, sha256: &str) -> Result<Vec<u8>, Thrown> {
        let opts = Opts { token: Some(token), binary: true, timeout_ms: Some(UPLOAD_TIMEOUT_MS), ..Opts::default() };
        self.bytes("GET", &format!("/v1/skins/files/{}", encode_uri_component(sha256)), opts).await
    }

    /// The catalog skins this launcher has turned on, in place of what it said before: `{ ok, count }`.
    pub async fn say_skins_in_use(&self, token: &str, build: &str, ids: &[u32]) -> Result<Js, Thrown> {
        let ids: Vec<Value> = ids.iter().map(|&i| Value::from(i)).collect();
        let body = object(&[("build", &Js::of(build)), ("ids", &Js::of(Value::Array(ids)))]);
        self.json("PUT", "/v1/me/skins", Opts { token: Some(token), body, ..Opts::default() }).await
    }

    /// The catalog skins of `build` players have on (the last day's): `{ items: [{ id, players }] }`, most first.
    pub async fn skins_in_use(&self, token: &str, build: &str) -> Result<Js, Thrown> {
        let path = format!("/v1/skins/in-use?build={}", encode_uri_component(build));
        self.json("GET", &path, Opts { token: Some(token), ..Opts::default() }).await
    }

    /// Asks the admins for the skin of a page (one request per link; each account counts once): `{ id, status }`.
    pub async fn request_skin(&self, token: &str, url: &str, fighter: Option<u8>) -> Result<Js, Thrown> {
        let fighter = fighter.map_or(Js::UNDEFINED, Js::of);
        let body = object(&[("url", &Js::of(url)), ("fighter", &fighter)]);
        self.json("POST", "/v1/skins/requests", Opts { token: Some(token), body, ..Opts::default() }).await
    }

    /// An admin's upload of a catalog file, `kind` "costume" or "picture": 201 stored, 200 already there.
    pub async fn upload_skin_file(&self, token: &str, sha256: &str, kind: &str, file: Vec<u8>) -> Result<(), Thrown> {
        let opts = Opts { token: Some(token), raw: Some((file, "application/octet-stream")), timeout_ms: Some(UPLOAD_TIMEOUT_MS), ..Opts::default() };
        let path = format!("/v1/admin/skins/files/{}?kind={}", encode_uri_component(sha256), encode_uri_component(kind));
        self.json("PUT", &path, opts).await?;
        Ok(())
    }

    /// An admin's publish of a bundle whose files are uploaded (its `bundle.json`): the catalog entry.
    pub async fn publish_skin(&self, token: &str, manifest: &Value, request_id: Option<i64>) -> Result<Js, Thrown> {
        let request_id = request_id.map_or(Js::UNDEFINED, Js::of);
        let body = object(&[("manifest", &Js::of(manifest.clone())), ("requestId", &request_id)]);
        self.json("POST", "/v1/admin/skins/catalog", Opts { token: Some(token), body, ..Opts::default() }).await
    }

    /// An admin takes a catalog entry off: the entry.
    pub async fn remove_catalog_skin(&self, token: &str, id: i64, reason: &str) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/skins/catalog/{id}?reason={}", encode_uri_component(reason));
        self.json("DELETE", &path, Opts { token: Some(token), ..Opts::default() }).await
    }

    /// An admin puts a removed catalog entry back: the entry.
    pub async fn restore_catalog_skin(&self, token: &str, id: i64) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/skins/catalog/{id}/restore");
        self.json("POST", &path, Opts { token: Some(token), body: object(&[]), ..Opts::default() }).await
    }

    /// The players' requests (admins): `[{ id, url, fighter?, count, firstAt, lastAt, status, catalogIds? }]`.
    pub async fn skin_requests(&self, token: &str, status: &str) -> Result<Js, Thrown> {
        let path = format!("/v1/admin/skins/requests?status={}", encode_uri_component(status));
        self.json("GET", &path, Opts { token: Some(token), ..Opts::default() }).await
    }

    /// An admin turns a request down.
    pub async fn reject_skin_request(&self, token: &str, id: i64) -> Result<(), Thrown> {
        let path = format!("/v1/admin/skins/requests/{id}/reject");
        self.json("POST", &path, Opts { token: Some(token), body: object(&[]), ..Opts::default() }).await?;
        Ok(())
    }

    async fn json(&self, method: &str, path: &str, opts: Opts<'_>) -> Result<Js, Thrown> {
        // (each request on the heap: the fetch's future is large, and the manager's futures nest it)
        match Box::pin(self.request(method, path, opts)).await? {
            Got::Json(value) => Ok(value),
            Got::Bytes(_) => unreachable!("bytes were not asked for"),
        }
    }

    /// The answer of a `binary` request. A request that was fine and had no bytes for an answer
    /// cannot be: the bytes are returned whenever the status is one of success.
    async fn bytes(&self, method: &str, path: &str, opts: Opts<'_>) -> Result<Vec<u8>, Thrown> {
        match Box::pin(self.request(method, path, opts)).await? {
            Got::Bytes(bytes) => Ok(bytes),
            Got::Json(_) => unreachable!("a binary request's answer is its bytes"),
        }
    }

    async fn request(&self, method: &str, path: &str, opts: Opts<'_>) -> Result<Got, Thrown> {
        // An object literal: a key set again keeps its place and takes the new value.
        let mut headers: Vec<(String, String)> = Vec::new();
        let set = |headers: &mut Vec<(String, String)>, key: &str, value: String| match headers.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value,
            None => headers.push((key.to_owned(), value)),
        };
        set(&mut headers, "accept", "application/json".to_owned());
        set(&mut headers, "user-agent", self.0.user_agent.clone());
        for (key, value) in opts.headers {
            set(&mut headers, &key, value);
        }
        if let Some(token) = opts.token.filter(|token| !token.is_empty()) {
            set(&mut headers, "authorization", format!("Bearer {token}"));
        }
        let mut payload = None;
        if !opts.body.is_undefined() {
            set(&mut headers, "content-type", "application/json".to_owned());
            // JSON.stringify(opts.body): a BigInt or a value that contains itself throws before the
            // request is made.
            let body = opts.body.js();
            if let Some(err) = ppo_common::js_payload::stringify_failure(&body) {
                return Err(Thrown::Other(err.message));
            }
            payload = Some(Body::Text(ppo_common::js_json::stringify(&body).unwrap_or_default()));
        } else if let Some((data, content_type)) = opts.raw {
            set(&mut headers, "content-type", content_type.to_owned());
            payload = Some(Body::Bytes(data));
        }

        let signal = fetch::timeout_signal(opts.timeout_ms.unwrap_or(REQUEST_TIMEOUT_MS));
        let url = format!("{}{path}", self.0.base_url);
        let http = self.0.http.as_deref().unwrap_or_else(|| ppo_common::node_fetch::global());
        let mut res = match fetch::fetch(http, &url, method, &headers, payload, &signal).await {
            Ok(res) => res,
            Err(err) => {
                let reason = err.message;
                return Err(AccountsHttpError::new("network", format!("Could not reach the account server ({reason})."), None, None).into());
            }
        };
        let status = res.status;
        let ok = res.ok();
        let retry_after = parse_retry_after(header(&res, "retry-after").as_deref());

        if opts.binary && ok {
            return Ok(Got::Bytes(fetch::read_body(&mut res).await?));
        }
        let text = fetch::utf8_decode(&fetch::read_body(&mut res).await?);
        if !ok {
            return Err(parse_error(status, &text, retry_after).into());
        }
        if status == 204 || js::trim(&text).is_empty() {
            return Ok(Got::Json(Js::UNDEFINED));
        }
        match serde_json::from_str::<Value>(&text) {
            Ok(value) => Ok(Got::Json(Js::of(value))),
            Err(_) => Err(AccountsHttpError::new("bad_response", "The account server sent an unreadable response.", Some(status), None).into()),
        }
    }
}

/// `res.headers.get(name)`: the header's values joined with ", ", or `None` without one.
fn header(res: &ppo_http::undici::Response, name: &str) -> Option<String> {
    res.header(name).map(str::to_owned)
}

/// `encodeURIComponent(s)`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A name or value as `URLSearchParams.toString()` writes it.
fn form_urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"*-._".contains(&byte) {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `?a=1&b=x` from the defined, non-empty values (`""` when there are none).
pub fn query_string(params: &[(&str, &Js)]) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (key, value) in params {
        if value.is_undefined() || value.as_str() == Some("") {
            continue;
        }
        // q.set(key, String(value))
        let text = value.to_js_string();
        match pairs.iter_mut().find(|(name, _)| name == key) {
            Some(pair) => pair.1 = text,
            None => pairs.push(((*key).to_owned(), text)),
        }
    }
    if pairs.is_empty() {
        return String::new();
    }
    let joined: Vec<String> = pairs.iter().map(|(name, value)| format!("{}={}", form_urlencode(name), form_urlencode(value))).collect();
    format!("?{}", joined.join("&"))
}

/// Seconds from a `Retry-After` header (the server sends whole seconds).
fn parse_retry_after(header: Option<&str>) -> Option<f64> {
    let header = js::trim(header?);
    if header.is_empty() {
        return None;
    }
    let secs = js::string_to_number(header);
    (secs.is_finite() && secs >= 0.0).then_some(secs)
}

fn parse_error(status: u16, text: &str, retry_after: Option<f64>) -> AccountsHttpError {
    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
        let err = parsed.as_object().and_then(|parsed| parsed.get("error"));
        if let Some(Value::String(message)) = err.and_then(Value::as_object).and_then(|err| err.get("message")) {
            // String(err.code ?? "error")
            let code = match err.and_then(Value::as_object).and_then(|err| err.get("code")) {
                None | Some(Value::Null) => "error".to_owned(),
                Some(code) => ppo_social::js::string_of(code),
            };
            return AccountsHttpError::new(code, message.clone(), Some(status), retry_after);
        }
    }
    // Not JSON: axum's own rejections (malformed body) are plain text.
    let trimmed = js::trim(text);
    let message = if !trimmed.is_empty() && js::length(text) < 300 { trimmed.to_owned() } else { format!("Account server error (HTTP {status}).") };
    AccountsHttpError::new(if status == 401 { "unauthorized" } else { "error" }, message, Some(status), retry_after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_query_leaves_out_what_is_undefined_or_empty() {
        let limit = Js::of(json!(50));
        let after = Js::of(json!("a+b/c"));
        assert_eq!(query_string(&[("limit", &limit), ("after", &after), ("q", &Js::UNDEFINED), ("game", &Js::of(json!("")))]), "?limit=50&after=a%2Bb%2Fc");
        assert_eq!(query_string(&[("q", &Js::UNDEFINED)]), "");
        assert_eq!(query_string(&[("q", &Js::null()), ("n", &Js::of(json!(2.5))), ("b", &Js::of(json!(false)))]), "?q=null&n=2.5&b=false");
    }

    #[test]
    fn a_wait_is_a_number_of_seconds_that_is_not_negative() {
        assert_eq!(parse_retry_after(Some("17")), Some(17.0));
        assert_eq!(parse_retry_after(Some(" 1.5 ")), Some(1.5));
        assert_eq!(parse_retry_after(Some("0x10")), Some(16.0));
        assert_eq!(parse_retry_after(Some("-1")), None);
        assert_eq!(parse_retry_after(Some("3, 4")), None);
        assert_eq!(parse_retry_after(Some("")), None);
        assert_eq!(parse_retry_after(Some("Infinity")), None);
        assert_eq!(parse_retry_after(None), None);
    }
}
