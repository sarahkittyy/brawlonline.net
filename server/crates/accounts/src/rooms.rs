//! `GET /v1/rooms`: the players online and the public rooms, for the launcher's Home page.
//!
//! Rooms live in mm's memory, so accounts asks mm: mm publishes a snapshot on a local HTTP
//! listener (`MM_STATUS_LISTEN`, `GET /status`) and accounts reads it from `MM_STATUS_URL`. One
//! read serves every launcher for [`CACHE_FOR`], so launchers polling every few seconds cost mm
//! at most one request a second. Launchers only ever talk to accounts (nginx proxies `/v1/` there
//! already), and mm's listener stays on loopback.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use common::badges::{NameBadge, Place};
use common::rooms::{clean_room_name, MmStatus, PublicRoom, QueueEta, RoomKind, YourRoom};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::api::{current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::slur_filter;
use crate::store;
use crate::AppState;

/// How long one snapshot from mm is served.
pub const CACHE_FOR: Duration = Duration::from_secs(1);
/// How long mm's games table is served before it is read again (it changes only with an mm deploy).
pub const GAMES_CACHE_FOR: Duration = Duration::from_secs(60);
/// mm answers from memory; anything slower means it is not there.
const FETCH_TIMEOUT: Duration = Duration::from_secs(2);

/// Reads mm's status, with the cache, and opens its live streams (`GET /live/{stream}` beside
/// `/status`).
pub struct MmStatusSource {
    url: String,
    http: reqwest::Client,
    /// For live streams: no overall timeout (they last as long as the game).
    live_http: reqwest::Client,
    cache: Mutex<Option<(Instant, MmStatus)>>,
    /// mm's games table ([`MmStatusSource::games`]): when it was read, and the last good copy.
    games: Mutex<Option<(Instant, String)>>,
    /// The latest snapshot with the players' flags filled in ([`MmStatusSource::get_with_flags`]),
    /// by its `updated_at`: one profiles query per snapshot, not per launcher.
    flagged: Mutex<Option<(String, MmStatus)>>,
}

impl MmStatusSource {
    pub fn new(url: &str) -> Self {
        let http = reqwest::Client::builder().timeout(FETCH_TIMEOUT).build().expect("reqwest client builds");
        let live_http =
            reqwest::Client::builder().connect_timeout(FETCH_TIMEOUT).build().expect("reqwest client builds");
        MmStatusSource {
            url: url.to_string(),
            http,
            live_http,
            cache: Mutex::new(None),
            games: Mutex::new(None),
            flagged: Mutex::new(None),
        }
    }

    /// Opens mm's stream of a live game from game `game` (1-based) chunk `chunk` on. The caller
    /// checks the status (404: no such stream).
    pub async fn open_live(
        &self,
        id: &str,
        game: Option<u32>,
        chunk: Option<u32>,
    ) -> anyhow::Result<reqwest::Response> {
        let base = self.url.strip_suffix("/status").unwrap_or(&self.url);
        let mut url = format!("{base}/live/{id}?game={}", game.unwrap_or(1));
        if let Some(c) = chunk {
            url.push_str(&format!("&chunk={c}"));
        }
        // Only the answer's headers are timed: the body lasts as long as the game.
        Ok(tokio::time::timeout(FETCH_TIMEOUT, self.live_http.get(url).send()).await??)
    }

    /// Tells mm the rooms to keep for tournaments' sets, all of them (`PUT /tournament-rooms`
    /// beside `/status`).
    pub async fn put_tournament_rooms(&self, specs: &[common::rooms::TournamentRoomSpec]) -> anyhow::Result<()> {
        let base = self.url.strip_suffix("/status").unwrap_or(&self.url);
        self.http.put(format!("{base}/tournament-rooms")).json(specs).send().await?.error_for_status()?;
        Ok(())
    }

    /// Tells mm the Other Games rooms tournaments' sets may be played in, all of them
    /// (`PUT /tournament-mod-rooms`).
    pub async fn put_tournament_mod_rooms(
        &self,
        specs: &[common::rooms::TournamentModRoomSpec],
    ) -> anyhow::Result<()> {
        let base = self.url.strip_suffix("/status").unwrap_or(&self.url);
        self.http.put(format!("{base}/tournament-mod-rooms")).json(specs).send().await?.error_for_status()?;
        Ok(())
    }

    /// Tells mm that `uid` accepted a launcher invite to the P+ room `code` (`POST /room-invite`
    /// on its status listener): they may join it while it is invite only (`docs/design/rooms.md`
    /// §1.5).
    pub async fn allow_invited(&self, code: &str, uid: uuid::Uuid) -> anyhow::Result<()> {
        let base = self.url.strip_suffix("/status").unwrap_or(&self.url);
        self.http
            .post(format!("{base}/room-invite"))
            .json(&serde_json::json!({"code": code, "uid": uid}))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// mm's games table (`GET /games` beside `/status`, its file as mm read it), read again after
    /// [`GAMES_CACHE_FOR`]. When mm does not answer, the last copy it gave is served: the table
    /// changes only with an mm deploy.
    pub async fn games(&self) -> anyhow::Result<String> {
        let mut games = self.games.lock().await;
        if let Some((at, json)) = games.as_ref() {
            if at.elapsed() < GAMES_CACHE_FOR {
                return Ok(json.clone());
            }
        }
        let base = self.url.strip_suffix("/status").unwrap_or(&self.url);
        let fetched = async {
            let text = self.http.get(format!("{base}/games")).send().await?.error_for_status()?.text().await?;
            // Only a JSON object with a `games` list is passed on.
            let value: serde_json::Value = serde_json::from_str(&text)?;
            anyhow::ensure!(value.get("games").is_some_and(|g| g.is_array()), "mm's /games has no games list");
            anyhow::Ok(text)
        }
        .await;
        match (fetched, games.as_mut()) {
            (Ok(text), _) => {
                *games = Some((Instant::now(), text.clone()));
                Ok(text)
            }
            (Err(e), Some((at, json))) => {
                tracing::warn!("mm's games table: {e:#}; serving the last copy");
                *at = Instant::now();
                Ok(json.clone())
            }
            (Err(e), None) => Err(e),
        }
    }

    pub async fn get(&self) -> anyhow::Result<MmStatus> {
        let mut cache = self.cache.lock().await;
        if let Some((at, s)) = cache.as_ref() {
            if at.elapsed() < CACHE_FOR {
                return Ok(s.clone());
            }
        }
        let status: MmStatus = self.http.get(&self.url).send().await?.error_for_status()?.json().await?;
        let status = crate::staging_fake::status(status);
        *cache = Some((Instant::now(), status.clone()));
        Ok(status)
    }
}

impl MmStatusSource {
    /// [`MmStatusSource::get`] with each room player's flag and primary main (`countries` and
    /// `mains`, by slot) and each Brawl Mods room host's flag (`hostCountry`), for those who show
    /// them beside their name.
    pub async fn get_with_flags(&self, pool: &sqlx::PgPool) -> anyhow::Result<MmStatus> {
        let status = self.get().await?;
        let mut flagged = self.flagged.lock().await;
        if let Some((at, s)) = flagged.as_ref() {
            if *at == status.updated_at {
                return Ok(s.clone());
            }
        }
        let s = with_flags(pool, status).await?;
        *flagged = Some((s.updated_at.clone(), s.clone()));
        Ok(s)
    }
}

/// Fills in the room players' flags, mains, main icons and badges and the Brawl Mods hosts' flags
/// and badges.
async fn with_flags(pool: &sqlx::PgPool, mut s: MmStatus) -> sqlx::Result<MmStatus> {
    let parse = |u: &String| uuid::Uuid::parse_str(u).ok();
    let mut uids: Vec<uuid::Uuid> =
        s.rooms.iter().chain(&s.friend_rooms).flat_map(|r| r.uids.iter().filter_map(parse)).collect();
    uids.extend(s.mod_rooms.iter().filter_map(|r| parse(&r.host_uid)));
    uids.sort();
    uids.dedup();
    let tags = crate::profile::name_tags(pool, &uids).await?;
    let tag = |u: &String| parse(u).and_then(|u| tags.get(&u));
    let flag = |u: &String| tag(u).and_then(|t| t.country.clone());
    let main = |u: &String| tag(u).and_then(|t| t.main.clone());
    let main_icon = |u: &String| tag(u).and_then(|t| t.main_icon.clone());
    let main_icon_label = |u: &String| tag(u).and_then(|t| t.main_icon_label.clone());
    // Only the badges for the room list, and without their places.
    let badges = |u: &String| -> Vec<NameBadge> {
        tag(u).map_or_else(Vec::new, |t| {
            t.badges
                .iter()
                .filter(|b| b.shows_in(Place::Rooms))
                .map(|b| NameBadge { places: None, ..b.clone() })
                .collect()
        })
    };
    for r in s.rooms.iter_mut().chain(s.friend_rooms.iter_mut()) {
        r.countries = r.uids.iter().map(flag).collect();
        r.mains = r.uids.iter().map(main).collect();
        r.main_icons = r.uids.iter().map(main_icon).collect();
        if r.main_icons.iter().all(Option::is_none) {
            r.main_icons.clear();
        }
        r.main_icon_labels = r.uids.iter().map(main_icon_label).collect();
        if r.main_icon_labels.iter().all(Option::is_none) {
            r.main_icon_labels.clear();
        }
        r.badges = r.uids.iter().map(badges).collect();
        if r.badges.iter().all(Vec::is_empty) {
            r.badges.clear();
        }
    }
    for r in &mut s.mod_rooms {
        r.host_country = flag(&r.host_uid);
        r.host_badges = badges(&r.host_uid);
    }
    Ok(s)
}

/// `GET /v1/rooms`: `{online, rooms: [{code, host, players, openSlots, mode, status, names,
/// countries, mains, joinable, name}], queues, playing, queueEta, updatedAt, yourRoom}`.
/// `queueEta` is the current hour's of the caller's part of the world, from
/// [`crate::queue_stats::EtaCache`] (absent until accounts first read the
/// searches). Session auth (the list names players); limited per account
/// ([`common::ratelimit::ROOMS_WINDOWS`]). 503 `mm_unavailable` when mm does not answer.
/// `yourRoom`: the room the caller is in, P+ or Brawl Mods, private ones too (their launcher pins
/// it and lets its host name it).
pub async fn rooms(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<MmStatus>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.rooms.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    match state.mm_status.get_with_flags(&state.pool).await {
        // Where each player is stays between mm and accounts (it names private rooms), as does
        // the index of every Brawl Mods room.
        Ok(s) => {
            let your_room = your_room(&s, &user.uid.to_string());
            // Friends-only rooms: those the caller or a friend of theirs plays in, first.
            let mut rooms = Vec::new();
            if !s.friend_rooms.is_empty() {
                let friends = state.friend_cache.get(&state.pool, user.uid).await?;
                let me = user.uid.to_string();
                rooms.extend(
                    s.friend_rooms
                        .iter()
                        .filter(|r| {
                            r.uids
                                .iter()
                                .any(|u| *u == me || uuid::Uuid::parse_str(u).is_ok_and(|u| friends.contains(&u)))
                        })
                        .cloned(),
                );
            }
            rooms.extend(s.rooms.iter().cloned());
            Ok(Json(public_view(s, rooms, your_room, state.queue_eta.now(&user.uid, chrono::Utc::now()))))
        }
        Err(e) => {
            tracing::warn!("mm status unavailable: {e}");
            Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "mm_unavailable",
                "The matchmaking server is not answering. Try again later.",
            ))
        }
    }
}

