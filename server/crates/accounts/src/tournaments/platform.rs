//! A tournament that is played from a start.gg or a parry.gg tournament
//! (`docs/design/tournaments.md` §21): which one, the people signed up for it there, which
//! Brawl Online account each of them is, and what its staff still have to set up.
//!
//! The platform is read once a minute while the tournament is open ([`poller`]) and when someone
//! asks ([`check`]):
//!
//! - **parry.gg**, with the Brawl Online account's key (`PARRY_API_KEY`): the tournament and the
//!   questions of its sign-up, what the account may do there, and, when it is a manager, every
//!   sign-up with what was typed for the connect code. A typed code that is an account's here
//!   asks that account whether the parry.gg user is them ([`crate::links::ask`]).
//! - **start.gg**, with the token of the tournament's owner here (their start.gg link, with what
//!   running a tournament needs): its participants and each one's start.gg user.
//!
//! Who a person is, in this order: the account a TO matched them to by hand (for this tournament
//! only), else the account linked to their user on the platform. Everyone else is not linked.
//!
//! A linked tournament's events, entries, bracket and results are [`super::follow`]'s.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as Db;
use uuid::Uuid;

use super::{code_of, parry, person_json, staff, startgg, Role};
use crate::api::current_user;
use crate::error::{ApiError, ApiResult};
use crate::links::{self, PARRY, STARTGG};
use crate::AppState;

/// How often an open tournament's platform is read.
const READ_EVERY: Duration = Duration::from_secs(60);
/// The least time between two reads someone asked for.
const CHECK_SECONDS: i64 = 10;
/// The question [`fix`] adds to a parry.gg tournament's sign-up.
pub const QUESTION_LABEL: &str = "Brawl Online connect code (CODE#123)";

/// What the last read of the platform found, for the staff's alerts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReadState {
    /// Empty when it was read. `key`: this server has no parry.gg key. `missing`: the platform has
    /// no such tournament, or none this server may see. `down`: it did not answer.
    pub problem: String,
    /// The tournament's name there.
    pub name: String,
    /// parry.gg: what the Brawl Online account is in the tournament (`admin`, `manager`,
    /// `reporter`, or nothing).
    pub bot: String,
    /// parry.gg: the sign-up question a connect code is typed into, when there is one.
    pub question: String,
    /// start.gg: the tournament's owner here has linked start.gg with what running one needs.
    pub token: bool,
    /// The tournament's events there, which an event here can be played from
    /// ([`super::follow::link`]).
    pub events: Vec<PlatformEvent>,
}

/// One of a platform tournament's events.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlatformEvent {
    /// Its name in its address there (start.gg `tournament/<t>/event/<e>`, parry.gg `<t>/<e>`).
    pub slug: String,
    pub name: String,
}

/// Someone signed up on the platform.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Person {
    id: String,
    name: String,
    anonymous: bool,
    typed: String,
}

struct Read {
    state: ReadState,
    /// The platform's id of the tournament.
    id: String,
    /// None when the people could not be listed (the list here is then left as it is).
    people: Option<Vec<Person>>,
}

/// The tournament's name in an address on the platform, or typed alone: `parry.gg/<name>`,
/// `start.gg/tournament/<name>/...`.
pub fn slug_of(platform: &str, address: &str) -> Option<String> {
    let rest = address.trim();
    let rest = rest.strip_prefix("https://").or_else(|| rest.strip_prefix("http://")).unwrap_or(rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let host = if platform == PARRY { "parry.gg/" } else { "start.gg/" };
    let rest = rest.strip_prefix(host).unwrap_or(rest);
    let rest = if platform == STARTGG { rest.strip_prefix("tournament/").unwrap_or(rest) } else { rest };
    let slug = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let fine = !slug.is_empty()
        && slug.len() <= 120
        && slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !slug.contains('.');
    fine.then(|| slug.to_string())
}

/// The tournament's page on the platform.
pub fn url_of(platform: &str, slug: &str) -> String {
    match platform {
        PARRY => format!("https://parry.gg/{slug}"),
        _ => format!("https://www.start.gg/tournament/{slug}"),
    }
}

/// A person's page on the platform (start.gg's are by a slug this does not keep).
fn person_url(platform: &str, id: &str) -> String {
    match platform {
        PARRY if !id.starts_with("p:") => format!("https://parry.gg/profile/{id}"),
        _ => String::new(),
    }
}

/// What someone typed for a connect code, taken apart: the letters in capitals and the digits as
/// typed. `sara#694`, `SARA 694`, `sara-694`, `sara694`, full-width too. None for what is no code.
fn typed_parts(typed: &str) -> Option<(String, String)> {
    // Full-width letters, digits and `＃` as the game's keyboard types them.
    let ascii: String = typed
        .trim()
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            c => c,
        })
        .collect();
    let prefix: String = ascii.chars().take_while(char::is_ascii_alphabetic).collect();
    let rest = &ascii[prefix.len()..];
    let digits = rest.trim_start_matches(['#', ' ', '-', '_']);
    if prefix.is_empty() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((prefix.to_ascii_uppercase(), digits.to_string()))
}

