//! Who sees tournaments and who creates them (docs/design/tournaments.md 12.1): two switches and a
//! list of testers in the database (migration 0042), set with `pp-admin tournament` and read on
//! each request, so a change needs no restart.
//!
//! - `testers_only` (`pp-admin tournament who-sees testers|everyone`): while on, tournaments are
//!   only for admin accounts and the testers (`pp-admin tournament testers add <player>`). To
//!   anyone else every tournaments call answers as if there were none: the list is empty with
//!   `visible: false` (the launcher leaves out its Tournaments page), anything else 404.
//! - `admins_create` (`pp-admin tournament who-creates admins|everyone`): while on, only admin
//!   accounts and the organizers (`pp-admin tournament organizers add <player>`, "TOs") create
//!   tournaments. An organizer sees them as a tester does. Their staff and owner can still be
//!   anyone who sees them.
//!
//! The launcher's Admin window has both lists too ([`lists`], [`add`], [`remove`]). Nobody puts an
//! account that does not see tournaments into one ([`needs_beta`]). The website's pages
//! (`/t/<code>`) are for anyone with the address: a read without a session passes the gate.

use std::collections::{BTreeMap, HashSet};

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::api::current_user;
use crate::error::{ApiError, ApiResult};
use crate::store::UserRow;
use crate::AppState;

/// The switches. With no row (never: the migration writes it), as on the first push.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Access {
    pub testers_only: bool,
    pub admins_create: bool,
}

impl Default for Access {
    fn default() -> Access {
        Access { testers_only: true, admins_create: true }
    }
}

impl Access {
    /// Whether `user` may create a tournament (the list's `canCreate`).
    pub async fn creates(&self, pool: &PgPool, user: &UserRow) -> sqlx::Result<bool> {
        Ok(!self.admins_create || user.role == "admin" || is_on(pool, List::Organizers, user.uid).await?)
    }
}

pub async fn get(pool: &PgPool) -> sqlx::Result<Access> {
    let row: Option<Access> =
        sqlx::query_as("SELECT testers_only, admins_create FROM tournament_access").fetch_optional(pool).await?;
    Ok(row.unwrap_or_default())
}

/// Sets either switch (None leaves it), and says what they are now.
pub async fn set(
    pool: &PgPool,
    testers_only: Option<bool>,
    admins_create: Option<bool>,
    by: &str,
) -> sqlx::Result<Access> {
    let defaults = Access::default();
    sqlx::query_as(
        "INSERT INTO tournament_access (testers_only, admins_create, updated_by)
         VALUES (COALESCE($1, $3), COALESCE($2, $4), $5)
         ON CONFLICT (one) DO UPDATE SET
            testers_only = COALESCE($1, tournament_access.testers_only),
            admins_create = COALESCE($2, tournament_access.admins_create),
            updated_at = now(), updated_by = $5
         RETURNING testers_only, admins_create",
    )
    .bind(testers_only)
    .bind(admins_create)
    .bind(defaults.testers_only)
    .bind(defaults.admins_create)
    .bind(by)
    .fetch_one(pool)
    .await
}

/// The beta's two lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    /// They see tournaments.
    Testers,
    /// They create them too ("TOs").
    Organizers,
}

impl List {
    fn table(self) -> &'static str {
        match self {
            List::Testers => "tournament_testers",
            List::Organizers => "tournament_organizers",
        }
    }

    /// As the API's addresses and the audit log name it.
    pub fn name(self) -> &'static str {
        match self {
            List::Testers => "testers",
            List::Organizers => "organizers",
        }
    }

    fn parse(name: &str) -> Option<List> {
        [List::Testers, List::Organizers].into_iter().find(|list| list.name() == name)
    }
}

pub async fn is_on(pool: &PgPool, list: List, uid: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar(&format!("SELECT EXISTS (SELECT 1 FROM {} WHERE uid = $1)", list.table()))
        .bind(uid)
        .fetch_one(pool)
        .await
}

