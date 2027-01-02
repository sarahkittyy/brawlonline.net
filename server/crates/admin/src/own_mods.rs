//! `pp-admin mods`: the mods on our own server (docs/design/own-mods.md), as the launcher's Admin box changes them.

use std::path::{Path, PathBuf};

use accounts::own_mods::{self, Edit, NewFile, OwnMod};
use anyhow::{anyhow, bail, ensure, Context};
use clap::{Args, Subcommand};
use serde::Deserialize;
use sqlx::PgPool;

#[derive(Subcommand)]
pub enum ModsCmd {
    /// Every mod, the hidden ones too.
    List,
    /// Put a mod on the server: every launcher lists it within minutes. Needs --name and --check (what
    /// `check_mods --file` says of the file: docs/design/own-mods.md section 4).
    Add {
        file: PathBuf,
        #[command(flatten)]
        fields: Fields,
    },
    /// Change what is given of mod ID.
    Set {
        id: i64,
        /// Another file in place of the one it has; needs --check.
        #[arg(long)]
        file: Option<PathBuf>,
        #[command(flatten)]
        fields: Fields,
    },
    /// Delete mod ID for good.
    Delete {
        id: i64,
        /// Required: confirms deleting it.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Default)]
pub struct Fields {
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    author: Option<String>,
    /// The author's own page (https).
    #[arg(long)]
    author_page: Option<String>,
    #[arg(long)]
    description: Option<String>,
    /// Who else it is from: one a line.
    #[arg(long)]
    credits: Option<String>,
    /// gmCharacterKind, when it is not the one the check found.
    #[arg(long)]
    fighter: Option<i16>,
    /// A picture, the first one first; again for each. In `set`: these in place of all it has.
    #[arg(long = "picture")]
    pictures: Vec<PathBuf>,
    /// true or false.
    #[arg(long)]
    nsfw: Option<bool>,
    /// true or false.
    #[arg(long)]
    hidden: Option<bool>,
    /// true or false: no Verified mark, whatever the check found.
    #[arg(long)]
    unverified: Option<bool>,
    /// The line `check_mods --file` printed for this file.
    #[arg(long)]
    check: Option<String>,
}

/// What `check_mods --file` prints.
#[derive(Deserialize)]
struct Check {
    bytes: u64,
    fighter: Option<i16>,
    costumes: i32,
    online: i32,
    offline: i32,
}

/// Where the files go (accounts' settings).
pub struct Store {
    pub dir: PathBuf,
    pub max_total: u64,
}

impl Store {
    async fn put(&self, pool: &PgPool, file: &Path, picture: bool) -> anyhow::Result<String> {
        let stored = own_mods::store_file(pool, &self.dir, self.max_total, file).await.map_err(|e| anyhow!("{e:?}"))?;
        ensure!(stored.picture == picture, "{} is {}", file.display(), if picture { "no picture" } else { "a picture, not a mod" });
        Ok(stored.name)
    }

    async fn edit(&self, pool: &PgPool, file: Option<&Path>, f: Fields) -> anyhow::Result<Edit> {
        let mut edit = Edit {
            fighter: f.fighter,
            name: f.name,
            author: f.author,
            author_page: f.author_page,
            description: f.description,
            credits: f.credits,
            nsfw: f.nsfw,
            hidden: f.hidden,
            unverified: f.unverified,
            ..Edit::default()
        };
        if let Some(file) = file {
            let check = f.check.ok_or_else(|| anyhow!("--check is missing: run check_mods --file on it first"))?;
            let check: Check = serde_json::from_str(&check).context("--check is not what check_mods --file prints")?;
            let bytes = std::fs::metadata(file).with_context(|| file.display().to_string())?.len();
            ensure!(bytes == check.bytes, "--check is of another file ({} bytes, this one has {bytes})", check.bytes);
            if check.online + check.offline == 0 {
                bail!("nothing in this file can be used");
            }
            edit.fighter = edit.fighter.or(check.fighter);
            edit.file = Some(NewFile {
                stored: self.put(pool, file, false).await?,
                name: file.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                costumes: check.costumes,
                online: check.online,
                offline: check.offline,
            });
        }
        if !f.pictures.is_empty() {
            let mut names = Vec::new();
            for picture in &f.pictures {
                names.push(self.put(pool, picture, true).await?);
            }
            edit.pictures = Some(names);
        }
        Ok(edit)
    }
}

fn line(m: &OwnMod) -> String {
    let mark = match (m.unverified, m.online, m.costumes) {
        (true, ..) => "unverified",
        (_, on, all) if on > 0 && on == all => "verified",
        (_, 0, _) => "offline only",
        _ => "partly online",
    };
    let flags = [(m.hidden, "  HIDDEN"), (m.nsfw, "  NSFW")].iter().filter(|(on, _)| *on).map(|(_, t)| *t).collect::<String>();
    format!(
        "#{}  {} by {}  fighter {:#04x}  {mark} ({}/{})  {:.1} MB  {} pictures  {} downloads{flags}",
        m.id, m.name, m.author, m.fighter, m.online, m.costumes, m.file_bytes as f64 / 1e6, m.pictures.len(), m.downloads
    )
}

pub async fn run(pool: &PgPool, actor: &str, store: &Store, cmd: ModsCmd) -> anyhow::Result<()> {
    let said = |e: accounts::error::ApiError| anyhow!("{e:?}");
    match cmd {
        ModsCmd::List => {
            let mods = own_mods::all(pool, true).await?;
            mods.iter().for_each(|m| println!("{}", line(m)));
            println!("{} mod(s), {:.1} MB", mods.len(), mods.iter().map(|m| m.file_bytes).sum::<i64>() as f64 / 1e6);
        }
        ModsCmd::Add { file, fields } => {
            let edit = store.edit(pool, Some(&file), fields).await?;
            println!("added {}", line(&own_mods::add(pool, actor, edit).await.map_err(said)?));
        }
        ModsCmd::Set { id, file, fields } => {
            let edit = store.edit(pool, file.as_deref(), fields).await?;
            let changed = own_mods::change(pool, actor, id, edit).await.map_err(said)?;
            println!("changed {}", line(&changed.ok_or_else(|| anyhow!("there is no mod {id}"))?));
        }
        ModsCmd::Delete { id, yes } => {
            let mods = own_mods::all(pool, true).await?;
            let m = mods.iter().find(|m| m.id == id).ok_or_else(|| anyhow!("there is no mod {id}"))?;
            ensure!(yes, "not deleted: {}; add --yes to delete it for good", line(m));
            own_mods::remove(pool, actor, id).await?;
            println!("deleted {}", line(m));
        }
    }
    Ok(())
}
