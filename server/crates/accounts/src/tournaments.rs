//! Tournaments (`docs/design/tournaments.md`).
//!
//! Anyone creates a tournament and is its owner; staff (`tournament_staff`) run it, and an account
//! with `role = 'admin'` counts as owner of every one and chooses which are featured.
//!
//! A tournament has one or more **events**; an event is one bracket, of single players or of teams
//! of two (its `players` setting). The tournament holds what the events share: name, description,
//! staff, listing. An event holds its settings, its **entries** (one side of the bracket each: a
//! player, or a team) and, once staff start it, the `tournament` crate's [`Run`]: one document in
//! the event's row, changed under the row's lock. The clocks of §4.1 are looked at whenever the
//! tournament is read or changed, and by [`ticker`] in between.
//!
//! In a doubles event a player is entered as one person first, and a team is two such players
//! brought together: by one **asking** the other (`tournament_partner_requests`; several players
//! can ask the same one) and the other accepting, or by staff pairing them. At the start an entry
//! that is not a whole team is dropped.
//!
//! Not here yet: the set's room (mm), which will say when a player is ready, seen or gone and what
//! each game's result is. Until then a set ends by staff entering its result, or by its clocks.

use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::{self, CACHE_CONTROL, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use common::net::ip_key;
use common::rules::{parse_ruleset_code, random_ruleset_code};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as Db;
use sqlx::{PgPool, Postgres, Transaction};
use tournament::{Absence, Bracket, Format, LiveSet, Rules, Run, RunError, Seed, SetId, Source, Status};
use uuid::Uuid;

pub mod access;
pub mod changes;
pub mod chat;
pub mod follow;
pub mod ids;
pub mod parry;
pub mod platform;
pub mod played;
pub mod promos;
pub mod set_rooms;
pub mod staff_acts;
pub mod startgg;

use crate::api::{client_ip, current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::profile::{Ident, NameTag};
use crate::store::UserRow;
use crate::AppState;

pub const MAX_NAME: usize = 64;
pub const MAX_DESCRIPTION: usize = 2000;
/// The fewest and most seconds a tournament gives a player for each thing they owe.
pub const ABSENCE_SECONDS: std::ops::RangeInclusive<u32> = 30..=3600;
/// The longest a reported game waits for its answer.
pub const MAX_CONFIRM_SECONDS: u32 = 600;
/// The longest a result can be objected to.
pub const MAX_OBJECT_SECONDS: u32 = 3600;
/// Events in one tournament.
pub const MAX_EVENTS: i64 = 8;
/// Tournaments in the list's last part (everyone's, newest first).
pub const MAX_OTHERS: usize = 100;
/// How long what happened to a player is news the list tells their launcher ([`list`]).
const NEWS_DAYS: i32 = 7;
const CODE_TRIES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// The brackets: every result, being played or past (enter, correct, reset), holds, calls,
    /// forfeits, disqualifications, disputes and objections. Not the tournament's details.
    Mod,
    /// Everything the owner can, but hand the tournament over or delete it.
    Admin,
    Owner,
}

impl Role {
    fn parse(s: &str) -> Option<Role> {
        match s {
            "mod" => Some(Role::Mod),
            "admin" => Some(Role::Admin),
            "owner" => Some(Role::Owner),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Role::Mod => "mod",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }
}

/// An event's settings (`tournament_events.settings`); the defaults are the design's §8.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct EventSettings {
    /// Players a side: 1 (singles) or 2 (doubles).
    pub players: u8,
    pub format: Format,
    /// The published ruleset its sets are played with; none: Ranked's rules.
    pub ruleset: Option<String>,
    pub best_of: u8,
    /// The set length from top `finals_from` on; `finals_from` 0: every set is `best_of`.
    pub finals_best_of: u8,
    pub finals_from: u32,
    /// The most entries.
    pub cap: u32,
    /// How long a player has for each thing a set asks of them.
    pub absence_seconds: u32,
    /// false: staff decide about an absent player. true: they forfeit the set by themselves.
    pub absence_forfeits: bool,
    /// Seconds a game one player reported waits for the other's answer before it counts. 0: it
    /// waits for as long as it takes.
    pub confirm_seconds: u32,
    /// Seconds after a set ended in which one of its players can object to its result. 0: never.
    pub object_seconds: u32,
    /// None: P+, played in the server's rooms with `ruleset`. An Other Games mod
    /// (`docs/design/tournaments.md` §19): its sets are played in Other Games rooms the server
    /// sees nothing of, any odd length, and a player reports each.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<OtherGame>,
    /// The game of the server's rooms its sets are played in when `game` is none: a build of mm's
    /// games table by its id (`vbrawl-v4`, `cobalt-1.35.2`; rooms' `Room::game`), empty for P+.
    /// `ruleset` is one of that game's, and its entries are seeded by that game's Ranked ratings
    /// (its `ladder`). Left out of the settings while P+.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plugin_game: String,
    /// Before the start: everyone sees the bracket as it would be with the entries and seeds of
    /// the moment (the view's `preview`), not its staff alone. From the start on the bracket is
    /// everyone's whatever this says. Left out of the settings while false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bracket_published: bool,
}

/// The Other Games game an event is played with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OtherGame {
    /// The mod as Other Games names a game (`common::mods::Build`): its build hash and name, its
    /// disc and its SD card's root. The card is the fingerprint only; the files are the players'.
    pub build: common::mods::Build,
    /// The Gecko and Action Replay codes the event's rooms run, in full, as the launcher keeps a
    /// game's (`{name, kind, lines}`): a set's host runs exactly these.
    #[serde(default)]
    pub codes: Vec<GameCode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GameCode {
    pub name: String,
    /// `gecko` or `ar`.
    pub kind: String,
    pub lines: Vec<String>,
}

/// The launcher's limits for a room's codes (`launcher/src/dolphin/mods/code_rules.ts`).
const MAX_CODES: usize = 256;
const MAX_CODE_LINES: usize = 2048;
const MAX_CODES_JSON: usize = 20_000;

impl Default for EventSettings {
    fn default() -> EventSettings {
        let rules = Rules::default();
        EventSettings {
            players: 1,
            format: Format::DoubleElimination { grand_final_reset: true },
            ruleset: None,
            best_of: rules.best_of,
            finals_best_of: rules.finals_best_of,
            finals_from: rules.finals_from,
            cap: 64,
            absence_seconds: rules.absence.seconds,
            absence_forfeits: rules.absence.forfeits,
            confirm_seconds: rules.confirm_seconds,
            object_seconds: rules.object_seconds,
            game: None,
            plugin_game: String::new(),
            bracket_published: false,
        }
    }
}

impl EventSettings {
    pub fn rules(&self) -> Rules {
        Rules {
            best_of: self.best_of,
            finals_best_of: self.finals_best_of,
            finals_from: self.finals_from,
            absence: Absence { seconds: self.absence_seconds, forfeits: self.absence_forfeits },
            confirm_seconds: self.confirm_seconds,
            object_seconds: self.object_seconds,
            manual: self.game.is_some(),
        }
    }

    /// What can still change once the event has started: its clocks.
    fn with_clocks_of(&self, other: &EventSettings) -> EventSettings {
        EventSettings {
            absence_seconds: other.absence_seconds,
            absence_forfeits: other.absence_forfeits,
            confirm_seconds: other.confirm_seconds,
            object_seconds: other.object_seconds,
            bracket_published: other.bracket_published,
            ..self.clone()
        }
    }

    fn check(&self) -> ApiResult<()> {
        let bad = |message: &str| Err(ApiError::bad_request("invalid", message));
        if !(1..=2).contains(&self.players) {
            return bad("An event is singles or doubles.");
        }
        // What a room's set can be (`common::rules::Ruleset::validate`): the game plays no other.
        let playable = |best_of: u8| [3, 5, 7].contains(&best_of);
        let rooms_count = self.game.is_none();
        if rooms_count && !(playable(self.best_of) && playable(self.finals_best_of)) {
            return bad("A set is best of 3, 5 or 7.");
        }
        if !self.rules().is_valid() {
            return bad("A set is best of 1, 3, 5, 7 or 9.");
        }
        if let Some(game) = &self.game {
            let hex = |text: &str| !text.is_empty() && text.len() <= 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
            let build = &game.build;
            let parts = [build.disc.as_deref(), build.sd.as_deref()];
            let fits = build.hash.len() == common::mods::BUILD_HASH_LEN
                && hex(&build.hash)
                && !build.name.trim().is_empty()
                && build.name.chars().count() <= common::mods::MAX_BUILD_NAME
                && build
                    .disc_label
                    .as_deref()
                    .is_none_or(|label| label.chars().count() <= common::mods::MAX_DISC_LABEL)
                && parts.into_iter().flatten().all(|part| part.is_empty() || hex(part))
                && build.codes.is_empty();
            if !fits {
                return bad("That is not a game of Other Games.");
            }
            if self.ruleset.is_some() {
                return bad("A ruleset is for P+.");
            }
            if !self.plugin_game.is_empty() {
                return bad("An event plays one game.");
            }
            let lines: usize = game.codes.iter().map(|code| code.lines.len()).sum();
            let named = game.codes.iter().all(|code| {
                !code.name.trim().is_empty()
                    && code.name.chars().count() <= common::mods::MAX_CODE_NAME
                    && matches!(code.kind.as_str(), "gecko" | "ar")
            });
            let size = serde_json::to_string(&game.codes).map_or(usize::MAX, |json| json.len());
            if !named || game.codes.len() > MAX_CODES || lines > MAX_CODE_LINES || size > MAX_CODES_JSON {
                return bad("Too many codes.");
            }
        }
        if !(tournament::MIN_ENTRANTS..=tournament::MAX_ENTRANTS).contains(&self.cap) {
            return bad("An event has 2 to 1024 entries.");
        }
        if !ABSENCE_SECONDS.contains(&self.absence_seconds) {
            return bad("The absence time is 30 seconds to an hour.");
        }
        if self.confirm_seconds > MAX_CONFIRM_SECONDS {
            return bad("A reported game waits ten minutes at most.");
        }
        if self.object_seconds > MAX_OBJECT_SECONDS {
            return bad("A result can be objected to for an hour at most.");
        }
        if self.finals_from > tournament::MAX_ENTRANTS {
            return bad("The longer sets start at top 1024 or later.");
        }
        Ok(())
    }

    /// The name an event has when none is given.
    fn default_name(&self) -> &'static str {
        if self.players == 2 {
            "Doubles"
        } else {
            "Singles"
        }
    }
}

#[derive(sqlx::FromRow)]
struct Tour {
    code: String,
    name: String,
    description: String,
    starts_at: Option<DateTime<Utc>>,
    state: String,
    listed: bool,
    featured: bool,
    created_by: Option<Uuid>,
}

const TOUR: &str = "code, name, description, starts_at, state, listed, featured, created_by";

#[derive(sqlx::FromRow)]
struct Event {
    event: i16,
    name: String,
    state: String,
    settings: Db<EventSettings>,
    run: Option<Db<Value>>,
    /// A linked event: what it follows on start.gg or parry.gg ([`follow::Link`]).
    platform: Option<Db<follow::Link>>,
}

const EVENT: &str = "event, name, state, settings, run, platform";

impl Event {
    /// The run of an event that has started.
    fn run(&self) -> ApiResult<Option<Run>> {
        match &self.run {
            Some(Db(value)) => Ok(Some(serde_json::from_value(value.clone()).map_err(ApiError::internal)?)),
            None => Ok(None),
        }
    }

    /// Taking entries.
    fn open(&self) -> bool {
        matches!(self.state.as_str(), "registration" | "check-in")
    }
}

/// Where a tournament is, for the list: its own state, or the furthest of its events.
fn phase(state: &str, events: &[&str]) -> &'static str {
    match state {
        "draft" => "draft",
        "cancelled" => "cancelled",
        _ if events.contains(&"running") => "running",
        _ if events.contains(&"check-in") => "check-in",
        _ if !events.is_empty() && events.iter().all(|&e| e == "complete") => "complete",
        _ => "registration",
    }
}

/// Every event of it is finished.
fn is_over(events: &[Event]) -> bool {
    !events.is_empty() && events.iter().all(|event| event.state == "complete")
}

fn now() -> u64 {
    Utc::now().timestamp().max(0) as u64
}

fn no_tournament() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no_tournament", "That tournament doesn't exist.")
}

fn no_event() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no_event", "The tournament has no such event.")
}

fn no_entrant() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no_entrant", "That player isn't in the event.")
}

fn no_player() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no_player", "That player doesn't exist.")
}

fn not_staff() -> ApiError {
    ApiError::forbidden("not_staff", "Only the tournament's staff can do that.")
}

fn wrong_state(message: &str) -> ApiError {
    ApiError::conflict("state", message)
}

fn run_error(e: RunError) -> ApiError {
    match e {
        RunError::Stored | RunError::Rules => ApiError::internal(e),
        _ => ApiError::conflict("bracket", staff_acts::sentence(&e)),
    }
}

fn code_of(input: &str) -> ApiResult<String> {
    parse_ruleset_code(input).ok_or_else(no_tournament)
}

fn uid_of(input: &str) -> ApiResult<Uuid> {
    Uuid::parse_str(input).map_err(|_| ApiError::bad_request("invalid", "Not a player."))
}

async fn fetch(pool: &PgPool, code: &str) -> ApiResult<Tour> {
    sqlx::query_as(&format!("SELECT {TOUR} FROM tournaments WHERE code = $1"))
        .bind(code)
        .fetch_optional(pool)
        .await?
        .ok_or_else(no_tournament)
}

async fn fetch_event(pool: &PgPool, code: &str, event: i16) -> ApiResult<Event> {
    sqlx::query_as(&format!("SELECT {EVENT} FROM tournament_events WHERE code = $1 AND event = $2"))
        .bind(code)
        .bind(event)
        .fetch_optional(pool)
        .await?
        .ok_or_else(no_event)
}

/// The event, its row locked: every change of its entries and its run goes through this.
async fn lock_event(tx: &mut Transaction<'_, Postgres>, code: &str, event: i16) -> ApiResult<Event> {
    sqlx::query_as(&format!("SELECT {EVENT} FROM tournament_events WHERE code = $1 AND event = $2 FOR UPDATE"))
        .bind(code)
        .bind(event)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(no_event)
}

/// The account's role in a tournament; an admin account is owner of every one.
async fn role_of(pool: &PgPool, code: &str, user: &UserRow) -> ApiResult<Option<Role>> {
    if user.role == "admin" {
        return Ok(Some(Role::Owner));
    }
    role_in(pool, code, user.uid).await
}

/// What a player is on a tournament's own staff.
async fn role_in(pool: &PgPool, code: &str, uid: Uuid) -> ApiResult<Option<Role>> {
    let role: Option<(String,)> = sqlx::query_as("SELECT role FROM tournament_staff WHERE code = $1 AND uid = $2")
        .bind(code)
        .bind(uid)
        .fetch_optional(pool)
        .await?;
    Ok(role.and_then(|(role,)| Role::parse(&role)))
}

/// The account, when it has at least `least` in the tournament: 403 `not_staff` otherwise.
async fn staff(state: &AppState, headers: &HeaderMap, code: &str, least: Role) -> ApiResult<UserRow> {
    let user = current_user(state, headers).await?;
    // A tournament that is not there is 404 for anyone.
    fetch(&state.pool, code).await?;
    match role_of(&state.pool, code, &user).await? {
        Some(role) if role >= least => Ok(user),
        _ => Err(not_staff()),
    }
}

/// The caller, when the request carries a session.
async fn viewer(state: &AppState, headers: &HeaderMap) -> ApiResult<Option<UserRow>> {
    if headers.contains_key("authorization") {
        Ok(Some(current_user(state, headers).await?))
    } else {
        Ok(None)
    }
}

fn limit_ip(state: &AppState, headers: &HeaderMap, peer: SocketAddr) -> ApiResult<()> {
    let ip = ip_key(client_ip(state, headers, peer));
    limit(state, |l, now| l.tournament_ip.check(&ip, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })
}

/// The looser limit, of what many behind one address read often.
fn limit_views(state: &AppState, headers: &HeaderMap, peer: SocketAddr) -> ApiResult<()> {
    let ip = ip_key(client_ip(state, headers, peer));
    limit(state, |l, now| l.tournament_view_ip.check(&ip, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })
}