/// The connect code someone meant, typed loosely ([`typed_parts`]), as a code is written.
pub fn typed_code(typed: &str) -> Option<String> {
    let (prefix, digits) = typed_parts(typed)?;
    let number: u16 = digits.parse().ok()?;
    common::codes::ConnectCode::new(&prefix, number).ok().map(|code| code.to_string())
}

/// Every code an account may have for what someone typed: the code as it is written
/// ([`typed_code`]), and the same with the digits as they typed them where those differ (`SARA#001`:
/// an account whose code was made by hand, with zeros in front).
pub fn typed_codes(typed: &str) -> Vec<String> {
    let (Some(code), Some((prefix, digits))) = (typed_code(typed), typed_parts(typed)) else { return Vec::new() };
    let as_typed = format!("{prefix}#{digits}");
    if as_typed != code && as_typed.len() <= common::codes::MAX_CODE_LEN {
        vec![code, as_typed]
    } else {
        vec![code]
    }
}

/// The account whose code someone typed, among the accounts found by their codes.
fn typed_account(by_code: &HashMap<&str, Uuid>, typed: &str) -> Option<Uuid> {
    typed_codes(typed).iter().find_map(|code| by_code.get(code.as_str()).copied())
}

#[derive(sqlx::FromRow)]
struct Linked {
    platform: Option<String>,
    platform_ref: String,
    platform_id: String,
    platform_state: Db<ReadState>,
    platform_read: Option<DateTime<Utc>>,
}

async fn linked(state: &AppState, code: &str) -> ApiResult<Linked> {
    sqlx::query_as(
        "SELECT platform, platform_ref, platform_id, platform_state, platform_read FROM tournaments WHERE code = $1",
    )
    .bind(code)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(super::no_tournament)
}

fn problem_of(e: &parry::Error) -> &'static str {
    match e {
        parry::Error::Missing | parry::Error::Permission(_) => "missing",
        parry::Error::Key => "key",
        _ => "down",
    }
}

async fn read_parry(state: &AppState, slug: &str) -> Read {
    let mut found = ReadState::default();
    let Some(key) = state.cfg.parry.key() else {
        found.problem = "key".into();
        return Read { state: found, id: String::new(), people: None };
    };
    let client = parry::Client::new(&state.cfg.parry.parry_url, Some(key));
    let tournament = match client.tournament(slug).await {
        Ok(tournament) => tournament,
        Err(e) => {
            found.problem = problem_of(&e).into();
            return Read { state: found, id: String::new(), people: None };
        }
    };
    found.name = tournament.name.chars().take(100).collect();
    let level = match client.permission(&tournament.id).await {
        Ok(level) => level,
        Err(e) => {
            tracing::warn!(slug, "parry.gg: the bot's level: {e}");
            None
        }
    };
    found.bot = match level {
        Some(parry::Permission::Admin) => "admin",
        Some(parry::Permission::Manager) => "manager",
        Some(parry::Permission::Reporter) => "reporter",
        _ => "",
    }
    .into();
    found.events = tournament
        .events
        .iter()
        .filter(|event| !event.slug.is_empty())
        .map(|event| PlatformEvent { slug: format!("{slug}/{}", event.slug), name: event.name.chars().take(100).collect() })
        .collect();
    let question = tournament.registration_form_fields.iter().find(|field| field.takes_a_code());
    found.question = question.map(|field| field.id.clone()).unwrap_or_default();
    let manages = matches!(level, Some(parry::Permission::Admin | parry::Permission::Manager));
    let people = if manages {
        match client.registrations(&tournament.id).await {
            Ok(all) => Some(
                all.into_iter()
                    .map(|sign_up| {
                        let typed = sign_up
                            .answers
                            .iter()
                            .find(|(field, _, _)| !found.question.is_empty() && *field == found.question)
                            .map(|(_, _, answer)| answer.trim().chars().take(40).collect())
                            .unwrap_or_default();
                        Person { id: sign_up.user_id, name: sign_up.gamer_tag, anonymous: sign_up.anonymous, typed }
                    })
                    .collect(),
            ),
            Err(e) => {
                tracing::warn!(slug, "parry.gg: the sign-ups: {e}");
                None
            }
        }
    } else {
        // Anyone's view of a public tournament: who is in it, and nothing they typed.
        client.attendees(&tournament.id).await.ok().map(|users| {
            users
                .into_iter()
                .map(|user| Person {
                    id: user.id,
                    name: user.gamer_tag,
                    anonymous: user.is_anonymous,
                    typed: String::new(),
                })
                .collect()
        })
    };
    Read { state: found, id: tournament.id, people }
}

