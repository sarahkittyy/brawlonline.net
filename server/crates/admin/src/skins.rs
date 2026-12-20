//! `admin skins`: the skin catalog (docs/design/skins-sync.md, migrations/0066_skins.sql): list it,
//! take an entry off and put it back, and move it to another server.
//!
//! `export <file> [--files <dir>]` writes every entry (removed ones too) with its manifest: the
//! fighter, base slot, name, author, where the costume came from (GameBanana / Brawl Mart ids or the
//! link, and its path in the download) and its files' SHA-256s. That list is the catalog's backup:
//! the nightly dump leaves the files out (pp-backup.sh). `--files` also writes each file the
//! database has as `<dir>/<sha256>`.
//!
//! `import <file> [--files <dir>] [--dry-run]` puts an export's entries on this server's catalog
//! with their ids (a taken id gets a new one, printed), each file from `--files` unless this server
//! has it already, through accounts' own checks (skin_check for costumes). An entry whose costume
//! is in the catalog already is skipped; one whose files are missing is skipped and named, to be
//! packed again from its source.

use accounts::skins::{self, CatalogExport, FileRef, StoreFileError, EXPORT_VERSION};
use accounts::store;
use anyhow::Context;
use clap::Subcommand;
use serde_json::json;
use sqlx::PgPool;
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum SkinsCmd {
    /// The catalog's entries, by id.
    List {
        /// Removed entries too.
        #[arg(long)]
        all: bool,
    },
    /// Take an entry off the catalog: launchers drop it at their next listing.
    Remove {
        id: i32,
        /// Why (kept with the entry and in audit_log).
        #[arg(long, default_value = "")]
        reason: String,
    },
    /// Undo a `remove`.
    Restore { id: i32 },
    /// Write the catalog's entries and sources (and with --files its files) for another server.
    Export {
        out: PathBuf,
        #[arg(long)]
        files: Option<PathBuf>,
    },
    /// Put an export's entries on this server's catalog.
    Import {
        file: PathBuf,
        #[arg(long)]
        files: Option<PathBuf>,
        /// Say what would happen, change nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

/// What an import did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    pub added: Vec<i32>,
    /// (exported id, id here) where the id was taken.
    pub renumbered: Vec<(i32, i32)>,
    pub skipped_present: Vec<i32>,
    /// (exported id, the missing file)
    pub skipped_missing: Vec<(i32, String)>,
    pub files_stored: usize,
}

fn roles(m: &skins::Manifest) -> Vec<(&FileRef, &'static str)> {
    let mut out = vec![(&m.files.costume, "costume")];
    for f in [&m.files.csp, &m.files.stc, &m.files.bp, &m.files.thumb].into_iter().flatten() {
        out.push((f, "picture"));
    }
    out
}

pub async fn export_to(pool: &PgPool, out: &Path, files: Option<&Path>) -> anyhow::Result<(usize, usize)> {
    let export = skins::export(pool).await?;
    let mut written = 0;
    if let Some(dir) = files {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
        for e in &export.skins {
            for (f, _) in roles(&e.manifest) {
                let path = dir.join(&f.sha256);
                if path.exists() {
                    continue;
                }
                if let Some((_, data)) = skins::file_bytes(pool, &f.sha256).await? {
                    std::fs::write(&path, data).with_context(|| format!("writing {}", path.display()))?;
                    written += 1;
                }
            }
        }
    }
    let json = serde_json::to_vec_pretty(&export)?;
    std::fs::write(out, json).with_context(|| format!("writing {}", out.display()))?;
    Ok((export.skins.len(), written))
}

pub async fn import_from(
    pool: &PgPool,
    actor: &str,
    file: &Path,
    files: Option<&Path>,
    dry_run: bool,
) -> anyhow::Result<ImportOutcome> {
    let export: CatalogExport =
        serde_json::from_slice(&std::fs::read(file).with_context(|| format!("reading {}", file.display()))?)
            .context("not a skin catalog export")?;
    anyhow::ensure!(export.v == EXPORT_VERSION, "export version {} (this pp-admin reads {EXPORT_VERSION})", export.v);
    let mut out = ImportOutcome::default();
    'entries: for e in &export.skins {
        let m = &e.manifest;
        skins::check_manifest(m).map_err(|why| anyhow::anyhow!("entry {}: {why}", e.id))?;
        let present: Option<i32> = sqlx::query_scalar("SELECT id FROM skin_catalog WHERE build = $1 AND costume = $2")
            .bind(&m.build)
            .bind(&m.files.costume.sha256)
            .fetch_optional(pool)
            .await?;
        if present.is_some() {
            out.skipped_present.push(e.id);
            continue;
        }
        // Every file here or in --files.
        let mut to_store: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
        for (f, kind) in roles(m) {
            let here: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM skin_files WHERE sha256 = $1)")
                .bind(&f.sha256)
                .fetch_one(pool)
                .await?;
            if here {
                continue;
            }
            match files.map(|d| d.join(&f.sha256)).and_then(|p| std::fs::read(p).ok()) {
                Some(data) => to_store.push((f.sha256.clone(), kind, data)),
                None => {
                    out.skipped_missing.push((e.id, f.sha256.clone()));
                    continue 'entries;
                }
            }
        }
        let id_free: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM skin_catalog WHERE id = $1)")
            .bind(e.id)
            .fetch_one(pool)
            .await?;
        if dry_run {
            out.files_stored += to_store.len();
            out.added.push(e.id);
            if !id_free {
                out.renumbered.push((e.id, 0));
            }
            continue;
        }
        for (sha, kind, data) in &to_store {
            match skins::store_file(pool, sha, kind, data, None).await {
                Ok(_) => out.files_stored += 1,
                Err(StoreFileError::Db(d)) => return Err(d.into()),
                Err(StoreFileError::File(why)) => anyhow::bail!("entry {}: file {sha} refused: {why:?}", e.id),
            }
        }
        let item = skins::publish_entry(pool, m, None, None, id_free.then_some(e.id))
            .await
            .map_err(|why| anyhow::anyhow!("entry {}: {why}", e.id))?;
        if e.status == "removed" {
            skins::set_removed(pool, item.id, true, e.removed_reason.as_deref().unwrap_or("")).await?;
        }
        if item.id != e.id {
            out.renumbered.push((e.id, item.id));
        }
        out.added.push(item.id);
    }
    if !dry_run {
        store::audit(
            pool,
            actor,
            "skin.import",
            None,
            json!({ "file": file.display().to_string(), "added": out.added.len(), "files": out.files_stored }),
        )
        .await?;
    }
    Ok(out)
}