/// A name as it is stored: trimmed, 1 to [`MAX_NAME`] characters, none of them control
/// characters, and screened as a room's name `by` gives is.
async fn clean_name(state: &AppState, by: &UserRow, name: &str) -> ApiResult<String> {
    let name = name.trim();
    let count = name.chars().count();
    if count == 0 || count > MAX_NAME || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("invalid", "A name is 1 to 64 characters."));
    }
    Ok(crate::slur_filter::screen_room_name(state, by, name).await.0)
}

fn clean_description(description: &str) -> ApiResult<String> {
    let description = description.trim();
    if description.chars().count() > MAX_DESCRIPTION {
        return Err(ApiError::bad_request("invalid", "A tournament's description is at most 2000 characters."));
    }
    Ok(description.to_string())
}

/// The settings with their ruleset's code as it is stored; 404 `no_ruleset` for a code nobody published.
/// `pluginGame` must be a game of mm's games table (P+'s own id is stored as empty; a retired
/// release as the one after it, [`current_release`]), and the ruleset one of that game's.
async fn clean_settings(state: &AppState, mut settings: EventSettings) -> ApiResult<EventSettings> {
    settings.check()?;
    let games = plugin_games(state).await;
    if settings.plugin_game == PPLUS_ID {
        settings.plugin_game.clear();
    }
    if !settings.plugin_game.is_empty() {
        settings.plugin_game = current_release(games.as_ref(), &settings.plugin_game);
        let known = games.as_ref().map(|g| g.get(&settings.plugin_game).is_some_and(|g| !g.retired));
        match known {
            Some(true) => {}
            Some(false) => return Err(ApiError::bad_request("invalid", "That game is not played online.")),
            None => return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "Try again in a moment.")),
        }
    }
    if let Some(code) = &settings.ruleset {
        let unknown = || ApiError::new(StatusCode::NOT_FOUND, "no_ruleset", "No ruleset has that code.");
        let code = parse_ruleset_code(code).ok_or_else(unknown)?;
        let published = common::db::fetch_ruleset(&state.pool, &code).await?.ok_or_else(unknown)?;
        if current_release(games.as_ref(), &published.ruleset.game) != settings.plugin_game {
            return Err(ApiError::bad_request("invalid", "That ruleset is for another game."));
        }
        settings.ruleset = Some(code);
    }
    Ok(settings)
}

/// mm's id of P+ in its games table; rooms, rulesets and ratings name it with an empty id.
const PPLUS_ID: &str = "pplus";

/// One build of mm's games table, as tournaments need it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginGame {
    pub id: String,
    /// The Ranked ladder its ratings are kept under (`ratings.game`); none: its id.
    #[serde(default)]
    pub ladder: Option<String>,
    /// No longer played: an event on it plays its catalog game's current release.
    #[serde(default)]
    pub retired: bool,
    /// The catalog's game it is a release of; every release of a mod has the same.
    #[serde(default)]
    pub catalog_id: Option<String>,
}

/// The release an event on `id` is played on: `id` itself, or for one that was retired since the
/// event was made the release players' launchers have now (`onlineGame` there does the same).
pub fn current_release(games: Option<&HashMap<String, PluginGame>>, id: &str) -> String {
    let next = || {
        let games = games?;
        let old = games.get(id).filter(|g| g.retired)?;
        let catalog = old.catalog_id.as_ref()?;
        games.values().find(|g| !g.retired && g.catalog_id.as_ref() == Some(catalog)).map(|g| g.id.clone())
    };
    next().unwrap_or_else(|| id.to_string())
}

/// mm's games table by id (`GET /games` beside its status); None while mm does not answer.
pub async fn plugin_games(state: &AppState) -> Option<HashMap<String, PluginGame>> {
    #[derive(Deserialize)]
    struct Table {
        games: Vec<PluginGame>,
    }
    let text = state.mm_status.games().await.ok()?;
    let table: Table = serde_json::from_str(&text).ok()?;
    Some(table.games.into_iter().map(|g| (g.id.clone(), g)).collect())
}

/// The Ranked ladder an event's entries are seeded by: `ratings.game` of its plugin game (empty
/// for P+ and for Other Games events, whose players' P+ ratings are the closest there is).
pub fn ladder_of(games: Option<&HashMap<String, PluginGame>>, settings: &EventSettings) -> String {
    let id = &settings.plugin_game;
    if id.is_empty() || settings.game.is_some() {
        return String::new();
    }
    games.and_then(|g| g.get(id)).and_then(|g| g.ladder.clone()).unwrap_or_else(|| id.clone())
}

/// An account that plays online and is not banned, by uid.
async fn player(pool: &PgPool, uid: Uuid) -> ApiResult<UserRow> {
    crate::store::user_by_uid(pool, uid)
        .await?
        .filter(|u| u.connect_code.is_some() && !u.is_banned())
        .ok_or_else(no_player)
}

/// The same by what a player types: a connect code, a profile address or a uid.
async fn player_named(pool: &PgPool, typed: &str) -> ApiResult<UserRow> {
    let typed = typed.trim();
    let found = match Ident::parse(typed.trim_end_matches('/').rsplit('/').next().unwrap_or(typed)) {
        Some(Ident::Uid(uid)) => crate::store::user_by_uid(pool, uid).await?,
        Some(Ident::Code(code)) => crate::store::find_user(pool, &code.to_string()).await?,
        None => None,
    };
    found.filter(|u| u.connect_code.is_some() && !u.is_banned()).ok_or_else(no_player)
}

// ---------------------------------------------------------------- views

#[derive(sqlx::FromRow)]
struct EntryRow {
    id: i64,
    event: i16,
    seed: Option<i32>,
    place: Option<i32>,
    /// A linked event's entry: the platform's entrant, and its name there.
    platform_entrant: Option<String>,
    platform_name: String,
}

#[derive(sqlx::FromRow)]
struct MemberRow {
    entry: i64,
    uid: Uuid,
    display_name: String,
    connect_code: Option<String>,
    checked_in_at: Option<DateTime<Utc>>,
}

/// A player asking another to be their partner in a doubles event.
#[derive(sqlx::FromRow)]
struct AskRow {
    event: i16,
    from_uid: Uuid,
    to_uid: Uuid,
    to_name: String,
}

/// What somebody else, or the start, last did to the caller in an event (`tournament_notes`).
#[derive(sqlx::FromRow)]
struct NoteRow {
    event: i16,
    what: String,
    from_uid: Option<Uuid>,
    from_name: Option<String>,
    at: DateTime<Utc>,
}

/// Writes a player's [`NoteRow`]: the newest is the one kept.
async fn put_note(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    event: i16,
    uid: Uuid,
    what: &str,
    from: Option<Uuid>,
) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO tournament_notes (code, event, uid, what, from_uid) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (code, event, uid) DO UPDATE SET what = EXCLUDED.what, from_uid = EXCLUDED.from_uid, at = now()",
    )
    .bind(code)
    .bind(event)
    .bind(uid)
    .bind(what)
    .bind(from)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The player did something themselves: what was done to them before is no news.
