//! A tournament's chat (`docs/design/tournaments.md` §17).
//!
//! Three kinds of chat ([`Chat`]), all relayed and stored by accounts (no padlock: a room of up to
//! a thousand, and a thread several staff read, are past what pairwise encryption does), all kept
//! for a year:
//!
//! - **The tournament's room.** Anyone reads it; its entrants, its staff and admin accounts post.
//!   Staff pin lines to its top (announcements) and remove lines.
//! - **A player's thread with the staff**: one player on one side, every member of the
//!   tournament's staff on the other, as one group chat. Admin accounts read every tournament's.
//!   A line can name the set it is about.
//! - **A set's chat**: the players of its two sides (all four of a doubles set) and the
//!   tournament's staff. It is the set's: whoever plays in it reads it, from when its sides are
//!   known.
//!
//! A new line is told on the social streams of who is concerned and connected
//! (`{"type": "tournament", "code", "change": "chat", "chat", "thread", "message"}`, `chat` being
//! [`Chat::key`]): the room's to the tournament's entrants and staff, a thread's to its player and
//! the staff, a set's to its players and the staff. A line taken down is told to the same
//! (`"removed"`, its id, in place of `message`). Everyone else reads the room when they look at
//! it. A muted account's lines (`pp-admin mute`, a shadowban) are kept for the author alone and
//! told to nobody. Every line goes through the name filter first, as the global chat's do
//! ([`crate::global_chat`]). Partners talk in their ordinary DM.
//!
//! What an account has read of each chat is kept here ([`mark_read`]), and [`unread`] says what
//! waits for it over all its tournaments: the launcher's tabs outside the tournament's page.

use axum::extract::Query;

use super::*;
use crate::global_chat::{screen, Screen};

/// One of a tournament's chats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chat {
    /// The tournament's room.
    Room,
    /// A player's thread with the staff.
    Thread(Uuid),
    /// A set's: its event and its id.
    Set(i16, i32),
}

/// The lines of the chat bound as `$2`, `$3` and `$4` ([`Chat::parts`]), of the tournament `$1`.
/// (A thread's line may name a set too: the one it is about.)
fn lines_of(chat: Chat) -> &'static str {
    match chat {
        Chat::Room => {
            "m.code = $1 AND $2::uuid IS NULL AND $3::smallint IS NULL AND $4::integer IS NULL
             AND m.thread IS NULL AND m.set_id IS NULL"
        }
        Chat::Thread(_) => "m.code = $1 AND m.thread = $2 AND $3::smallint IS NULL AND $4::integer IS NULL",
        Chat::Set(..) => {
            "m.code = $1 AND $2::uuid IS NULL AND m.thread IS NULL AND m.event = $3 AND m.set_id = $4"
        }
    }
}

impl Chat {
    /// Its name in the API and in `tournament_chat_reads`: `room`, `@<uid>`, `<event>/<set>`.
    pub fn key(self) -> String {
        match self {
            Chat::Room => "room".into(),
            Chat::Thread(uid) => format!("@{uid}"),
            Chat::Set(event, set) => format!("{event}/{set}"),
        }
    }

    pub fn parse(key: &str) -> Option<Chat> {
        if key == "room" {
            return Some(Chat::Room);
        }
        if let Some(uid) = key.strip_prefix('@') {
            return Uuid::parse_str(uid).ok().map(Chat::Thread);
        }
        let (event, set) = key.split_once('/')?;
        Some(Chat::Set(event.parse().ok()?, set.parse().ok()?))
    }

    fn parts(self) -> (Option<Uuid>, Option<i16>, Option<i32>) {
        match self {
            Chat::Room => (None, None, None),
            Chat::Thread(uid) => (Some(uid), None, None),
            Chat::Set(event, set) => (None, Some(event), Some(set)),
        }
    }
}

/// Code points in a line of the room, as the game's and the spectators' chat.
pub const ROOM_TEXT: usize = 100;
/// And of a thread with the staff or a set's chat, where a player explains what happened.
pub const THREAD_TEXT: usize = 300;
/// Lines in one page.
pub const PAGE: i64 = 50;
/// Pinned lines of a room.
pub const MAX_PINNED: i64 = 5;
/// How long lines are kept.
pub const KEPT_DAYS: i32 = 365;