async fn read_startgg(state: &AppState, code: &str, slug: &str) -> Read {
    let mut found = ReadState::default();
    let nothing = |found: ReadState| Read { state: found, id: String::new(), people: None };
    // The owner's token: the one of its staff whose tournament it is on start.gg.
    let owner: Option<(Uuid, String)> = match sqlx::query_as(
        "SELECT s.uid, l.scopes FROM tournament_staff s
         JOIN platform_links l ON l.uid = s.uid AND l.platform = $2
         WHERE s.code = $1 AND s.role = 'owner'",
    )
    .bind(code)
    .bind(STARTGG)
    .fetch_optional(&state.pool)
    .await
    {
        Ok(owner) => owner,
        Err(e) => {
            tracing::warn!(code, "start.gg: the owner's link: {e}");
            None
        }
    };
    let token = match (state.cfg.startgg.token(), owner) {
        // A testing server's own token (`STARTGG_TOKEN`).
        (Some(token), _) => Some(token.to_string()),
        (None, Some((uid, scopes))) if scopes.split(' ').any(|scope| scope == "tournament.manager") => {
            links::access_token(state, uid).await.ok().flatten()
        }
        _ => None,
    };
    let Some(token) = token else { return nothing(found) };
    found.token = true;
    let client = startgg::Client::new(&state.cfg.startgg.startgg_api_url, &token);
    match client.events(slug).await {
        Ok(events) => {
            found.events = events
                .into_iter()
                .map(|event| PlatformEvent { slug: event.slug, name: event.name.chars().take(100).collect() })
                .collect()
        }
        Err(e) => tracing::warn!(slug, "start.gg: the tournament's events: {e}"),
    }
    match client.participants(slug).await {
        Ok((id, name, participants)) => {
            found.name = name.chars().take(100).collect();
            let people = participants
                .into_iter()
                .map(|p| match p.user {
                    Some(user) => {
                        Person { id: user.id.to_string(), name: p.gamer_tag, anonymous: false, typed: String::new() }
                    }
                    // Added by name on start.gg: nobody's account.
                    None => {
                        Person { id: format!("p:{}", p.id), name: p.gamer_tag, anonymous: true, typed: String::new() }
                    }
                })
                .collect();
            Read { state: found, id: id.to_string(), people: Some(people) }
        }
        Err(e) => {
            found.problem = match e {
                startgg::ReadError::Missing(_) => "missing",
                startgg::ReadError::Token => {
                    found.token = false;
                    ""
                }
                _ => "down",
            }
            .into();
            nothing(found)
        }
    }
}