async fn drop_note(tx: &mut Transaction<'_, Postgres>, code: &str, event: i16, uid: Uuid) -> ApiResult<()> {
    sqlx::query("DELETE FROM tournament_notes WHERE code = $1 AND event = $2 AND uid = $3")
        .bind(code)
        .bind(event)
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// A player as the launcher's lists show one: the name, the code, and what shows beside a name
/// (the flag, the main, an admin's icon and badges: [`NameTag`]).
fn person_json(uid: Uuid, name: &str, code: Option<&String>, tags: &HashMap<Uuid, NameTag>) -> Value {
    let mut person = json!({"uid": uid, "displayName": name, "connectCode": code});
    if let Some(Value::Object(tag)) = tags.get(&uid).and_then(|tag| serde_json::to_value(tag).ok()) {
        person.as_object_mut().expect("an object").extend(tag);
    }
    person
}

fn source_json(source: Source) -> Value {
    match source {
        Source::Seed(seed) => json!({"seed": seed}),
        Source::Winner(set) => json!({"winnerOf": set}),
        Source::Loser(set) => json!({"loserOf": set}),
    }
}

/// The bracket an event would have were it started now, with `sides` (entry ids) in seed order:
/// every set as `bracket_json` gives one, none of them called. Null with fewer than two sides.
/// The entries are the view's, in the order the start seeds them (staff's order, then by rating,
/// then as entered), without the ones the start drops (a side that is not whole); check-in is not
/// looked at, since who checks in is not known yet.
fn preview_json(format: Format, rules: Rules, sides: &[i64]) -> Value {
    let Ok(bracket) = Bracket::new(format, sides.len() as u32) else {
        return Value::Null;
    };
    let entry = |seed: Seed| sides.get(seed as usize - 1).copied();
    let sets: Vec<Value> = bracket
        .sets()
        .iter()
        .map(|set| {
            let finals = bracket.top(set.id).is_ok_and(|top| top <= rules.finals_from);
            let entries = [0, 1].map(|slot| bracket.player(set.id, slot).and_then(entry));
            let best_of = if finals { rules.finals_best_of } else { rules.best_of };
            json!({
                "id": set.id,
                "side": set.side,
                "round": set.round,
                "from": set.slots.map(source_json),
                "top": bracket.top(set.id).unwrap_or(0),
                "bestOf": best_of,
                "status": Status::Waiting,
                "entries": entries,
                "result": Value::Null,
                "games": Value::Null,
                "held": false,
                "endedAt": Value::Null,
                "objection": Value::Null,
                "live": Value::Null,
            })
        })
        .collect();
    json!({ "sets": sets, "order": sides })
}

/// The bracket as the launcher and the web page draw it: every set with its entries, state, score
/// and, while it is called, who is waited for.
fn bracket_json(
    run: &Run,
    rules: Rules,
    by_seed: &HashMap<Seed, i64>,
    at: u64,
    room: impl Fn(SetId) -> Option<set_rooms::SetRoom>,
    staff: bool,
    link: Option<&follow::Link>,
) -> Value {
    let bracket = run.bracket();
    let sets: Vec<Value> = bracket
        .sets()
        .iter()
        .map(|set| {
            let entries = [0, 1].map(|slot| bracket.player(set.id, slot).and_then(|seed| by_seed.get(&seed)));
            let live = run.live().get(&set.id).map(|live| {
                let watch = live.watch(at, rules.absence);
                json!({
                    "phase": live.phase(),
                    "game": live.game(),
                    "score": live.score(),
                    // When its players were last asked to play it: the call, a call again, the end
                    // of a hold.
                    "calledAt": live.called_at(),
                    "players": watch.players,
                    "cannotConnect": watch.cannot_connect,
                    "claims": watch.claims,
                    // Its players can report now: what they played did not count by itself.
                    "reportable": live.reportable(),
                    "disputed": watch.disputed,
                    "confirmBy": watch.confirm_by,
                    // Staff stopped its absence clocks.
                    "clockStopped": live.clock_stopped(),
                    // Its room's host changed the rules the tournament gave it.
                    "alteredRules": room(set.id).is_some_and(|room| room.altered),
                    // An Other Games set's room, for the tournament's staff: they may come into it.
                    "room": room(set.id).filter(|room| staff && room.staff).map(|room| room.code),
                    // Its SD card (its host's) is not the event's.
                    "otherCard": room(set.id).is_some_and(|room| room.other_card),
                })
            });
            // A player objects to its result: what correcting it would take with it.
            let objection = run
                .objection(set.id)
                .map(|objection| json!({"slot": objection.slot, "at": objection.at, "later": run.later(set.id)}));
            json!({
                "id": set.id,
                "side": set.side,
                "round": set.round,
                "from": set.slots.map(source_json),
                "top": bracket.top(set.id).unwrap_or(0),
                "bestOf": run.best_of(set.id, rules).unwrap_or(rules.best_of),
                "status": bracket.status(set.id).unwrap_or(Status::Waiting),
                "entries": entries,
                "result": bracket.results()[set.id as usize],
                // Its games in order (winner, stage, characters, who says so), when every one is known.
                "games": run.games(set.id),
                "held": run.held(set.id),
                // A linked event's set held because its platform has it on stream, or because it
                // was called while the platform did not answer.
                "onStream": link.is_some_and(|link| link.on_stream.contains(&set.id)),
                // Its id on the platform.
                "platformId": link.and_then(|link| link.sets.get(set.id as usize)),
                "linkHeld": link.is_some_and(|link| link.link_held.contains(&set.id)),
                "endedAt": run.ended(set.id),
                "objection": objection,
                "live": live,
            })
        })
        .collect();
    json!({ "sets": sets })
}

#[allow(clippy::too_many_arguments)]
/// One event of the view: settings, entries, bracket, and the caller's place in it (with the
/// code of their set's room; `room`: a set's room in mm). `viewer`: the caller, and whether
/// they are on the tournament's staff.
fn event_json(
    room: impl Fn(SetId) -> Option<set_rooms::SetRoom>,
    event: &Event,
    entries: &[EntryRow],
    members: &[MemberRow],
    asks: &[AskRow],
    notes: &[NoteRow],
    tags: &HashMap<Uuid, NameTag>,
    viewer: Option<(Uuid, bool)>,
    at: u64,
    platform: Value,
) -> ApiResult<Value> {
    let staff = viewer.is_some_and(|(_, staff)| staff);
    let link = event.platform.as_ref().map(|Db(link)| link);
    let viewer = viewer.map(|(uid, _)| uid);
    let run = event.run()?;
    let rules = event.settings.rules();
    let mine: Vec<&EntryRow> = entries.iter().filter(|e| e.event == event.event).collect();
    let of = |entry: i64| members.iter().filter(move |m| m.entry == entry);
    let by_seed: HashMap<Seed, i64> = mine.iter().filter_map(|e| Some((Seed::try_from(e.seed?).ok()?, e.id))).collect();
    let out: BTreeSet<Seed> = run.as_ref().map(|run| run.bracket().disqualified().clone()).unwrap_or_default();
    // A linked event's entry is the platform's entrant: a whole side, whoever of it is known here.
    let linked: BTreeSet<i64> = mine.iter().filter(|e| e.platform_entrant.is_some()).map(|e| e.id).collect();
    let whole = |entry: i64| linked.contains(&entry) || of(entry).count() >= event.settings.players as usize;
    let you = viewer.map(|uid| {
        let entry = mine.iter().find(|e| of(e.id).any(|m| m.uid == uid));
        let me = entry.and_then(|e| of(e.id).find(|m| m.uid == uid));
        // The set they are called to, and the one they play next, called or not, with the sets it
        // still waits for.
        let seed = entry.and_then(|e| e.seed).map(|seed| seed as Seed);
        let seat = run.as_ref().zip(seed).and_then(|(run, seed)| run.seat(seed));
        // (A disqualified player plays nothing more, though the bracket still has them in sets to
        // come, which their opponents win.)
        let next = run.as_ref().zip(seed.filter(|seed| !out.contains(seed))).and_then(|(run, seed)| {
            let bracket = run.bracket();
            let (set, slot) = bracket.next_set(seed)?;
            let waits: Vec<SetId> = (0..2)
                .filter(|&other| bracket.player(set, other).is_none())
                .filter_map(|other| match bracket.sets()[set as usize].slots[other] {
                    Source::Winner(from) | Source::Loser(from) => Some(from),
                    Source::Seed(_) => None,
                })
                .collect();
            Some(json!({"id": set, "slot": slot, "waitsFor": waits}))
        });
        let here = asks.iter().filter(|a| a.event == event.event);
        json!({
            "entry": entry.map(|e| e.id),
            "checkedIn": me.is_some_and(|m| m.checked_in_at.is_some()),
            // The set they are called to, and its room once mm has made it: what their launcher
            // hands the game.
            "set": seat.map(|(set, slot)| json!({
                "id": set, "slot": slot, "room": room(set).map(|room| room.code),
            })),
            "next": next,
            // The players who ask them to be their partner, and the ones they ask.
            "askedBy": here.clone().filter(|a| a.to_uid == uid).map(|a| a.from_uid).collect::<Vec<_>>(),
            "asking": here.clone().filter(|a| a.from_uid == uid).map(|a| a.to_uid).collect::<Vec<_>>(),
            // (With their names: a player asked before they entered is in no entry.)
            "asked": here.filter(|a| a.from_uid == uid)
                .map(|a| json!({"uid": a.to_uid, "displayName": a.to_name})).collect::<Vec<_>>(),
            // What somebody else, or the start, last did to them here: taken out and why, a
            // partner who left.
            "note": notes.iter().find(|n| n.event == event.event).map(|n| json!({
                "what": n.what, "from": n.from_uid, "fromName": n.from_name, "at": n.at,
            })),
        })
    });
    Ok(json!({
        "event": event.event,
        "name": event.name,
        "state": event.state,
        "settings": event.settings.0,
        // A linked event ([`follow::view`]): what it follows on start.gg or parry.gg, and how.
        "platform": platform,
        "you": you,
        "entries": mine.iter().map(|e| json!({
            "id": e.id,
            "seed": e.seed,
            // A linked event's entrant: its id and name there (an entrant nobody is matched to has
            // no members).
            "platformId": e.platform_entrant,
            "name": (!e.platform_name.is_empty()).then_some(&e.platform_name),
            // A side that is not whole yet: a doubles player without a partner.
            "whole": whole(e.id),
            // Every member checked in.
            "checkedIn": whole(e.id) && of(e.id).count() > 0 && of(e.id).all(|m| m.checked_in_at.is_some()),
            "place": e.place,
            "out": e.seed.is_some_and(|seed| out.contains(&(seed as Seed))),
            "members": of(e.id).map(|m| {
                let mut member = person_json(m.uid, &m.display_name, m.connect_code.as_ref(), tags);
                member["checkedIn"] = json!(m.checked_in_at.is_some());
                member
            }).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "bracket": run.as_ref().map(|run| bracket_json(run, rules, &by_seed, at, &room, staff, link)),
        // Before the start: the bracket as it would be were the event started now, for its staff,
        // and for everyone once they published it. A linked event's bracket is the platform's:
        // none here before it starts there.
        "preview": match &run {
            None if (staff || event.settings.bracket_published) && link.is_none() => {
                let sides: Vec<i64> = mine.iter().filter(|e| whole(e.id)).map(|e| e.id).collect();
                preview_json(event.settings.format, rules, &sides)
            }
            _ => Value::Null,
        },
    }))
}

async fn events_of(pool: &PgPool, code: &str) -> ApiResult<Vec<Event>> {
    Ok(sqlx::query_as(&format!("SELECT {EVENT} FROM tournament_events WHERE code = $1 ORDER BY event"))
        .bind(code)
        .fetch_all(pool)
        .await?)
}

async fn view(state: &AppState, tour: &Tour, viewer: Option<&UserRow>) -> ApiResult<Value> {
    let pool = &state.pool;
    let at = now();
    let events = events_of(pool, &tour.code).await?;
    // Each event's Ranked ladder ({"<event>": "<ratings.game>"}): its entries' order before seeds.
    let games = plugin_games(state).await;
    let ladders: serde_json::Map<String, Value> =
        events.iter().map(|e| (e.event.to_string(), Value::from(ladder_of(games.as_ref(), &e.settings)))).collect();
    let entries: Vec<EntryRow> = sqlx::query_as(
        "SELECT n.id, n.event, n.seed, n.place, n.platform_entrant, n.platform_name FROM tournament_entries n
         WHERE n.code = $1
         ORDER BY n.event, n.seed NULLS LAST,
                  (SELECT avg(r.rating) FROM tournament_entry_members m JOIN ratings r ON r.uid = m.uid
                   WHERE m.entry = n.id AND r.game = COALESCE($2::jsonb ->> n.event::text, '')) DESC NULLS LAST,
                  n.entered_at, n.id",
    )
    .bind(&tour.code)
    .bind(Value::Object(ladders))
    .fetch_all(pool)
    .await?;
    let members: Vec<MemberRow> = sqlx::query_as(
        "SELECT m.entry, m.uid, u.display_name, u.connect_code, m.checked_in_at
         FROM tournament_entry_members m JOIN users u ON u.uid = m.uid
         WHERE m.code = $1 ORDER BY m.entry, m.joined_at, u.display_name, m.uid",
    )
    .bind(&tour.code)
    .fetch_all(pool)
    .await?;
    // Who asks whom is the two players' own business: the caller's only.
    let asks: Vec<AskRow> = match viewer {
        Some(user) => {
            sqlx::query_as(
                "SELECT r.event, r.from_uid, r.to_uid, u.display_name AS to_name
                 FROM tournament_partner_requests r JOIN users u ON u.uid = r.to_uid
                 WHERE r.code = $1 AND (r.from_uid = $2 OR r.to_uid = $2) ORDER BY r.created_at, r.from_uid, r.to_uid",
            )
            .bind(&tour.code)
            .bind(user.uid)
            .fetch_all(pool)
            .await?
        }
        None => Vec::new(),
    };
    let notes: Vec<NoteRow> = match viewer {
        Some(user) => {
            sqlx::query_as(
                "SELECT n.event, n.what, n.from_uid, u.display_name AS from_name, n.at
                 FROM tournament_notes n LEFT JOIN users u ON u.uid = n.from_uid WHERE n.code = $1 AND n.uid = $2",
            )
            .bind(&tour.code)
            .bind(user.uid)
            .fetch_all(pool)
            .await?
        }
        None => Vec::new(),
    };
    let staff: Vec<(Uuid, String, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT s.uid, u.display_name, u.connect_code, s.role, COALESCE(u.banned_until > now(), false)
         FROM tournament_staff s JOIN users u ON u.uid = s.uid
         WHERE s.code = $1 ORDER BY s.added_at, s.uid",
    )
    .bind(&tour.code)
    .fetch_all(pool)
    .await?;
    let role = match viewer {
        Some(user) => role_of(pool, &tour.code, user).await?,
        None => None,
    };
    let you = match viewer {
        Some(_) => json!({ "role": role }),
        None => Value::Null,
    };
    let states: Vec<&str> = events.iter().map(|e| e.state.as_str()).collect();
    let viewer = viewer.map(|u| (u.uid, role.is_some()));
    // The start.gg or parry.gg tournament it is played from, and who signed up there.
    let platform = platform::view(state, &tour.code, viewer).await?;
    // What shows beside each name in the launcher's lists: the main's icon, the flag, badges.
    let people: Vec<Uuid> = members.iter().map(|m| m.uid).chain(staff.iter().map(|s| s.0)).collect();
    let tags = crate::profile::name_tags(pool, &people).await?;
    let rooms = state.tournament_rooms.read().map(|rooms| rooms.clone()).unwrap_or_default();
    let kind = platform["platform"].as_str().unwrap_or_default().to_string();
    let mut links = Vec::with_capacity(events.len());
    for event in &events {
        links.push(match &event.platform {
            Some(Db(link)) if !kind.is_empty() => {
                follow::view(pool, &tour.code, event.event, &kind, link, role.is_some()).await?
            }
            _ => Value::Null,
        });
    }
    let mut view = json!({
        "code": tour.code,
        "name": tour.name,
        "description": tour.description,
        "startsAt": tour.starts_at,
        "state": tour.state,
        "phase": phase(&tour.state, &states),
        "listed": tour.listed,
        "featured": tour.featured,
        "createdBy": tour.created_by,
        // Nobody on its staff can act (banned, or gone): it runs on, and is an admin account's to look after.
        "staffless": staff.iter().all(|member| member.4),
        "platform": platform,
        "now": at,
        "you": you,
        "staff": staff.iter().map(|(uid, name, code, role, banned)| {
            let mut member = person_json(*uid, name, code.as_ref(), &tags);
            member["role"] = json!(role);
            // A banned member of the staff cannot act: the launcher leaves them out of its list.
            member["banned"] = json!(banned);
            member
        }).collect::<Vec<_>>(),
        "events": events
            .iter()
            .zip(links)
            .map(|(event, link)| {
                let room = |set: SetId| rooms.get(&set_rooms::key(&tour.code, event.event, set)).cloned();
                event_json(room, event, &entries, &members, &asks, &notes, &tags, viewer, at, link)
            })
            .collect::<ApiResult<Vec<_>>>()?,
    });
    // For its staff: each set as they saw it, and who of them acted on it last.
    if let (true, Some(shown)) = (role.is_some(), view["events"].as_array_mut()) {
        staff_acts::show(pool, &tour.code, &events, shown).await?;
    }
    Ok(view)
}

/// A draft is its staff's only: 404 for anyone else.
async fn visible(state: &AppState, tour: &Tour, viewer: Option<&UserRow>) -> ApiResult<()> {
    if tour.state != "draft" {
        return Ok(());
    }
    match viewer {
        Some(user) if role_of(&state.pool, &tour.code, user).await?.is_some() => Ok(()),
        _ => Err(no_tournament()),
    }
}

async fn answer(state: &AppState, code: &str, viewer: Option<&UserRow>) -> ApiResult<Json<Value>> {
    let tour = fetch(&state.pool, code).await?;
    Ok(Json(view(state, &tour, viewer).await?))
}

// ---------------------------------------------------------------- the run

/// The sides of a started event: each seed's entry and its members, and each member's seed.
struct Seats {
    by_seed: HashMap<Seed, i64>,
    by_uid: HashMap<Uuid, Seed>,
    members: HashMap<Seed, Vec<Uuid>>,
}

impl Seats {
    async fn load(tx: &mut Transaction<'_, Postgres>, code: &str, event: i16) -> ApiResult<Seats> {
        let rows: Vec<(i32, i64, Uuid)> = sqlx::query_as(
            "SELECT n.seed, n.id, m.uid FROM tournament_entries n
             JOIN tournament_entry_members m ON m.entry = n.id
             WHERE n.code = $1 AND n.event = $2 AND n.seed IS NOT NULL",
        )
        .bind(code)
        .bind(event)
        .fetch_all(&mut **tx)
        .await?;
        let mut seats = Seats { by_seed: HashMap::new(), by_uid: HashMap::new(), members: HashMap::new() };
        for (seed, entry, uid) in rows {
            let seed = seed as Seed;
            seats.by_seed.insert(seed, entry);
            seats.by_uid.insert(uid, seed);
            seats.members.entry(seed).or_default().push(uid);
        }
        Ok(seats)
    }

    /// The players of a set, once its sides are known.
    fn players<'a>(&'a self, run: &'a Run, id: SetId) -> impl Iterator<Item = Uuid> + 'a {
        (0..2)
            .filter_map(move |slot| run.bracket().player(id, slot))
            .filter_map(|seed| self.members.get(&seed))
            .flatten()
            .copied()
    }

    fn seed(&self, uid: Uuid) -> ApiResult<Seed> {
        self.by_uid.get(&uid).copied().ok_or_else(no_entrant)
    }
}

/// Writes a run back: its document, the event's state (complete with its last set, running again
/// after a reset) and every entry's place so far. Returns the players of the sets that were called
/// by this change.
async fn save(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    event: i16,
    run: &Run,
    called_before: &BTreeSet<SetId>,
    seats: &Seats,
) -> ApiResult<Vec<(Uuid, SetId)>> {
    let state = if run.bracket().is_complete() { "complete" } else { "running" };
    sqlx::query(
        "UPDATE tournament_events SET run = $3, state = $4,
            completed_at = CASE WHEN $4 = 'complete' THEN COALESCE(completed_at, now()) END
         WHERE code = $1 AND event = $2",
    )
    .bind(code)
    .bind(event)
    .bind(Db(run))
    .bind(state)
    .execute(&mut **tx)
    .await?;
    let places = run.bracket().placements();
    let seeds: Vec<i32> = places.iter().map(|p| p.seed as i32).collect();
    let ranks: Vec<i32> = places.iter().map(|p| p.place as i32).collect();
    sqlx::query(
        "UPDATE tournament_entries e SET place = p.place
         FROM (SELECT e2.id, t.place FROM tournament_entries e2
               LEFT JOIN UNNEST($3::int[], $4::int[]) AS t(seed, place) ON t.seed = e2.seed
               WHERE e2.code = $1 AND e2.event = $2) p
         WHERE e.id = p.id AND e.place IS DISTINCT FROM p.place",
    )
    .bind(code)
    .bind(event)
    .bind(&seeds)
    .bind(&ranks)
    .execute(&mut **tx)
    .await?;
    let mut called = Vec::new();
    for &id in run.live().keys().filter(|id| !called_before.contains(id)) {
        called.extend(seats.players(run, id).map(|uid| (uid, id)));
    }
    Ok(called)
}

/// Tells players on their social streams of something that happened to them in a tournament
/// (`{"type": "tournament", "code", "name", "event", "change"[, "from", "fromName"]}`), for the
/// launcher's corner notifications: `partner` (asked to team), `teamed` (a team now),
/// `partner-left`, `entered` and `removed` (by staff, or by the start: an entry that did not check
/// in or is not whole), `disqualified`, `reinstated`, `check-in` (it opened), `started`,
/// `cancelled` and `staff` (made one of its staff; both event 0). A launcher that was closed finds
/// the same in the list ([`list`]) and the view: where the player stands, and their note.
/// `except` is the one who did it, who is not told.
fn tell(
    state: &AppState,
    tour: &Tour,
    event: i16,
    change: &str,
    to: impl IntoIterator<Item = Uuid>,
    from: Option<&UserRow>,
    except: Option<Uuid>,
) {
    let mut told =
        json!({"type": "tournament", "code": tour.code, "name": tour.name, "event": event, "change": change});
    if let Some(from) = from {
        told["from"] = json!(from.uid);
        told["fromName"] = json!(from.display_name);
    }
    let told = told.to_string();
    let to: BTreeSet<Uuid> = to.into_iter().filter(|&uid| Some(uid) != except).collect();
    for uid in to {
        state.social.notify(&uid.to_string(), told.clone());
    }
}

/// The players entered in an event (every event of the tournament with `event` None).
async fn entrants(pool: &PgPool, code: &str, event: Option<i16>) -> ApiResult<Vec<Uuid>> {
    let rows: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT DISTINCT uid FROM tournament_entry_members WHERE code = $1 AND ($2::smallint IS NULL OR event = $2)",
    )
    .bind(code)
    .bind(event)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(uid,)| uid).collect())
}

/// Changes a started event's run under its row's lock: the clocks are looked at first, then
/// `change` is made. The players of sets newly called, called again or let go from a hold are told
/// on their social streams
/// (`{"type": "tournament", "code", "event", "change": "called", "set"}`), and the tournament's
/// staff of a set whose players disagree about a game (`"change": "disputed"`) and of a result a
/// player objects to (`"change": "objected"`). A linked event's platform is told what changed
/// ([`follow::writes`]).
async fn change_run(
    state: &AppState,
    code: &str,
    event: i16,
    change: impl FnOnce(&mut Run, Rules, u64, &Seats) -> ApiResult<()>,
) -> ApiResult<()> {
    change_run_as(state, code, event, None, |run, rules, at, seats, _| change(run, rules, at, seats)).await.map(drop)
}

/// [`change_run`] by one of the staff's hand on a set: refused when the set is not what they saw,
/// and written down as theirs ([`staff_acts`]).
async fn change_run_by(
    state: &AppState,
    code: &str,
    event: i16,
    act: Option<staff_acts::Act>,
    change: impl FnOnce(&mut Run, Rules, u64, &Seats) -> ApiResult<()>,
) -> ApiResult<()> {
    change_run_act(state, code, event, None, act, |run, rules, at, seats, _| change(run, rules, at, seats))
        .await
        .map(drop)
}

/// [`change_run`], with the event's link to its platform at hand. `platform`: the change brings
/// the run in line with what the platform has (by the run's sets and slots, [`follow::follow`]):
/// it is made only while nothing waits to be written there (else the platform is behind us, not
/// changed), and what it has already is not written back. Returns whether it was made.
async fn change_run_as(
    state: &AppState,
    code: &str,
    event: i16,
    platform: Option<&[Option<tournament::SetResult>]>,
    change: impl FnOnce(&mut Run, Rules, u64, &Seats, &mut Option<follow::Link>) -> ApiResult<()>,
) -> ApiResult<bool> {
    change_run_act(state, code, event, platform, None, change).await
}

async fn change_run_act(
    state: &AppState,
    code: &str,
    event: i16,
    platform: Option<&[Option<tournament::SetResult>]>,
    act: Option<staff_acts::Act>,
    change: impl FnOnce(&mut Run, Rules, u64, &Seats, &mut Option<follow::Link>) -> ApiResult<()>,
) -> ApiResult<bool> {
    let tour = fetch(&state.pool, code).await?;
    if tour.state == "cancelled" {
        return Err(wrong_state("The tournament was cancelled."));
    }
    let mut tx = state.pool.begin().await?;
    let row = lock_event(&mut tx, code, event).await?;
    let Some(mut run) = row.run()? else {
        return Err(wrong_state("The event has not started."));
    };
    if platform.is_some() {
        let (queued,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM tournament_platform_writes WHERE code = $1 AND event = $2 AND state = 'queued'",
        )
        .bind(code)
        .bind(event)
        .fetch_one(&mut *tx)
        .await?;
        if queued > 0 {
            return Ok(false);
        }
    }
    let seats = Seats::load(&mut tx, code, event).await?;
    let rules = row.settings.rules();
    let at = now();
    let before = run.clone();
    let called_before: BTreeSet<SetId> = run.live().keys().copied().collect();
    let as_called = |set: &LiveSet| (set.called_at(), set.held(), set.disputed(), set.clock_stopped());
    let as_before: HashMap<SetId, _> = run.live().iter().map(|(&id, set)| (id, as_called(set))).collect();
    let disputed = |run: &Run| -> BTreeSet<SetId> {
        run.live().iter().filter(|(_, set)| set.disputed()).map(|(&id, _)| id).collect()
    };
    let objected = |run: &Run| -> BTreeSet<SetId> {
        (0..run.bracket().sets().len() as SetId).filter(|&id| run.objection(id).is_some()).collect()
    };
    let (disputed_before, objected_before) = (disputed(&run), objected(&run));
    let mut link = row.platform.as_ref().map(|Db(link)| link.clone());
    run.tick(at, rules);
    if let Some(act) = &act {
        staff_acts::check(&mut tx, code, event, &run, act).await?;
    }
    change(&mut run, rules, at, &seats, &mut link)?;
    if let Some(act) = &act {
        staff_acts::write(&mut tx, code, event, &before, &seats, act).await?;
    }
    let mut wrote = false;
    if let (Some(link), Some(kind)) = (link.as_mut(), tour_platform(&state.pool, code).await?) {
        // The platform does not answer: what is called meanwhile waits for it (§6.2).
        if link.down() && !link.sets.is_empty() {
            let new: Vec<SetId> = run.live().keys().filter(|id| !called_before.contains(id)).copied().collect();
            for id in new {
                if run.hold(id).is_ok() {
                    link.link_held.insert(id);
                }
            }
        }
        let ops = follow::writes(&kind, &before, &run, link, platform);
        wrote = !ops.is_empty();
        follow::enqueue(&mut tx, code, event, &ops).await?;
    }
    if link.as_ref() != row.platform.as_ref().map(|Db(link)| link) {
        sqlx::query("UPDATE tournament_events SET platform = $3 WHERE code = $1 AND event = $2")
            .bind(code)
            .bind(event)
            .bind(link.as_ref().map(Db))
            .execute(&mut *tx)
            .await?;
    }
    let mut called = save(&mut tx, code, event, &run, &called_before, &seats).await?;
    // Called again, held or let go, its clocks stopped or started: its players' launchers read it again, and tell
    // them anew when they are asked to play (`calledAt`).
    for (&id, set) in run.live() {
        if as_before.get(&id).is_some_and(|&before| before != as_called(set)) {
            called.extend(seats.players(&run, id).map(|uid| (uid, id)));
        }
    }
    let mut for_staff: Vec<(&str, SetId)> = Vec::new();
    for_staff.extend(disputed(&run).difference(&disputed_before).map(|&set| ("disputed", set)));
    for_staff.extend(objected(&run).difference(&objected_before).map(|&set| ("objected", set)));
    let staff: Vec<(Uuid,)> = if for_staff.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as("SELECT uid FROM tournament_staff WHERE code = $1").bind(code).fetch_all(&mut *tx).await?
    };
    tx.commit().await?;
    for (uid, set) in called {
        let told = json!({"type": "tournament", "code": code, "event": event, "change": "called", "set": set});
        state.social.notify(&uid.to_string(), told.to_string());
    }
    if run != before {
        let over = |run: &Run| run.bracket().is_complete();
        changes::mark(state, code, over(&run) != over(&before));
        // A set of theirs that changed in any way, or that they have no more.
        for (&id, set) in before.live() {
            if run.live().get(&id) != Some(set) {
                seats.players(&before, id).for_each(|uid| changes::mark_player(state, code, uid));
            }
        }
    }
    changes::needs(state, code, event, &run, rules, at).await?;
    for (what, set) in for_staff {
        let told = json!({"type": "tournament", "code": code, "event": event, "change": what, "set": set}).to_string();
        for (uid,) in &staff {
            state.social.notify(&uid.to_string(), told.clone());
        }
    }
    // Written at once; a follow that made the change writes them itself.
    if wrote && platform.is_none() {
        follow::flush_later(state.clone(), code.to_string(), event);
    }
    Ok(true)
}