#[derive(sqlx::FromRow)]
struct Line {
    id: i64,
    thread: Option<Uuid>,
    from_uid: Uuid,
    display_name: String,
    connect_code: Option<String>,
    role: Option<String>,
    body: String,
    event: Option<i16>,
    set_id: Option<i32>,
    pinned: bool,
    created_at: DateTime<Utc>,
}

/// `m` is the message, `u` its author, `s` the author's place on the tournament's staff.
const LINE: &str = "m.id, m.thread, m.from_uid, u.display_name, u.connect_code, s.role, m.body, m.event, m.set_id,
    m.pinned, m.created_at";
const FROM: &str = "FROM tournament_messages m JOIN users u ON u.uid = m.from_uid
    LEFT JOIN tournament_staff s ON s.code = m.code AND s.uid = m.from_uid";

fn line_json(line: &Line) -> Value {
    json!({
        "id": line.id,
        "from": {
            "uid": line.from_uid,
            "displayName": line.display_name,
            "connectCode": line.connect_code,
            // Their level on the tournament's staff, for the line's look.
            "role": line.role,
        },
        "text": line.body,
        "at": line.created_at,
        "pinned": line.pinned,
        "event": line.event,
        "set": line.set_id,
    })
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    /// Lines older than this id; the newest without it.
    pub before: Option<i64>,
}

/// A page of a thread, oldest first: the lines everyone sees and the caller's own muted ones.
async fn page(
    pool: &PgPool,
    code: &str,
    chat: Chat,
    before: Option<i64>,
    viewer: Option<Uuid>,
) -> ApiResult<Vec<Value>> {
    let (thread, event, set) = chat.parts();
    let mut lines: Vec<Line> = sqlx::query_as(&format!(
        "SELECT {LINE} {FROM}
         WHERE {} AND ($5::bigint IS NULL OR m.id < $5) AND (NOT m.muted OR m.from_uid = $6)
         ORDER BY m.id DESC LIMIT {PAGE}",
        lines_of(chat)
    ))
    .bind(code)
    .bind(thread)
    .bind(event)
    .bind(set)
    .bind(before)
    .bind(viewer)
    .fetch_all(pool)
    .await?;
    lines.reverse();
    Ok(lines.iter().map(line_json).collect())
}

/// Whether the account is entered in one of the tournament's events.
async fn entrant(pool: &PgPool, code: &str, uid: Uuid) -> ApiResult<bool> {
    let (entered,): (bool,) =
        sqlx::query_as("SELECT EXISTS (SELECT 1 FROM tournament_entry_members WHERE code = $1 AND uid = $2)")
            .bind(code)
            .bind(uid)
            .fetch_one(pool)
            .await?;
    Ok(entered)
}

fn limit_chat(state: &AppState, user: &UserRow) -> ApiResult<()> {
    limit(state, |l, now| l.tournament_chat.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("You're sending messages too fast. Try again in {} s.", wait.as_secs().max(1)))
    })
}

fn clean(text: &str, max: usize) -> ApiResult<String> {
    common::chat::clean_text(text.as_bytes(), max).ok_or_else(|| ApiError::bad_request("invalid", "Nothing to send."))
}

/// Who hears a chat's lines as they are said, the connected of them. The room's: whoever has the
/// tournament's page open too.
async fn listeners(state: &AppState, code: &str, chat: Chat) -> ApiResult<Vec<Uuid>> {
    let mut uids = staff_of(&state.pool, code).await?;
    match chat {
        Chat::Room => uids.extend(entrants(&state.pool, code, None).await?),
        Chat::Thread(uid) => uids.push(uid),
        Chat::Set(event, set) => uids.extend(set_players(&state.pool, code, event, set).await?),
    }
    let mut uids = state.social.connected(&uids);
    if chat == Chat::Room {
        uids.extend(state.social.tournament_watchers(code));
    }
    uids.sort_unstable();
    uids.dedup();
    Ok(uids)
}

/// The filter's row in the audit log (`pp-admin user slur-log`), as the global chat's.
async fn audit_flag(pool: &PgPool, author: Uuid, code: &str, chat: Chat, text: &str, rule: i64, late: bool) {
    let detail =
        json!({"reason": "slur", "from": text, "tournament": code, "chat": chat.key(), "rule": rule, "late": late});
    if let Err(e) =
        crate::store::audit(pool, "slur-filter", "chat.filtered", Some(&author.to_string()), detail).await
    {
        tracing::error!("audit of a filtered tournament line failed: {e}");
    }
}

