//! The parts of the admin CLI that tests call directly.

pub mod games;
pub mod skins;

use accounts::mail::{self, Mailer};
use accounts::store::{self, TokenPurpose, UserRow};
use chrono::Duration;
use sqlx::PgPool;

pub async fn find(pool: &PgPool, ident: &str) -> anyhow::Result<UserRow> {
    store::find_user(pool, ident).await?.ok_or_else(|| anyhow::anyhow!("no user matches {ident:?}"))
}

/// The names the account gives its P+ rooms and its Brawl Mods rooms (`None`: "alice's room").
pub async fn room_names(pool: &PgPool, uid: uuid::Uuid) -> anyhow::Result<(Option<String>, Option<String>)> {
    Ok(sqlx::query_as("SELECT room_name, mods_room_name FROM users WHERE uid = $1").bind(uid).fetch_one(pool).await?)
}

/// A one-time reset link for one account.
#[derive(Debug, Clone)]
pub struct ResetLink {
    pub email: String,
    pub link: String,
}

/// Issues a password-reset link valid 24 h. With `mailer`, also sends it with
/// [`mail::reset_email`] through that mailer, which the CLI builds from the
/// same settings as `accounts` ([`mail::from_config`]). The audit row says
/// whether it was emailed and with which mailer.
pub async fn reset_password(
    pool: &PgPool,
    actor: &str,
    ident: &str,
    public_base_url: &str,
    mailer: Option<(&dyn Mailer, &str)>,
) -> anyhow::Result<ResetLink> {
    let u = find(pool, ident).await?;
    let token = store::create_email_token(pool, u.uid, TokenPurpose::ResetPassword, Duration::hours(24)).await?;
    let link = format!("{}/reset-password?token={token}", public_base_url.trim_end_matches('/'));
    let sent = match mailer {
        Some((m, _)) => Some(m.send(&mail::reset_email(&u.email, &u.display_name, &link)).await),
        None => None,
    };
    store::audit(
        pool,
        actor,
        "user.reset_password",
        Some(&u.uid.to_string()),
        serde_json::json!({
            "emailed": matches!(sent, Some(Ok(()))),
            "mailer": mailer.map(|(_, kind)| kind),
        }),
    )
    .await?;
    if let Some(Err(e)) = sent {
        return Err(e.context(format!("emailing the reset link to {}", u.email)));
    }
    Ok(ResetLink { email: u.email, link })
}

/// A chat report as `admin chat-reports` lists it (`migrations/0006_chat.sql`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ChatReportRow {
    pub id: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub reporter: Option<uuid::Uuid>,
    pub reporter_code: Option<String>,
    pub reporter_name: Option<String>,
    pub reported: Option<uuid::Uuid>,
    pub reported_code: Option<String>,
    pub reported_name: Option<String>,
    pub group_id: String,
    pub reason: String,
    /// `[{seq, text, raw, sig, verified}]`.
    pub messages: serde_json::Value,
    pub verified: i32,
    pub total: i32,
}