/// The platform a tournament is played from.
async fn tour_platform(pool: &PgPool, code: &str) -> ApiResult<Option<String>> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT platform FROM tournaments WHERE code = $1").bind(code).fetch_optional(pool).await?;
    Ok(row.and_then(|(platform,)| platform))
}

/// Looks at the clocks of every running event every few seconds, so an absent player forfeits
/// (where the event has that) and a reported game counts without anyone reading the tournament;
/// takes banned accounts out ([`sweep_banned`]), and once an hour removes chat lines past their
/// year ([`chat::sweep_old`]).
pub async fn ticker(state: AppState) {
    let mut every = tokio::time::interval(Duration::from_secs(5));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ticks: u64 = 0;
    loop {
        every.tick().await;
        // Once an hour: chat lines past their year.
        if ticks % 720 == 0 {
            match chat::sweep_old(&state.pool).await {
                Ok(0) => {}
                Ok(gone) => tracing::info!(gone, "tournaments: old chat lines removed"),
                Err(e) => tracing::warn!("tournaments: old chat lines: {}", e.message),
            }
        }
        ticks += 1;
        if let Err(e) = sweep_banned(&state).await {
            tracing::warn!("tournaments: banned entrants: {}", e.message);
        }
        let running: Vec<(String, i16)> = match sqlx::query_as(
            "SELECT e.code, e.event FROM tournament_events e JOIN tournaments t ON t.code = e.code
             WHERE e.state = 'running' AND t.state = 'open'",
        )
        .fetch_all(&state.pool)
        .await
        {
            Ok(running) => running,
            Err(e) => {
                tracing::warn!("tournaments: reading the running events: {e}");
                continue;
            }
        };
        for (code, event) in running {
            if let Err(e) = tick(&state, &code, event).await {
                tracing::warn!(code, event, "tournaments: tick: {}", e.message);
            }
        }
    }
}

/// A banned account is out of its tournaments: taken off the entries of the
/// events that have not started (a partner stays entered, alone) with what it asked and was asked,
/// and its entry disqualified from the events being played. Whoever banned it (the launcher's admin
/// tools, `pp-admin`) only writes `users.banned_until`; this finds them. Staff put another player
/// in its place ([`PlayerReq::Substitute`]) and the entry back.
pub async fn sweep_banned(state: &AppState) -> ApiResult<()> {
    let gone = sqlx::query(
        "DELETE FROM tournament_entry_members m USING users u, tournament_events e
         WHERE u.uid = m.uid AND e.code = m.code AND e.event = m.event AND u.banned_until > now()
           AND e.state IN ('registration', 'check-in')",
    )
    .execute(&state.pool)
    .await?
    .rows_affected();
    if gone > 0 {
        // (Rare, and which ones they were is not at hand: the lists.)
        changes::mark_list(state);
        sqlx::query(
            "DELETE FROM tournament_entries n USING tournament_events e
             WHERE e.code = n.code AND e.event = n.event AND e.state IN ('registration', 'check-in')
               AND NOT EXISTS (SELECT 1 FROM tournament_entry_members m WHERE m.entry = n.id)",
        )
        .execute(&state.pool)
        .await?;
    }
    sqlx::query(
        "DELETE FROM tournament_partner_requests r USING users u
         WHERE u.uid IN (r.from_uid, r.to_uid) AND u.banned_until > now()",
    )
    .execute(&state.pool)
    .await?;
    let playing: Vec<(String, i16, i32)> = sqlx::query_as(
        "SELECT DISTINCT n.code, n.event, n.seed FROM tournament_entry_members m
         JOIN users u ON u.uid = m.uid JOIN tournament_entries n ON n.id = m.entry
         JOIN tournament_events e ON e.code = n.code AND e.event = n.event
         WHERE u.banned_until > now() AND e.state = 'running' AND n.seed IS NOT NULL
           AND NOT (e.run->'disqualified') @> to_jsonb(n.seed)",
    )
    .fetch_all(&state.pool)
    .await?;
    for (code, event, seed) in playing {
        change_run(state, &code, event, |run, rules, at, _| {
            run.disqualify(seed as Seed, at, rules).map(|_| ()).map_err(run_error)
        })
        .await?;
        tracing::info!(code, event, seed, "tournaments: a banned account's entry was disqualified");
    }
    Ok(())
}

/// Does what a running event's clocks say, when they say anything.
async fn tick(state: &AppState, code: &str, event: i16) -> ApiResult<()> {
    let row = fetch_event(&state.pool, code, event).await?;
    let Some(run) = row.run()? else { return Ok(()) };
    let mut after = run.clone();
    after.tick(now(), row.settings.rules());
    if row.state != "running" {
        return Ok(());
    }
    if after == run {
        return Ok(changes::needs(state, code, event, &run, row.settings.rules(), now()).await?);
    }
    change_run(state, code, event, |_, _, _, _| Ok(())).await
}

// ---------------------------------------------------------------- the list

/// `GET /v1/tournaments`: `{mine, featured, promoted, others}`. `mine` (with a session): the tournaments the
/// caller is entered in, asked into by a partner, or runs, their drafts too. `featured`: the ones
/// an admin featured. `others`: everyone's listed ones, newest first, at most [`MAX_OTHERS`]. A
/// tournament is in the first of the three it fits; drafts, cancelled and unlisted ones are only
/// ever in `mine`. Within each, running ones first, then the ones taking entries, then by creation,
/// newest first. Each has its events (name, singles or doubles, state, entries, cap, and what it
/// plays: `pluginGame` as in its settings, or `game`, the name of its Other Games game) and its
/// `phase`: where the furthest of them is; and with a session, `you`: where the caller stands in
/// it and what was last done to them there (their entry, check-in, place, a disqualification, who
/// asks them to team, their note), from which their launcher tells them what they missed. It is
/// null [`NEWS_DAYS`] after the event ended, and a tournament they were taken out of stays in
/// `mine` as long. `promoted`: the ones held on another site
/// ([`promos`]), the soonest first.
pub async fn list(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let viewer = viewer(&state, &headers).await?;
    if viewer.is_none() {
        limit_ip(&state, &headers, peer)?;
    }
    #[derive(sqlx::FromRow)]
    struct Item {
        code: String,
        name: String,
        state: String,
        starts_at: Option<DateTime<Utc>>,
        listed: bool,
        featured: bool,
        created_at: DateTime<Utc>,
        by_name: Option<String>,
        by_uid: Option<Uuid>,
        by_code: Option<String>,
        mine: bool,
        role: Option<String>,
        new_staff: bool,
        events: Db<Vec<Value>>,
    }
    let mut items: Vec<Item> = sqlx::query_as(
        "SELECT * FROM (
            SELECT t.code, t.name, t.state, t.starts_at, t.listed, t.featured, t.created_at,
                   u.display_name AS by_name, u.uid AS by_uid, u.connect_code AS by_code,
                   (EXISTS (SELECT 1 FROM tournament_entry_members m WHERE m.code = t.code AND m.uid = $1)
                    OR EXISTS (SELECT 1 FROM tournament_partner_requests r WHERE r.code = t.code AND r.to_uid = $1)
                    OR EXISTS (SELECT 1 FROM tournament_notes o WHERE o.code = t.code AND o.uid = $1
                               AND o.what IN ('removed', 'missed-check-in', 'partner-missed-check-in', 'no-partner')
                               AND o.at > now() - $2 * interval '1 day')
                    OR s.uid IS NOT NULL) AS mine,
                   s.role, COALESCE(s.role_at > now() - $2 * interval '1 day', false)
                       AS new_staff,
                   COALESCE((SELECT jsonb_agg(jsonb_build_object(
                        'event', e.event, 'name', e.name, 'state', e.state,
                        'players', (e.settings->>'players')::int, 'cap', (e.settings->>'cap')::int,
                        'pluginGame', COALESCE(e.settings->>'pluginGame', ''),
                        'game', e.settings->'game'->'build'->>'name',
                        'entries', (SELECT count(*) FROM tournament_entries n
                                    WHERE n.code = e.code AND n.event = e.event),
                        'you', CASE WHEN $1::uuid IS NOT NULL
                                     AND COALESCE(e.completed_at, now()) > now() - $2 * interval '1 day'
                                     AND (t.state <> 'cancelled' OR t.updated_at > now() - $2 * interval '1 day')
                               THEN jsonb_build_object(
                            'entered', m.uid IS NOT NULL,
                            'checkedIn', m.checked_in_at IS NOT NULL,
                            'place', n.place,
                            'out', COALESCE((e.run->'disqualified') @> to_jsonb(n.seed), false),
                            'askedBy', COALESCE((SELECT jsonb_agg(jsonb_build_object(
                                    'uid', a.from_uid, 'displayName', au.display_name) ORDER BY a.created_at)
                                FROM tournament_partner_requests a JOIN users au ON au.uid = a.from_uid
                                WHERE a.code = e.code AND a.event = e.event AND a.to_uid = $1), '[]'::jsonb),
                            'note', (SELECT jsonb_build_object('what', o.what, 'from', o.from_uid,
                                                               'fromName', ou.display_name, 'at', o.at)
                                FROM tournament_notes o LEFT JOIN users ou ON ou.uid = o.from_uid
                                WHERE o.code = e.code AND o.event = e.event AND o.uid = $1
                                  AND o.at > now() - $2 * interval '1 day')
                        ) END) ORDER BY e.event)
                     FROM tournament_events e
                     LEFT JOIN tournament_entry_members m ON m.code = e.code AND m.event = e.event AND m.uid = $1
                     LEFT JOIN tournament_entries n ON n.id = m.entry
                     WHERE e.code = t.code), '[]'::jsonb) AS events
            FROM tournaments t
            LEFT JOIN tournament_staff s ON s.code = t.code AND s.uid = $1
            LEFT JOIN users u ON u.uid = COALESCE(
                (SELECT s.uid FROM tournament_staff s WHERE s.code = t.code AND s.role = 'owner' LIMIT 1),
                t.created_by)
         ) t
         WHERE mine OR (listed AND state = 'open')",
    )
    .bind(viewer.as_ref().map(|u| u.uid))
    .bind(NEWS_DAYS)
    .fetch_all(&state.pool)
    .await?;
    let phase_of = |item: &Item| {
        let states: Vec<&str> = item.events.iter().filter_map(|e| e["state"].as_str()).collect();
        phase(&item.state, &states)
    };
    let rank =
        |phase: &str| ["running", "check-in", "registration", "draft", "complete"].iter().position(|&p| p == phase);
    items.sort_by(|a, b| {
        let key = |item: &Item| rank(phase_of(item)).unwrap_or(9);
        key(a).cmp(&key(b)).then(b.created_at.cmp(&a.created_at)).then(a.code.cmp(&b.code))
    });
    let codes: Vec<String> = items.iter().map(|item| item.code.clone()).collect();
    let platforms = platform::of_all(&state, &codes).await?;
    let (mut mine, mut featured, mut others) = (Vec::new(), Vec::new(), Vec::new());
    for item in items {
        let phase = phase_of(&item);
        let part = if item.mine {
            &mut mine
        } else if item.featured {
            &mut featured
        } else {
            &mut others
        };
        part.push(json!({
            "code": item.code,
            "name": item.name,
            "state": item.state,
            "phase": phase,
            "startsAt": item.starts_at,
            "listed": item.listed,
            "featured": item.featured,
            // Who runs it: its owner (whoever made it, until it is handed over), by name, and as a
            // player the launcher can open the profile of.
            "by": item.by_name,
            "owner": item.by_uid.map(|uid| json!({
                "uid": uid, "displayName": item.by_name, "connectCode": item.by_code,
            })),
            // `startgg` or `parry` for one played from a tournament there.
            "platform": platforms.get(&item.code),
            // What the caller is on its own staff, and whether they were made it lately, by somebody else.
            "role": item.role,
            "newStaff": item.new_staff,
            "events": item.events.0,
        }));
    }
    others.truncate(MAX_OTHERS);
    // (Hidden tournaments never get here: access::gate answers for them.)
    let access = access::get(&state.pool).await?;
    let can_create = match viewer.as_ref() {
        Some(user) => access.creates(&state.pool, user).await?,
        None => false,
    };
    Ok(Json(json!({
        "visible": true, "canCreate": can_create, "mine": mine, "featured": featured,
        "promoted": promos::shown(&state.pool).await?, "others": others
    })))
}