/// Tells everyone who hears a chat that one of its lines is gone.
async fn tell_removed(state: &AppState, code: &str, chat: Chat, id: i64) -> ApiResult<()> {
    let told =
        json!({"type": "tournament", "code": code, "change": "chat", "chat": chat.key(), "removed": id}).to_string();
    for uid in listeners(state, code, chat).await? {
        state.social.notify(&uid.to_string(), told.clone());
    }
    Ok(())
}

/// Stores a line and tells who hears the chat, unless its author is muted. A line the name filter
/// flags goes nowhere (422 `filtered`); one it flags too late to wait for is taken down again.
/// `about`: the set a thread's line is about.
async fn post(
    state: &AppState,
    code: &str,
    chat: Chat,
    author: &UserRow,
    body: String,
    about: Option<(i16, i32)>,
) -> ApiResult<Value> {
    let muted = author.chat_muted_at.is_some();
    let screened = if author.is_admin() { Screen::Clean } else { screen(state, &body).await };
    if let Screen::Flagged(rule) = screened {
        audit_flag(&state.pool, author.uid, code, chat, &body, rule, false).await;
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "filtered", "Message not sent."));
    }
    let (thread, event, set) = chat.parts();
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO tournament_messages (code, thread, from_uid, body, event, set_id, muted)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(code)
    .bind(thread)
    .bind(author.uid)
    .bind(&body)
    .bind(event.or(about.map(|(event, _)| event)))
    .bind(set.or(about.map(|(_, set)| set)))
    .bind(muted)
    .fetch_one(&state.pool)
    .await?;
    // Whoever writes in a chat has read it.
    put_read(&state.pool, author.uid, code, chat, id).await?;
    let line: Line =
        sqlx::query_as(&format!("SELECT {LINE} {FROM} WHERE m.id = $1")).bind(id).fetch_one(&state.pool).await?;
    let message = line_json(&line);
    if !muted {
        let told = json!({
            "type": "tournament", "code": code, "change": "chat", "chat": chat.key(), "thread": thread,
            "message": message,
        })
        .to_string();
        for uid in listeners(state, code, chat).await? {
            if uid != author.uid {
                state.social.notify(&uid.to_string(), told.clone());
            }
        }
    }
    if let Screen::Late(check) = screened {
        let (state, code, author) = (state.clone(), code.to_string(), author.uid);
        tokio::spawn(async move {
            let Ok(Ok(Some(rule))) = check.await else { return };
            audit_flag(&state.pool, author, &code, chat, &body, rule, true).await;
            let gone = sqlx::query("DELETE FROM tournament_messages WHERE id = $1").bind(id).execute(&state.pool).await;
            if let Err(e) = gone {
                tracing::error!(line = id, "taking down a filtered tournament line failed: {e}");
            }
            if let Err(e) = tell_removed(&state, &code, chat, id).await {
                tracing::error!(line = id, "telling of a filtered tournament line failed: {e:?}");
            }
        });
    }
    Ok(message)
}

async fn staff_of(pool: &PgPool, code: &str) -> ApiResult<Vec<Uuid>> {
    let staff: Vec<(Uuid,)> =
        sqlx::query_as("SELECT uid FROM tournament_staff WHERE code = $1").bind(code).fetch_all(pool).await?;
    Ok(staff.into_iter().map(|(uid,)| uid).collect())
}

// ---------------------------------------------------------------- the tournament's room