/// What a launcher gets of mm's snapshot `s`: its own `rooms` and `your_room`, none of the internal lists. The live
/// games go to `GET /v1/live` only: until 2026-12-12 they went out here too (unread), about 120 KB a response.
fn public_view(
    s: MmStatus,
    rooms: Vec<PublicRoom>,
    your_room: Option<YourRoom>,
    queue_eta: Option<QueueEta>,
) -> MmStatus {
    MmStatus {
        rooms,
        members: Vec::new(),
        mod_room_index: Vec::new(),
        mod_members: Vec::new(),
        friend_rooms: Vec::new(),
        searching: Vec::new(),
        matched: Vec::new(),
        on_wii: Vec::new(),
        live: Vec::new(),
        ranked_band: None,
        tournament_rooms: Vec::new(),
        tournament_mod_rooms: Vec::new(),
        your_room,
        queue_eta,
        ..s
    }
}

/// The room list feed (`crate::feeds`), with mm's latest snapshot: `GET /v1/rooms`' answer as everyone gets it plus
/// `liveGames` (the live games' count, Spectate's sidebar badge), and as each launcher's own part `friendRooms` (the
/// friends-only rooms it may see, which go before `rooms`), `yourRoom` and `queueEta` (its area's).
pub async fn feed(state: &AppState) -> anyhow::Result<()> {
    let s = state.mm_status.get_with_flags(&state.pool).await?;
    // A friends-only room is seen by its players and their friends (friendships go both ways).
    let mut friend_rooms: Vec<(serde_json::Value, HashSet<String>)> = Vec::new();
    for r in &s.friend_rooms {
        let mut seen_by: HashSet<String> = r.uids.iter().cloned().collect();
        for u in r.uids.iter().filter_map(|u| uuid::Uuid::parse_str(u).ok()) {
            seen_by.extend(state.friend_cache.get(&state.pool, u).await?.iter().map(|f| f.to_string()));
        }
        friend_rooms.push((serde_json::to_value(r)?, seen_by));
    }
    let mut yours: HashMap<String, YourRoom> = HashMap::new();
    for m in &s.mod_members {
        yours.insert(
            m.uid.clone(),
            YourRoom { kind: RoomKind::Mods, code: m.code.clone(), host: m.host, name: m.name.clone() },
        );
    }
    // A P+ room or 2v2 party first, as `your_room`.
    for m in &s.members {
        let kind = if m.twos { RoomKind::Twos } else { RoomKind::Pplus };
        yours.insert(m.uid.clone(), YourRoom { kind, code: m.code.clone(), host: m.host, name: m.name.clone() });
    }
    let live_games = s.live.iter().filter(|e| crate::live::watchable(e, Some(1))).count();
    let rooms = s.rooms.clone();
    let now = chrono::Utc::now();
    let view = public_view(s, rooms, None, None);
    let serde_json::Value::Object(mut shared) = serde_json::to_value(&view)? else {
        anyhow::bail!("the room list is not an object");
    };
    shared.insert("liveGames".into(), live_games.into());
    let own = |uid: &str| {
        let mut m = serde_json::Map::new();
        let mine: Vec<serde_json::Value> =
            friend_rooms.iter().filter(|(_, seen_by)| seen_by.contains(uid)).map(|(r, _)| r.clone()).collect();
        if !mine.is_empty() {
            m.insert("friendRooms".into(), mine.into());
        }
        if let Some(y) = yours.get(uid) {
            m.insert("yourRoom".into(), serde_json::to_value(y).unwrap_or_default());
        }
        if let Some(eta) = uuid::Uuid::parse_str(uid).ok().and_then(|u| state.queue_eta.now(&u, now)) {
            m.insert("queueEta".into(), serde_json::to_value(eta).unwrap_or_default());
        }
        m
    };
    state.social.send_rooms(shared, own, std::time::Instant::now());
    Ok(())
}