/// `GET /v1/tournaments/<code>`: the whole tournament, for anyone (the website's page, the
/// launcher): details, staff, and its events, each with its settings, entries and, once started,
/// its bracket. With a session, `you` says the caller's role, and each event's `you` their entry
/// and the set they are called to. A draft is 404 except to its staff. Without a session, limited
/// per client IP.
///
/// Without a session (the website's page, read every 15 s by each of its viewers) the view is
/// made at most once in [`VIEW_CACHE`] per tournament and shared: a read the cache answers counts
/// only against the looser [`TOURNAMENT_VIEW_IP_WINDOWS`], one that makes the view against both
/// (with the rate limits off, every read makes it).
/// It carries an `ETag` (the view without its `now`), and `If-None-Match` with it is answered
/// `304` with no body.
///
/// [`TOURNAMENT_VIEW_IP_WINDOWS`]: common::ratelimit::TOURNAMENT_VIEW_IP_WINDOWS
pub async fn get(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<Response> {
    let viewer = viewer(&state, &headers).await?;
    if viewer.is_some() {
        return Ok(get_view(&state, &code, viewer.as_ref()).await?.into_response());
    }
    limit_views(&state, &headers, peer)?;
    let code = code_of(&code)?;
    // The sharing is for the limits' sake: with them off (tests, a dev server) every read is fresh.
    let shared = !state.cfg.disable_rate_limits;
    let cached = if shared { state.tournament_views.get(&code) } else { None };
    let (body, etag) = match cached {
        Some(cached) => cached,
        None => {
            limit_ip(&state, &headers, peer)?;
            let Json(body) = get_view(&state, &code, None).await?;
            if shared {
                state.tournament_views.put(&code, body)
            } else {
                let etag = view_etag(&body);
                (body, etag)
            }
        }
    };
    let tag = HeaderValue::from_str(&etag).ok();
    let mut response = if if_none_match(&headers, &etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Json(body).into_response()
    };
    let h = response.headers_mut();
    if let Some(tag) = tag {
        h.insert(ETAG, tag);
    }
    // Always asked again: the browser revalidates with the tag instead of keeping a copy.
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(response)
}

/// How long a tournament's view without a session is shared between readers.
pub const VIEW_CACHE: Duration = Duration::from_secs(5);
/// The most tournaments whose view is kept at once.
const VIEW_CACHE_MAX: usize = 512;

/// The views of tournaments as anyone without a session sees them, for [`VIEW_CACHE`] each.
#[derive(Default)]
pub struct ViewCache {
    views: std::sync::Mutex<HashMap<String, (std::time::Instant, Value, String)>>,
}

impl ViewCache {
    /// A view made less than [`VIEW_CACHE`] ago, with its tag.
    fn get(&self, code: &str) -> Option<(Value, String)> {
        let views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        let (at, body, etag) = views.get(code)?;
        (at.elapsed() < VIEW_CACHE).then(|| (body.clone(), etag.clone()))
    }

    /// Keeps a view just made; returns it with its tag.
    fn put(&self, code: &str, body: Value) -> (Value, String) {
        let etag = view_etag(&body);
        let mut views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        if views.len() >= VIEW_CACHE_MAX {
            views.retain(|_, (at, _, _)| at.elapsed() < VIEW_CACHE);
            if views.len() >= VIEW_CACHE_MAX {
                views.clear();
            }
        }
        views.insert(code.to_string(), (std::time::Instant::now(), body.clone(), etag.clone()));
        (body, etag)
    }
}

/// A view's tag: the view without `now`, which changes every second when nothing else does.
fn view_etag(body: &Value) -> String {
    use sha2::{Digest, Sha256};
    let mut without = body.clone();
    if let Some(o) = without.as_object_mut() {
        o.remove("now");
    }
    let digest = Sha256::digest(without.to_string().as_bytes());
    format!("\"{}\"", hex::encode(&digest[..12]))
}

/// The request's `If-None-Match` names `etag` (or is `*`).
fn if_none_match(headers: &HeaderMap, etag: &str) -> bool {
    headers.get_all(IF_NONE_MATCH).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(|tag| {
        let tag = tag.trim();
        tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag
    })
}

/// [`get`]'s view, made now.
async fn get_view(state: &AppState, code: &str, viewer: Option<&UserRow>) -> ApiResult<Json<Value>> {
    let code = code_of(code)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(state, &tour, viewer).await?;
    // A clock that ran out is acted on before the tournament is shown.
    if tour.state == "open" {
        for event in events_of(&state.pool, &code).await? {
            if event.state == "running" {
                tick(state, &code, event.event).await?;
            }
        }
    }
    answer(state, &code, viewer).await
}

// ---------------------------------------------------------------- the website's page

/// `GET /v1/tournaments/<code>/preview`: the tournament's page as link previews (Discord, Slack,
/// ...) see it. They run no script, so the website's static `/t/<code>` page (`website/t/`) cannot
/// name the tournament for them; nginx sends them here instead
/// (`deploy/sarahvps2/nginx-brawl-online.conf`, `$brawl_unfurler`), as it does for a ruleset's
/// page. A small embed: the name, and one line of the phase with what stays true longest (a link
/// is read once, when it is posted). A draft is 404, as everywhere without a session. Limited per
/// client IP together with the tournament itself.
pub async fn preview(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<Html<String>> {
    limit_ip(&state, &headers, peer)?;
    let code = code_of(&code)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(&state, &tour, None).await?;
    let seen = view(&state, &tour, None).await?;
    Ok(Html(preview_page(&seen, state.cfg.public_base_url.trim_end_matches('/'))))
}

/// The embed's line (docs/design/tournaments-ui.md §8), from the view anyone gets. The time is
/// UTC: a preview has no reader's time zone.
fn preview_description(view: &Value) -> String {
    let events = view["events"].as_array().map(Vec::as_slice).unwrap_or_default();
    let name = |e: &Value| e["name"].as_str().unwrap_or_default().to_string();
    let counts: Vec<String> = events
        .iter()
        .map(|e| format!("{} {}/{}", name(e), e["entries"].as_array().map_or(0, Vec::len), e["settings"]["cap"]))
        .collect();
    let starts = view["startsAt"]
        .as_str()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .map(|at| format!(" Starts {}.", at.with_timezone(&Utc).format("%a, %b %-d, %H:%M UTC")))
        .unwrap_or_default();
    let listed = if counts.is_empty() { String::new() } else { format!(" {}.", counts.join(", ")) };
    match view["phase"].as_str().unwrap_or_default() {
        "registration" => format!("Registration.{starts}{listed}"),
        "check-in" => format!("Check-in.{starts}{listed}"),
        "running" => {
            let format = match (events, events.first().map(|e| e["settings"]["format"]["type"].as_str())) {
                ([_], Some(Some("double-elimination"))) => ", Double elimination",
                ([_], Some(Some("single-elimination"))) => ", Single elimination",
                _ => "",
            };
            if counts.is_empty() {
                "Running.".to_string()
            } else {
                format!("Running. {}{format}.", counts.join(", "))
            }
        }
        "complete" => {
            let places = ["1st", "2nd", "3rd"];
            let top: Vec<String> = events
                .iter()
                .filter_map(|e| {
                    let mut placed: Vec<(i64, String)> = e["entries"]
                        .as_array()?
                        .iter()
                        .filter_map(|entry| {
                            let place = entry["place"].as_i64().filter(|place| (1..=3).contains(place))?;
                            let members: Vec<&str> =
                                entry["members"].as_array()?.iter().filter_map(|m| m["displayName"].as_str()).collect();
                            Some((place, members.join(" / ")))
                        })
                        .collect();
                    placed.sort();
                    placed.truncate(3);
                    let said: Vec<String> =
                        placed.iter().map(|(place, who)| format!("{} {who}", places[*place as usize - 1])).collect();
                    (!said.is_empty()).then(|| format!("{}: {}", name(e), said.join(", ")))
                })
                .collect();
            if top.is_empty() {
                "Complete.".to_string()
            } else {
                format!("Complete. {}.", top.join("; "))
            }
        }
        "cancelled" => "Cancelled.".to_string(),
        _ => String::new(),
    }
}

fn preview_page(view: &Value, base: &str) -> String {
    let esc = crate::pages::esc;
    let title = esc(view["name"].as_str().unwrap_or_default());
    let description = esc(&preview_description(view));
    let url = esc(&format!("{base}/t/{}", view["code"].as_str().unwrap_or_default()));
    let image = esc(&format!("{base}/assets/icon-512.png"));
    // A link-only tournament stays out of search results. theme-color is the embed's side bar.
    let robots = if view["listed"] == json!(false) { "<meta name=\"robots\" content=\"noindex\">" } else { "" };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"theme-color\" content=\"#2c9d34\"><title>{title} \u{b7} Brawl Online</title>{robots}\
         <meta name=\"description\" content=\"{description}\">\
         <meta property=\"og:site_name\" content=\"Brawl Online\">\
         <meta property=\"og:title\" content=\"{title}\">\
         <meta property=\"og:description\" content=\"{description}\">\
         <meta property=\"og:url\" content=\"{url}\">\
         <meta property=\"og:image\" content=\"{image}\">\
         <meta name=\"twitter:card\" content=\"summary\"></head>\
         <body><h1>{title}</h1><p>{description}</p></body></html>"
    )
}

/// `GET /t/<code>` on a server with no web server in front of it (staging, local runs): the
/// website's tournament page, `t/index.html` of `WEBSITE_DIR`, whose script reads the code from
/// the address (its own files are [`crate::profile::site_file`]'s). In production nginx serves it
/// and never asks accounts; without `WEBSITE_DIR` it is a 404.
pub async fn site_page(State(state): State<AppState>) -> Response {
    let Some(root) = state.cfg.website_dir.as_ref() else { return StatusCode::NOT_FOUND.into_response() };
    match tokio::fs::read(root.join("t").join("index.html")).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------------------------------------------------------------- creating and editing

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EventReq {
    pub name: Option<String>,
    pub settings: Option<EventSettings>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Details {
    pub name: Option<String>,
    pub description: Option<String>,
    /// RFC 3339; null takes the time away.
    #[serde(default, deserialize_with = "some")]
    pub starts_at: Option<Option<DateTime<Utc>>>,
    pub listed: Option<bool>,
    /// When creating: its events (one of singles, with the default settings, when left out).
    pub events: Option<Vec<EventReq>>,
}

/// A field that is there and null is `Some(None)`.
fn some<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// An event as it is stored: its name (the default one for singles or doubles when none is given)
/// and its checked settings.
async fn clean_event(state: &AppState, by: &UserRow, req: EventReq) -> ApiResult<(String, EventSettings)> {
    let settings = clean_settings(state, req.settings.unwrap_or_default()).await?;
    let name = match req.name {
        Some(name) => clean_name(state, by, &name).await?,
        None => settings.default_name().to_string(),
    };
    Ok((name, settings))
}

/// `POST /v1/tournaments {name, description?, startsAt?, listed?, events?}`: a new tournament, a
/// draft, with the caller as its owner and its events taking entries from the moment it is
/// published. 403 `admins_only` while only admin accounts create tournaments ([`access`]), 400
/// `invalid`, 404 `no_ruleset`, 429 over
/// [`common::ratelimit::TOURNAMENT_CREATE_WINDOWS`].
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<Details>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = current_user(&state, &headers).await?;
    if !access::get(&state.pool).await?.creates(&state.pool, &user).await? {
        return Err(ApiError::forbidden("admins_only", "Only admins can create tournaments for now."));
    }
    if user.connect_code.is_none() {
        return Err(ApiError::forbidden("no_code", "Pick a connect code first."));
    }
    let name = clean_name(&state, &user, req.name.as_deref().unwrap_or("")).await?;
    let description = clean_description(req.description.as_deref().unwrap_or(""))?;
    let wanted = req.events.unwrap_or_else(|| vec![EventReq { name: None, settings: None }]);
    if wanted.is_empty() || wanted.len() as i64 > MAX_EVENTS {
        return Err(ApiError::bad_request("invalid", "A tournament has 1 to 8 events."));
    }
    let mut events = Vec::new();
    for event in wanted {
        events.push(clean_event(&state, &user, event).await?);
    }
    limit(&state, |l, now| l.tournament_create.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait).with_message(format!(
            "You created a lot of tournaments lately. Try again in {} min.",
            wait.as_secs().div_ceil(60).max(1)
        ))
    })?;
    for _ in 0..CODE_TRIES {
        let code = random_ruleset_code(&mut rand::thread_rng());
        let mut tx = state.pool.begin().await?;
        let made = sqlx::query(
            "INSERT INTO tournaments (code, name, description, starts_at, listed, created_by)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (code) DO NOTHING",
        )
        .bind(&code)
        .bind(&name)
        .bind(&description)
        .bind(req.starts_at.flatten())
        .bind(req.listed.unwrap_or(true))
        .bind(user.uid)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if made == 0 {
            continue;
        }
        sqlx::query("INSERT INTO tournament_staff (code, uid, role) VALUES ($1, $2, 'owner')")
            .bind(&code)
            .bind(user.uid)
            .execute(&mut *tx)
            .await?;
        for (number, (name, settings)) in events.iter().enumerate() {
            sqlx::query("INSERT INTO tournament_events (code, event, name, settings) VALUES ($1, $2, $3, $4)")
                .bind(&code)
                .bind(number as i16 + 1)
                .bind(name)
                .bind(Db(settings))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        return Ok((StatusCode::CREATED, answer(&state, &code, Some(&user)).await?));
    }
    Err(ApiError::internal("no free tournament code"))
}

/// `PUT /v1/tournaments/<code> {name?, description?, startsAt?, listed?}`: admins of the tournament.
pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<Details>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    if req.events.is_some() {
        return Err(ApiError::bad_request("invalid", "Events are changed one by one."));
    }
    let name = match &req.name {
        Some(name) => Some(clean_name(&state, &user, name).await?),
        None => None,
    };
    let description = req.description.as_deref().map(clean_description).transpose()?;
    let tour = fetch(&state.pool, &code).await?;
    sqlx::query(
        "UPDATE tournaments SET name = $2, description = $3, starts_at = $4, listed = $5, updated_at = now()
         WHERE code = $1",
    )
    .bind(&code)
    .bind(name.unwrap_or(tour.name))
    .bind(description.unwrap_or(tour.description))
    .bind(req.starts_at.unwrap_or(tour.starts_at))
    .bind(req.listed.unwrap_or(tour.listed))
    .execute(&state.pool)
    .await?;
    answer(&state, &code, Some(&user)).await
}