/// Reads a tournament's platform and files what it found. Nothing for a tournament without one.
pub async fn read(state: &AppState, code: &str) -> ApiResult<()> {
    let row = linked(state, code).await?;
    let Some(platform) = row.platform.as_deref() else { return Ok(()) };
    let found = match platform {
        PARRY => read_parry(state, &row.platform_ref).await,
        _ => read_startgg(state, code, &row.platform_ref).await,
    };
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE tournaments SET platform_state = $2, platform_read = now(),
                platform_id = CASE WHEN $3 = '' THEN platform_id ELSE $3 END
         WHERE code = $1 AND platform = $4 AND platform_ref = $5",
    )
    .bind(code)
    .bind(Db(&found.state))
    .bind(&found.id)
    .bind(platform)
    .bind(&row.platform_ref)
    .execute(&mut *tx)
    .await?;
    if let Some(people) = &found.people {
        let ids: Vec<&str> = people.iter().map(|p| p.id.as_str()).collect();
        sqlx::query("DELETE FROM tournament_platform_entrants WHERE code = $1 AND platform_user_id <> ALL($2)")
            .bind(code)
            .bind(&ids)
            .execute(&mut *tx)
            .await?;
        for person in people {
            sqlx::query(
                "INSERT INTO tournament_platform_entrants (code, platform_user_id, name, anonymous, typed)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (code, platform_user_id) DO UPDATE SET
                    name = EXCLUDED.name, anonymous = EXCLUDED.anonymous, typed = EXCLUDED.typed",
            )
            .bind(code)
            .bind(&person.id)
            .bind(person.name.chars().take(100).collect::<String>())
            .bind(person.anonymous)
            .bind(&person.typed)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    // An event here with none to follow, and one there: they are linked.
    if found.state.problem.is_empty() {
        let slugs: Vec<String> = found.state.events.iter().map(|event| event.slug.clone()).collect();
        if let Err(e) = super::follow::link_alone(state, code, &slugs).await {
            tracing::warn!(code, "tournaments: linking its event: {}", e.message);
        }
    }
    // The staff's open pages read it again when their alerts or the events there changed.
    if row.platform_state.0 != found.state {
        super::changes::mark(state, code, true);
        tell_staff(state, code).await?;
    }
    // parry.gg: each typed code that is an account's here asks that account.
    if platform == PARRY {
        if let Some(people) = &found.people {
            let typed: Vec<&Person> =
                people.iter().filter(|p| !p.anonymous && typed_code(&p.typed).is_some()).collect();
            let codes: Vec<String> = typed.iter().flat_map(|p| typed_codes(&p.typed)).collect();
            let accounts: Vec<(Uuid, String)> =
                sqlx::query_as(
                    "SELECT uid, connect_code FROM users WHERE connect_code = ANY($1) AND tournament_seen_by(uid)",
                )
                .bind(&codes)
                .fetch_all(&state.pool)
                .await?;
            let by_code: HashMap<&str, Uuid> = accounts.iter().map(|(uid, code)| (code.as_str(), *uid)).collect();
            for person in &typed {
                if let Some(uid) = typed_account(&by_code, &person.typed) {
                    links::ask(state, uid, &person.id, &person.name, code).await?;
                }
            }
        }
    }
    Ok(())
}

/// Tells a tournament's staff that what its platform says changed
/// (`{"type": "tournament", "code", "event": 0, "change": "platform"}`): the launcher reads the tournament again.
async fn tell_staff(state: &AppState, code: &str) -> ApiResult<()> {
    let staff: Vec<(Uuid,)> =
        sqlx::query_as("SELECT uid FROM tournament_staff WHERE code = $1").bind(code).fetch_all(&state.pool).await?;
    let told = json!({"type": "tournament", "code": code, "event": 0, "change": "platform"}).to_string();
    for (uid,) in staff {
        state.social.notify(&uid.to_string(), told.clone());
    }
    Ok(())
}

/// An account linked start.gg: the open tournaments it owns that are played from there are read
/// now, in the background, not at the next minute's read (the organizer's alert goes with it).
pub fn read_owned(state: &AppState, uid: Uuid) {
    let state = state.clone();
    tokio::spawn(async move {
        let owned: Vec<(String,)> = match sqlx::query_as(
            "SELECT t.code FROM tournaments t JOIN tournament_staff s ON s.code = t.code
             WHERE s.uid = $1 AND s.role = 'owner' AND t.platform = $2 AND t.state = 'open'",
        )
        .bind(uid)
        .bind(STARTGG)
        .fetch_all(&state.pool)
        .await
        {
            Ok(owned) => owned,
            Err(e) => {
                tracing::warn!(%uid, "tournaments: the ones an organizer linked for: {e}");
                return;
            }
        };
        for (code,) in owned {
            if let Err(e) = read(&state, &code).await {
                tracing::warn!(code, "tournaments: reading its platform: {}", e.message);
            }
        }
    });
}

/// Reads every open tournament's platform, one after the other, once a minute.
pub async fn poller(state: AppState) {
    let mut every = tokio::time::interval(READ_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let due: Vec<(String,)> = match sqlx::query_as(
            "SELECT code FROM tournaments t WHERE platform IS NOT NULL AND state = 'open'
             AND EXISTS (SELECT 1 FROM tournament_events e WHERE e.code = t.code AND e.state <> 'complete')
             ORDER BY platform_read NULLS FIRST",
        )
        .fetch_all(&state.pool)
        .await
        {
            Ok(due) => due,
            Err(e) => {
                tracing::warn!("tournaments: the linked ones: {e}");
                continue;
            }
        };
        for (code,) in due {
            if let Err(e) = read(&state, &code).await {
                tracing::warn!(code, "tournaments: reading its platform: {}", e.message);
            }
        }
    }
}

/// What a person is to the launcher.
///
/// - `matched`: a TO said which account they are, for this tournament.
/// - `linked`: their user on the platform is linked to an account.
/// - `asked`: (parry.gg) the account whose code they typed has not answered yet.
/// - `declined`: (parry.gg) that account said it is not them.
/// - `conflict`: (parry.gg) that account is linked to another parry.gg user.
/// - `typo`: (parry.gg) what they typed is no account's code.
/// - `name`: added by name on the platform: nobody's account there.
/// - `unlinked`: nothing links them.
#[derive(sqlx::FromRow)]
struct EntrantRow {
    platform_user_id: String,
    name: String,
    anonymous: bool,
    typed: String,
    matched_uid: Option<Uuid>,
}

/// The tournament's `platform` for the view: null without one.
///
/// `{platform, ref, url, name, readAt, people: [{id, name, url, state, person?, typed?, asked?}],
///   unlinked, you?: {linked, entrant?, request?}, alerts?: [{kind, fix?}]}`.
///
/// `typed`, `asked` (the account a typed code asked), `alerts`, and the states `asked`, `declined`,
/// `conflict`, `typo` and `beta` (linked to an account outside the closed beta, which cannot play:
/// [`super::access`]; each `unlinked` to anyone else) are the staff's alone. `you`:
/// whether the caller has linked that platform, the person they are here, and the open request
/// to them that came from this tournament.
pub async fn view(state: &AppState, code: &str, viewer: Option<(Uuid, bool)>) -> ApiResult<Value> {
    let row = linked(state, code).await?;
    let Some(platform) = row.platform.as_deref() else { return Ok(Value::Null) };
    let pool = &state.pool;
    let is_staff = viewer.is_some_and(|(_, staff)| staff);
    let people: Vec<EntrantRow> = sqlx::query_as(
        "SELECT platform_user_id, name, anonymous, typed, matched_uid FROM tournament_platform_entrants
         WHERE code = $1 ORDER BY lower(name), platform_user_id",
    )
    .bind(code)
    .fetch_all(pool)
    .await?;
    let ids: Vec<&str> = people.iter().map(|p| p.platform_user_id.as_str()).collect();
    let links: Vec<(String, Uuid, bool)> = sqlx::query_as(
        "SELECT platform_user_id, uid, tournament_seen_by(uid) FROM platform_links
         WHERE platform = $1 AND platform_user_id = ANY($2)",
    )
    .bind(platform)
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let link_of: HashMap<&str, Uuid> = links.iter().map(|(id, uid, _)| (id.as_str(), *uid)).collect();
    // parry.gg: the account each typed code is, and where its request stands.
    let codes: Vec<String> = people.iter().flat_map(|p| typed_codes(&p.typed)).collect();
    let coded: Vec<(Uuid, String, bool)> = if platform == PARRY && !codes.is_empty() {
        sqlx::query_as(
            "SELECT uid, connect_code, tournament_seen_by(uid) FROM users WHERE connect_code = ANY($1)",
        )
        .bind(&codes)
        .fetch_all(pool)
        .await?
    } else {
        Vec::new()
    };
    let by_code: HashMap<&str, Uuid> = coded.iter().map(|(uid, code, _)| (code.as_str(), *uid)).collect();
    // The accounts tournaments are not there for yet (the closed beta): nobody here plays as them.
    let linked_outside = links.iter().filter(|(_, _, sees)| !sees).map(|(_, uid, _)| *uid);
    let coded_outside = coded.iter().filter(|(_, _, sees)| !sees).map(|(uid, _, _)| *uid);
    let outside: HashSet<Uuid> = linked_outside.chain(coded_outside).collect();
    let requests: Vec<(i64, Uuid, String, String)> = if platform == PARRY {
        sqlx::query_as(
            "SELECT id, uid, platform_user_id, state FROM platform_link_requests
             WHERE platform = $1 AND platform_user_id = ANY($2)",
        )
        .bind(PARRY)
        .bind(&ids)
        .fetch_all(pool)
        .await?
    } else {
        Vec::new()
    };
    // The accounts those codes are that have a parry.gg link already: to someone else, a conflict.
    let coded_uids: Vec<Uuid> = coded.iter().map(|(uid, _, _)| *uid).collect();
    let taken: Vec<(Uuid, String)> = if coded_uids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as("SELECT uid, platform_user_id FROM platform_links WHERE platform = $1 AND uid = ANY($2)")
            .bind(PARRY)
            .bind(&coded_uids)
            .fetch_all(pool)
            .await?
    };
    let taken: HashMap<Uuid, &str> = taken.iter().map(|(uid, user)| (*uid, user.as_str())).collect();
    let request_of: HashMap<(&str, Uuid), (i64, &str)> =
        requests.iter().map(|(id, uid, user, state)| ((user.as_str(), *uid), (*id, state.as_str()))).collect();
    // Everyone named below.
    let mut uids: HashSet<Uuid> = people.iter().filter_map(|p| p.matched_uid).collect();
    uids.extend(link_of.values());
    uids.extend(by_code.values());
    let uids: Vec<Uuid> = uids.into_iter().collect();
    let accounts: Vec<(Uuid, String, Option<String>)> =
        sqlx::query_as("SELECT uid, display_name, connect_code FROM users WHERE uid = ANY($1)")
            .bind(&uids)
            .fetch_all(pool)
            .await?;
    let tags = crate::profile::name_tags(pool, &uids).await?;
    let person = |uid: Uuid| {
        accounts
            .iter()
            .find(|(id, _, _)| *id == uid)
            .map(|(uid, name, code)| person_json(*uid, name, code.as_ref(), &tags))
    };
    let mut unlinked = 0;
    let (mut your_entrant, mut your_request) = (None, None);
    let listed: Vec<Value> = people
        .iter()
        .map(|p| {
            let id = p.platform_user_id.as_str();
            let typed_account = typed_account(&by_code, &p.typed);
            let request = typed_account.and_then(|uid| request_of.get(&(id, uid)).copied());
            let (state, account) = match (p.matched_uid, link_of.get(id)) {
                (Some(uid), _) => ("matched", Some(uid)),
                (None, Some(uid)) if outside.contains(uid) => ("beta", None),
                (None, Some(&uid)) => ("linked", Some(uid)),
                _ if p.anonymous => ("name", None),
                _ if platform != PARRY => ("unlinked", None),
                _ if p.typed.is_empty() => ("unlinked", None),
                _ => match (typed_account, request) {
                    (None, _) => ("typo", None),
                    (Some(uid), None) if outside.contains(&uid) => ("beta", None),
                    (Some(uid), _) if taken.get(&uid).is_some_and(|user| *user != id) => ("conflict", None),
                    (Some(_), Some((_, "open"))) => ("asked", None),
                    (Some(_), Some((_, _))) => ("declined", None),
                    (Some(_), None) => ("conflict", None),
                },
            };
            if account.is_none() {
                unlinked += 1;
            }
            // Why someone is not linked (what they typed, whom it asked, who said no) is the staff's
            // to read: to anyone else they are not linked.
            let state = if is_staff || account.is_some() || state == "name" { state } else { "unlinked" };
            if let Some((you, _)) = viewer {
                if account == Some(you) {
                    your_entrant = Some(id.to_string());
                }
                if let (Some(uid), Some((request, "open"))) = (typed_account, request) {
                    if uid == you && !taken.contains_key(&you) {
                        your_request = Some(request);
                    }
                }
            }
            let mut entry = json!({"id": id, "name": p.name, "url": person_url(platform, id), "state": state});
            if let Some(found) = account.and_then(person) {
                entry["person"] = found;
            }
            if is_staff {
                if !p.typed.is_empty() {
                    entry["typed"] = json!(p.typed);
                }
                if let (None, Some(asked)) = (account, typed_account.and_then(person)) {
                    entry["asked"] = asked;
                }
            }
            entry
        })
        .collect();
    let found = &row.platform_state.0;
    let mut out = json!({
        "platform": platform,
        "ref": row.platform_ref,
        "url": url_of(platform, &row.platform_ref),
        "name": found.name,
        "readAt": row.platform_read,
        "people": listed,
        "unlinked": unlinked,
    });
    if let Some((you, _)) = viewer {
        let has: Option<(String,)> =
            sqlx::query_as("SELECT platform_user_id FROM platform_links WHERE uid = $1 AND platform = $2")
                .bind(you)
                .bind(platform)
                .fetch_optional(pool)
                .await?;
        out["you"] = json!({"linked": has.is_some(), "entrant": your_entrant, "request": your_request});
    }
    if is_staff {
        out["alerts"] = json!(alerts(platform, found, row.platform_read.is_some()));
        // Its events there, which an event here can be played from (`PUT .../events/<n>/platform`).
        out["events"] = json!(found.events);
    }
    Ok(out)
}