/// `GET /v1/tournaments/<code>/chat?before=<id>`: a page of the tournament's room, oldest first,
/// and its pinned lines. For anyone (a draft's: its staff); without a session, limited per client IP.
pub async fn room(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    let viewer = viewer(&state, &headers).await?;
    if viewer.is_none() {
        limit_ip(&state, &headers, peer)?;
    }
    let code = code_of(&code)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(&state, &tour, viewer.as_ref()).await?;
    let uid = viewer.as_ref().map(|u| u.uid);
    let pinned: Vec<Line> = sqlx::query_as(&format!(
        "SELECT {LINE} {FROM}
         WHERE m.code = $1 AND m.thread IS NULL AND m.set_id IS NULL AND m.pinned AND NOT m.muted ORDER BY m.id"
    ))
    .bind(&code)
    .fetch_all(&state.pool)
    .await?;
    let mut answer = json!({
        "messages": page(&state.pool, &code, Chat::Room, query.before, uid).await?,
        "pinned": pinned.iter().map(line_json).collect::<Vec<_>>(),
    });
    if let Some(uid) = uid {
        answer["read"] = json!(read_of(&state.pool, uid, &code, Chat::Room).await?);
    }
    Ok(Json(answer))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    pub text: String,
    /// A thread with the staff: the event and the set the line is about.
    pub event: Option<i16>,
    pub set: Option<i32>,
}

/// `POST /v1/tournaments/<code>/chat {text}`: a line in the tournament's room, from one of its
/// entrants, its staff or an admin account (403 `not_entered`). At most [`ROOM_TEXT`] code points,
/// cleaned as every chat line is; 429 over [`common::ratelimit::TOURNAMENT_CHAT_WINDOWS`].
pub async fn say(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<Say>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(&state, &tour, Some(&user)).await?;
    let on_staff = role_of(&state.pool, &code, &user).await?.is_some();
    if !on_staff && !entrant(&state.pool, &code, user.uid).await? {
        return Err(ApiError::forbidden("not_entered", "Only the tournament's entrants and staff write here."));
    }
    let body = clean(&req.text, ROOM_TEXT)?;
    limit_chat(&state, &user)?;
    let message = post(&state, &code, Chat::Room, &user, body, None).await?;
    Ok((StatusCode::CREATED, Json(message)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinReq {
    pub pinned: bool,
}

/// `PUT /v1/tournaments/<code>/chat/<id> {pinned}`: the tournament's staff pin a line of its room
/// to the top (an announcement), [`MAX_PINNED`] at most (409 `full`), or take it down.
pub async fn pin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, id)): Path<(String, i64)>,
    Json(req): Json<PinReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    staff(&state, &headers, &code, Role::Mod).await?;
    if req.pinned {
        let (pinned,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM tournament_messages
             WHERE code = $1 AND thread IS NULL AND set_id IS NULL AND pinned AND id <> $2",
        )
        .bind(&code)
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        if pinned >= MAX_PINNED {
            return Err(ApiError::conflict("full", "Five lines are pinned already."));
        }
    }
    let changed = sqlx::query(
        "UPDATE tournament_messages SET pinned = $3
         WHERE code = $1 AND id = $2 AND thread IS NULL AND set_id IS NULL",
    )
    .bind(&code)
    .bind(id)
    .bind(req.pinned)
    .execute(&state.pool)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({"id": id, "pinned": req.pinned})))
}

/// `DELETE /v1/tournaments/<code>/chat/<id>`: a line goes, from whichever of the tournament's
/// chats it is in: its author's own, or any by the tournament's staff.
pub async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, id)): Path<(String, i64)>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    fetch(&state.pool, &code).await?;
    let on_staff = role_of(&state.pool, &code, &user).await?.is_some();
    let gone: Option<(Option<Uuid>, Option<i16>, Option<i32>)> = sqlx::query_as(
        "DELETE FROM tournament_messages WHERE code = $1 AND id = $2 AND (from_uid = $3 OR $4)
         RETURNING thread, event, set_id",
    )
    .bind(&code)
    .bind(id)
    .bind(user.uid)
    .bind(on_staff)
    .fetch_optional(&state.pool)
    .await?;
    let chat = match gone.ok_or_else(ApiError::not_found)? {
        (Some(uid), _, _) => Chat::Thread(uid),
        (None, Some(event), Some(set)) => Chat::Set(event, set),
        _ => Chat::Room,
    };
    tell_removed(&state, &code, chat, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- threads with the staff

/// `GET /v1/tournaments/<code>/threads`: the tournament's staff (and admin accounts) see the
/// players who have a thread with them, the one written in last first, each with its last line.
pub async fn threads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    staff(&state, &headers, &code, Role::Mod).await?;
    let last: Vec<Line> = sqlx::query_as(&format!(
        "SELECT {LINE} {FROM}
         WHERE m.id IN (SELECT max(id) FROM tournament_messages
                        WHERE code = $1 AND thread IS NOT NULL AND NOT muted GROUP BY thread)
         ORDER BY m.id DESC"
    ))
    .bind(&code)
    .fetch_all(&state.pool)
    .await?;
    let players: Vec<Uuid> = last.iter().filter_map(|line| line.thread).collect();
    let names: Vec<(Uuid, String, Option<String>)> =
        sqlx::query_as("SELECT uid, display_name, connect_code FROM users WHERE uid = ANY($1)")
            .bind(&players)
            .fetch_all(&state.pool)
            .await?;
    let threads: Vec<Value> = last
        .iter()
        .map(|line| {
            let who = names.iter().find(|(uid, _, _)| Some(*uid) == line.thread);
            json!({
                "uid": line.thread,
                "displayName": who.map(|(_, name, _)| name),
                "connectCode": who.and_then(|(_, _, code)| code.as_ref()),
                "last": line_json(line),
            })
        })
        .collect();
    Ok(Json(json!({ "threads": threads })))
}