/// `GET /v1/mod-rooms/{code}`: the Brawl Mods room with this exact code, private ones too
/// (`{code, build: {hash, name}, hostName, players, open}`), so a launcher joining by code starts
/// the room's game; 404 `unknown_room`, or 404 `pplus_room` when the code is a P+ room's (bug report #767:
/// P+ room codes typed in Other Games' room code box were "Room not found."; a launcher that knows the
/// error joins it as a P+ room, an older one shows the same message as before). Session auth, the same
/// limit as `GET /v1/rooms`. Only a player who has the code learns the room's game.
pub async fn mod_room(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<Json<common::mods::PublicModRoom>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.rooms.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    // A typed O or 0 is the code's Q (parse_typed_room_code; bug report #643: SKON for SKQN).
    let code = common::rooms::parse_typed_room_code(&code).unwrap_or_else(|| code.trim().to_ascii_uppercase());
    let status = state.mm_status.get().await.map_err(|e| {
        tracing::warn!("mm status unavailable: {e}");
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "mm_unavailable",
            "The matchmaking server is not answering. Try again later.",
        )
    })?;
    if is_pplus_room(&status, &code) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "pplus_room", "Room not found."));
    }
    status
        .mod_room_index
        .into_iter()
        .find(|r| r.code == code)
        .map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_room", "Room not found."))
}