/// What the staff still have to set up, most pressing first. `fix`: [`fix`] can do it for them.
fn alerts(platform: &str, found: &ReadState, read: bool) -> Vec<Value> {
    let mut alerts = Vec::new();
    if !read {
        return alerts;
    }
    match found.problem.as_str() {
        "" => {}
        // Hidden on parry.gg and the bot not in it reads as missing: adding the bot is the cure.
        "missing" if platform == PARRY => alerts.push(json!({"kind": "bot"})),
        kind => alerts.push(json!({ "kind": kind })),
    }
    if !found.problem.is_empty() {
        return alerts;
    }
    if platform == PARRY {
        let manages = matches!(found.bot.as_str(), "admin" | "manager");
        if !manages {
            alerts.push(json!({"kind": "bot"}));
        }
        if found.question.is_empty() {
            alerts.push(json!({"kind": "question", "fix": manages}));
        }
    } else if !found.token {
        alerts.push(json!({"kind": "token"}));
    }
    alerts
}

/// Each listed tournament's platform, for the list: `code -> platform`.
pub async fn of_all(state: &AppState, codes: &[String]) -> ApiResult<HashMap<String, String>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT code, platform FROM tournaments WHERE code = ANY($1) AND platform IS NOT NULL")
            .bind(codes)
            .fetch_all(&state.pool)
            .await?;
    Ok(rows.into_iter().collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlatformReq {
    /// `startgg`, `parry`, or null: the tournament is Brawl Online's alone again.
    pub platform: Option<String>,
    /// The tournament's address there, or its name in it.
    #[serde(default)]
    pub address: String,
}

/// `PUT /v1/tournaments/<code>/platform {platform, address}`: which tournament on start.gg or
/// parry.gg this one is played from; its admins. Reads it at once. 400 `invalid` for a platform
/// or an address this cannot read.
pub async fn set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<PlatformReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let now = linked(&state, &code).await?;
    let wanted = match req.platform.as_deref() {
        None => None,
        Some(platform @ (STARTGG | PARRY)) => Some((
            platform,
            slug_of(platform, &req.address)
                .ok_or_else(|| ApiError::bad_request("invalid", "That is not a tournament's address there."))?,
        )),
        Some(_) => return Err(ApiError::bad_request("invalid", "A tournament is on start.gg or on parry.gg.")),
    };
    let same = match &wanted {
        Some((platform, slug)) => now.platform.as_deref() == Some(*platform) && now.platform_ref == *slug,
        None => now.platform.is_none(),
    };
    if !same {
        let mut tx = state.pool.begin().await?;
        sqlx::query(
            "UPDATE tournaments SET platform = $2, platform_ref = $3, platform_id = '', platform_state = '{}',
                    platform_read = NULL, updated_at = now() WHERE code = $1",
        )
        .bind(&code)
        .bind(wanted.as_ref().map(|(platform, _)| *platform))
        .bind(wanted.as_ref().map(|(_, slug)| slug.as_str()).unwrap_or_default())
        .execute(&mut *tx)
        .await?;
        // Another tournament's people are not this one's.
        sqlx::query("DELETE FROM tournament_platform_entrants WHERE code = $1").bind(&code).execute(&mut *tx).await?;
        tx.commit().await?;
        tracing::info!(code, by = %user.uid, platform = ?wanted.as_ref().map(|w| w.0), "tournament's platform set");
    }
    if wanted.is_some() {
        read(&state, &code).await?;
    }
    super::answer(&state, &code, Some(&user)).await
}