/// Whether tournaments are there for `viewer` (None: no session). The same as the database's
/// `tournament_seen_by` (migration 0079), which the queries use.
pub async fn sees(pool: &PgPool, access: Access, viewer: Option<&UserRow>) -> sqlx::Result<bool> {
    match viewer {
        _ if !access.testers_only => Ok(true),
        None => Ok(false),
        Some(user) if user.role == "admin" => Ok(true),
        Some(user) => seen_by(pool, user.uid).await,
    }
}

async fn seen_by(pool: &PgPool, uid: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT tournament_seen_by($1)").bind(uid).fetch_one(pool).await
}

/// 403 `not_in_beta` for putting an account into a tournament that does not see them: it would be
/// called to sets it has no page for. The launcher knows the refusal by this sentence
/// (`lib/tournaments/beta.ts`).
pub async fn needs_beta(pool: &PgPool, uid: Uuid) -> ApiResult<()> {
    if seen_by(pool, uid).await? {
        return Ok(());
    }
    Err(ApiError::forbidden("not_in_beta", "This person is not in the closed tournament beta."))
}

/// Puts an account on a list; false when it was on it.
pub async fn put(pool: &PgPool, list: List, uid: Uuid, by: &str) -> sqlx::Result<bool> {
    let sql = format!("INSERT INTO {} (uid, added_by) VALUES ($1, $2) ON CONFLICT DO NOTHING", list.table());
    Ok(sqlx::query(&sql).bind(uid).bind(by).execute(pool).await?.rows_affected() == 1)
}

/// Takes an account off a list; false when it was not on it.
pub async fn take(pool: &PgPool, list: List, uid: Uuid) -> sqlx::Result<bool> {
    let sql = format!("DELETE FROM {} WHERE uid = $1", list.table());
    Ok(sqlx::query(&sql).bind(uid).execute(pool).await?.rows_affected() == 1)
}

#[derive(Debug, sqlx::FromRow)]
pub struct Listed {
    pub uid: Uuid,
    pub display_name: String,
    pub connect_code: Option<String>,
    pub added_at: DateTime<Utc>,
    pub added_by: String,
}

/// A list's accounts, the first added first.
pub async fn on(pool: &PgPool, list: List) -> sqlx::Result<Vec<Listed>> {
    sqlx::query_as(&format!(
        "SELECT t.uid, u.display_name, u.connect_code, t.added_at, t.added_by
         FROM {} t JOIN users u ON u.uid = t.uid ORDER BY t.added_at, u.display_name",
        list.table()
    ))
    .fetch_all(pool)
    .await
}

/// Every account on a list, and whether it is the organizers' (`super::changes::access_watcher`).
pub async fn listed(pool: &PgPool) -> sqlx::Result<HashSet<(Uuid, bool)>> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT uid, false FROM tournament_testers UNION ALL SELECT uid, true FROM tournament_organizers",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

// ---------------------------------------------------------------- the launcher's Admin window

/// `{testers: [player], organizers: [player]}`, each by name; `player` as in the admin's player
/// search, and in `testers` with `organizer: true` for one who is there as an organizer: they see
/// tournaments whether or not they were put on the testers' own list (`tester`).
async fn lists_json(pool: &PgPool) -> ApiResult<Value> {
    let (testers, organizers) = (on(pool, List::Testers).await?, on(pool, List::Organizers).await?);
    let uids: Vec<Uuid> = testers.iter().chain(&organizers).map(|l| l.uid).collect();
    let tags = crate::profile::name_tags(pool, &uids).await?;
    let person = |l: &Listed| {
        let tag = tags.get(&l.uid).cloned().unwrap_or_default();
        json!({
            "uid": l.uid, "displayName": l.display_name, "connectCode": l.connect_code.clone().unwrap_or_default(),
            "country": tag.country, "main": tag.main, "banned": false,
        })
    };
    let by_name = |l: &Listed| (l.display_name.to_lowercase(), l.uid);
    let mut seen: BTreeMap<(String, Uuid), Value> = BTreeMap::new();
    for l in &organizers {
        let mut p = person(l);
        p["organizer"] = json!(true);
        p["tester"] = json!(false);
        seen.insert(by_name(l), p);
    }
    for l in &testers {
        seen.entry(by_name(l)).or_insert_with(|| person(l))["tester"] = json!(true);
    }
    let organizers: BTreeMap<(String, Uuid), Value> = organizers.iter().map(|l| (by_name(l), person(l))).collect();
    Ok(json!({
        "testers": seen.into_values().collect::<Vec<_>>(),
        "organizers": organizers.into_values().collect::<Vec<_>>(),
    }))
}