/// The caller's side of a player's thread: the player themselves, or the tournament's staff (an
/// admin account is on every tournament's). 403 `not_yours` for anyone else.
async fn thread_side(state: &AppState, code: &str, user: &UserRow, player_uid: Uuid) -> ApiResult<bool> {
    let on_staff = role_of(&state.pool, code, user).await?.is_some();
    if !on_staff && user.uid != player_uid {
        return Err(ApiError::forbidden("not_yours", "That isn't your thread."));
    }
    Ok(on_staff)
}

/// `GET /v1/tournaments/<code>/threads/<uid>?before=<id>`: a page of a player's thread with the
/// staff, oldest first, for that player and for the staff.
pub async fn thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, uid)): Path<(String, String)>,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    let uid = uid_of(&uid)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(&state, &tour, Some(&user)).await?;
    thread_side(&state, &code, &user, uid).await?;
    let chat = Chat::Thread(uid);
    Ok(Json(json!({
        "messages": page(&state.pool, &code, chat, query.before, Some(user.uid)).await?,
        "read": read_of(&state.pool, user.uid, &code, chat).await?,
    })))
}

/// `POST /v1/tournaments/<code>/threads/<uid> {text, event?, set?}`: a line in a player's thread
/// with the staff, from that player (any account that plays online: someone asking before they
/// enter too) or from the staff. At most [`THREAD_TEXT`] code points; `event` and `set` name the
/// set it is about. The player and the staff are told. Admin accounts read every tournament's
/// threads (decision 31), which is who reads them when a tournament has no staff left.
pub async fn say_to_staff(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, uid)): Path<(String, String)>,
    Json(req): Json<Say>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    let uid = uid_of(&uid)?;
    let tour = fetch(&state.pool, &code).await?;
    visible(&state, &tour, Some(&user)).await?;
    let on_staff = thread_side(&state, &code, &user, uid).await?;
    if user.connect_code.is_none() {
        return Err(ApiError::forbidden("no_code", "Pick a connect code first."));
    }
    if on_staff && user.uid != uid {
        // Staff write to a player who is there to read it.
        player(&state.pool, uid).await?;
    }
    let about = match (req.event, req.set) {
        (Some(event), Some(set)) => {
            fetch_event(&state.pool, &code, event).await?;
            Some((event, set))
        }
        (None, None) => None,
        _ => return Err(ApiError::bad_request("invalid", "A set is named with its event.")),
    };
    let body = clean(&req.text, THREAD_TEXT)?;
    limit_chat(&state, &user)?;
    let message = post(&state, &code, Chat::Thread(uid), &user, body, about).await?;
    Ok((StatusCode::CREATED, Json(message)))
}

// ---------------------------------------------------------------- a set's chat

/// The players of a set's sides, as far as they are known, by the event's run.
async fn players_of(pool: &PgPool, code: &str, event: i16, run: &Run) -> ApiResult<HashMap<SetId, Vec<Uuid>>> {
    let mut tx = pool.begin().await?;
    let seats = Seats::load(&mut tx, code, event).await?;
    let bracket = run.bracket();
    Ok(bracket
        .sets()
        .iter()
        .map(|set| {
            let sides = (0..2).filter_map(|slot| bracket.player(set.id, slot));
            (set.id, sides.filter_map(|seed| seats.members.get(&seed)).flatten().copied().collect())
        })
        .collect())
}