/// A live P+ room has this code (private ones too: mm's member lists; a 2v2 party is no room).
fn is_pplus_room(s: &MmStatus, code: &str) -> bool {
    s.members.iter().any(|m| !m.twos && m.code == code) || s.rooms.iter().any(|r| r.code == code)
}

/// The room `uid` is in, from mm's internal member lists.
fn your_room(s: &MmStatus, uid: &str) -> Option<YourRoom> {
    if let Some(m) = s.members.iter().find(|m| m.uid == uid) {
        // A 2v2 party (2026-11-02): the launcher's envelope invites to it, and it pins no room.
        let kind = if m.twos { RoomKind::Twos } else { RoomKind::Pplus };
        return Some(YourRoom { kind, code: m.code.clone(), host: m.host, name: m.name.clone() });
    }
    s.mod_members.iter().find(|m| m.uid == uid).map(|m| YourRoom {
        kind: RoomKind::Mods,
        code: m.code.clone(),
        host: m.host,
        name: m.name.clone(),
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRoomNameReq {
    /// P+ rooms or Brawl Mods rooms: each has its own name.
    pub kind: RoomKind,
    /// As typed; empty or null: no name.
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RoomNameView {
    pub kind: RoomKind,
    /// What was stored: the name cleaned up, or a kind one if it was a slur.
    pub name: Option<String>,
}

/// `PUT /v1/me/room-name` `{kind, name}`: the name of the rooms the account hosts
/// (`docs/design/rooms.md` §1.4), kept for its next rooms of that kind. mm renames the room it
/// hosts now within a few seconds (its account poll). A slur is replaced by a kind name at
/// once (the answer says what was stored). 400 `invalid_room_name`; limited per account
/// ([`common::ratelimit::ROOM_NAME_WINDOWS`]).
pub async fn set_room_name(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SetRoomNameReq>,
) -> ApiResult<Json<RoomNameView>> {
    let user = current_user(&state, &headers).await?;
    if req.kind == RoomKind::Twos {
        return Err(ApiError::bad_request("invalid_room_name", "2v2 parties have no name."));
    }
    let name = clean_room_name(req.name.as_deref().unwrap_or_default())
        .map_err(|e| ApiError::bad_request("invalid_room_name", e))?;
    limit(&state, |l, now| l.room_name.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many name changes. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let typed = name.clone();
    let (name, recheck) = match name {
        Some(n) => {
            let (n, recheck) = slur_filter::screen_room_name(&state, &user, &n).await;
            (Some(n), recheck)
        }
        None => (None, false),
    };
    store::set_room_name(&state.pool, user.uid, req.kind, name.as_deref()).await?;
    if let (Some(from), Some(to)) = (&typed, &name) {
        if from != to {
            slur_filter::audit_screened(&state, "user.room-name", user.uid, from, to).await;
        }
    }
    if let (true, Some(n)) = (recheck, &name) {
        slur_filter::recheck_room_name(&state, user.uid, req.kind, n.clone());
    }
    Ok(Json(RoomNameView { kind: req.kind, name }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bug report #767: a P+ room's code (private too) is told apart from a code no room has; a 2v2
    /// party's code is no P+ room.
    #[test]
    fn a_pplus_rooms_code_is_known_as_one() {
        let member = |code: &str, twos: bool| {
            serde_json::json!({"uid": "u", "code": code, "players": 1, "openSlots": 2, "mode": "1v1",
                "status": "waiting", "joinable": true, "twos": twos})
        };
        let status: MmStatus = serde_json::from_value(serde_json::json!({
            "online": 3, "updatedAt": "2026-12-16T23:56:00Z",
            "rooms": [],
            "members": [member("ZCCS", false), member("TWQS", true)],
        }))
        .unwrap();
        assert!(is_pplus_room(&status, "ZCCS"));
        assert!(!is_pplus_room(&status, "TWQS"));
        assert!(!is_pplus_room(&status, "JDJN"));
    }
}
