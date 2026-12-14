//! A build's hash (docs/design/brawl-mods.md §4): SHA-256 over the hashes of the parts every
//! player must have the same, so two players with the same hash run the same machine:
//!
//!   "brawl-mods-build-v3\n" + "disc:<sha1>\n" + "launcher:<sha256 or ->\n" + "sd:<card or ->\n"
//!
//! The disc's is the SHA-1 of its contents (`disc_info.ts`: DolphinTool reads every format), so an
//! ISO and an RVZ of the same disc are the same build. The launcher is hashed as a file. Of the SD
//! card only whether the build has one counts: in a room everyone plays the host's card (Dolphin
//! fetches the chunks a joiner's own card does not have), so a card the player wrote to (a mod's
//! settings, played offline) still joins any room of the same mod. A build is hashed again only
//! when a part's size or modification time changed (`hashKey`).
//!
//! The port of `mods/build_hash.ts`.

use std::sync::Arc;

use futures::future::BoxFuture;
use ppo_common::node_error::NodeError;

use crate::types::ModBuildParts;

pub use crate::build_hash_text::{combine_build_hash, BUILD_HASH_PREFIX};

/// `buildHashKey`'s version: a game whose key has another was hashed by an older launcher.
/// v4: the disc is its game data (disc_info.ts discIdentity), not its contents' SHA-1. v5: a WBFS
/// without Brawl's Masterpieces partitions (USB Loader GX) has its game data too (bug report #110).
pub const BUILD_HASH_VERSION: &str = "v5";

/// `ByteProgress`: `(done, total)`, JavaScript numbers.
pub type Progress = Arc<dyn Fn(f64, f64) + Send + Sync>;

/// The disc's part (`disc_info.ts` discIdentity), reporting the disc's bytes done if it can.
pub type DiscDigest = Arc<dyn Fn(String, Option<Progress>) -> BoxFuture<'static, Result<String, NodeError>> + Send + Sync>;

/// `Pick<ModBuild, "discPath" | "launcherPath" | "sdPath">`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildPaths {
    pub disc_path: String,
    pub launcher_path: Option<String>,
    pub sd_path: Option<String>,
}

impl BuildPaths {
    pub fn of(build: &crate::types::ModBuild) -> Self {
        BuildPaths { disc_path: build.disc_path.clone(), launcher_path: build.launcher_path.clone(), sd_path: build.sd_path.clone() }
    }
}

async fn stat(p: &str) -> Result<std::fs::Metadata, NodeError> {
    tokio::fs::metadata(p).await.map_err(|e| NodeError::from_io(&e, "stat", p))
}

fn size_mtime(s: &std::fs::Metadata) -> String {
    format!("{}:{}", s.len(), ppo_common::js::number_to_string(ppo_common::node_fs::mtime_ms(s).floor()))
}

/// "<size>:<mtimeMs>" of the disc and the launcher ("-" for none), and whether there is an SD
/// card: when it changes, the build is hashed again.
pub async fn build_hash_key(build: &BuildPaths) -> Result<String, NodeError> {
    let mut keys = Vec::new();
    for p in [Some(build.disc_path.as_str()), build.launcher_path.as_deref()] {
        match p.filter(|p| !p.is_empty()) {
            None => keys.push("-".to_owned()),
            Some(p) => keys.push(size_mtime(&stat(p).await?)),
        }
    }
    keys.push(if build.sd_path.as_deref().is_some_and(|s| !s.is_empty()) { "card" } else { "-" }.to_owned());
    Ok(format!("{BUILD_HASH_VERSION}|{}", keys.join("|")))
}

/// "<size>:<mtimeMs>" of the SD card ("-" for none): when it changes, its root is taken again
/// (`sd_hash.ts`), not the disc's hash.
pub async fn sd_hash_key(sd_path: Option<&str>) -> Result<String, NodeError> {
    match sd_path.filter(|s| !s.is_empty()) {
        None => Ok("-".to_owned()),
        Some(p) => Ok(size_mtime(&stat(p).await?)),
    }
}

/// Every part's hash; `on_progress` gets the bytes done of the disc and the launcher (the disc's
/// all at once when the digest reports none: DolphinTool's).
pub async fn compute_build_parts(build: &BuildPaths, disc_digest: &DiscDigest, on_progress: Option<Progress>) -> Result<ModBuildParts, NodeError> {
    let disc_size = stat(&build.disc_path).await?.len() as f64;
    let launcher = build.launcher_path.as_deref().filter(|l| !l.is_empty());
    let launcher_size = match launcher {
        Some(l) => stat(l).await?.len() as f64,
        None => 0.0,
    };
    let total = disc_size + launcher_size;
    let report = |done: f64, of: f64| {
        if let Some(p) = &on_progress {
            p(done, of)
        }
    };
    report(0.0, total);
    // The disc's bytes read, as a share of the file (a compressed image is smaller than the disc).
    let outer = on_progress.clone();
    let disc_progress: Progress = Arc::new(move |done: f64, of: f64| {
        if let Some(p) = &outer {
            let share = if of > 0.0 { ppo_common::js::math_round((done / of) * disc_size) } else { done };
            p(disc_size.min(share), total);
        }
    });
    let disc = disc_digest(build.disc_path.clone(), Some(disc_progress)).await?;
    report(disc_size, total);
    let launcher_hash = match launcher {
        Some(l) => {
            let outer = on_progress.clone();
            let progress: Box<ppo_common::copy_file::ByteProgress<'_, NodeError>> = Box::new(move |done: u64, _total: u64| {
                if let Some(p) = &outer {
                    p(disc_size + done as f64, total);
                }
                Ok(())
            });
            Some(ppo_common::copy_file::hash_file_with_progress::<NodeError>(l, "sha256", Some(progress), 4 * 1024 * 1024).await?)
        }
        None => None,
    };
    report(total, total);
    Ok(ModBuildParts {
        disc,
        launcher: launcher_hash,
        sd: build.sd_path.as_deref().is_some_and(|s| !s.is_empty()),
        sd_card: None,
        codes: None,
    })
}

/// The first 8 hex digits, as the tab shows a build (the full hash on hover).
pub fn short_hash(hash: &str) -> String {
    ppo_common::js::slice(hash, 0, Some(8))
}
