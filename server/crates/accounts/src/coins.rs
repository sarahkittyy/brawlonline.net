//! Coins (internal name; docs/design/coins-backend.md): a balance on each account that is never
//! bought for real money and never paid out. Tables `coin_balances` and `coin_ledger` (append-only,
//! migration 0068).
//!
//! Every move is one transaction. A balance only goes down through
//! `UPDATE coin_balances SET balance = balance - n WHERE uid = $1 AND balance >= n`, so it never goes
//! below zero, and only up while it stays within `i64`. A payment locks both balances in uid order,
//! so A paying B while B pays A can't deadlock. A payment carries an idempotency key (the Discord
//! interaction's id, the launcher's request id): the same key from the same payer pays once, and the
//! retry gets the first payment's answer.
//!
//! Only an admin adds or takes away coins ([`grant`], [`revoke`]: `pp-admin coins`); players pay
//! each other from the launcher (`/v1/me/coins`) or through the Discord bot (`/v1/bot/coins/...`,
//! `BOT_FEED_TOKEN`), which knows players by their connected Discord account
//! ([`crate::discord_link`]).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::api::{current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// The most one move (payment, grant, revoke) may be.
pub const MAX_MOVE: i64 = 1_000_000_000;
/// Ledger rows `GET /v1/me/coins` answers.
pub const HISTORY_ROWS: i64 = 50;
/// The longest top list the bot may ask for.
pub const TOP_MAX: i64 = 50;
/// The longest idempotency key.
pub const MAX_KEY_LEN: usize = 100;

/// Why a move was refused.
#[derive(Debug, thiserror::Error)]
pub enum CoinError {
    #[error("the amount must be 1 to {MAX_MOVE}")]
    BadAmount,
    #[error("the key must be 1 to {MAX_KEY_LEN} printable ASCII characters")]
    BadKey,
    #[error("paying yourself")]
    SelfPay,
    #[error("the balance is {balance}")]
    Insufficient { balance: i64 },
    #[error("the balance would overflow")]
    Overflow,
    #[error("this key was used for a different payment")]
    KeyReused,
    #[error("the payer is banned")]
    PayerBanned,
    #[error("the recipient is banned")]
    RecipientBanned,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<CoinError> for ApiError {
    fn from(e: CoinError) -> Self {
        match e {
            CoinError::BadAmount => ApiError::bad_request(
                "invalid_amount",
                format!("The amount must be a whole number from 1 to {MAX_MOVE}."),
            ),
            CoinError::BadKey => ApiError::bad_request("invalid_key", e.to_string()),
            CoinError::SelfPay => ApiError::bad_request("self_pay", "You can't pay yourself."),
            CoinError::Insufficient { .. } => ApiError::conflict("insufficient_funds", "Your balance is too low."),
            CoinError::Overflow => ApiError::conflict("too_much", "That balance can't hold that much."),
            CoinError::KeyReused => ApiError::conflict("key_reused", e.to_string()),
            CoinError::PayerBanned => ApiError::forbidden("banned", "This account is banned."),
            CoinError::RecipientBanned => ApiError::forbidden("recipient_banned", "That player is banned."),
            CoinError::Db(e) => ApiError::internal(e),
        }
    }
}

/// A payment made (or, with `repeated`, the one made before with the same key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    /// The payer's ledger row.
    pub id: i64,
    pub to: Uuid,
    pub amount: i64,
    /// The payer's balance after it.
    pub balance: i64,
    pub repeated: bool,
}

fn check_amount(amount: i64) -> Result<(), CoinError> {
    if (1..=MAX_MOVE).contains(&amount) {
        Ok(())
    } else {
        Err(CoinError::BadAmount)
    }
}

fn check_key(key: &str) -> Result<(), CoinError> {
    if !key.is_empty() && key.len() <= MAX_KEY_LEN && key.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(CoinError::BadKey)
    }
}

/// Makes sure `uid` has a balance row and locks it for the rest of the transaction.
async fn lock_balance(tx: &mut Transaction<'_, Postgres>, uid: Uuid) -> sqlx::Result<i64> {
    sqlx::query("INSERT INTO coin_balances (uid) VALUES ($1) ON CONFLICT (uid) DO NOTHING")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    sqlx::query_scalar("SELECT balance FROM coin_balances WHERE uid = $1 FOR UPDATE")
        .bind(uid)
        .fetch_one(&mut **tx)
        .await
}