/// `GET /v1/admin/tournaments/beta`: both lists ([`lists_json`]); an admin account's alone.
pub async fn lists(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    crate::admin::require_admin(&state, &headers).await?;
    Ok(Json(lists_json(&state.pool).await?))
}

/// `PUT /v1/admin/tournaments/beta/<testers|organizers>/<uid>`: puts an account on a list. The
/// lists as they are then. Its launcher is told ([`super::changes`]).
pub async fn add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((list, uid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    edit(&state, &headers, &list, &uid, true).await
}

/// `DELETE /v1/admin/tournaments/beta/<testers|organizers>/<uid>`: takes it off.
pub async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((list, uid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    edit(&state, &headers, &list, &uid, false).await
}

async fn edit(state: &AppState, headers: &HeaderMap, list: &str, uid: &str, on: bool) -> ApiResult<Json<Value>> {
    let admin = crate::admin::require_admin(state, headers).await?;
    let list = List::parse(list).ok_or_else(|| ApiError::bad_request("invalid", "No such list."))?;
    let uid = super::uid_of(uid)?;
    let by = crate::admin::actor(&admin);
    let changed = if on {
        if crate::store::user_by_uid(&state.pool, uid).await?.is_none() {
            return Err(super::no_player());
        }
        put(&state.pool, list, uid, &by).await?
    } else {
        take(&state.pool, list, uid).await?
    };
    if changed {
        audit(&state.pool, &by, list, uid, on).await?;
    }
    lists(State(state.clone()), headers.clone()).await
}

/// Writes a list's change into the audit log (`pp-admin` too).
pub async fn audit(pool: &PgPool, by: &str, list: List, uid: Uuid, on: bool) -> sqlx::Result<()> {
    let what = format!("tournament.{}_{}", list.name(), if on { "add" } else { "remove" });
    crate::store::audit(pool, by, &what, Some(&uid.to_string()), json!({})).await
}

/// In front of every tournaments route: while they are hidden from the caller, the list is empty
/// and anything else is "That tournament doesn't exist.", so nothing shows that they are there.
pub async fn gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let access = match get(&state.pool).await {
        Ok(access) => access,
        Err(e) => return crate::error::ApiError::from(e).into_response(),
    };
    if !access.testers_only || website_page(&req) {
        return next.run(req).await;
    }
    let viewer = if req.headers().contains_key(header::AUTHORIZATION) {
        match current_user(&state, req.headers()).await {
            Ok(user) => Some(user),
            Err(e) => return e.into_response(),
        }
    } else {
        None
    };
    match sees(&state.pool, access, viewer.as_ref()).await {
        Ok(true) => next.run(req).await,
        Ok(false) if req.method() == Method::GET && req.uri().path() == "/v1/tournaments" => Json(json!({
            "visible": false, "canCreate": false, "mine": [], "featured": [], "others": []
        }))
        .into_response(),
        Ok(false) => super::no_tournament().into_response(),
        Err(e) => crate::error::ApiError::from(e).into_response(),
    }
}

/// The website's page of one tournament, or its link preview: read without a session.
fn website_page(req: &Request) -> bool {
    let path = req.uri().path().trim_start_matches("/v1/tournaments/");
    let code = path.strip_suffix("/preview").unwrap_or(path);
    req.method() == Method::GET && !req.headers().contains_key(header::AUTHORIZATION) && super::code_of(code).is_ok()
}