/// `DELETE /v1/tournaments/<code>`: its owner alone. Everything of it goes. 409 `state` for one that
/// people have entered and that is not over: it is cancelled first, which tells them.
pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<StatusCode> {
    let code = code_of(&code)?;
    staff(&state, &headers, &code, Role::Owner).await?;
    let tour = fetch(&state.pool, &code).await?;
    if tour.state == "open"
        && !is_over(&events_of(&state.pool, &code).await?)
        && !entrants(&state.pool, &code, None).await?.is_empty()
    {
        return Err(wrong_state("Cancel the tournament first."));
    }
    sqlx::query("DELETE FROM tournaments WHERE code = $1").bind(&code).execute(&state.pool).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeaturedReq {
    pub featured: bool,
}

/// `PUT /v1/admin/tournaments/<code>/featured {featured}`: an admin account features a tournament
/// (the list's second part, and the launcher's Home when it is live) or takes that back.
pub async fn set_featured(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<FeaturedReq>,
) -> ApiResult<Json<Value>> {
    let admin = crate::admin::require_admin(&state, &headers).await?;
    let code = code_of(&code)?;
    let changed = sqlx::query("UPDATE tournaments SET featured = $2, updated_at = now() WHERE code = $1")
        .bind(&code)
        .bind(req.featured)
        .execute(&state.pool)
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(no_tournament());
    }
    answer(&state, &code, Some(&admin)).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateReq {
    pub to: String,
}

/// `POST /v1/tournaments/<code>/state {to}`: admins of the tournament publish a draft (`open`: it
/// is seen, and its events take entries) or cancel it (`cancelled`, from any state but a finished one).
pub async fn set_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<StateReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let from = match req.to.as_str() {
        "open" => "state = 'draft'",
        "cancelled" => "state <> 'cancelled'",
        _ => return Err(wrong_state("A tournament is opened or cancelled.")),
    };
    if req.to == "cancelled" && is_over(&events_of(&state.pool, &code).await?) {
        return Err(wrong_state("The tournament is over."));
    }
    let moved =
        sqlx::query(&format!("UPDATE tournaments SET state = $2, updated_at = now() WHERE code = $1 AND {from}"))
            .bind(&code)
            .bind(&req.to)
            .execute(&state.pool)
            .await?
            .rows_affected();
    if moved == 0 {
        return Err(wrong_state("The tournament can't go there from where it is."));
    }
    if req.to == "cancelled" {
        let tour = fetch(&state.pool, &code).await?;
        tell(&state, &tour, 0, "cancelled", entrants(&state.pool, &code, None).await?, None, Some(user.uid));
    }
    answer(&state, &code, Some(&user)).await
}

// ---------------------------------------------------------------- events

/// `POST /v1/tournaments/<code>/events {name?, settings?}`: admins of the tournament add an event
/// (409 `full` at [`MAX_EVENTS`]).
pub async fn add_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<EventReq>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let (name, settings) = clean_event(&state, &user, req).await?;
    let mut tx = state.pool.begin().await?;
    // The tournament's row is the lock for its list of events.
    sqlx::query("SELECT 1 FROM tournaments WHERE code = $1 FOR UPDATE").bind(&code).execute(&mut *tx).await?;
    let (count, last): (i64, Option<i16>) =
        sqlx::query_as("SELECT count(*), max(event) FROM tournament_events WHERE code = $1")
            .bind(&code)
            .fetch_one(&mut *tx)
            .await?;
    if count >= MAX_EVENTS {
        return Err(ApiError::conflict("full", "A tournament has 8 events at most."));
    }
    sqlx::query("INSERT INTO tournament_events (code, event, name, settings) VALUES ($1, $2, $3, $4)")
        .bind(&code)
        .bind(last.unwrap_or(0) + 1)
        .bind(&name)
        .bind(Db(&settings))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, answer(&state, &code, Some(&user)).await?))
}

/// `PUT /v1/tournaments/<code>/events/<n> {name?, settings?}`: admins of the tournament. Once the
/// event has started only its name and its clocks (absence, confirm, object) change: 409 `state`
/// for the rest. Singles and doubles cannot change while it has entries.
pub async fn update_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event)): Path<(String, i16)>,
    Json(req): Json<EventReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let name = match &req.name {
        Some(name) => Some(clean_name(&state, &user, name).await?),
        None => None,
    };
    let settings = match req.settings {
        Some(settings) => Some(clean_settings(&state, settings).await?),
        None => None,
    };
    let mut tx = state.pool.begin().await?;
    let row = lock_event(&mut tx, &code, event).await?;
    if let Some(new) = &settings {
        if row.run.is_some() && new.with_clocks_of(&row.settings) != row.settings.0 {
            return Err(wrong_state("The event has started: only its clocks can change."));
        }
        if new.players != row.settings.players {
            let (entries,): (i64,) =
                sqlx::query_as("SELECT count(*) FROM tournament_entries WHERE code = $1 AND event = $2")
                    .bind(&code)
                    .bind(event)
                    .fetch_one(&mut *tx)
                    .await?;
            if entries > 0 {
                return Err(wrong_state("The event has entries: it stays singles or doubles."));
            }
        }
    }
    sqlx::query("UPDATE tournament_events SET name = $3, settings = $4 WHERE code = $1 AND event = $2")
        .bind(&code)
        .bind(event)
        .bind(name.unwrap_or(row.name))
        .bind(Db(settings.unwrap_or(row.settings.0)))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    answer(&state, &code, Some(&user)).await
}

/// `DELETE /v1/tournaments/<code>/events/<n>`: admins of the tournament, before the event starts
/// and while the tournament has another.
pub async fn delete_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event)): Path<(String, i16)>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let mut tx = state.pool.begin().await?;
    sqlx::query("SELECT 1 FROM tournaments WHERE code = $1 FOR UPDATE").bind(&code).execute(&mut *tx).await?;
    let row = lock_event(&mut tx, &code, event).await?;
    if row.run.is_some() {
        return Err(wrong_state("The event has started."));
    }
    let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM tournament_events WHERE code = $1")
        .bind(&code)
        .fetch_one(&mut *tx)
        .await?;
    if count <= 1 {
        return Err(wrong_state("A tournament has an event."));
    }
    sqlx::query("DELETE FROM tournament_events WHERE code = $1 AND event = $2")
        .bind(&code)
        .bind(event)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    answer(&state, &code, Some(&user)).await
}

/// `POST /v1/tournaments/<code>/events/<n>/state {to}`: admins of the tournament move an event on.
///
/// - `check-in` (from registration): entries confirm they are here; entering stays open.
/// - `registration` (from check-in): check-in closes again. Who checked in stays checked in, for
///   when it opens again, and nobody is dropped at a start from here.
/// - `running` (from either): the start, in a published tournament. After a check-in, an entry
///   with a member who did not check in is dropped; so is a doubles player without a partner. The rest are
///   seeded (staff's order first, then by Ranked rating, a team's the average of its members',
///   then by entry) and the bracket's first sets are called. 409 `state` with fewer than two.
pub async fn set_event_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event)): Path<(String, i16)>,
    Json(req): Json<StateReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let tour = fetch(&state.pool, &code).await?;
    let mut tx = state.pool.begin().await?;
    let row = lock_event(&mut tx, &code, event).await?;
    // A linked event starts when its bracket starts on the platform.
    if follow::is_linked(&row) && req.to == "running" {
        tx.rollback().await?;
        if tour.state != "open" {
            return Err(wrong_state("The tournament is not published."));
        }
        follow::start(&state, &code, event).await?;
        return answer(&state, &code, Some(&user)).await;
    }
    let mut called = Vec::new();
    let before = entrants(&state.pool, &code, Some(event)).await?;
    match (row.state.as_str(), req.to.as_str()) {
        ("registration", "check-in") => {
            sqlx::query("UPDATE tournament_events SET state = 'check-in' WHERE code = $1 AND event = $2")
                .bind(&code)
                .bind(event)
                .execute(&mut *tx)
                .await?;
        }
        ("check-in", "registration") => {
            sqlx::query("UPDATE tournament_events SET state = 'registration' WHERE code = $1 AND event = $2")
                .bind(&code)
                .bind(event)
                .execute(&mut *tx)
                .await?;
        }
        ("registration" | "check-in", "running") => {
            if tour.state != "open" {
                return Err(wrong_state("The tournament is not published."));
            }
            if row.state == "check-in" {
                // Every member checks in for themselves: an entry with one who did not is dropped, and each
                // of its players is told whose check-in it was.
                sqlx::query(
                    "INSERT INTO tournament_notes (code, event, uid, what, from_uid)
                     SELECT m.code, m.event, m.uid,
                            CASE WHEN m.checked_in_at IS NULL THEN 'missed-check-in' ELSE 'partner-missed-check-in' END,
                            CASE WHEN m.checked_in_at IS NOT NULL THEN mate.uid END
                     FROM tournament_entry_members m
                     LEFT JOIN tournament_entry_members mate ON mate.entry = m.entry AND mate.uid <> m.uid
                                                            AND mate.checked_in_at IS NULL
                     WHERE m.code = $1 AND m.event = $2 AND (m.checked_in_at IS NULL OR mate.uid IS NOT NULL)
                     ON CONFLICT (code, event, uid)
                     DO UPDATE SET what = EXCLUDED.what, from_uid = EXCLUDED.from_uid, at = now()",
                )
                .bind(&code)
                .bind(event)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "DELETE FROM tournament_entries n WHERE n.code = $1 AND n.event = $2 AND EXISTS
                       (SELECT 1 FROM tournament_entry_members m WHERE m.entry = n.id AND m.checked_in_at IS NULL)",
                )
                .bind(&code)
                .bind(event)
                .execute(&mut *tx)
                .await?;
            }
            // A side that is not whole does not play: a doubles player who found no partner.
            sqlx::query(
                "INSERT INTO tournament_notes (code, event, uid, what)
                 SELECT m.code, m.event, m.uid, 'no-partner' FROM tournament_entry_members m
                 WHERE m.code = $1 AND m.event = $2 AND $3 >
                   (SELECT count(*) FROM tournament_entry_members o WHERE o.entry = m.entry)
                 ON CONFLICT (code, event, uid) DO UPDATE SET what = EXCLUDED.what, from_uid = NULL, at = now()",
            )
            .bind(&code)
            .bind(event)
            .bind(row.settings.players as i64)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM tournament_entries n WHERE n.code = $1 AND n.event = $2 AND $3 >
                   (SELECT count(*) FROM tournament_entry_members m WHERE m.entry = n.id)",
            )
            .bind(&code)
            .bind(event)
            .bind(row.settings.players as i64)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM tournament_partner_requests WHERE code = $1 AND event = $2")
                .bind(&code)
                .bind(event)
                .execute(&mut *tx)
                .await?;
            // Unseeded entries by their game's Ranked rating (the members' average).
            let ladder = ladder_of(plugin_games(&state).await.as_ref(), &row.settings);
            let order: Vec<(i64,)> = sqlx::query_as(
                "SELECT n.id FROM tournament_entries n WHERE n.code = $1 AND n.event = $2
                 ORDER BY n.seed NULLS LAST,
                          (SELECT avg(r.rating) FROM tournament_entry_members m JOIN ratings r ON r.uid = m.uid
                           WHERE m.entry = n.id AND r.game = $3) DESC NULLS LAST,
                          n.entered_at, n.id",
            )
            .bind(&code)
            .bind(event)
            .bind(&ladder)
            .fetch_all(&mut *tx)
            .await?;
            if order.len() < 2 {
                return Err(wrong_state(if row.state == "check-in" {
                    "An event needs two checked-in entries to start."
                } else {
                    "An event needs two entries to start."
                }));
            }
            let ids: Vec<i64> = order.iter().map(|&(id,)| id).collect();
            sqlx::query(
                "UPDATE tournament_entries e SET seed = s.seed
                 FROM UNNEST($1::bigint[]) WITH ORDINALITY AS s(id, seed) WHERE e.id = s.id",
            )
            .bind(&ids)
            .execute(&mut *tx)
            .await?;
            let run =
                Run::start(row.settings.format, ids.len() as u32, now(), row.settings.rules()).map_err(run_error)?;
            let seats = Seats::load(&mut tx, &code, event).await?;
            called = save(&mut tx, &code, event, &run, &BTreeSet::new(), &seats).await?;
            sqlx::query("UPDATE tournament_events SET started_at = now() WHERE code = $1 AND event = $2")
                .bind(&code)
                .bind(event)
                .execute(&mut *tx)
                .await?;
        }
        _ => return Err(wrong_state("The event can't go there from where it is.")),
    }
    tx.commit().await?;
    for (uid, set) in called {
        let told = json!({"type": "tournament", "code": code, "event": event, "change": "called", "set": set});
        state.social.notify(&uid.to_string(), told.to_string());
    }
    if req.to == "check-in" {
        // (Opened again: whoever checked in the first time still is.)
        let waited: BTreeSet<Uuid> = sqlx::query_as(
            "SELECT uid FROM tournament_entry_members WHERE code = $1 AND event = $2 AND checked_in_at IS NULL",
        )
        .bind(&code)
        .bind(event)
        .fetch_all(&state.pool)
        .await?
        .into_iter()
        .map(|(uid,)| uid)
        .collect();
        tell(&state, &tour, event, "check-in", waited, None, Some(user.uid));
    } else if req.to == "registration" {
        // (No news to anybody: their launchers read the tournament again.)
        tell(&state, &tour, event, "check-in-closed", before, None, None);
    } else {
        // The start drops the entries that did not check in or are not whole: their players are told that instead.
        let playing: BTreeSet<Uuid> = entrants(&state.pool, &code, Some(event)).await?.into_iter().collect();
        let dropped = before.iter().copied().filter(|uid| !playing.contains(uid));
        tell(&state, &tour, event, "removed", dropped, None, None);
        tell(&state, &tour, event, "started", playing.iter().copied(), None, Some(user.uid));
    }
    answer(&state, &code, Some(&user)).await
}

// ---------------------------------------------------------------- entries

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PlayerReq {
    /// Enters the player (anyone themselves; admins of the tournament anyone), while the event
    /// takes entries. In a doubles event they are entered alone, and with `partner` (a connect
    /// code, a profile address or a uid) that player is asked: the two are a team once the partner
    /// enters naming this player back. Several players can ask the same one. A pair staff enter is
    /// a team at once.
    Enter {
        #[serde(default)]
        partner: Option<String>,
    },
    /// A doubles player takes back what they asked of `partner`, or turns down what `partner`
    /// asked of them.
    Decline { partner: String },
    /// Takes the player out. Before the start their partner stays entered, alone. Once the event
    /// runs only the player themselves can, while they have a set to play: their entry is
    /// disqualified, as staff would (who can put it back).
    Leave,
    /// Checks the player in, while check-in is open (admins: any time before the start). Each
    /// member of a team checks in for themselves.
    CheckIn,
    /// Admins: the player takes the place of `for` (a uid) in that player's entry, at any time: a
    /// partner who cannot make it, a banned account, a player on another account.
    Substitute {
        #[serde(rename = "for")]
        replaces: String,
    },
    /// Mods: the player's entry is out of a started event; every set it is in or reaches is forfeited.
    Disqualify,
    /// Mods: back in for the sets to come.
    Reinstate,
}

/// The entry `uid` is in.
async fn entry_of(tx: &mut Transaction<'_, Postgres>, code: &str, event: i16, uid: Uuid) -> ApiResult<Option<i64>> {
    let entry: Option<(i64,)> =
        sqlx::query_as("SELECT entry FROM tournament_entry_members WHERE code = $1 AND event = $2 AND uid = $3")
            .bind(code)
            .bind(event)
            .bind(uid)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(entry.map(|(entry,)| entry))
}

/// The other member of an entry.
async fn mate_of(tx: &mut Transaction<'_, Postgres>, entry: i64, uid: Uuid) -> ApiResult<Option<Uuid>> {
    let mate: Option<(Uuid,)> =
        sqlx::query_as("SELECT uid FROM tournament_entry_members WHERE entry = $1 AND uid <> $2")
            .bind(entry)
            .bind(uid)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(mate.map(|(mate,)| mate))
}