/// `balance - amount` if the balance holds it (catcoin's guard), else the balance as it is.
async fn take(tx: &mut Transaction<'_, Postgres>, uid: Uuid, amount: i64) -> Result<i64, CoinError> {
    let after: Option<i64> = sqlx::query_scalar(
        "UPDATE coin_balances SET balance = balance - $2, updated_at = now()
          WHERE uid = $1 AND balance >= $2 RETURNING balance",
    )
    .bind(uid)
    .bind(amount)
    .fetch_optional(&mut **tx)
    .await?;
    match after {
        Some(b) => Ok(b),
        None => {
            let balance: Option<i64> = sqlx::query_scalar("SELECT balance FROM coin_balances WHERE uid = $1")
                .bind(uid)
                .fetch_optional(&mut **tx)
                .await?;
            Err(CoinError::Insufficient { balance: balance.unwrap_or(0) })
        }
    }
}

/// `balance + amount` unless that passes `i64::MAX`.
async fn give(tx: &mut Transaction<'_, Postgres>, uid: Uuid, amount: i64) -> Result<i64, CoinError> {
    sqlx::query_scalar(
        "UPDATE coin_balances SET balance = balance + $2, updated_at = now()
          WHERE uid = $1 AND balance <= 9223372036854775807 - $2 RETURNING balance",
    )
    .bind(uid)
    .bind(amount)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(CoinError::Overflow)
}

#[allow(clippy::too_many_arguments)]
async fn ledger_row(
    tx: &mut Transaction<'_, Postgres>,
    uid: Uuid,
    delta: i64,
    balance_after: i64,
    kind: &str,
    counterparty: Option<Uuid>,
    note: Option<&str>,
    actor: &str,
    key: Option<&str>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO coin_ledger (uid, delta, balance_after, kind, counterparty, note, actor, idem_key)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(uid)
    .bind(delta)
    .bind(balance_after)
    .bind(kind)
    .bind(counterparty)
    .bind(note)
    .bind(actor)
    .bind(key)
    .fetch_one(&mut **tx)
    .await
}

/// `from` pays `to` `amount`, once per `key` ([`Payment::repeated`] for a retry with the same key,
/// the same recipient and amount; [`CoinError::KeyReused`] for a different one). Refused: paying
/// yourself, an amount outside 1..=[`MAX_MOVE`], too low a balance, a banned payer or recipient.
pub async fn pay(
    pool: &PgPool,
    from: Uuid,
    to: Uuid,
    amount: i64,
    key: &str,
    actor: &str,
) -> Result<Payment, CoinError> {
    check_amount(amount)?;
    check_key(key)?;
    if from == to {
        return Err(CoinError::SelfPay);
    }
    let mut tx = pool.begin().await?;
    // Both balances, locked in uid order: payments both ways at once wait for each other instead
    // of deadlocking. The payer's lock also makes the same key's retries wait for the first.
    let (first, second) = if from < to { (from, to) } else { (to, from) };
    lock_balance(&mut tx, first).await?;
    lock_balance(&mut tx, second).await?;
    let before: Option<(i64, Option<Uuid>, i64, i64)> = sqlx::query_as(
        "SELECT id, counterparty, -delta, balance_after FROM coin_ledger WHERE uid = $1 AND idem_key = $2",
    )
    .bind(from)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((id, counterparty, paid, balance)) = before {
        if counterparty != Some(to) || paid != amount {
            return Err(CoinError::KeyReused);
        }
        return Ok(Payment { id, to, amount, balance, repeated: true });
    }
    let banned: Vec<Uuid> = sqlx::query_scalar("SELECT uid FROM users WHERE uid = ANY($1) AND banned_until > now()")
        .bind([from, to].as_slice())
        .fetch_all(&mut *tx)
        .await?;
    if banned.contains(&from) {
        return Err(CoinError::PayerBanned);
    }
    if banned.contains(&to) {
        return Err(CoinError::RecipientBanned);
    }
    let balance = take(&mut tx, from, amount).await?;
    let received = give(&mut tx, to, amount).await?;
    let id = ledger_row(&mut tx, from, -amount, balance, "pay_out", Some(to), None, actor, Some(key)).await?;
    ledger_row(&mut tx, to, amount, received, "pay_in", Some(from), None, actor, None).await?;
    tx.commit().await?;
    Ok(Payment { id, to, amount, balance, repeated: false })
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    actor: &str,
    action: &str,
    uid: Uuid,
    detail: serde_json::Value,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO audit_log (actor, action, target, detail) VALUES ($1, $2, $3, $4)")
        .bind(actor)
        .bind(action)
        .bind(uid.to_string())
        .bind(sqlx::types::Json(detail))
        .execute(&mut **tx)
        .await
        .map(|_| ())
}