/// The players of one set: 404 `no_set` when the event has no such set (or has not started).
async fn set_players(pool: &PgPool, code: &str, event: i16, set: i32) -> ApiResult<Vec<Uuid>> {
    let no_set = || ApiError::new(StatusCode::NOT_FOUND, "no_set", "The event has no such set.");
    let run = fetch_event(pool, code, event).await?.run()?.ok_or_else(no_set)?;
    let mut players = players_of(pool, code, event, &run).await?;
    SetId::try_from(set).ok().and_then(|set| players.remove(&set)).ok_or_else(no_set)
}

/// The caller of a set's chat: one of its players, or the tournament's staff. 403 `not_yours` for
/// anyone else.
async fn set_side(state: &AppState, headers: &HeaderMap, code: &str, event: i16, set: i32) -> ApiResult<UserRow> {
    let user = current_user(state, headers).await?;
    let tour = fetch(&state.pool, code).await?;
    visible(state, &tour, Some(&user)).await?;
    let players = set_players(&state.pool, code, event, set).await?;
    if !players.contains(&user.uid) && role_of(&state.pool, code, &user).await?.is_none() {
        return Err(ApiError::forbidden("not_yours", "That isn't your set."));
    }
    Ok(user)
}

/// `GET /v1/tournaments/<code>/events/<event>/sets/<id>/chat?before=<id>`: a page of a set's chat,
/// oldest first, for its players and the tournament's staff.
pub async fn set_chat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event, set)): Path<(String, i16, i32)>,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = set_side(&state, &headers, &code, event, set).await?;
    let chat = Chat::Set(event, set);
    Ok(Json(json!({
        "messages": page(&state.pool, &code, chat, query.before, Some(user.uid)).await?,
        "read": read_of(&state.pool, user.uid, &code, chat).await?,
    })))
}

/// `POST /v1/tournaments/<code>/events/<event>/sets/<id>/chat {text}`: a line in a set's chat, from
/// one of its players or the tournament's staff. At most [`THREAD_TEXT`] code points.
pub async fn say_in_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event, set)): Path<(String, i16, i32)>,
    Json(req): Json<Say>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let code = code_of(&code)?;
    let user = set_side(&state, &headers, &code, event, set).await?;
    let body = clean(&req.text, THREAD_TEXT)?;
    limit_chat(&state, &user)?;
    let message = post(&state, &code, Chat::Set(event, set), &user, body, None).await?;
    Ok((StatusCode::CREATED, Json(message)))
}

// ---------------------------------------------------------------- what is read, and what is not

/// The last line an account read of a chat; None before it read any.
async fn read_of(pool: &PgPool, uid: Uuid, code: &str, chat: Chat) -> ApiResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT last_id FROM tournament_chat_reads WHERE uid = $1 AND code = $2 AND chat = $3")
        .bind(uid)
        .bind(code)
        .bind(chat.key())
        .fetch_optional(pool)
        .await?)
}