/// `POST /v1/tournaments/<code>/platform/check`: reads the platform now (someone just signed up
/// there and does not want to wait a minute), with its linked events, at most once in ten seconds
/// for the tournament.
pub async fn check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = current_user(&state, &headers).await?;
    let tour = super::fetch(&state.pool, &code).await?;
    super::visible(&state, &tour, Some(&user)).await?;
    let row = linked(&state, &code).await?;
    let fresh = row.platform_read.is_some_and(|at| Utc::now() - at < chrono::Duration::seconds(CHECK_SECONDS));
    if row.platform.is_some() && !fresh {
        read(&state, &code).await?;
        // Its linked events too: someone entered there, the bracket was started there.
        let events: Vec<(i16,)> =
            sqlx::query_as("SELECT event FROM tournament_events WHERE code = $1 AND platform IS NOT NULL ORDER BY event")
                .bind(&code)
                .fetch_all(&state.pool)
                .await?;
        for (event,) in events {
            super::follow::follow(&state, &code, event).await?;
        }
    }
    super::answer(&state, &code, Some(&user)).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchReq {
    /// The person on the platform ([`view`]'s `people[].id`).
    pub id: String,
    /// The account they are, for this tournament: a uid or a connect code. Null takes it back.
    pub player: Option<String>,
}

