//! pplus_card_update.ts: brings a player's P+ SD card (<netplay User>/Wii/sd.raw) up to the pinned
//! P+ release when P+ changed its game files. The card is never replaced as a whole: only the files
//! P+ itself changed between two releases are written (taken from the new release's card) and the
//! files it removed are deleted, so anything else on the card stays as the player has it.
//!
//! Players on different P+ releases cannot play each other (v3.2.1 changed gameplay codes, fighters
//! and stages; a mixed match desyncs), so every card that is on the previous release is updated.
//! A card on neither release (a player's own build) is left alone.
//!
//! The update is made on a copy of the card, checked (every written file reads back with P+'s
//! sha256, the FAT is consistent, the card reads as the new release) and only then renamed over it.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{InstallError, InstallResult};
use crate::fsx::{self, blocking, sha256_hex};
use crate::{BoxFuture, ByteProgress};
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_common::copy_file::{copy_file_with_progress, CopyOptions};
use serde::Deserialize;
use std::sync::OnceLock;

/// pplus_card_update_v3.2.1.json, read where the TypeScript has it.
const V3_2_1: &str = include_str!("../../../../src/dolphin/install/pplus_card_update_v3.2.1.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PPlusCardUpdate {
    /// P+ release tags.
    pub from: String,
    pub to: String,
    /// A file whose sha256 tells which of the two releases a card is on.
    pub probe: CardProbe,
    /// The files P+ changed or added, with their sha256 in `to`.
    pub write: Vec<CardWrite>,
    /// The files P+ removed.
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CardProbe {
    pub path: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CardWrite {
    pub path: String,
    pub sha256: String,
}

/// One entry per P+ release whose card differs from the one before it. Made from the two release
/// zips' user/Wii/sd.raw (every file's sha256 compared; v3.2.0 -> v3.2.1: 134 written, 12 removed).
pub fn pplus_card_updates() -> &'static [PPlusCardUpdate] {
    static PARSED: OnceLock<Vec<PPlusCardUpdate>> = OnceLock::new();
    PARSED.get_or_init(|| vec![serde_json::from_str(V3_2_1).expect("pplus_card_update_v3.2.1.json")])
}

pub fn card_update_to(version: &str) -> Option<&'static PPlusCardUpdate> {
    pplus_card_updates().iter().find(|u| u.to == version)
}

/// Which side of an update a card is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardRelease {
    From,
    To,
    /// On neither (also a card that cannot be read).
    Other,
}

impl CardRelease {
    /// The TypeScript's text: "from", "to" or "other".
    pub fn as_str(self) -> &'static str {
        match self {
            CardRelease::From => "from",
            CardRelease::To => "to",
            CardRelease::Other => "other",
        }
    }
}

/// Which side of `update` the card is on: `from`, `to`, or `other` (also when it cannot be read).
pub async fn card_release(card: &str, update: &PPlusCardUpdate) -> CardRelease {
    let card = card.to_owned();
    let probe = update.probe.clone();
    let read = blocking(move || {
        let mut image = FatImage::open(&card)?;
        Ok(sha256_hex(&image.read_file(&probe.path)?))
    })
    .await;
    match read {
        Ok(hash) if hash == update.probe.to => CardRelease::To,
        Ok(hash) if hash == update.probe.from => CardRelease::From,
        _ => CardRelease::Other,
    }
}

/// What [`update_project_plus_card`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardUpdateResult {
    Updated,
    /// Already on `to`.
    Current,
    /// On neither release: not touched.
    Other,
}

impl CardUpdateResult {
    /// The TypeScript's text: "updated", "current" or "other".
    pub fn as_str(self) -> &'static str {
        match self {
            CardUpdateResult::Updated => "updated",
            CardUpdateResult::Current => "current",
            CardUpdateResult::Other => "other",
        }
    }
}

/// The releases an update goes from and to (`{ from, to }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReleases {
    pub from: String,
    pub to: String,
}

/// `beforeWrite(card, paths, { from, to })`: its failure is logged, not thrown.
pub type BeforeCardWrite<'a> =
    dyn for<'b> Fn(&'b str, &'b [String], &'b UpdateReleases) -> BoxFuture<'b, InstallResult<()>> + Send + Sync + 'a;

/// What [`update_project_plus_card`] is told (the TypeScript's options object).
pub struct UpdateProjectPlusCard<'a> {
    pub card: &'a str,
    pub new_card: &'a str,
    pub update: &'a PPlusCardUpdate,
    /// Called with the card (still on `from`) and the paths the update writes or deletes, before
    /// anything is: the files of `from` are kept for its replays (pplus_versions keepReplacedFiles).
    pub before_write: Option<&'a BeforeCardWrite<'a>>,
    /// Bytes of the card copied, then files written (as bytes of the update).
    pub on_progress: Option<&'a mut ByteProgress<'a>>,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

impl<'a> UpdateProjectPlusCard<'a> {
    pub fn new(card: &'a str, new_card: &'a str, update: &'a PPlusCardUpdate) -> Self {
        Self { card, new_card, update, before_write: None, on_progress: None, log: None }
    }
}