/// The account read a chat up to `last` (or to its newest line before that, when that one is gone).
async fn put_read(pool: &PgPool, uid: Uuid, code: &str, chat: Chat, last: i64) -> ApiResult<()> {
    let (thread, event, set) = chat.parts();
    sqlx::query(&format!(
        "INSERT INTO tournament_chat_reads (uid, code, chat, last_id)
         SELECT $5, $1, $6, max(m.id) FROM tournament_messages m WHERE {} AND m.id <= $7 HAVING max(m.id) IS NOT NULL
         ON CONFLICT (uid, code, chat)
         DO UPDATE SET last_id = GREATEST(tournament_chat_reads.last_id, EXCLUDED.last_id)",
        lines_of(chat)
    ))
    .bind(code)
    .bind(thread)
    .bind(event)
    .bind(set)
    .bind(uid)
    .bind(chat.key())
    .bind(last)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadReq {
    /// [`Chat::key`].
    pub chat: String,
    /// The last line read.
    pub last: i64,
}

/// `PUT /v1/tournaments/<code>/read {chat, last}`: the caller read a chat up to a line.
pub async fn mark_read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(req): Json<ReadReq>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let code = code_of(&code)?;
    let chat = Chat::parse(&req.chat).ok_or_else(|| ApiError::bad_request("invalid", "Not a chat."))?;
    fetch(&state.pool, &code).await?;
    put_read(&state.pool, user.uid, &code, chat, req.last).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct UnreadQuery {
    /// A tournament to look at too, though the caller has no part in it: an admin account's, on its
    /// page.
    pub code: Option<String>,
}

/// Lines of one chat that wait for the caller.
#[derive(sqlx::FromRow)]
struct Waiting {
    code: String,
    thread: Option<Uuid>,
    event: Option<i16>,
    set_id: Option<i32>,
    /// The caller wrote in it.
    wrote: bool,
    unread: i64,
    last: i64,
}

/// `GET /v1/tournaments/chats/unread[?code=]`: what waits for the caller in the tournaments they
/// are entered in or run, `{"tournaments": [{"code", "name", "chats": [{"chat", "unread",
/// "last"}], "needs": [{"event", "set", "why"}]}]}`, only the tournaments where something does.
///
/// `chats`, by [`Chat::key`]: a player's own thread with the staff and the chats of their sets;
/// for the staff, the threads whose player no TO has answered since, and the chats of the sets
/// they wrote in themselves. Never the room's: it is everyone's. A line counts until it is read,
/// for the staff only from when they were added. `needs`, for the staff: the sets that wait for a
/// TO, `disputed`, `objected` or `absent` (where staff decide what happens to absent players).
pub async fn unread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<UnreadQuery>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    let pool = &state.pool;
    let asked = match query.code {
        Some(code) if user.is_admin() => Some(code_of(&code)?),
        _ => None,
    };
    // The caller's tournaments, and since when they are on the staff of each.
    let mine: Vec<(String, String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT t.code, t.name, t.state, CASE WHEN t.code = $2 THEN COALESCE(s.added_at, t.created_at) ELSE s.added_at END
         FROM tournaments t LEFT JOIN tournament_staff s ON s.code = t.code AND s.uid = $1
         WHERE s.uid IS NOT NULL OR t.code = $2
            OR EXISTS (SELECT 1 FROM tournament_entry_members m WHERE m.code = t.code AND m.uid = $1)
            OR EXISTS (SELECT 1 FROM tournament_messages m WHERE m.code = t.code AND m.thread = $1)
         ORDER BY t.created_at, t.code",
    )
    .bind(user.uid)
    .bind(&asked)
    .fetch_all(pool)
    .await?;
    let codes: Vec<&str> = mine.iter().map(|t| t.0.as_str()).collect();
    let staffed: Vec<&str> = mine.iter().filter(|t| t.3.is_some()).map(|t| t.0.as_str()).collect();
    let since: Vec<DateTime<Utc>> = mine.iter().filter_map(|t| t.3).collect();
    // The threads: the caller's own (what others wrote), and for the staff everyone's (what its
    // player wrote since a TO last did).
    let waiting: Vec<Waiting> = sqlx::query_as(
        "WITH staffed AS (SELECT * FROM unnest($3::text[], $4::timestamptz[]) AS s (code, since))
         SELECT m.code, m.thread, NULL::smallint AS event, NULL::integer AS set_id, false AS wrote,
                count(*) AS unread, max(m.id) AS last
         FROM tournament_messages m
         LEFT JOIN staffed s ON s.code = m.code
         LEFT JOIN tournament_chat_reads r ON r.uid = $1 AND r.code = m.code AND r.chat = '@' || m.thread::text
         WHERE m.code = ANY($2) AND m.thread IS NOT NULL AND NOT m.muted AND m.from_uid <> $1
           AND m.id > COALESCE(r.last_id, 0)
           AND (m.thread = $1
                OR (s.code IS NOT NULL AND m.from_uid = m.thread AND m.created_at > s.since
                    AND m.id > COALESCE((SELECT max(a.id) FROM tournament_messages a
                                         WHERE a.code = m.code AND a.thread = m.thread AND a.from_uid <> a.thread
                                           AND NOT a.muted), 0)))
         GROUP BY m.code, m.thread
         UNION ALL
         SELECT m.code, NULL, m.event, m.set_id,
                EXISTS (SELECT 1 FROM tournament_messages a WHERE a.code = m.code AND a.event = m.event
                        AND a.set_id = m.set_id AND a.thread IS NULL AND a.from_uid = $1),
                count(*), max(m.id)
         FROM tournament_messages m
         LEFT JOIN tournament_chat_reads r ON r.uid = $1 AND r.code = m.code
              AND r.chat = m.event::text || '/' || m.set_id::text
         WHERE m.code = ANY($2) AND m.thread IS NULL AND m.set_id IS NOT NULL AND NOT m.muted AND m.from_uid <> $1
           AND m.id > COALESCE(r.last_id, 0)
         GROUP BY m.code, m.event, m.set_id
         ORDER BY last",
    )
    .bind(user.uid)
    .bind(&codes)
    .bind(&staffed)
    .bind(&since)
    .fetch_all(pool)
    .await?;
    let at = now();
    let mut out = Vec::new();
    for (code, name, tour_state, since) in &mine {
        let here: Vec<&Waiting> = waiting.iter().filter(|w| &w.code == code).collect();
        // A set's chat is the caller's while they play in it, or once they wrote in it as staff.
        let mut events: HashMap<i16, Event> = HashMap::new();
        let needed = since.is_some() && tour_state == "open";
        if needed || here.iter().any(|w| w.set_id.is_some() && !w.wrote) {
            events = events_of(pool, code).await?.into_iter().map(|e| (e.event, e)).collect();
        }
        let mut seats: HashMap<i16, HashMap<SetId, Vec<Uuid>>> = HashMap::new();
        let mut chats = Vec::new();
        for w in here {
            let chat = match (w.thread, w.event, w.set_id) {
                (Some(uid), _, _) => Chat::Thread(uid),
                (None, Some(event), Some(set)) => {
                    let staff_wrote = w.wrote && since.is_some();
                    if !staff_wrote {
                        if let std::collections::hash_map::Entry::Vacant(seat) = seats.entry(event) {
                            let run = match events.get(&event) {
                                Some(e) => e.run()?,
                                None => fetch_event(pool, code, event).await?.run()?,
                            };
                            seat.insert(match run {
                                Some(run) => players_of(pool, code, event, &run).await?,
                                None => HashMap::new(),
                            });
                        }
                        let plays = SetId::try_from(set).ok().and_then(|set| seats[&event].get(&set));
                        if !plays.is_some_and(|players| players.contains(&user.uid)) {
                            continue;
                        }
                    }
                    Chat::Set(event, set)
                }
                _ => continue,
            };
            chats.push(json!({"chat": chat.key(), "unread": w.unread, "last": w.last}));
        }
        let mut needs = Vec::new();
        if needed {
            let mut running: Vec<&Event> = events.values().filter(|e| e.run.is_some()).collect();
            running.sort_by_key(|e| e.event);
            for event in running {
                if let Some(run) = event.run()? {
                    needs.extend(needs_of(&run, event.settings.rules(), at).into_iter().map(|(set, why)| {
                        json!({"event": event.event, "set": set, "why": why})
                    }));
                }
            }
        }
        if !chats.is_empty() || !needs.is_empty() {
            out.push(json!({"code": code, "name": name, "chats": chats, "needs": needs}));
        }
    }
    Ok(Json(json!({ "tournaments": out })))
}

/// The sets of a run that wait for a TO, and for what.
pub(super) fn needs_of(run: &Run, rules: Rules, at: u64) -> Vec<(SetId, &'static str)> {
    let mut needs = Vec::new();
    for set in run.bracket().sets() {
        let watch = run.watch(set.id, at, rules);
        if watch.as_ref().is_some_and(|watch| watch.disputed) {
            needs.push((set.id, "disputed"));
        } else if run.objection(set.id).is_some() {
            needs.push((set.id, "objected"));
        } else if !rules.absence.forfeits && watch.is_some_and(|watch| watch.players.iter().any(|p| p.absent)) {
            needs.push((set.id, "absent"));
        }
    }
    needs
}

/// Lines older than [`KEPT_DAYS`] go: a tournament's chat is kept for a year.
pub async fn sweep_old(pool: &PgPool) -> ApiResult<u64> {
    Ok(sqlx::query("DELETE FROM tournament_messages WHERE created_at < now() - make_interval(days => $1)")
        .bind(KEPT_DAYS)
        .execute(pool)
        .await?
        .rows_affected())
}