/// Adds `amount` to `uid`'s balance (an admin's grant, audit-logged as `coins.grant`). Answers the
/// ledger row's id and the balance after.
pub async fn grant(
    pool: &PgPool,
    uid: Uuid,
    amount: i64,
    actor: &str,
    note: Option<&str>,
) -> Result<(i64, i64), CoinError> {
    check_amount(amount)?;
    let mut tx = pool.begin().await?;
    lock_balance(&mut tx, uid).await?;
    let balance = give(&mut tx, uid, amount).await?;
    let id = ledger_row(&mut tx, uid, amount, balance, "grant", None, note, actor, None).await?;
    let detail = serde_json::json!({"ledger_id": id, "amount": amount, "balance_after": balance, "note": note});
    audit(&mut tx, actor, "coins.grant", uid, detail).await?;
    tx.commit().await?;
    Ok((id, balance))
}

/// Takes `amount` from `uid`'s balance (an admin's revoke, audit-logged as `coins.revoke`);
/// [`CoinError::Insufficient`] when the balance is lower. Answers the ledger row's id and the
/// balance after.
pub async fn revoke(
    pool: &PgPool,
    uid: Uuid,
    amount: i64,
    actor: &str,
    note: Option<&str>,
) -> Result<(i64, i64), CoinError> {
    check_amount(amount)?;
    let mut tx = pool.begin().await?;
    lock_balance(&mut tx, uid).await?;
    let balance = take(&mut tx, uid, amount).await?;
    let id = ledger_row(&mut tx, uid, -amount, balance, "revoke", None, note, actor, None).await?;
    let detail = serde_json::json!({"ledger_id": id, "amount": amount, "balance_after": balance, "note": note});
    audit(&mut tx, actor, "coins.revoke", uid, detail).await?;
    tx.commit().await?;
    Ok((id, balance))
}

/// `uid`'s balance (0 without a row).
pub async fn balance(pool: &PgPool, uid: Uuid) -> sqlx::Result<i64> {
    Ok(sqlx::query_scalar("SELECT balance FROM coin_balances WHERE uid = $1")
        .bind(uid)
        .fetch_optional(pool)
        .await?
        .unwrap_or(0))
}

/// One ledger row as `pp-admin coins show` and the launcher see it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LedgerRow {
    pub id: i64,
    pub delta: i64,
    pub balance_after: i64,
    pub kind: String,
    pub counterparty: Option<Uuid>,
    pub counterparty_name: Option<String>,
    pub counterparty_code: Option<String>,
    pub note: Option<String>,
    pub actor: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// `uid`'s latest `limit` ledger rows, newest first.
pub async fn history(pool: &PgPool, uid: Uuid, limit: i64) -> sqlx::Result<Vec<LedgerRow>> {
    sqlx::query_as(
        "SELECT l.id, l.delta, l.balance_after, l.kind, l.counterparty, c.display_name AS counterparty_name,
                c.connect_code AS counterparty_code, l.note, l.actor, l.created_at
           FROM coin_ledger l LEFT JOIN users c ON c.uid = l.counterparty
          WHERE l.uid = $1 ORDER BY l.id DESC LIMIT $2",
    )
    .bind(uid)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// A player as the coin endpoints name them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoinPlayer {
    pub uid: Uuid,
    pub display_name: String,
    pub connect_code: Option<String>,
    /// Their connected Discord account's id (bot endpoints only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discord_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub delta: i64,
    pub balance_after: i64,
    /// `grant`, `revoke`, `pay_out`, `pay_in`.
    pub kind: String,
    /// The other player of a payment (null for grants, revokes and deleted accounts).
    pub counterparty: Option<CoinPlayer>,
    pub at: String,
}

#[derive(Debug, Serialize)]
pub struct MyCoins {
    pub balance: i64,
    pub history: Vec<HistoryEntry>,
}