/// The player's own entry, made when they have none and the event has room.
async fn own_entry(tx: &mut Transaction<'_, Postgres>, code: &str, row: &Event, uid: Uuid) -> ApiResult<i64> {
    if let Some(entry) = entry_of(tx, code, row.event, uid).await? {
        return Ok(entry);
    }
    let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM tournament_entries WHERE code = $1 AND event = $2")
        .bind(code)
        .bind(row.event)
        .fetch_one(&mut **tx)
        .await?;
    if count >= row.settings.cap as i64 {
        return Err(ApiError::conflict("full", "The event is full."));
    }
    let (entry,): (i64,) = sqlx::query_as("INSERT INTO tournament_entries (code, event) VALUES ($1, $2) RETURNING id")
        .bind(code)
        .bind(row.event)
        .fetch_one(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO tournament_entry_members (entry, code, event, uid) VALUES ($1, $2, $3, $4)")
        .bind(entry)
        .bind(code)
        .bind(row.event)
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    Ok(entry)
}

/// What entering did, for whoever has to be told.
enum Entered {
    /// Nobody to tell.
    Quietly,
    /// `partner` is asked.
    Asked(Uuid),
    /// The two are a team now.
    Teamed(Uuid),
}

/// Enters `target`, and in a doubles event asks `partner` or, when the partner asked first or
/// staff say so, makes the two a team.
async fn enter(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    row: &Event,
    target: Uuid,
    partner: Option<Uuid>,
    by_staff: bool,
) -> ApiResult<Entered> {
    let event = row.event;
    if row.settings.players == 1 && partner.is_some() {
        return Err(ApiError::bad_request("invalid", "A singles event has no partners."));
    }
    let Some(partner) = partner else {
        own_entry(tx, code, row, target).await?;
        return Ok(Entered::Quietly);
    };
    if partner == target {
        return Err(ApiError::bad_request("invalid", "A partner is another player."));
    }
    // A player in a team asks nobody, and is asked by nobody.
    let mine = entry_of(tx, code, event, target).await?;
    if let Some(entry) = mine {
        match mate_of(tx, entry, target).await? {
            Some(mate) if mate == partner => return Ok(Entered::Quietly),
            Some(_) => return Err(ApiError::conflict("entered", "You are in a team: leave it first.")),
            None => {}
        }
    }
    let theirs = entry_of(tx, code, event, partner).await?;
    if let Some(entry) = theirs {
        if mate_of(tx, entry, partner).await?.is_some() {
            return Err(ApiError::conflict("partner_taken", "That player is in a team."));
        }
    }
    let asked_first: Option<(i32,)> = sqlx::query_as(
        "SELECT 1 FROM tournament_partner_requests WHERE code = $1 AND event = $2 AND from_uid = $3 AND to_uid = $4",
    )
    .bind(code)
    .bind(event)
    .bind(partner)
    .bind(target)
    .fetch_optional(&mut **tx)
    .await?;
    if !by_staff && asked_first.is_none() {
        // They are entered, alone, and their partner is asked.
        own_entry(tx, code, row, target).await?;
        sqlx::query(
            "INSERT INTO tournament_partner_requests (code, event, from_uid, to_uid) VALUES ($1, $2, $3, $4)
             ON CONFLICT DO NOTHING",
        )
        .bind(code)
        .bind(event)
        .bind(target)
        .bind(partner)
        .execute(&mut **tx)
        .await?;
        return Ok(Entered::Asked(partner));
    }
    // A team: the two in one entry, which is one of theirs when either has one.
    match (mine, theirs) {
        (Some(entry), Some(other)) => {
            sqlx::query("UPDATE tournament_entry_members SET entry = $1 WHERE entry = $2")
                .bind(entry)
                .bind(other)
                .execute(&mut **tx)
                .await?;
            sqlx::query("DELETE FROM tournament_entries WHERE id = $1").bind(other).execute(&mut **tx).await?;
        }
        (Some(entry), None) | (None, Some(entry)) => {
            let joins = if mine.is_some() { partner } else { target };
            sqlx::query("INSERT INTO tournament_entry_members (entry, code, event, uid) VALUES ($1, $2, $3, $4)")
                .bind(entry)
                .bind(code)
                .bind(event)
                .bind(joins)
                .execute(&mut **tx)
                .await?;
        }
        (None, None) => {
            let entry = own_entry(tx, code, row, target).await?;
            sqlx::query("INSERT INTO tournament_entry_members (entry, code, event, uid) VALUES ($1, $2, $3, $4)")
                .bind(entry)
                .bind(code)
                .bind(event)
                .bind(partner)
                .execute(&mut **tx)
                .await?;
        }
    }
    // Whatever else the two asked or were asked is over.
    sqlx::query(
        "DELETE FROM tournament_partner_requests
         WHERE code = $1 AND event = $2 AND (from_uid IN ($3, $4) OR to_uid IN ($3, $4))",
    )
    .bind(code)
    .bind(event)
    .bind(target)
    .bind(partner)
    .execute(&mut **tx)
    .await?;
    Ok(Entered::Teamed(partner))
}

/// `POST /v1/tournaments/<code>/events/<n>/players/<uid> {do}`: see [`PlayerReq`]. A player does
/// `enter`, `decline`, `leave` and `check-in` for themselves; staff for anyone. 409 `state` when
/// the event is not where that can be done, 409 `full` at its cap, 409 `partner_taken` /
/// `entered`, 404 `no_entrant`, `no_player`. A player asked to be a partner, one whose partner
/// accepted, and one staff entered, took out, substituted, disqualified or put back are told on
/// their social streams ([`tell`]).
pub async fn player_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event, uid)): Path<(String, i16, String)>,
    Json(req): Json<PlayerReq>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    let uid = uid_of(&uid)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(&state, &tour, Some(&user)).await?;
    fetch_event(&state.pool, &code, event).await?;
    let role = role_of(&state.pool, &code, &user).await?;
    let own = uid == user.uid;
    let least = match req {
        PlayerReq::Disqualify | PlayerReq::Reinstate => Some(Role::Mod),
        PlayerReq::Substitute { .. } => Some(Role::Admin),
        _ if own => None,
        _ => Some(Role::Admin),
    };
    if least.is_some_and(|least| role.is_none_or(|role| role < least)) {
        return Err(not_staff());
    }
    let linked = follow::is_linked(&fetch_event(&state.pool, &code, event).await?);
    let platform_name = || async { tour_platform(&state.pool, &code).await.map(|p| p.unwrap_or_default()) };
    match req {
        // A linked event's entrants are the platform's: a player enters there (start.gg: from
        // here, with the TO's token), and leaves or is replaced there.
        PlayerReq::Enter { .. } if linked => {
            if !own {
                return Err(follow::on_platform(&platform_name().await?));
            }
            follow::enter(&state, &code, event, uid).await?;
        }
        PlayerReq::Leave | PlayerReq::Substitute { .. } if linked => {
            return Err(follow::on_platform(&platform_name().await?));
        }
        PlayerReq::Enter { partner } => {
            let target = player(&state.pool, uid).await?;
            access::needs_beta(&state.pool, target.uid).await?;
            let partner = match partner {
                Some(typed) => Some(player_named(&state.pool, &typed).await?.uid),
                None => None,
            };
            if let Some(partner) = partner {
                access::needs_beta(&state.pool, partner).await?;
            }
            let mut tx = state.pool.begin().await?;
            let row = lock_event(&mut tx, &code, event).await?;
            if tour.state != "open" || !row.open() {
                return Err(wrong_state("The event isn't taking entries."));
            }
            let entered = enter(&mut tx, &code, &row, target.uid, partner, !own).await?;
            match entered {
                Entered::Quietly if !own => put_note(&mut tx, &code, event, target.uid, "entered", None).await?,
                Entered::Quietly | Entered::Asked(_) => drop_note(&mut tx, &code, event, target.uid).await?,
                Entered::Teamed(partner) => {
                    if partner != user.uid {
                        put_note(&mut tx, &code, event, partner, "teamed", Some(target.uid)).await?;
                    }
                    if own {
                        drop_note(&mut tx, &code, event, target.uid).await?;
                    } else {
                        put_note(&mut tx, &code, event, target.uid, "teamed", Some(partner)).await?;
                    }
                }
            }
            tx.commit().await?;
            let me = Some(user.uid);
            match entered {
                // (Staff entered them.)
                Entered::Quietly if !own => tell(&state, &tour, event, "entered", [target.uid], None, me),
                Entered::Quietly => {}
                Entered::Asked(partner) => tell(&state, &tour, event, "partner", [partner], Some(&target), me),
                Entered::Teamed(partner) => {
                    tell(&state, &tour, event, "teamed", [partner], Some(&target), me);
                    if !own {
                        // (A pair staff made: both are told.)
                        let partner = player(&state.pool, partner).await?;
                        tell(&state, &tour, event, "teamed", [target.uid], Some(&partner), me);
                    }
                }
            }
        }
        PlayerReq::Decline { partner } => {
            let partner = player_named(&state.pool, &partner).await?.uid;
            sqlx::query(
                "DELETE FROM tournament_partner_requests WHERE code = $1 AND event = $2
                   AND ((from_uid = $3 AND to_uid = $4) OR (from_uid = $4 AND to_uid = $3))",
            )
            .bind(&code)
            .bind(event)
            .bind(uid)
            .bind(partner)
            .execute(&state.pool)
            .await?;
        }
        PlayerReq::Leave => {
            let mut tx = state.pool.begin().await?;
            let row = lock_event(&mut tx, &code, event).await?;
            if row.run.is_some() {
                tx.rollback().await?;
                if !own || row.state != "running" {
                    return Err(wrong_state("The event has started."));
                }
                change_run(&state, &code, event, |run, rules, at, seats| {
                    let seed = seats.seed(uid)?;
                    let out = run.bracket().disqualified().contains(&seed);
                    if out || run.bracket().next_set(seed).is_none() {
                        return Err(wrong_state("You have no sets left in this event."));
                    }
                    run.disqualify(seed, at, rules).map(|_| ()).map_err(run_error)
                })
                .await?;
                let mut side = side_of(&state.pool, &code, event, uid).await?;
                side.retain(|&member| member != uid);
                tell(&state, &tour, event, "disqualified", side, None, Some(user.uid));
                return answer(&state, &code, Some(&user)).await;
            }
            let Some(entry) = entry_of(&mut tx, &code, event, uid).await? else {
                return Err(no_entrant());
            };
            let mate = mate_of(&mut tx, entry, uid).await?;
            sqlx::query("DELETE FROM tournament_entry_members WHERE entry = $1 AND uid = $2")
                .bind(entry)
                .bind(uid)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "DELETE FROM tournament_entries n WHERE n.id = $1 AND NOT EXISTS
                   (SELECT 1 FROM tournament_entry_members m WHERE m.entry = n.id)",
            )
            .bind(entry)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM tournament_partner_requests WHERE code = $1 AND event = $2 AND $3 IN (from_uid, to_uid)",
            )
            .bind(&code)
            .bind(event)
            .bind(uid)
            .execute(&mut *tx)
            .await?;
            if own {
                drop_note(&mut tx, &code, event, uid).await?;
            } else {
                put_note(&mut tx, &code, event, uid, "removed", None).await?;
            }
            if let Some(mate) = mate {
                put_note(&mut tx, &code, event, mate, "partner-left", Some(uid)).await?;
            }
            tx.commit().await?;
            if !own {
                tell(&state, &tour, event, "removed", [uid], None, Some(user.uid));
            }
            if let Some(mate) = mate {
                let left = player(&state.pool, uid).await.ok();
                tell(&state, &tour, event, "partner-left", [mate], left.as_ref(), None);
            }
        }
        PlayerReq::CheckIn => {
            let row = fetch_event(&state.pool, &code, event).await?;
            let allowed = if own { row.state == "check-in" } else { row.open() };
            if !allowed {
                return Err(wrong_state("Check-in isn't open."));
            }
            let checked = sqlx::query(
                "UPDATE tournament_entry_members SET checked_in_at = COALESCE(checked_in_at, now())
                 WHERE code = $1 AND event = $2 AND uid = $3",
            )
            .bind(&code)
            .bind(event)
            .bind(uid)
            .execute(&state.pool)
            .await?
            .rows_affected();
            if checked == 0 {
                return Err(no_entrant());
            }
        }
        PlayerReq::Substitute { replaces } => {
            let replaces = uid_of(&replaces)?;
            let target = player(&state.pool, uid).await?;
            access::needs_beta(&state.pool, target.uid).await?;
            let mut tx = state.pool.begin().await?;
            lock_event(&mut tx, &code, event).await?;
            let Some(entry) = entry_of(&mut tx, &code, event, replaces).await? else {
                return Err(no_entrant());
            };
            if entry_of(&mut tx, &code, event, target.uid).await?.is_some() {
                return Err(ApiError::conflict("entered", "That player is in the event already."));
            }
            // In their place as they were: checked in or not.
            sqlx::query("UPDATE tournament_entry_members SET uid = $3 WHERE entry = $1 AND uid = $2")
                .bind(entry)
                .bind(replaces)
                .bind(target.uid)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "DELETE FROM tournament_partner_requests
                 WHERE code = $1 AND event = $2 AND (from_uid IN ($3, $4) OR to_uid IN ($3, $4))",
            )
            .bind(&code)
            .bind(event)
            .bind(replaces)
            .bind(target.uid)
            .execute(&mut *tx)
            .await?;
            put_note(&mut tx, &code, event, replaces, "removed", None).await?;
            if target.uid != user.uid {
                put_note(&mut tx, &code, event, target.uid, "entered", None).await?;
            }
            let mate = mate_of(&mut tx, entry, target.uid).await?;
            if let Some(mate) = mate {
                put_note(&mut tx, &code, event, mate, "teamed", Some(target.uid)).await?;
            }
            tx.commit().await?;
            tell(&state, &tour, event, "removed", [replaces], None, Some(user.uid));
            tell(&state, &tour, event, "entered", [target.uid], None, Some(user.uid));
            tell(&state, &tour, event, "teamed", mate, Some(&target), Some(user.uid));
        }
        PlayerReq::Disqualify => {
            change_run(&state, &code, event, |run, rules, at, seats| {
                run.disqualify(seats.seed(uid)?, at, rules).map(|_| ()).map_err(run_error)
            })
            .await?;
            tell(
                &state,
                &tour,
                event,
                "disqualified",
                side_of(&state.pool, &code, event, uid).await?,
                None,
                Some(user.uid),
            );
        }
        PlayerReq::Reinstate => {
            change_run(&state, &code, event, |run, _, _, seats| run.reinstate(seats.seed(uid)?).map_err(run_error))
                .await?;
            let side = side_of(&state.pool, &code, event, uid).await?;
            let mut tx = state.pool.begin().await?;
            for &uid in side.iter().filter(|&&uid| uid != user.uid) {
                put_note(&mut tx, &code, event, uid, "reinstated", None).await?;
            }
            tx.commit().await?;
            tell(&state, &tour, event, "reinstated", side, None, Some(user.uid));
        }
    }
    answer(&state, &code, Some(&user)).await
}

/// The players of `uid`'s entry in an event (them and their partner).
async fn side_of(pool: &PgPool, code: &str, event: i16, uid: Uuid) -> ApiResult<Vec<Uuid>> {
    let rows: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT o.uid FROM tournament_entry_members m JOIN tournament_entry_members o ON o.entry = m.entry
         WHERE m.code = $1 AND m.event = $2 AND m.uid = $3",
    )
    .bind(code)
    .bind(event)
    .bind(uid)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(uid,)| uid).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedsReq {
    /// One player of each entry (their uid), the best first. Entries not named come after them, by rating.
    pub order: Vec<String>,
}

/// `PUT /v1/tournaments/<code>/events/<n>/seeds {order}`: admins of the tournament seed an event,
/// before its start.
pub async fn set_seeds(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event)): Path<(String, i16)>,
    Json(req): Json<SeedsReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let named: Vec<Uuid> = req.order.iter().map(|uid| uid_of(uid)).collect::<ApiResult<_>>()?;
    let mut tx = state.pool.begin().await?;
    let row = lock_event(&mut tx, &code, event).await?;
    if row.run.is_some() {
        return Err(wrong_state("The event has started."));
    }
    if follow::is_linked(&row) {
        return Err(follow::on_platform(&tour_platform(&state.pool, &code).await?.unwrap_or_default()));
    }
    let mut order: Vec<i64> = Vec::new();
    for uid in named {
        let Some(entry) = entry_of(&mut tx, &code, event, uid).await? else {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "no_entrant", "A player named isn't in the event."));
        };
        if order.contains(&entry) {
            return Err(ApiError::bad_request("invalid", "An entry is named twice."));
        }
        order.push(entry);
    }
    sqlx::query("UPDATE tournament_entries SET seed = NULL WHERE code = $1 AND event = $2")
        .bind(&code)
        .bind(event)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE tournament_entries e SET seed = s.seed
         FROM UNNEST($1::bigint[]) WITH ORDINALITY AS s(id, seed) WHERE e.id = s.id",
    )
    .bind(&order)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    answer(&state, &code, Some(&user)).await
}

// ---------------------------------------------------------------- staff

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffReq {
    /// `admin`, `mod`, or `owner` to hand the tournament over.
    pub role: String,
}

