//! `admin skins`: taking a shared skin down (docs/design/skins-sync.md, migrations/0066_skins.sql).
//! A removed file is never served again (`GET /v1/skins/<sha256>` answers 410), can't be uploaded
//! again, and drops out of every account's shared skins as mm reads them, so no later match names it.
//! mm has the change within its account poll (3 s): `remove` touches the sharing accounts'
//! `updated_at`.

use accounts::store;
use clap::Subcommand;
use serde_json::json;
use sqlx::PgPool;

#[derive(Subcommand)]
pub enum SkinsCmd {
    /// Take a skin down by its SHA-256 (as reports and logs name it).
    Remove {
        sha256: String,
        /// Why (kept with the skin and in audit_log).
        #[arg(long, default_value = "")]
        reason: String,
    },
    /// Undo a `remove`.
    Restore { sha256: String },
    /// Reports of skins, newest first, with the skin's uploader and state.
    Reports {
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
}

/// Takes `sha256` down. Ok(false): no such skin, or already removed.
pub async fn remove(pool: &PgPool, actor: &str, sha256: &str, reason: &str) -> anyhow::Result<bool> {
    let mut tx = pool.begin().await?;
    let done = sqlx::query(
        "UPDATE skins SET status = 'removed', removed_at = now(), removed_reason = NULLIF($2, '')
          WHERE sha256 = $1 AND status <> 'removed'",
    )
    .bind(sha256)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    // mm reads shared skins with the account: the accounts that share it are changed accounts now.
    let sharing = sqlx::query(
        "UPDATE users SET updated_at = now() WHERE uid IN (SELECT uid FROM account_skins WHERE sha256 = $1)",
    )
    .bind(sha256)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    store::audit(pool, actor, "skin.remove", Some(sha256), json!({ "reason": reason, "sharing": sharing })).await?;
    Ok(true)
}

/// Undoes [`remove`]. Ok(false): no such skin, or not removed.
pub async fn restore(pool: &PgPool, actor: &str, sha256: &str) -> anyhow::Result<bool> {
    let mut tx = pool.begin().await?;
    let done = sqlx::query(
        "UPDATE skins SET status = 'ok', removed_at = NULL, removed_reason = NULL WHERE sha256 = $1 AND status = 'removed'",
    )
    .bind(sha256)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query("UPDATE users SET updated_at = now() WHERE uid IN (SELECT uid FROM account_skins WHERE sha256 = $1)")
        .bind(sha256)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    store::audit(pool, actor, "skin.restore", Some(sha256), json!({})).await?;
    Ok(true)
}

pub async fn run(pool: &PgPool, actor: &str, cmd: SkinsCmd) -> anyhow::Result<()> {
    match cmd {
        SkinsCmd::Remove { sha256, reason } => {
            let sha256 = sha256.trim().to_ascii_lowercase();
            if remove(pool, actor, &sha256, &reason).await? {
                println!("skin {sha256} taken down; mm stops passing it within seconds");
            } else {
                anyhow::bail!("no skin {sha256} that is not already removed");
            }
        }
        SkinsCmd::Restore { sha256 } => {
            let sha256 = sha256.trim().to_ascii_lowercase();
            if !restore(pool, actor, &sha256).await? {
                anyhow::bail!("no removed skin {sha256}");
            }
            println!("skin {sha256} restored");
        }
        SkinsCmd::Reports { limit } => {
            type Row = (String, String, chrono::DateTime<chrono::Utc>, Option<String>, Option<String>, String, i32);
            let rows: Vec<Row> = sqlx::query_as(
                "SELECT r.sha256, r.reason, r.created_at, rep.connect_code, up.connect_code, s.status, s.size
                   FROM skin_reports r JOIN skins s ON s.sha256 = r.sha256
                   LEFT JOIN users rep ON rep.uid = r.reporter
                   LEFT JOIN users up ON up.uid = s.uploaded_by
                  ORDER BY r.created_at DESC LIMIT $1",
            )
            .bind(limit.clamp(1, 1000))
            .fetch_all(pool)
            .await?;
            if rows.is_empty() {
                println!("no skin reports");
            }
            for (sha256, reason, at, reporter, uploader, status, size) in rows {
                println!(
                    "{} {sha256} ({size} bytes, {status}, uploaded by {}) reported by {}: {reason}",
                    at.format("%Y-%m-%d %H:%M UTC"),
                    uploader.as_deref().unwrap_or("-"),
                    reporter.as_deref().unwrap_or("-"),
                );
            }
        }
    }
    Ok(())
}