fn rfc3339(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// `GET /v1/me/coins`: the balance and the latest [`HISTORY_ROWS`] moves, newest first. Admins'
/// notes and actors are not in it.
pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<MyCoins>> {
    let user = current_user(&state, &headers).await?;
    let history = history(&state.pool, user.uid, HISTORY_ROWS)
        .await?
        .into_iter()
        .map(|r| HistoryEntry {
            id: r.id,
            delta: r.delta,
            balance_after: r.balance_after,
            kind: r.kind,
            counterparty: r.counterparty.map(|uid| CoinPlayer {
                uid,
                display_name: r.counterparty_name.unwrap_or_default(),
                connect_code: r.counterparty_code,
                discord_id: None,
            }),
            at: rfc3339(r.created_at),
        })
        .collect();
    Ok(Json(MyCoins { balance: balance(&state.pool, user.uid).await?, history }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayAnswer {
    pub id: i64,
    pub amount: i64,
    /// The payer's balance after the payment.
    pub balance: i64,
    /// The same key paid before: this is that payment, nothing moved now.
    pub repeated: bool,
    pub to: CoinPlayer,
}

/// The player with this connect code (any case, `#` and number), with their linked Discord id.
async fn player_by_code(pool: &PgPool, typed: &str) -> ApiResult<CoinPlayer> {
    let not_found = || {
        let shown: String = typed.trim().chars().take(40).collect();
        ApiError::new(StatusCode::NOT_FOUND, "no_player", format!("No player has the code {shown}."))
    };
    let code = common::codes::parse_connect_code(typed).map_err(|_| not_found())?;
    sqlx::query_as::<_, (Uuid, String, Option<String>, Option<String>)>(
        "SELECT u.uid, u.display_name, u.connect_code, l.discord_id
           FROM users u LEFT JOIN discord_links l ON l.uid = u.uid WHERE u.connect_code = $1",
    )
    .bind(code.to_string())
    .fetch_optional(pool)
    .await?
    .map(|(uid, display_name, connect_code, discord_id)| CoinPlayer { uid, display_name, connect_code, discord_id })
    .ok_or_else(not_found)
}

/// uid, name, code, Discord id, balance, banned.
type DiscordPlayerRow = (Uuid, String, Option<String>, String, Option<i64>, bool);

/// The account a Discord user connected (404 `not_linked` for none), with its balance and whether
/// it is banned.
async fn player_by_discord(pool: &PgPool, discord_id: &str) -> ApiResult<(CoinPlayer, i64, bool)> {
    let row: Option<DiscordPlayerRow> = sqlx::query_as(
        "SELECT u.uid, u.display_name, u.connect_code, l.discord_id, b.balance,
                COALESCE(u.banned_until > now(), false)
           FROM discord_links l JOIN users u ON u.uid = l.uid LEFT JOIN coin_balances b ON b.uid = l.uid
          WHERE l.discord_id = $1",
    )
    .bind(discord_id)
    .fetch_optional(pool)
    .await?;
    let (uid, display_name, connect_code, discord_id, balance, banned) = row.ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "not_linked",
            "No Brawl Online account is connected to that Discord account.",
        )
    })?;
    Ok((CoinPlayer { uid, display_name, connect_code, discord_id: Some(discord_id) }, balance.unwrap_or(0), banned))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PayReq {
    /// The recipient's connect code.
    pub to: String,
    pub amount: i64,
    /// The idempotency key: one per payment the player means, the same for its retries.
    pub key: String,
}

/// `POST /v1/me/coins/pay {to, amount, key}`: pays the player with connect code `to` ([`pay`]).
/// 404 `no_player`, 400 `invalid_amount` / `invalid_key` / `self_pay`, 409 `insufficient_funds` /
/// `key_reused` / `too_much`, 403 `recipient_banned`, 429 over [`common::ratelimit::COIN_PAY_WINDOWS`].
pub async fn me_pay(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PayReq>,
) -> ApiResult<Json<PayAnswer>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.coin_pay.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    let mut to = player_by_code(&state.pool, &req.to).await?;
    to.discord_id = None;
    let p = pay(&state.pool, user.uid, to.uid, req.amount, &req.key, &format!("launcher:{}", user.uid)).await?;
    Ok(Json(PayAnswer { id: p.id, amount: p.amount, balance: p.balance, repeated: p.repeated, to }))
}

/// 404 for anyone but the bot (`BOT_FEED_TOKEN`), as the other `/v1/bot/` endpoints.
fn require_bot(state: &AppState, headers: &HeaderMap) -> ApiResult<()> {
    if crate::global_chat::is_bot(state, headers) {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotBalance {
    #[serde(flatten)]
    pub player: CoinPlayer,
    pub balance: i64,
    pub banned: bool,
}

/// `GET /v1/bot/coins/{discord_id}`: the account that Discord user connected and its balance;
/// 404 `not_linked` when they connected none.
pub async fn bot_balance(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(discord_id): Path<String>,
) -> ApiResult<Json<BotBalance>> {
    require_bot(&state, &headers)?;
    let (player, balance, banned) = player_by_discord(&state.pool, &discord_id).await?;
    Ok(Json(BotBalance { player, balance, banned }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BotPayReq {
    /// The paying Discord user (the command's caller).
    pub from_discord: String,
    /// The recipient: a Discord user, or a connect code (exactly one).
    #[serde(default)]
    pub to_discord: Option<String>,
    #[serde(default)]
    pub to_code: Option<String>,
    pub amount: i64,
    /// The Discord interaction's id.
    pub key: String,
}

/// `POST /v1/bot/coins/pay {fromDiscord, toDiscord | toCode, amount, key}`: the Discord user's
/// account pays the other ([`pay`], actor `discord:<fromDiscord>`). 404 `not_linked` (either side
/// by Discord), `no_player` (the code); 403 `banned` (the payer) and the rest as
/// `POST /v1/me/coins/pay`.
pub async fn bot_pay(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<BotPayReq>,
) -> ApiResult<Json<PayAnswer>> {
    require_bot(&state, &headers)?;
    let (from, _, _) = player_by_discord(&state.pool, &req.from_discord).await?;
    let to = match (req.to_discord.as_deref(), req.to_code.as_deref()) {
        (Some(d), None) => player_by_discord(&state.pool, d).await?.0,
        (None, Some(code)) => player_by_code(&state.pool, code).await?,
        _ => return Err(ApiError::bad_request("invalid", "Give toDiscord or toCode.")),
    };
    let actor = format!("discord:{}", req.from_discord);
    let p = pay(&state.pool, from.uid, to.uid, req.amount, &req.key, &actor).await?;
    Ok(Json(PayAnswer { id: p.id, amount: p.amount, balance: p.balance, repeated: p.repeated, to }))
}

#[derive(Debug, Deserialize)]
pub struct TopQuery {
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopEntry {
    pub rank: i64,
    #[serde(flatten)]
    pub player: CoinPlayer,
    pub balance: i64,
}

#[derive(Debug, Serialize)]
pub struct Top {
    pub players: Vec<TopEntry>,
}

/// `GET /v1/bot/coins/top?limit=10`: the largest balances of accounts with a connected Discord
/// account (banned ones and empty balances left out), largest first; `limit` 1 to [`TOP_MAX`].
pub async fn bot_top(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TopQuery>,
) -> ApiResult<Json<Top>> {
    require_bot(&state, &headers)?;
    let limit = q.limit.unwrap_or(10).clamp(1, TOP_MAX);
    let rows: Vec<(Uuid, String, Option<String>, String, i64)> = sqlx::query_as(
        "SELECT u.uid, u.display_name, u.connect_code, l.discord_id, b.balance
           FROM coin_balances b JOIN discord_links l ON l.uid = b.uid JOIN users u ON u.uid = b.uid
          WHERE b.balance > 0 AND (u.banned_until IS NULL OR u.banned_until <= now())
          ORDER BY b.balance DESC, b.uid LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    let players = rows
        .into_iter()
        .enumerate()
        .map(|(i, (uid, display_name, connect_code, discord_id, balance))| TopEntry {
            rank: i as i64 + 1,
            player: CoinPlayer { uid, display_name, connect_code, discord_id: Some(discord_id) },
            balance,
        })
        .collect();
    Ok(Json(Top { players }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_and_keys_are_checked() {
        assert!(check_amount(1).is_ok());
        assert!(check_amount(MAX_MOVE).is_ok());
        for bad in [0, -1, MAX_MOVE + 1, i64::MIN, i64::MAX] {
            assert!(matches!(check_amount(bad), Err(CoinError::BadAmount)), "{bad}");
        }
        assert!(check_key("1452365982342").is_ok());
        assert!(check_key(&"k".repeat(MAX_KEY_LEN)).is_ok());
        for bad in ["", "has space", "tab\t", "é"] {
            assert!(matches!(check_key(bad), Err(CoinError::BadKey)), "{bad:?}");
        }
        assert!(matches!(check_key(&"k".repeat(MAX_KEY_LEN + 1)), Err(CoinError::BadKey)));
    }
}