/// `PUT /v1/tournaments/<code>/staff/<uid> {role}`: the tournament's owner and admins make a
/// player an admin or a mod of it. `owner` hands the tournament over, which is the owner's alone
/// (403 `not_owner`): that player is the owner, and the owner before becomes one of its admins.
/// An account with `role = 'admin'` does the same for any tournament, and alone changes an owner's role any other way (409 `owner`).
pub async fn set_staff(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, uid)): Path<(String, String)>,
    Json(req): Json<StaffReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let uid = uid_of(&uid)?;
    let site_admin = user.role == "admin";
    let role =
        Role::parse(&req.role).ok_or_else(|| ApiError::bad_request("invalid", "A role is owner, admin or mod."))?;
    let owner = role_of(&state.pool, &code, &user).await? == Some(Role::Owner);
    if role == Role::Owner && !owner {
        return Err(ApiError::forbidden("not_owner", "Only the owner hands the tournament over."));
    }
    player(&state.pool, uid).await?;
    access::needs_beta(&state.pool, uid).await?;
    let tour = fetch(&state.pool, &code).await?;
    let before = role_in(&state.pool, &code, uid).await?;
    let mut tx = state.pool.begin().await?;
    if role == Role::Owner {
        sqlx::query("UPDATE tournament_staff SET role = 'admin' WHERE code = $1 AND role = 'owner' AND uid <> $2")
            .bind(&code)
            .bind(uid)
            .execute(&mut *tx)
            .await?;
    }
    let set = sqlx::query(
        "INSERT INTO tournament_staff (code, uid, role, role_at) VALUES ($1, $2, $3, now())
         ON CONFLICT (code, uid) DO UPDATE SET role = EXCLUDED.role,
            role_at = CASE WHEN tournament_staff.role = EXCLUDED.role THEN tournament_staff.role_at ELSE now() END
         WHERE tournament_staff.role <> 'owner' OR $4",
    )
    .bind(&code)
    .bind(uid)
    .bind(role.as_str())
    .bind(site_admin || role == Role::Owner)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if set == 0 {
        return Err(ApiError::conflict("owner", "The owner stays the owner."));
    }
    tx.commit().await?;
    if before != Some(role) {
        tell(&state, &tour, 0, "staff", [uid], None, Some(user.uid));
    }
    answer(&state, &code, Some(&user)).await
}

/// `DELETE /v1/tournaments/<code>/staff/<uid>`: the tournament's owner and admins take an admin or
/// a mod off its staff; an admin account takes the owner off too (the tournament runs on without
/// one, and is the admin accounts' to look after until it has another).
pub async fn remove_staff(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, uid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    sqlx::query("DELETE FROM tournament_staff WHERE code = $1 AND uid = $2 AND (role <> 'owner' OR $3)")
        .bind(&code)
        .bind(uid_of(&uid)?)
        .bind(user.role == "admin")
        .execute(&state.pool)
        .await?;
    answer(&state, &code, Some(&user)).await
}

// ---------------------------------------------------------------- sets

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum SetReq {
    /// A player of the set says they are here (Play).
    Answer,
    /// A player of the set reports the game the room did not count (it was quit from the pause
    /// screen): `winner` is the slot they say won it. Between games only. Saying the opponent won
    /// counts at once, which is also how a player agrees with their opponent's report; saying they
    /// won it themselves waits for the opponent (it counts by itself after the confirm time), and
    /// two players who each say that are a dispute: the set is held and its staff are told.
    Game {
        winner: usize,
    },
    /// A player of a set that has ended objects to its result, within the event's time for that.
    /// The result stands and the sets after it go on: the tournament's staff are told, and decide.
    Object,
    /// A player of a set of an Other Games event says how it ended: `score` is the games each
    /// slot won, a whole set. It is the result at once; the other player can object.
    Result {
        score: [u8; 2],
    },
    /// Mods: the result, `winner` the slot (0 or 1) and `score` the games each slot won. For a set
    /// that has a result too: the same winner corrects its games; another winner resets it and
    /// enters the new result, which needs `withLater` once sets were played with its players.
    /// `games`: the same game by game, each by the slot that won it (W / L in order), which the
    /// set keeps (without it, a result entered or corrected has no games, only its score).
    Report {
        winner: usize,
        score: [u8; 2],
        #[serde(default)]
        games: Option<Vec<u8>>,
        #[serde(default)]
        with_later: bool,
    },
    /// Mods: the games so far of a set being played, whatever its room counted. `games`: the same
    /// game by game, each by the slot that won it (W / L in order), so the room knows who won the
    /// last one; without it, a score that is not one more game or the last games taken back loses
    /// the order, and the next game is struck from the start. For a set that has its result: it
    /// is opened again at that score (a game lost to a crash that its players agree to play
    /// again), which needs `withLater` once sets were played with its players.
    Score {
        score: [u8; 2],
        #[serde(default)]
        games: Option<Vec<u8>>,
        #[serde(default)]
        with_later: bool,
    },
    /// Mods: the set is lost by the player in slot `loser` without being played out.
    Forfeit {
        loser: usize,
    },
    /// Mods: neither player came. Both forfeit, and one goes on in the bracket by a coin's toss.
    ForfeitBoth,
    /// Mods: what the players said is turned down. Of a set being played: a reported game counts
    /// for nobody and is played again. Of a set that has ended: the objection, and the result stands.
    Dismiss,
    /// Mods: the result is taken back; `withLater` takes the sets already played with its players too.
    Reset {
        #[serde(default)]
        with_later: bool,
    },
    /// Mods: no clock runs and nothing starts (the stream, a dispute).
    Hold,
    Release,
    /// Mods: the set's clocks start over.
    Call,
    /// Mods: the set's absence clocks stop: its players take as long as they need, and nobody is
    /// absent. Games start as usual (unlike a hold).
    StopClock,
    /// Mods: the clocks run again, from now.
    StartClock,
}

impl SetReq {
    /// Its `do`.
    fn name(&self) -> &'static str {
        match self {
            SetReq::Answer => "answer",
            SetReq::Game { .. } => "game",
            SetReq::Object => "object",
            SetReq::Result { .. } => "result",
            SetReq::Report { .. } => "report",
            SetReq::Score { .. } => "score",
            SetReq::Forfeit { .. } => "forfeit",
            SetReq::ForfeitBoth => "forfeit-both",
            SetReq::Dismiss => "dismiss",
            SetReq::Reset { .. } => "reset",
            SetReq::Hold => "hold",
            SetReq::Release => "release",
            SetReq::Call => "call",
            SetReq::StopClock => "stop-clock",
            SetReq::StartClock => "start-clock",
        }
    }
}

/// `POST /v1/tournaments/<code>/events/<n>/sets/<id> {do}`: see [`SetReq`]. In a doubles event
/// either teammate speaks for the team. 409 `bracket` when the set is not where that can be done
/// (not called, later sets played, no such score, too late to object), 409 `state` before the
/// start, 403 `not_staff`, 403 `not_yours` for a player's action in someone else's set. Staff send
/// `?seen=` with the set's `seen` from the view: 409 `changed` when it is not that any more
/// ([`staff_acts`]).
pub async fn set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event, id)): Path<(String, i16, SetId)>,
    Query(seen): Query<staff_acts::Seen>,
    Json(req): Json<SetReq>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    fetch(&state.pool, &code).await?;
    let role = role_of(&state.pool, &code, &user).await?;
    let least = match req {
        SetReq::Answer | SetReq::Game { .. } | SetReq::Object | SetReq::Result { .. } => None,
        _ => Some(Role::Mod),
    };
    if least.is_some_and(|least| role.is_none_or(|role| role < least)) {
        return Err(not_staff());
    }
    let uid = user.uid;
    // A score somebody entered: the set's other players are told (`"change": "reported"`). What its
    // room counts they saw.
    let entered = matches!(
        req,
        SetReq::Game { .. }
            | SetReq::Result { .. }
            | SetReq::Report { .. }
            | SetReq::Score { .. }
            | SetReq::Forfeit { .. }
            | SetReq::ForfeitBoth
    );
    let mut to: Vec<Uuid> = Vec::new();
    let act = least.map(|_| staff_acts::Act { set: id, by: uid, what: req.name(), seen: seen.seen });
    change_run_by(&state, &code, event, act, |run, rules, at, seats| {
        let not_yours = || ApiError::forbidden("not_yours", "That isn't your set.");
        // The slot the caller's entry has in this set, called or ended.
        let slot = |run: &Run| {
            let seed = *seats.by_uid.get(&uid)?;
            (0..2).find(|&slot| run.bracket().player(id, slot) == Some(seed))
        };
        let counts = |games: &Vec<u8>| [0, 1].map(|slot| games.iter().filter(|&&w| w == slot).count() as u8);
        if entered {
            to = seats.players(run, id).filter(|&player| player != uid).collect();
        }
        match req {
            SetReq::Answer => run.answer(id, slot(run).ok_or_else(not_yours)?, at),
            SetReq::Game { winner } => run.claim(id, slot(run).ok_or_else(not_yours)?, winner, at, rules).map(|_| ()),
            SetReq::Object => run.object(id, slot(run).ok_or_else(not_yours)?, at, rules),
            SetReq::Result { score } => {
                run.report_by(id, slot(run).ok_or_else(not_yours)?, score, at, rules).map(|_| ())
            }
            SetReq::Report { winner, score, games: None, with_later } => {
                run.amend(id, winner, score, with_later, at, rules).map(|_| ())
            }
            SetReq::Report { winner, score, games: Some(games), with_later } => {
                if counts(&games) != score {
                    return Err(ApiError::bad_request("invalid", "The games do not add up to the score."));
                }
                run.amend_games(id, winner, &games, with_later, at, rules).map(|_| ())
            }
            SetReq::Score { score, games, with_later } => {
                if games.as_ref().is_some_and(|games| counts(games) != score) {
                    return Err(ApiError::bad_request("invalid", "The games do not add up to the score."));
                }
                let ended = run.bracket().results().get(id as usize).is_some_and(Option::is_some);
                let opened = if ended { run.reopen(id, score, with_later, at, rules).map(|_| ()) } else { Ok(()) };
                opened.and_then(|()| match (&games, ended) {
                    (Some(games), _) => run.set_games(id, games, at, rules).map(|_| ()),
                    (None, false) => run.set_score(id, score, at, rules).map(|_| ()),
                    (None, true) => Ok(()),
                })
            }
            SetReq::Forfeit { loser } => run.forfeit(id, loser, at, rules).map(|_| ()),
            SetReq::ForfeitBoth => run.forfeit_both(id, at, rules).map(|_| ()),
            SetReq::Dismiss => run.dismiss(id, at),
            SetReq::Reset { with_later } => run.reset(id, with_later, at, rules).map(|_| ()),
            SetReq::Hold => run.hold(id),
            SetReq::Release => run.release(id, at),
            SetReq::Call => run.call_again(id, at),
            SetReq::StopClock => run.stop_clock(id),
            SetReq::StartClock => run.start_clock(id, at),
        }
        .map_err(run_error)
    })
    .await?;
    let told = json!({"type": "tournament", "code": code, "event": event, "change": "reported", "set": id});
    for player in to {
        state.social.notify(&player.to_string(), told.to_string());
    }
    answer(&state, &code, Some(&user)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retired_release_is_the_one_after_it() {
        let game = |id: &str, catalog: Option<&str>, retired: bool| PluginGame {
            id: id.into(),
            ladder: None,
            retired,
            catalog_id: catalog.map(str::to_string),
        };
        let games: HashMap<String, PluginGame> = [
            game("cobalt-1.34", Some("cobalt-x"), true),
            game("cobalt-1.35.2", Some("cobalt-x"), false),
            game("rex-0.5", Some("rex"), false),
            game("gone-1", Some("gone"), true),
        ]
        .into_iter()
        .map(|g| (g.id.clone(), g))
        .collect();
        let now = |id| current_release(Some(&games), id);
        assert_eq!(now("cobalt-1.34"), "cobalt-1.35.2");
        // Itself: the current one, P+, one with none after it, one the table does not have, and with no table.
        for id in ["cobalt-1.35.2", "rex-0.5", "", "gone-1", "unknown-1"] {
            assert_eq!(now(id), id);
        }
        assert_eq!(current_release(None, "cobalt-1.34"), "cobalt-1.34");
    }

    fn entry(place: Option<i64>, names: &[&str]) -> Value {
        json!({"place": place, "members": names.iter().map(|name| json!({"displayName": name})).collect::<Vec<_>>()})
    }

    fn event(name: &str, cap: u32, format: &str, entries: Vec<Value>) -> Value {
        json!({"name": name, "entries": entries, "settings": {"cap": cap, "format": {"type": format}}})
    }

    fn view(phase: &str, starts: Option<&str>, events: Vec<Value>) -> Value {
        json!({"code": "GKCLRV", "name": "Cat<fight> \"3\" & co", "phase": phase, "startsAt": starts, "listed": true,
               "events": events})
    }

    #[test]
    fn a_link_preview_says_the_phase_and_what_stays_true() {
        let twelve: Vec<Value> = (0..12).map(|_| entry(None, &["x"])).collect();
        let ten: Vec<Value> = (0..10).map(|_| entry(None, &["x", "y"])).collect();
        let events = vec![
            event("Singles", 64, "double-elimination", twelve.clone()),
            event("Doubles", 16, "double-elimination", ten),
        ];
        let starts = Some("2026-11-21T19:00:00+00:00");
        assert_eq!(
            preview_description(&view("registration", starts, events.clone())),
            "Registration. Starts Sat, Nov 21, 19:00 UTC. Singles 12/64, Doubles 10/16."
        );
        // Another zone's time is said in UTC; no start, no sentence about it.
        assert_eq!(
            preview_description(&view("check-in", Some("2026-11-05T22:30:00-05:00"), events[..1].to_vec())),
            "Check-in. Starts Fri, Nov 6, 03:30 UTC. Singles 12/64."
        );
        assert_eq!(preview_description(&view("check-in", None, events[..1].to_vec())), "Check-in. Singles 12/64.");
        // Running: the format of a tournament with one event; no round or score, a link is read once.
        assert_eq!(
            preview_description(&view("running", starts, events[..1].to_vec())),
            "Running. Singles 12/64, Double elimination."
        );
        assert_eq!(
            preview_description(&view("running", starts, events.clone())),
            "Running. Singles 12/64, Doubles 10/16."
        );
        let single = vec![event("Singles", 8, "single-elimination", twelve[..2].to_vec())];
        assert_eq!(preview_description(&view("running", None, single)), "Running. Singles 2/8, Single elimination.");
        // Complete: the first three of each event that has placings, a team by both names.
        let done = vec![
            event(
                "Singles",
                8,
                "double-elimination",
                vec![
                    entry(Some(3), &["Io"]),
                    entry(Some(1), &["Rook"]),
                    entry(Some(4), &["Vex"]),
                    entry(Some(2), &["Onyx"]),
                    entry(None, &["Pip"]),
                ],
            ),
            event(
                "Doubles",
                8,
                "double-elimination",
                vec![entry(Some(1), &["Nyx", "Pip"]), entry(Some(2), &["Io", "Vex"])],
            ),
            event("Crews", 8, "double-elimination", vec![entry(None, &["a"])]),
        ];
        assert_eq!(
            preview_description(&view("complete", starts, done)),
            "Complete. Singles: 1st Rook, 2nd Onyx, 3rd Io; Doubles: 1st Nyx / Pip, 2nd Io / Vex."
        );
        assert_eq!(preview_description(&view("complete", None, vec![])), "Complete.");
        assert_eq!(preview_description(&view("cancelled", starts, events)), "Cancelled.");
    }

    #[test]
    fn a_link_preview_is_escaped_and_a_link_only_tournament_is_not_indexed() {
        let listed = view("cancelled", None, vec![]);
        let html = preview_page(&listed, "https://brawlonline.net");
        assert!(html.contains("<title>Cat&lt;fight&gt; &quot;3&quot; &amp; co \u{b7} Brawl Online</title>"), "{html}");
        assert!(html.contains("<meta property=\"og:title\" content=\"Cat&lt;fight&gt; &quot;3&quot; &amp; co\">"));
        assert!(html.contains("<meta property=\"og:description\" content=\"Cancelled.\">"));
        assert!(html.contains("<meta property=\"og:url\" content=\"https://brawlonline.net/t/GKCLRV\">"));
        assert!(html.contains("<meta property=\"og:image\" content=\"https://brawlonline.net/assets/icon-512.png\">"));
        assert!(!html.contains("noindex"));
        let mut link_only = listed;
        link_only["listed"] = json!(false);
        assert!(
            preview_page(&link_only, "https://brawlonline.net").contains("<meta name=\"robots\" content=\"noindex\">")
        );
    }
}