/// The reports nobody has handled yet, newest first.
pub async fn unhandled_chat_reports(pool: &PgPool, limit: i64) -> anyhow::Result<Vec<ChatReportRow>> {
    Ok(sqlx::query_as::<_, ChatReportRow>(
        "SELECT r.id, r.created_at, r.reporter, a.connect_code AS reporter_code, a.display_name AS reporter_name,
                r.reported, b.connect_code AS reported_code, b.display_name AS reported_name,
                r.group_id, r.reason, r.messages, r.verified, r.total
           FROM chat_reports r
           LEFT JOIN users a ON a.uid = r.reporter
           LEFT JOIN users b ON b.uid = r.reported
          WHERE r.handled_at IS NULL
          ORDER BY r.created_at DESC, r.id DESC
          LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Marks a report handled (it leaves the list). `false` if there is no such unhandled report.
pub async fn chat_report_done(pool: &PgPool, actor: &str, id: i64) -> anyhow::Result<bool> {
    let done = sqlx::query("UPDATE chat_reports SET handled_at = now() WHERE id = $1 AND handled_at IS NULL")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        == 1;
    if done {
        store::audit(pool, actor, "chat_report.done", Some(&id.to_string()), serde_json::json!({})).await?;
    }
    Ok(done)
}

/// A slur the filter or `slur-scan` replaced, as `admin user slur-log` lists it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SlurReplacement {
    pub at: chrono::DateTime<chrono::Utc>,
    /// `slur-filter` (sign-up, rename, code pick, room name, or its late re-check) or the admin
    /// who ran `slur-scan --apply`.
    pub actor: String,
    /// `user.signup_name`, `user.rename`, `user.set_code`, `user.room-name` or `chat.filtered` (a global
    /// chat line, removed: no `to`).
    pub action: String,
    pub target: Option<String>,
    pub from_text: Option<String>,
    pub to_text: Option<String>,
    /// The account as it is now (none once it is deleted).
    pub code: Option<String>,
    pub name: Option<String>,
}

/// The newest `limit` slur replacements (audit rows with reason "slur", "racial slur" before
/// 2026-10-31), newest first.
pub async fn slur_replacements(pool: &PgPool, limit: i64) -> anyhow::Result<Vec<SlurReplacement>> {
    Ok(sqlx::query_as::<_, SlurReplacement>(
        "SELECT a.at, a.actor, a.action, a.target, a.detail->>'from' AS from_text, a.detail->>'to' AS to_text,
                u.connect_code AS code, u.display_name AS name
           FROM audit_log a
           LEFT JOIN users u ON u.uid::text = a.target
          WHERE a.detail->>'reason' IN ('slur', 'racial slur')
          ORDER BY a.at DESC, a.id DESC
          LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// `admin ranked recompute`: every rank and placement from the rating history, audit-logged.
pub async fn recompute_ranked_tiers(pool: &PgPool, actor: &str) -> anyhow::Result<accounts::ranked::Recomputed> {
    let done = accounts::ranked::recompute_tiers(pool).await?;
    store::audit(
        pool,
        actor,
        "ranked.recompute_tiers",
        None,
        serde_json::json!({ "players": done.players, "sets": done.sets, "ranks_changed": done.ranks_changed }),
    )
    .await?;
    Ok(done)
}

/// `admin unranked rebuild`: every Unranked rating from the game reports, audit-logged.
pub async fn rebuild_unranked_ratings(pool: &PgPool, actor: &str) -> anyhow::Result<accounts::unranked::Rebuilt> {
    let done = accounts::unranked::rebuild(pool).await?;
    store::audit(
        pool,
        actor,
        "unranked.rebuild",
        None,
        serde_json::json!({ "players": done.players, "games": done.games }),
    )
    .await?;
    Ok(done)
}

/// What `admin ranked void` did (or, with `dry_run`, would do).
#[derive(Debug, Clone)]
pub struct Voided {
    /// The set's status before (`COMPLETE` or `ABANDONED`).
    pub previous_status: String,
    /// The set's own rating changes, deleted.
    pub deleted: usize,
    /// Rating changes settled since the set (the replayed window, the set's own included).
    pub window: usize,
    /// Later rating changes whose values changed.
    pub rerated: usize,
    /// Players whose rating changed: (uid, connect code, before, after), biggest change first.
    pub moved: Vec<(uuid::Uuid, Option<String>, f64, f64)>,
    pub ranks: accounts::ranked::Recomputed,
}

/// `admin ranked void`: voids a rated ranked set as if it had never been played, in one
/// transaction with `ratings` locked against settles.
///
/// Elo depends on the order of sets, so every rating change settled since the set is replayed
/// without it ([`common::ranked::rerate`]): the set's players' later sets, their opponents' later
/// sets, and so on. First the window is replayed unchanged, and the void is refused unless that
/// reproduces every stored row and every player's `ratings` row exactly (a history corrected by
/// hand, or rated under rules `rerate` does not know, needs a look first). Then the later rows and
/// the moved players' ratings are rewritten, the set's own rows deleted (its players get back the
/// rated set, and the win or loss), the set marked `TERMINATED` with `voided by admin: <reason>`,
/// ranks and RDs recomputed, and an audit row (`ranked.void_set`) keeps every old value.
/// `dry_run` does all of it and rolls back.
pub async fn void_ranked_set(
    pool: &PgPool,
    actor: &str,
    match_id: &str,
    reason: &str,
    dry_run: bool,
) -> anyhow::Result<Voided> {
    use common::ranked::{rerate, StoredChange};
    use std::collections::HashMap;
    use uuid::Uuid;

    anyhow::ensure!(!reason.trim().is_empty(), "a reason is required");
    let mut tx = pool.begin().await?;
    // EXCLUSIVE, not recompute's SHARE ROW EXCLUSIVE: a settle's `SELECT ... FOR UPDATE` on two
    // rows waits here too, so it cannot hold a row this rewrites.
    sqlx::query("LOCK TABLE ratings IN EXCLUSIVE MODE").execute(&mut *tx).await?;
    // (`game`: a set re-rates only the later sets of its own game's Ranked.)
    let row: Option<(i16, String, Option<Uuid>, Option<String>, String)> =
        sqlx::query_as("SELECT mode, status, winner, end_reason, game FROM mm_matches WHERE match_id = $1 FOR UPDATE")
            .bind(match_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((mode, status, winner, end_reason, game)) = row else { anyhow::bail!("no match {match_id:?}") };
    anyhow::ensure!(mode == accounts::ranked::MODE_RANKED, "{match_id} is not a ranked set");
    anyhow::ensure!(
        status == "COMPLETE" || status == "ABANDONED",
        "{match_id} is {status}: only a COMPLETE or ABANDONED set is rated"
    );

    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        i64,
        Uuid,
        String,
        Option<Uuid>,
        f64,
        f64,
        f64,
        f64,
        f64,
        i32,
        chrono::DateTime<chrono::Utc>,
        Option<f64>,
    )> = sqlx::query_as(
        "SELECT id, uid, match_id, opponent, score, rating_before, rating_after, opponent_rating, k,
                sets_before, created_at, settled_before
           FROM rating_events
          WHERE created_at >= (SELECT min(created_at) FROM rating_events WHERE match_id = $1) AND game = $2
          ORDER BY created_at, id",
    )
    .bind(match_id)
    .bind(&game)
    .fetch_all(&mut *tx)
    .await?;
    let window: Vec<StoredChange> = rows
        .into_iter()
        .map(|(id, uid, match_id, opponent, score, rating_before, rating_after, opponent_rating, k, n, at, settled)| {
            StoredChange {
                id,
                uid,
                match_id,
                opponent,
                score,
                rating_before,
                rating_after,
                opponent_rating,
                k,
                sets_before: n.max(0) as u32,
                at,
                settled_before: settled,
            }
        })
        .collect();
    let own: Vec<&StoredChange> = window.iter().filter(|s| s.match_id == match_id).collect();
    anyhow::ensure!(!own.is_empty(), "{match_id} changed nobody's rating");

    // The stored history must be what replaying it gives, and end where `ratings` stands.
    let (same, same_finals) = rerate(&window, &[]);
    if let Some((r, s)) = same.iter().zip(&window).find(|(r, s)| !r.matches(s)) {
        anyhow::bail!(
            "replaying the rating history does not reproduce rating_events row {} ({} in {}): stored \
             {} -> {} against {} (k {}, {} sets before), replayed {} -> {} against {} (k {}, {} sets before); \
             nothing was changed",
            s.id,
            s.uid,
            s.match_id,
            s.rating_before,
            s.rating_after,
            s.opponent_rating,
            s.k,
            s.sets_before,
            r.rating_before,
            r.rating_after,
            r.opponent_rating,
            r.k,
            r.sets_before
        );
    }
    let mut last: HashMap<Uuid, &StoredChange> = HashMap::new();
    for s in &window {
        last.insert(s.uid, s);
    }
    let uids: Vec<Uuid> = last.keys().copied().collect();
    let stored: Vec<(Uuid, f64, i32, f64)> = sqlx::query_as(
        "SELECT uid, rating, sets_played, COALESCE(settled, sets_played) FROM ratings WHERE uid = ANY($1) AND game = $2",
    )
    .bind(&uids)
    .bind(&game)
    .fetch_all(&mut *tx)
    .await?;
    for (uid, rating, n, settled) in &stored {
        let s = last[uid];
        let replayed = same_finals[uid].settled;
        anyhow::ensure!(
            common::ranked::same_value(*rating, s.rating_after)
                && *n == s.sets_before as i32 + 1
                && common::ranked::same_value(*settled, replayed),
            "ratings row of {uid} ({rating}, {n} sets, settled {settled}) is not where its last rating change \
             left it ({}, {} sets, settled {replayed}); nothing was changed",
            s.rating_after,
            s.sets_before + 1
        );
    }

    let removed: Vec<i64> = own.iter().map(|s| s.id).collect();
    let (rerated, finals) = rerate(&window, &removed);
    let by_id: HashMap<i64, &StoredChange> = window.iter().map(|s| (s.id, s)).collect();
    let changed: Vec<_> = rerated.iter().filter(|r| !r.matches(by_id[&r.id])).collect();
    sqlx::query(
        "UPDATE rating_events e
            SET rating_before = v.rb, rating_after = v.ra, opponent_rating = v.o, k = v.k, sets_before = v.n,
                settled_before = v.s
           FROM unnest($1::bigint[], $2::float8[], $3::float8[], $4::float8[], $5::float8[], $6::int[], $7::float8[])
                AS v(id, rb, ra, o, k, n, s)
          WHERE e.id = v.id",
    )
    .bind(changed.iter().map(|r| r.id).collect::<Vec<_>>())
    .bind(changed.iter().map(|r| r.rating_before).collect::<Vec<_>>())
    .bind(changed.iter().map(|r| r.rating_after).collect::<Vec<_>>())
    .bind(changed.iter().map(|r| r.opponent_rating).collect::<Vec<_>>())
    .bind(changed.iter().map(|r| r.k).collect::<Vec<_>>())
    .bind(changed.iter().map(|r| r.sets_before as i32).collect::<Vec<_>>())
    .bind(changed.iter().map(|r| r.settled_before).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?;

    // Every player of the window ends where the replay leaves them; the set's players also get
    // back the rated set and its win or loss.
    let score: HashMap<Uuid, f64> = own.iter().map(|s| (s.uid, s.score)).collect();
    let mut moved = vec![];
    for uid in &uids {
        let (before, mut after) = (last[uid].rating_after, finals[uid]);
        // A player whose only changes in the window were the set's own is left at the set's start,
        // its evidence already lowered for the time away before it; but the next settle counts time
        // away from their previous set again, so that time comes back off.
        if let Some(gone) = own.iter().find(|s| s.uid == *uid && last[uid].id == s.id && s.settled_before.is_some()) {
            let previous: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
                "SELECT max(created_at) FROM rating_events WHERE uid = $1 AND game = $2 AND match_id <> $3
                    AND created_at <= $4",
            )
            .bind(uid)
            .bind(&game)
            .bind(match_id)
            .bind(gone.at)
            .fetch_one(&mut *tx)
            .await?;
            after.settled =
                common::ranked::unidle(after.settled, previous.map(|p| gone.at.timestamp() - p.timestamp()));
        }
        let s = score.get(uid);
        sqlx::query(
            "UPDATE ratings SET rating = $2, sets_played = $3, wins = wins - $4, losses = losses - $5, settled = $7
              WHERE uid = $1 AND game = $6",
        )
        .bind(uid)
        .bind(after.rating)
        .bind(after.sets_played as i32)
        .bind(i32::from(s.is_some_and(|&s| s > 0.5)))
        .bind(i32::from(s.is_some_and(|&s| s < 0.5)))
        .bind(&game)
        .bind(after.settled)
        .execute(&mut *tx)
        .await?;
        if after.rating != before {
            moved.push((*uid, before, after.rating));
        }
    }
    let deleted = sqlx::query("DELETE FROM rating_events WHERE match_id = $1")
        .bind(match_id)
        .execute(&mut *tx)
        .await?
        .rows_affected() as usize;
    // Nor does it count toward anyone's Ranked cooldown any more.
    sqlx::query(
        "UPDATE mm_matches SET status = 'TERMINATED', winner = NULL, end_reason = $2, fault = NULL WHERE match_id = $1",
    )
    .bind(match_id)
    .bind(format!("voided by admin: {reason}"))
    .execute(&mut *tx)
    .await?;
    let ranks = accounts::ranked::recompute_tiers_in(&mut tx).await?;

    let values = |s: &StoredChange| {
        serde_json::json!({
            "rating_before": s.rating_before, "rating_after": s.rating_after,
            "opponent_rating": s.opponent_rating, "sets_before": s.sets_before,
            "settled_before": s.settled_before,
        })
    };
    let detail = serde_json::json!({
        "reason": reason,
        "previous_status": status,
        "previous_winner": winner,
        "previous_end_reason": end_reason,
        "events": own.iter().map(|s| serde_json::json!({
            "id": s.id, "uid": s.uid, "score": s.score, "rating_before": s.rating_before,
            "rating_after": s.rating_after, "sets_before": s.sets_before,
        })).collect::<Vec<_>>(),
        "rerated": changed.iter().map(|r| serde_json::json!({
            "id": r.id, "uid": by_id[&r.id].uid, "match_id": by_id[&r.id].match_id,
            "before": values(by_id[&r.id]),
            "after": {
                "rating_before": r.rating_before, "rating_after": r.rating_after,
                "opponent_rating": r.opponent_rating, "sets_before": r.sets_before,
                "settled_before": r.settled_before,
            },
        })).collect::<Vec<_>>(),
        "ratings": moved.iter().map(|(u, b, a)| (u.to_string(), serde_json::json!([b, a])))
            .collect::<serde_json::Map<_, _>>(),
    });
    sqlx::query("INSERT INTO audit_log (actor, action, target, detail) VALUES ($1, 'ranked.void_set', $2, $3)")
        .bind(actor)
        .bind(match_id)
        .bind(&detail)
        .execute(&mut *tx)
        .await?;

    let codes: HashMap<Uuid, Option<String>> =
        sqlx::query_as::<_, (Uuid, Option<String>)>("SELECT uid, connect_code FROM users WHERE uid = ANY($1)")
            .bind(&uids)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    if dry_run {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    moved.sort_by(|a, b| (b.2 - b.1).abs().total_cmp(&(a.2 - a.1).abs()));
    Ok(Voided {
        previous_status: status,
        deleted,
        window: window.len(),
        rerated: changed.len(),
        moved: moved.into_iter().map(|(u, b, a)| (u, codes.get(&u).cloned().flatten(), b, a)).collect(),
        ranks,
    })
}

/// A bug report as `admin bug list` / `admin bug show` print it (`migrations/0011_bug_reports.sql`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct BugReportRow {
    pub id: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub uid: Option<uuid::Uuid>,
    pub connect_code: Option<String>,
    pub display_name: Option<String>,
    pub description: String,
    pub launcher_version: String,
    pub platform: String,
    /// The zip's size, or `None` when no zip came (yet).
    pub logs_bytes: Option<i64>,
    pub resolved_at: Option<chrono::DateTime<chrono::Utc>>,
    pub resolution: String,
}

const BUG_REPORT_COLUMNS: &str = "b.id, b.created_at, b.uid, u.connect_code, u.display_name, b.description,
    b.launcher_version, b.platform, b.logs_bytes, b.resolved_at, b.resolution
    FROM bug_reports b LEFT JOIN users u ON u.uid = b.uid";

/// Newest first: the unresolved ones, or with `all` the resolved ones too.
pub async fn bug_reports(pool: &PgPool, all: bool, limit: i64) -> anyhow::Result<Vec<BugReportRow>> {
    Ok(sqlx::query_as::<_, BugReportRow>(&format!(
        "SELECT {BUG_REPORT_COLUMNS} WHERE $1 OR b.resolved_at IS NULL ORDER BY b.id DESC LIMIT $2"
    ))
    .bind(all)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn bug_report(pool: &PgPool, id: i64) -> anyhow::Result<BugReportRow> {
    sqlx::query_as::<_, BugReportRow>(&format!("SELECT {BUG_REPORT_COLUMNS} WHERE b.id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no bug report #{id}"))
}

/// Marks a report resolved, with an optional note (it leaves `bug list`). `false` if there is no
/// such unresolved report.
pub async fn resolve_bug_report(pool: &PgPool, actor: &str, id: i64, note: &str) -> anyhow::Result<bool> {
    let done = sqlx::query(
        "UPDATE bug_reports SET resolved_at = now(), resolution = $2 WHERE id = $1 AND resolved_at IS NULL",
    )
    .bind(id)
    .bind(note)
    .execute(pool)
    .await?
    .rows_affected()
        == 1;
    if done {
        store::audit(pool, actor, "bug_report.resolve", Some(&id.to_string()), serde_json::json!({"note": note}))
            .await?;
    }
    Ok(done)
}

/// Puts a resolved report back on the list. `false` if there is no such resolved report.
pub async fn reopen_bug_report(pool: &PgPool, actor: &str, id: i64) -> anyhow::Result<bool> {
    let done = sqlx::query("UPDATE bug_reports SET resolved_at = NULL WHERE id = $1 AND resolved_at IS NOT NULL")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        == 1;
    if done {
        store::audit(pool, actor, "bug_report.reopen", Some(&id.to_string()), serde_json::json!({})).await?;
    }
    Ok(done)
}

/// Deletes reports and their zips in `dir`: the ids given, or with `ids` empty every resolved
/// report. The zips go first, so a report is never left pointing at nothing it claims to have.
/// Returns the ids deleted.
pub async fn delete_bug_reports(
    pool: &PgPool,
    actor: &str,
    dir: &std::path::Path,
    ids: &[i64],
) -> anyhow::Result<Vec<i64>> {
    let found: Vec<i64> = if ids.is_empty() {
        sqlx::query_scalar("SELECT id FROM bug_reports WHERE resolved_at IS NOT NULL ORDER BY id")
            .fetch_all(pool)
            .await?
    } else {
        sqlx::query_scalar("SELECT id FROM bug_reports WHERE id = ANY($1) ORDER BY id")
            .bind(ids)
            .fetch_all(pool)
            .await?
    };
    for &id in &found {
        let path = accounts::bug_reports::logs_path(dir, id);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => anyhow::bail!("deleting {}: {e}", path.display()),
        }
        sqlx::query("DELETE FROM bug_reports WHERE id = $1").bind(id).execute(pool).await?;
    }
    if !found.is_empty() {
        store::audit(pool, actor, "bug_report.delete", None, serde_json::json!({"ids": found})).await?;
    }
    Ok(found)
}

/// What `ruleset delete` / `ruleset rename` changed: the versions (code, version, name before),
/// and the ruleset's other versions it left alone.
#[derive(Debug)]
pub struct RulesetChange {
    pub changed: Vec<(String, i32, String)>,
    pub others: Vec<(String, i32)>,
}

/// The published versions `code` names: itself, or with `all_versions` every version of its
/// ruleset; and the ruleset's other versions. Locked for the transaction.
async fn ruleset_versions(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    code: &str,
    all_versions: bool,
) -> anyhow::Result<RulesetChange> {
    let code = common::rules::parse_ruleset_code(code).ok_or_else(|| anyhow::anyhow!("{code:?} is no ruleset code"))?;
    let lineage: uuid::Uuid = sqlx::query_scalar("SELECT lineage FROM rulesets WHERE code = $1")
        .bind(&code)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no ruleset {code}"))?;
    let rows: Vec<(String, i32, String)> =
        sqlx::query_as("SELECT code, version, name FROM rulesets WHERE lineage = $1 ORDER BY version FOR UPDATE")
            .bind(lineage)
            .fetch_all(&mut **tx)
            .await?;
    let (changed, others): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| all_versions || r.0 == code);
    Ok(RulesetChange { changed, others: others.into_iter().map(|(c, v, _)| (c, v)).collect() })
}

/// Lets this transaction change published rulesets (0014_ruleset_plays.sql).
async fn ruleset_admin(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> sqlx::Result<()> {
    sqlx::query("SET LOCAL pp.ruleset_admin = 'on'").execute(&mut **tx).await.map(|_| ())
}

async fn audit_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    actor: &str,
    action: &str,
    target: &str,
    detail: serde_json::Value,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO audit_log (actor, action, target, detail) VALUES ($1, $2, $3, $4)")
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(sqlx::types::Json(detail))
        .execute(&mut **tx)
        .await
        .map(|_| ())
}

/// Starts a cooldown for an account (`pp-admin cooldown add`): it may not search `scope` for
/// `length` from now. Audit-logged. Returns its id.
pub async fn add_cooldown(
    pool: &PgPool,
    actor: &str,
    uid: uuid::Uuid,
    length: chrono::Duration,
    note: &str,
) -> anyhow::Result<i64> {
    use common::cooldown;
    let mut tx = pool.begin().await?;
    let now = chrono::Utc::now();
    let id =
        cooldown::add(&mut *tx, uid, cooldown::SCOPE_RANKED, cooldown::REASON_ADMIN, note, now, length, actor, false)
            .await?;
    let detail = serde_json::json!({"id": id, "scope": cooldown::SCOPE_RANKED, "length": cooldown::format_duration(length),
                                    "ends_at": now + length, "note": note});
    audit_tx(&mut tx, actor, "cooldown.add", &uid.to_string(), detail).await?;
    tx.commit().await?;
    Ok(id)
}

/// Ends cooldowns now (`pp-admin cooldown remove`): the one with `id`, or every running one of
/// `uid`. Their rows stay (`cooldown list --ended`), and their launcher popups are done.
/// Audit-logged. Returns the ids it ended.
pub async fn end_cooldowns(
    pool: &PgPool,
    actor: &str,
    id: Option<i64>,
    uid: Option<uuid::Uuid>,
) -> anyhow::Result<Vec<i64>> {
    let mut tx = pool.begin().await?;
    let ended: Vec<(i64, uuid::Uuid, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "UPDATE cooldowns c SET ends_at = now(), notice_pending = false FROM cooldowns old
          WHERE old.id = c.id AND c.ends_at > now() AND ($1::bigint IS NULL OR c.id = $1)
            AND ($2::uuid IS NULL OR c.uid = $2) AND ($1::bigint IS NOT NULL OR $2::uuid IS NOT NULL)
         RETURNING c.id, c.uid, old.ends_at",
    )
    .bind(id)
    .bind(uid)
    .fetch_all(&mut *tx)
    .await?;
    for (id, uid, was) in &ended {
        audit_tx(&mut tx, actor, "cooldown.remove", &uid.to_string(), serde_json::json!({"id": id, "was_until": was}))
            .await?;
    }
    tx.commit().await?;
    Ok(ended.into_iter().map(|(id, _, _)| id).collect())
}

/// Ranked cooldowns of the match quality's own rule (3 sets ended on the player's own end in a
/// day, `mm_matches.fault`): no `cooldowns` row; `ranked unfault` ends one. Player and until when,
/// those still running.
pub async fn fault_cooldowns(
    pool: &PgPool,
) -> anyhow::Result<Vec<(uuid::Uuid, Option<String>, chrono::DateTime<chrono::Utc>)>> {
    Ok(sqlx::query_as(
        "SELECT f.fault, u.connect_code, f.until FROM (
             SELECT fault, max(ended_at) + make_interval(secs => $3) AS until FROM mm_matches
              WHERE fault IS NOT NULL AND ended_at > now() - make_interval(secs => $1)
              GROUP BY fault HAVING count(*) >= $2) f
           LEFT JOIN users u ON u.uid = f.fault
          WHERE f.until > now() ORDER BY f.until DESC",
    )
    .bind(common::ranked::COOLDOWN_WINDOW.num_seconds() as f64)
    .bind(common::ranked::COOLDOWN_FAULTS)
    .bind(common::ranked::COOLDOWN.num_seconds() as f64)
    .fetch_all(pool)
    .await?)
}

/// A Ranked set that ended on one player's own end, their PC or connection (`mm_matches.fault`,
/// 0027): [`common::ranked::COOLDOWN_FAULTS`] in a day are a Ranked cooldown.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FaultRow {
    pub match_id: String,
    pub fault: uuid::Uuid,
    pub connect_code: Option<String>,
    pub status: String,
    pub end_reason: Option<String>,
    pub ended_at: chrono::DateTime<chrono::Utc>,
}

/// The sets of the last `days` that ended on a player's own end (one player's, with `uid`),
/// newest first.
pub async fn ranked_faults(pool: &PgPool, uid: Option<uuid::Uuid>, days: i64) -> anyhow::Result<Vec<FaultRow>> {
    Ok(sqlx::query_as(
        "SELECT m.match_id, m.fault, u.connect_code, m.status, m.end_reason, m.ended_at
           FROM mm_matches m LEFT JOIN users u ON u.uid = m.fault
          WHERE m.fault IS NOT NULL AND m.ended_at > now() - make_interval(days => $1)
            AND ($2::uuid IS NULL OR m.fault = $2)
          ORDER BY m.ended_at DESC",
    )
    .bind(days as i32)
    .bind(uid)
    .fetch_all(pool)
    .await?)
}

/// Takes a set off its player's fault count (its result stays as it is): a cooldown it was part of
/// ends if fewer than [`common::ranked::COOLDOWN_FAULTS`] are left. Audit-logged. Returns the player
/// it was on, or `None` for a set with no fault.
pub async fn unfault_ranked_set(
    pool: &PgPool,
    actor: &str,
    match_id: &str,
    reason: &str,
) -> anyhow::Result<Option<uuid::Uuid>> {
    let mut tx = pool.begin().await?;
    let fault: Option<uuid::Uuid> = sqlx::query_scalar(
        "UPDATE mm_matches m SET fault = NULL FROM mm_matches old
          WHERE m.match_id = $1 AND old.match_id = m.match_id AND old.fault IS NOT NULL
         RETURNING old.fault",
    )
    .bind(match_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(uid) = fault {
        let detail = serde_json::json!({"reason": reason, "fault": uid});
        audit_tx(&mut tx, actor, "ranked.unfault", match_id, detail).await?;
    }
    tx.commit().await?;
    Ok(fault)
}

/// Deletes a published ruleset version (with `all_versions`, the whole ruleset) for good: its
/// game count, and every account's remembered or recent use of it; drafts made from it keep their
/// rules but no longer edit it. Match history keeps the name it was played under (its link finds
/// nothing). A room playing it in mm plays it on until its rules change.
pub async fn delete_ruleset(
    pool: &PgPool,
    actor: &str,
    code: &str,
    all_versions: bool,
) -> anyhow::Result<RulesetChange> {
    let mut tx = pool.begin().await?;
    ruleset_admin(&mut tx).await?;
    let change = ruleset_versions(&mut tx, code, all_versions).await?;
    let codes: Vec<&str> = change.changed.iter().map(|r| r.0.as_str()).collect();
    sqlx::query("DELETE FROM remembered_rulesets WHERE code = ANY($1)").bind(&codes).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM ruleset_recent WHERE code = ANY($1)").bind(&codes).execute(&mut *tx).await?;
    sqlx::query("UPDATE ruleset_drafts SET based_on = NULL WHERE based_on = ANY($1)")
        .bind(&codes)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM rulesets WHERE code = ANY($1)").bind(&codes).execute(&mut *tx).await?;
    audit_tx(
        &mut tx,
        actor,
        "ruleset.delete",
        &codes.join(","),
        serde_json::json!({"versions": change.changed.iter().map(|(c, v, n)| serde_json::json!({"code": c, "version": v, "name": n})).collect::<Vec<_>>()}),
    )
    .await?;
    tx.commit().await?;
    Ok(change)
}

/// Renames a published ruleset version (with `all_versions`, every version of the ruleset): the
/// name in its row and its JSON, and so its hash (`Ruleset::hash` covers the name). The name must
/// pass the publisher's own rule (`Ruleset::validate`). Match history keeps the name and hash it
/// was played under.
pub async fn rename_ruleset(
    pool: &PgPool,
    actor: &str,
    code: &str,
    name: &str,
    all_versions: bool,
) -> anyhow::Result<RulesetChange> {
    let mut tx = pool.begin().await?;
    ruleset_admin(&mut tx).await?;
    let change = ruleset_versions(&mut tx, code, all_versions).await?;
    for (code, _, _) in &change.changed {
        let json: String =
            sqlx::query_scalar("SELECT json FROM rulesets WHERE code = $1").bind(code).fetch_one(&mut *tx).await?;
        let mut r: common::rules::Ruleset = serde_json::from_str(&json)?;
        r.name = name.to_string();
        r.validate().map_err(|e| anyhow::anyhow!("{name:?}: {e}"))?;
        sqlx::query("UPDATE rulesets SET name = $2, json = $3, hash = $4 WHERE code = $1")
            .bind(code)
            .bind(name)
            .bind(r.canonical_json())
            .bind(r.hash())
            .execute(&mut *tx)
            .await?;
    }
    audit_tx(
        &mut tx,
        actor,
        "ruleset.rename",
        &change.changed.iter().map(|r| r.0.as_str()).collect::<Vec<_>>().join(","),
        serde_json::json!({"to": name, "versions": change.changed.iter().map(|(c, v, n)| serde_json::json!({"code": c, "version": v, "from": n})).collect::<Vec<_>>()}),
    )
    .await?;
    tx.commit().await?;
    Ok(change)
}

// ---- Speed (`common::speed`, docs/design/speed-check.md): log only, nothing is refused ----

/// One thing a player's PC did, as `speed_reports` and `speed_checks` have it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SpeedEventRow {
    pub at: chrono::DateTime<chrono::Utc>,
    /// `game` (a speed report) or `check` (the waiting room).
    pub kind: String,
    pub mode: String,
    pub match_id: Option<String>,
    pub frames: Option<i32>,
    pub fps: Option<f32>,
    pub own_late: Option<f32>,
    pub followed: Option<f32>,
    pub peer_fps: Option<f32>,
    pub windows: Option<Vec<f32>>,
    pub backend: Option<String>,
    pub platform: String,
    pub app_version: String,
    /// The engine that ran the game (`dolphin`, `emissary`; `common::client_engine`) and its version.
    pub engine: String,
    pub engine_version: String,
    // The game's input delay and what it cost on this screen (`common::speed::GameDelay`; games
    // of builds before 2026-10-22 have none).
    pub delay: Option<i16>,
    pub delay_profile: Option<String>,
    pub delay_asked: Option<String>,
    pub delay_fixed: Option<bool>,
    pub rtt_start: Option<f32>,
    pub ping: Option<f32>,
    pub jitter: Option<f32>,
    pub rollbacks: Option<f32>,
    pub depth: Option<f32>,
    pub rollback_ms: Option<f32>,
    pub late_after_rollback: Option<f32>,
    pub hitches: Option<f32>,
    pub waits: Option<i32>,
    pub wait_ms: Option<f32>,
    pub resim_ms: Option<f32>,
}

impl SpeedEventRow {
    /// A game's speed as its game sent it.
    pub fn perf(&self) -> Option<common::speed::GamePerf> {
        (self.kind == "game").then(|| common::speed::GamePerf {
            frames: self.frames.unwrap_or(0).max(0) as u32,
            fps: self.fps.unwrap_or(0.0) as f64,
            own_late: self.own_late.unwrap_or(0.0) as f64,
            followed: self.followed.unwrap_or(0.0) as f64,
            peer_fps: self.peer_fps.map(f64::from),
            slow: false,
            peer_slow: false,
            delay: self.game_delay(),
        })
    }

    fn game_delay(&self) -> Option<Box<common::speed::GameDelay>> {
        let f = |v: Option<f32>| v.unwrap_or(0.0) as f64;
        Some(Box::new(common::speed::GameDelay {
            delay: self.delay?.max(0) as u32,
            delay_profile: self.delay_profile.clone()?,
            delay_asked: self.delay_asked.clone().unwrap_or_default(),
            delay_fixed: self.delay_fixed.unwrap_or(false),
            rtt_start: self.rtt_start.map_or(-1.0, f64::from),
            ping: f(self.ping),
            jitter: f(self.jitter),
            rollbacks: f(self.rollbacks),
            depth: f(self.depth),
            rollback_ms: f(self.rollback_ms),
            late_after_rollback: f(self.late_after_rollback),
            hitches: f(self.hitches),
            waits: self.waits.unwrap_or(0).max(0) as u32,
            wait_ms: f(self.wait_ms),
            resim_ms: f(self.resim_ms),
        }))
    }

    pub fn check(&self) -> Option<common::speed::Check> {
        let w: Vec<f64> = self.windows.as_ref()?.iter().map(|w| *w as f64).collect();
        Some(common::speed::check_verdict(&w))
    }

    /// What the lock rule reads: Ranked games and every check.
    pub fn event(&self) -> Option<common::speed::Event> {
        match self.kind.as_str() {
            "game" if self.mode == "ranked" => {
                Some(common::speed::Event::RankedGame { slow: self.perf()?.slow_game() })
            }
            "check" => Some(common::speed::Event::Check(self.check()?)),
            _ => None,
        }
    }
}

/// A player's games and checks of the last `days` days, oldest first.
pub async fn speed_events(pool: &PgPool, uid: uuid::Uuid, days: i64) -> anyhow::Result<Vec<SpeedEventRow>> {
    Ok(sqlx::query_as::<_, SpeedEventRow>(
        "SELECT created_at AS at, 'game' AS kind, mode, match_id, frames, fps, own_late, followed, peer_fps,
                NULL::real[] AS windows, NULL::text AS backend, platform, app_version, engine, engine_version,
                delay, delay_profile, delay_asked, delay_fixed, rtt_start, ping, jitter, rollbacks, depth,
                rollback_ms, late_after_rollback, hitches, waits, wait_ms, resim_ms
           FROM speed_reports WHERE uid = $1 AND created_at > now() - make_interval(days => $2::int)
         UNION ALL
         SELECT created_at, 'check', mode, NULL, NULL, NULL, NULL, NULL, NULL, windows, backend, platform, app_version,
                engine, engine_version, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL
           FROM speed_checks WHERE uid = $1 AND created_at > now() - make_interval(days => $2::int)
         ORDER BY at",
    )
    .bind(uid)
    .bind(days as i32)
    .fetch_all(pool)
    .await?)
}

/// A player the rule would lock out of Ranked now.
#[derive(Debug, Clone)]
pub struct SpeedLocked {
    pub uid: uuid::Uuid,
    pub connect_code: Option<String>,
    pub display_name: Option<String>,
    /// Slow Ranked games in a row with no passing check since.
    pub streak: u32,
    /// The last Ranked game.
    pub last: SpeedEventRow,
}

/// Everyone with a slow Ranked game in the last `days` days whom the rule would lock now, by
/// their history over those days, latest first. `engine`: only players with a slow Ranked game
/// on that engine (the rule still reads all their games).
pub async fn speed_locked(pool: &PgPool, days: i64, engine: Option<&str>) -> anyhow::Result<Vec<SpeedLocked>> {
    use common::speed::{MIN_GAME_FRAMES, SLOW_FPS, SLOW_OWN_LATE};
    let candidates: Vec<(uuid::Uuid, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT DISTINCT r.uid, u.connect_code, u.display_name
           FROM speed_reports r LEFT JOIN users u ON u.uid = r.uid
          WHERE r.mode = 'ranked' AND r.frames >= $1 AND r.fps < $2 AND r.own_late > $3
            AND r.created_at > now() - make_interval(days => $4::int)
            AND ($5::text IS NULL OR r.engine = $5)",
    )
    .bind(MIN_GAME_FRAMES as i32)
    .bind(SLOW_FPS as f32)
    .bind(SLOW_OWN_LATE as f32)
    .bind(days as i32)
    .bind(engine)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for (uid, connect_code, display_name) in candidates {
        let rows = speed_events(pool, uid, days).await?;
        let events: Vec<_> = rows.iter().filter_map(SpeedEventRow::event).collect();
        if !common::speed::locked(&events) {
            continue;
        }
        let streak = common::speed::slow_streak(&events);
        if let Some(last) = rows.into_iter().rev().find(|r| r.kind == "game" && r.mode == "ranked") {
            out.push(SpeedLocked { uid, connect_code, display_name, streak, last });
        }
    }
    out.sort_by(|a, b| b.last.at.cmp(&a.last.at));
    Ok(out)
}

/// Waiting-room checks of one platform, engine and video backend.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpeedCheckCounts {
    pub platform: String,
    pub engine: String,
    pub backend: String,
    pub pass: i64,
    pub slow: i64,
    pub unsure: i64,
    pub players: i64,
}

/// Games of one mode on one engine (each player's own report of a game).
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct SpeedGameCounts {
    pub mode: String,
    pub engine: String,
    pub reported: i64,
    /// This PC's own slowness.
    pub slow: i64,
    /// Players with a slow one.
    pub slow_players: i64,
    /// Reports that ended in a desync.
    pub desynced: i64,
}

/// Games by the engines of their players (each side reported it): `dolphin+emissary`.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct SpeedPairCounts {
    pub engines: String,
    pub games: i64,
    /// Games a player's report says desynced.
    pub desynced: i64,
}

/// The numbers over the last `days` days.
#[derive(Debug, Clone, Default)]
pub struct SpeedSummary {
    /// Per mode and engine, most reported first.
    pub games: Vec<SpeedGameCounts>,
    /// Games with a report from two or more players, by their engines.
    pub pairs: Vec<SpeedPairCounts>,
    pub checks: Vec<SpeedCheckCounts>,
    /// Players the Ranked rule would lock now.
    pub locked: usize,
}

/// `engine`: only that engine's reports and checks, and only games one of whose players ran it.
pub async fn speed_summary(pool: &PgPool, days: i64, engine: Option<&str>) -> anyhow::Result<SpeedSummary> {
    use common::speed::{Check, MIN_GAME_FRAMES, SLOW_FPS, SLOW_OWN_LATE};
    let games: Vec<SpeedGameCounts> = sqlx::query_as(
        "SELECT mode, engine, count(*) AS reported,
                count(*) FILTER (WHERE frames >= $1 AND fps < $2 AND own_late > $3) AS slow,
                count(DISTINCT uid) FILTER (WHERE frames >= $1 AND fps < $2 AND own_late > $3) AS slow_players,
                count(*) FILTER (WHERE end_method = 'desync') AS desynced
           FROM speed_reports WHERE created_at > now() - make_interval(days => $4::int)
            AND ($5::text IS NULL OR engine = $5)
          GROUP BY mode, engine ORDER BY count(*) DESC, mode, engine",
    )
    .bind(MIN_GAME_FRAMES as i32)
    .bind(SLOW_FPS as f32)
    .bind(SLOW_OWN_LATE as f32)
    .bind(days as i32)
    .bind(engine)
    .fetch_all(pool)
    .await?;
    let pairs: Vec<SpeedPairCounts> = sqlx::query_as(
        "SELECT engines, count(*) AS games, count(*) FILTER (WHERE desynced) AS desynced
           FROM (SELECT string_agg(engine, '+' ORDER BY engine) AS engines,
                        bool_or(end_method = 'desync') AS desynced,
                        bool_or($2::text IS NULL OR engine = $2) AS wanted
                   FROM speed_reports WHERE created_at > now() - make_interval(days => $1::int)
                  GROUP BY game_uid HAVING count(*) >= 2) g
          WHERE wanted
          GROUP BY engines ORDER BY count(*) DESC, engines",
    )
    .bind(days as i32)
    .bind(engine)
    .fetch_all(pool)
    .await?;
    let rows: Vec<(uuid::Uuid, String, String, String, Vec<f32>)> = sqlx::query_as(
        "SELECT uid, platform, engine, backend, windows FROM speed_checks
          WHERE created_at > now() - make_interval(days => $1::int) AND ($2::text IS NULL OR engine = $2)",
    )
    .bind(days as i32)
    .bind(engine)
    .fetch_all(pool)
    .await?;
    type Counts = (SpeedCheckCounts, std::collections::HashSet<uuid::Uuid>);
    let mut by: std::collections::BTreeMap<(String, String, String), Counts> = Default::default();
    for (uid, platform, engine, backend, windows) in rows {
        let w: Vec<f64> = windows.iter().map(|w| *w as f64).collect();
        let (c, who) = by.entry((platform.clone(), engine.clone(), backend.clone())).or_insert_with(|| {
            (SpeedCheckCounts { platform, engine, backend, ..Default::default() }, Default::default())
        });
        match common::speed::check_verdict(&w) {
            Check::Pass => c.pass += 1,
            Check::Slow => c.slow += 1,
            Check::Unsure => c.unsure += 1,
        }
        who.insert(uid);
    }
    let checks = by.into_values().map(|(c, who)| SpeedCheckCounts { players: who.len() as i64, ..c }).collect();
    Ok(SpeedSummary { games, pairs, checks, locked: speed_locked(pool, days, engine).await?.len() })
}
/// The searches and waits `stats` prints (shared with accounts' `queueEta`).
pub use accounts::queue_stats::{
    hourly_waits, join_queue_searches, queue_searches, searches_by_game, wait_quantile, HourWait, QueueSearch, QueueSearchRow,
    MIN_SEARCHES, QUEUE_REJOIN_SECS, TWOS_REQUEUE_JOIN_SECS,
};