/// `PUT /v1/tournaments/<code>/platform/match {id, player}`: a TO says which account someone is,
/// for this tournament only, whatever is linked; its mods. 404 `no_entrant`, `no_player`; 409
/// `taken` when that account is already someone else in this tournament (by a match or by its
/// own link): an account is one person in a tournament.
pub async fn match_(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<MatchReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Mod).await?;
    let uid = match req.player.as_deref() {
        Some(typed) => Some(super::player_named(&state.pool, typed).await?.uid),
        None => None,
    };
    if let Some(uid) = uid {
        super::access::needs_beta(&state.pool, uid).await?;
        let row = linked(&state, &code).await?;
        let other: Option<(String,)> = sqlx::query_as(
            "SELECT e.platform_user_id FROM tournament_platform_entrants e
             LEFT JOIN platform_links l ON l.platform = $4 AND l.platform_user_id = e.platform_user_id
             WHERE e.code = $1 AND e.platform_user_id <> $2
               AND (e.matched_uid = $3 OR (e.matched_uid IS NULL AND l.uid = $3))
             LIMIT 1",
        )
        .bind(&code)
        .bind(&req.id)
        .bind(uid)
        .bind(row.platform.as_deref().unwrap_or_default())
        .fetch_optional(&state.pool)
        .await?;
        if other.is_some() {
            return Err(ApiError::conflict("taken", "That player is already someone else in this tournament."));
        }
    }
    let changed = sqlx::query(
        "UPDATE tournament_platform_entrants SET matched_uid = $3 WHERE code = $1 AND platform_user_id = $2",
    )
    .bind(&code)
    .bind(&req.id)
    .bind(uid)
    .execute(&state.pool)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(super::no_entrant());
    }
    tracing::info!(code, by = %user.uid, person = %req.id, account = ?uid, "tournament's person matched by hand");
    // A linked event's entrant plays as that account from now on.
    super::follow::resync(&state, &code).await?;
    super::answer(&state, &code, Some(&user)).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixReq {
    /// `question`: add the connect code question to the parry.gg sign-up.
    pub what: String,
}

