//! `admin games`: mm's games table published without a deploy (`migrations/0063_games_tables.sql`,
//! docs/design/mod-releases.md section 11). `publish` checks a games.json as mm does and stores it; mm reads the
//! published tables every 30 s and plays the one of the highest version when it is newer than the file it was built
//! with (so a later deploy of a newer `config/games.json` wins), and launchers read the table mm plays within 10
//! minutes. `withdraw` takes one back.

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;

use accounts::store;
use anyhow::Context;
use clap::Subcommand;
use mm::games::{Games, DEFAULT_GAMES};
use serde_json::json;
use sqlx::PgPool;

#[derive(Subcommand)]
pub enum GamesCmd {
    /// Publish a games table (server/config/games.json with the new release; "-": stdin). Its `version` must be
    /// higher than the deployed file's and every published one's. mm plays it within 30 s.
    Publish {
        file: PathBuf,
        /// Why (shown by `status`).
        #[arg(long, default_value = "")]
        note: String,
    },
    /// The deployed file's version, the published tables and which one mm plays.
    Status,
    /// Take a published table back: mm plays the next newest one (or the deployed file) within 30 s.
    Withdraw { version: i64 },
}

/// What `publish` stored.
#[derive(Debug)]
pub struct Published {
    pub version: i64,
    /// Ids the table it replaces (the one mm plays) has not.
    pub added: Vec<String>,
    /// Ids it has retired that the one it replaces had playing.
    pub retired: Vec<String>,
    /// Ids it no longer has.
    pub removed: Vec<String>,
}

/// The table mm plays (built in: the deployed `config/games.json`, which this program is built with too) and the
/// highest published version.
async fn playing(pool: &PgPool) -> anyhow::Result<(Games, Option<i64>)> {
    let built_in = Games::parse(DEFAULT_GAMES)?;
    let latest = common::db::latest_games_table(pool).await?;
    let version = latest.as_ref().map(|(v, _)| *v);
    match latest {
        Some((v, body)) if v as u64 > built_in.version() => Ok((Games::parse(&body)?, version)),
        _ => Ok((built_in, version)),
    }
}

/// Checks `body` as mm reads a games table and stores it as the newest published one.
pub async fn publish(pool: &PgPool, actor: &str, body: &str, note: &str) -> anyhow::Result<Published> {
    let table = Games::parse(body).context("mm would not play this table")?;
    let (before, latest) = playing(pool).await?;
    let built_in = Games::parse(DEFAULT_GAMES)?.version();
    let version = table.version();
    anyhow::ensure!(version > built_in, "its version {version} is not higher than the deployed file's ({built_in})");
    if let Some(latest) = latest {
        anyhow::ensure!(version as i64 > latest, "its version {version} is not higher than the published {latest}");
    }
    let version = i64::try_from(version).context("version")?;
    sqlx::query("INSERT INTO games_tables (version, body, note) VALUES ($1, $2, $3)")
        .bind(version)
        .bind(body)
        .bind(note)
        .execute(pool)
        .await?;
    let ids = |g: &Games| g.all().iter().map(|e| e.id.clone()).collect::<HashSet<_>>();
    let (old, new) = (ids(&before), ids(&table));
    let was_playing = |id: &str| before.all().iter().any(|e| e.id == id && !e.retired);
    let published = Published {
        version,
        added: table.all().iter().filter(|e| !old.contains(&e.id)).map(|e| e.id.clone()).collect(),
        retired: table.all().iter().filter(|e| e.retired && was_playing(&e.id)).map(|e| e.id.clone()).collect(),
        removed: before.all().iter().filter(|e| !new.contains(&e.id)).map(|e| e.id.clone()).collect(),
    };
    store::audit(
        pool,
        actor,
        "games.publish",
        Some(&version.to_string()),
        json!({"note": note, "added": published.added, "retired": published.retired, "removed": published.removed}),
    )
    .await?;
    Ok(published)
}

/// Deletes a published table; false when there is none of that version.
pub async fn withdraw(pool: &PgPool, actor: &str, version: i64) -> anyhow::Result<bool> {
    let done = sqlx::query("DELETE FROM games_tables WHERE version = $1").bind(version).execute(pool).await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    store::audit(pool, actor, "games.withdraw", Some(&version.to_string()), json!({})).await?;
    Ok(true)
}

pub async fn run(pool: &PgPool, actor: &str, cmd: GamesCmd) -> anyhow::Result<()> {
    match cmd {
        GamesCmd::Publish { file, note } => {
            let body = if file.as_os_str() == "-" {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text)?;
                text
            } else {
                std::fs::read_to_string(&file).with_context(|| file.display().to_string())?
            };
            let p = publish(pool, actor, &body, &note).await?;
            println!("published games table version {}", p.version);
            let list = |ids: &[String]| if ids.is_empty() { "-".to_string() } else { ids.join(", ") };
            println!("  new: {}", list(&p.added));
            println!("  retired: {}", list(&p.retired));
            if !p.removed.is_empty() {
                println!("  no longer listed: {}", list(&p.removed));
            }
            println!("mm plays it within 30 s; launchers read it within 10 minutes. Publish the catalog after that.");
        }
        GamesCmd::Status => {
            let built_in = Games::parse(DEFAULT_GAMES)?.version();
            let rows: Vec<(i64, String, chrono::DateTime<chrono::Utc>)> =
                sqlx::query_as("SELECT version, note, published_at FROM games_tables ORDER BY version DESC")
                    .fetch_all(pool)
                    .await?;
            let (table, _) = playing(pool).await?;
            println!("deployed file: version {built_in}");
            for (version, note, at) in &rows {
                let state = if *version as u64 <= built_in { " (older than the deployed file)" } else { "" };
                println!("published {version}: {}{state}  {note}", at.format("%Y-%m-%d %H:%M UTC"));
            }
            let ids: Vec<&str> = table.all().iter().filter(|g| !g.retired).map(|g| g.id.as_str()).collect();
            println!("mm plays version {}: {}", table.version(), ids.join(", "));
        }
        GamesCmd::Withdraw { version } => {
            anyhow::ensure!(withdraw(pool, actor, version).await?, "no published games table {version}");
            println!("withdrew games table {version}; mm plays the next newest within 30 s");
        }
    }
    Ok(())
}