pub async fn run(pool: &PgPool, actor: &str, cmd: SkinsCmd) -> anyhow::Result<()> {
    match cmd {
        SkinsCmd::List { all } => {
            type Row = (i32, String, i16, i16, String, Option<String>, String, i32);
            let rows: Vec<Row> = sqlx::query_as(
                "SELECT id, build, fighter, base_slot, name, author, status, costume_size FROM skin_catalog
                  WHERE $1 OR status = 'ok' ORDER BY id",
            )
            .bind(all)
            .fetch_all(pool)
            .await?;
            if rows.is_empty() {
                println!("the catalog is empty");
            }
            for (id, build, fighter, base_slot, name, author, status, size) in rows {
                println!(
                    "{id:>6} {build} fighter {fighter} slot {base_slot} {size:>8} bytes {status:<7} {name}{}",
                    author.map(|a| format!(" by {a}")).unwrap_or_default()
                );
            }
        }
        SkinsCmd::Remove { id, reason } => {
            anyhow::ensure!(
                skins::set_removed(pool, id, true, &reason).await?,
                "no catalog skin {id} that is not already removed"
            );
            store::audit(pool, actor, "skin.remove", Some(&id.to_string()), json!({ "reason": reason })).await?;
            println!("catalog skin {id} removed; launchers drop it at their next listing");
        }
        SkinsCmd::Restore { id } => {
            anyhow::ensure!(skins::set_removed(pool, id, false, "").await?, "no removed catalog skin {id}");
            store::audit(pool, actor, "skin.restore", Some(&id.to_string()), json!({})).await?;
            println!("catalog skin {id} restored");
        }
        SkinsCmd::Export { out, files } => {
            let (entries, written) = export_to(pool, &out, files.as_deref()).await?;
            println!(
                "{entries} entries written to {}{}",
                out.display(),
                if files.is_some() { format!(", {written} files") } else { String::new() }
            );
        }
        SkinsCmd::Import { file, files, dry_run } => {
            let o = import_from(pool, actor, &file, files.as_deref(), dry_run).await?;
            let verb = if dry_run { "would add" } else { "added" };
            println!(
                "{verb} {} entries ({} files); {} already here",
                o.added.len(),
                o.files_stored,
                o.skipped_present.len()
            );
            for (from, to) in &o.renumbered {
                if dry_run {
                    println!("  entry {from}: id taken here, gets a new one");
                } else {
                    println!("  entry {from} is {to} here (its id was taken)");
                }
            }
            for (id, sha) in &o.skipped_missing {
                println!("  entry {id} skipped: no file {sha} (pack it again from its source)");
            }
        }
    }
    Ok(())
}