/// `POST /v1/tournaments/<code>/platform/fix {what}`: does for the staff what an alert asks for,
/// where the platform lets the Brawl Online account do it; its admins. 409 `cannot` otherwise.
pub async fn fix(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<FixReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = staff(&state, &headers, &code, Role::Admin).await?;
    let row = linked(&state, &code).await?;
    let cannot = || ApiError::conflict("cannot", "That cannot be done from here.");
    match (req.what.as_str(), row.platform.as_deref(), state.cfg.parry.key()) {
        ("question", Some(PARRY), Some(key)) if !row.platform_id.is_empty() => {
            let client = parry::Client::new(&state.cfg.parry.parry_url, Some(key));
            client.add_text_question(&row.platform_id, QUESTION_LABEL).await.map_err(|e| {
                tracing::warn!(code, "parry.gg: adding the question: {e}");
                ApiError::new(StatusCode::BAD_GATEWAY, "platform", "parry.gg did not take it. Try again later.")
            })?;
            tracing::info!(code, by = %user.uid, "parry.gg: the connect code question was added");
        }
        _ => return Err(cannot()),
    }
    read(&state, &code).await?;
    super::answer(&state, &code, Some(&user)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_typed_loosely_is_the_code() {
        for typed in
            ["sara#694", "SARA 694", "sara-694", "sara694", " Sara#694 ", "ＳＡＲＡ＃６９４", "sara_694", "sara # 694"]
        {
            assert_eq!(typed_code(typed).as_deref(), Some("SARA#694"), "{typed}");
        }
        assert_eq!(typed_code("ab#1").as_deref(), Some("AB#1"));
        // Zeros in front: the code as it is written, and as it was typed (a code made by hand).
        assert_eq!(typed_code("sara 001").as_deref(), Some("SARA#1"));
        assert_eq!(typed_codes("sara 001"), ["SARA#1", "SARA#001"]);
        assert_eq!(typed_codes("ＳＡＲＡ＃６９４"), ["SARA#694"]);
        assert_eq!(typed_codes("sara#00001"), ["SARA#1"], "longer than a code can be");
        assert!(typed_codes("sarah").is_empty());
        // No code: a name, a number alone, letters after the number, a prefix too long.
        for typed in ["", "sarah", "694", "#694", "sara#694x", "sarah694", "sara#", "sara#70000", "11"] {
            assert_eq!(typed_code(typed), None, "{typed}");
        }
    }

    #[test]
    fn a_tournaments_name_in_its_address() {
        for address in [
            "https://parry.gg/test-01a1f586",
            "parry.gg/test-01a1f586/p-singles/main/bracket",
            "https://www.parry.gg/test-01a1f586?tab=attendees",
            "test-01a1f586",
        ] {
            assert_eq!(slug_of(PARRY, address).as_deref(), Some("test-01a1f586"), "{address}");
        }
        for address in [
            "https://www.start.gg/tournament/catfight-1-brawl-online/event/project-singles",
            "start.gg/tournament/catfight-1-brawl-online",
            "tournament/catfight-1-brawl-online/details",
            "catfight-1-brawl-online",
        ] {
            assert_eq!(slug_of(STARTGG, address).as_deref(), Some("catfight-1-brawl-online"), "{address}");
        }
        assert_eq!(slug_of(PARRY, ""), None);
        assert_eq!(slug_of(PARRY, "https://parry.gg/"), None);
        assert_eq!(slug_of(STARTGG, "a b"), None);
        assert_eq!(url_of(PARRY, "x"), "https://parry.gg/x");
        assert_eq!(url_of(STARTGG, "x"), "https://www.start.gg/tournament/x");
    }

    #[test]
    fn what_the_staff_are_told() {
        let kinds = |platform: &str, found: &ReadState| -> Vec<String> {
            alerts(platform, found, true).iter().map(|a| a["kind"].as_str().unwrap().to_string()).collect()
        };
        let fine = ReadState { bot: "manager".into(), question: "q".into(), ..Default::default() };
        assert!(kinds(PARRY, &fine).is_empty());
        // Nothing before the first read.
        assert!(alerts(PARRY, &ReadState::default(), false).is_empty());
        // A reporter cannot read the sign-ups, and cannot add the question.
        let reporter = ReadState { bot: "reporter".into(), ..Default::default() };
        assert_eq!(kinds(PARRY, &reporter), ["bot", "question"]);
        assert_eq!(alerts(PARRY, &reporter, true)[1]["fix"], false);
        let no_question = ReadState { bot: "admin".into(), ..Default::default() };
        assert_eq!(alerts(PARRY, &no_question, true), vec![json!({"kind": "question", "fix": true})]);
        // A hidden tournament the bot is not in cannot be seen at all.
        let hidden = ReadState { problem: "missing".into(), ..Default::default() };
        assert_eq!(kinds(PARRY, &hidden), ["bot"]);
        assert_eq!(kinds(STARTGG, &hidden), ["missing"]);
        assert_eq!(kinds(PARRY, &ReadState { problem: "key".into(), ..Default::default() }), ["key"]);
        assert_eq!(kinds(STARTGG, &ReadState::default()), ["token"]);
        assert!(kinds(STARTGG, &ReadState { token: true, ..Default::default() }).is_empty());
    }
}