/// Updates `card` from `update.from` to `update.to`, with the files read from `new_card` (the `to`
/// release's own sd.raw). Returns what it found: `updated`, `current` (already on `to`) or `other`
/// (on neither release: not touched).
pub async fn update_project_plus_card(opts: UpdateProjectPlusCard<'_>) -> InstallResult<CardUpdateResult> {
    let UpdateProjectPlusCard { card, new_card, update, before_write, mut on_progress, log } = opts;
    let log = |message: String| {
        if let Some(log) = log {
            log(message);
        }
    };
    match card_release(card, update).await {
        CardRelease::To => return Ok(CardUpdateResult::Current),
        CardRelease::Other => {
            log(format!("{card} is on neither Project+ {} nor {}; it is left as it is", update.from, update.to));
            return Ok(CardUpdateResult::Other);
        }
        CardRelease::From => {}
    }

    if let Some(before_write) = before_write {
        let paths: Vec<String> = update.write.iter().map(|w| w.path.clone()).chain(update.remove.iter().cloned()).collect();
        let releases = UpdateReleases { from: update.from.clone(), to: update.to.clone() };
        if let Err(err) = before_write(card, &paths, &releases).await {
            log(format!("Keeping {}'s files failed: {}", update.from, err.message));
        }
    }
    let partial = format!("{card}.update.partial");
    fsx::rm_force(&partial).await?;
    let card_size = fsx::stat(card).await?.len();
    // (the source card is opened before the `try`, so its failure leaves nothing to clean)
    let source_path = new_card.to_owned();
    let wanted = update.write.clone();
    let to = update.to.clone();

    let result: InstallResult<(usize, usize)> = async {
        // Read everything first: a wrong source must not leave a half-written copy behind.
        let files: Vec<(String, Vec<u8>)> = blocking(move || {
            let mut source = FatImage::open(&source_path)?;
            let mut files = Vec::new();
            for w in &wanted {
                let data = source.read_file(&w.path)?;
                if sha256_hex(&data) != w.sha256 {
                    return Err(InstallError::new(format!("Project+ {to}'s {} is not the expected file", w.path)));
                }
                files.push((w.path.clone(), data));
            }
            Ok(files)
        })
        .await?;
        let update_bytes: u64 = files.iter().map(|(_, data)| data.len() as u64).sum();
        let total = card_size + update_bytes;

        {
            let progress = &mut on_progress;
            let options = CopyOptions::<InstallError> {
                on_progress: Some(Box::new(move |current, _| match progress.as_mut() {
                    Some(on_progress) => on_progress(current, total),
                    None => Ok(()),
                })),
                ..Default::default()
            };
            copy_file_with_progress(card, &partial, options).await?;
        }
        // The FAT writer is synchronous: the files are written off the async threads, and their
        // progress is reported from here as each one is done.
        let (sent, mut done_files) = tokio::sync::mpsc::unbounded_channel::<u64>();
        let partial_path = partial.clone();
        let remove = update.remove.clone();
        let writing = tokio::task::spawn_blocking(move || -> InstallResult<(usize, usize)> {
            let mut volume = Fat32Volume::open_with(&partial_path, true)?;
            let work = (|| -> InstallResult<(usize, usize)> {
                let mut done = card_size;
                for (path, data) in &files {
                    volume.write_file(path, data)?;
                    done += data.len() as u64;
                    if sent.send(done).is_err() {
                        // The progress callback threw: the update stops here.
                        return Err(InstallError::new("cancelled"));
                    }
                }
                let mut removed = 0;
                for p in &remove {
                    if volume.delete(p)? {
                        removed += 1;
                    }
                }
                volume.flush()?;
                let problems = volume.check();
                if !problems.is_empty() {
                    let first: Vec<&str> = problems.iter().take(3).map(String::as_str).collect();
                    return Err(InstallError::new(format!("The updated SD card is inconsistent: {}", first.join("; "))));
                }
                for (path, data) in &files {
                    if sha256_hex(&volume.read_file(path)?) != sha256_hex(data) {
                        return Err(InstallError::new(format!("{path} did not read back from the updated SD card")));
                    }
                }
                Ok((files.len(), removed))
            })();
            let closed = volume.close();
            let counts = work?;
            closed?;
            Ok(counts)
        });
        let mut progress_error = None;
        while let Some(done) = done_files.recv().await {
            if let Some(on_progress) = on_progress.as_mut() {
                if let Err(err) = on_progress(done, total) {
                    progress_error = Some(err);
                    break;
                }
            }
        }
        drop(done_files);
        let counts = writing.await.unwrap_or_else(|err| Err(InstallError::new(err.to_string())));
        if let Some(err) = progress_error {
            return Err(err);
        }
        let counts = counts?;
        if card_release(&partial, update).await != CardRelease::To {
            return Err(InstallError::new(format!("The updated SD card does not read as Project+ {}", update.to)));
        }
        fsx::rename(&partial, card).await?;
        Ok(counts)
    }
    .await;
    match result {
        Ok((written, removed)) => {
            log(format!("Updated {card} from Project+ {} to {}: {written} files written, {removed} removed", update.from, update.to));
            Ok(CardUpdateResult::Updated)
        }
        Err(err) => {
            fsx::rm_force(&partial).await?;
            Err(err)
        }
    }
}
