//! The start's move to one SD card per game (manager.ts `startCardMigration`, `_oneCardPerGame`,
//! `_onePPlusCard`).

use super::moving::{file_id, size_and_links};
use super::{deferred, DolphinManager, ManagerResult, Promise, LOG};
use futures::FutureExt;
use ppo_common::js::{number_to_string, to_fixed};
use ppo_common::js_value::JsValue;
use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::paths::patched_sd_card_folder;
use ppo_dolphin_install::sd_card::SdFileHash;
use ppo_dolphin_install::sd_card_in_place::record_card_in_place;
use ppo_dolphin_install::InstallError;
use ppo_dolphin_mods::one_card::{adopt_own_game, plan_card_copies, release_own_games, WrittenFile};
use std::sync::Arc;

/// `` `${(bytes / 1024 ** 3).toFixed(1)} GB` ``.
fn gb(bytes: u64) -> String {
    format!("{} GB", to_fixed(bytes as f64 / 1024f64.powi(3), 1))
}

/// `fs.promises.rm(file, { force: true })`, libuv's calls with Node's error (ppo-common's `node_fs::rm`).
async fn rm_force(file: &str) -> Result<(), NodeError> {
    ppo_common::node_fs::rm(file, ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await
}

/// `fs.promises.rm(dir, { recursive: true, force: true })`, as [`rm_force`].
async fn node_rm_rf(dir: &str) -> Result<(), NodeError> {
    ppo_common::node_fs::rm(dir, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() }).await
}

/// `fs.promises.stat(file)`'s size and `mtimeMs`, or `None`.
async fn stat_size_mtime(file: &str) -> Option<(u64, f64)> {
    let meta = tokio::fs::metadata(file).await.ok()?;
    Some((if meta.is_dir() { 0 } else { meta.len() }, ppo_common::node_fs::mtime_ms(&meta)))
}

/// A file of ours as recordCardInPlace takes it (`{ sdPath, sha256 }`); a damaged manifest's value that is not text
/// fails there.
fn written_hash(w: &WrittenFile) -> ManagerResult<SdFileHash> {
    match (&w.sd_path, &w.sha256) {
        (JsValue::String(sd_path), JsValue::String(sha256)) => Ok(SdFileHash { sd_path: sd_path.clone(), sha256: sha256.clone() }),
        _ => Err(InstallError::new("A file of the copy's manifest has no path or hash")),
    }
}

/// Node's ERR_INVALID_ARG_TYPE "Received ..." part (`path.resolve` of a value that is not text).
fn received(value: &JsValue) -> String {
    match value {
        JsValue::Bool(b) => format!("Received type boolean ({b})"),
        JsValue::Number(n) => {
            let text = if *n == 0.0 && n.is_sign_negative() { "-0".to_owned() } else { number_to_string(*n) };
            format!("Received type number ({text})")
        }
        JsValue::Array(_) => "Received an instance of Array".into(),
        _ => "Received an instance of Object".into(),
    }
}

/// `value?.[key]`.
fn prop<'a>(value: &'a JsValue, key: &str) -> &'a JsValue {
    const UNDEFINED: &JsValue = &JsValue::Undefined;
    value.get(key).unwrap_or(UNDEFINED)
}

impl DolphinManager {
    /// Once at the start, before anything plays: one SD card per downloaded game (mods/stale_card_copies.ts). Each copy
    /// of a mod's card an older launcher made (`pponline-sd-<id>`, 8 GB for Cobalt X or REX) takes its game's card's place
    /// when it was made from it, else is deleted; EmissaryRecomp's links to a deleted one, and its links that are the last
    /// name of a card (an older card it still held after an update), go too.
    /// The answer is the original's returned promise: it runs whether awaited or not.
    pub fn start_card_migration(&self) -> Promise<()> {
        let this = self.clone();
        let task = deferred(
            async move {
                if let Err(err) = this.one_card_per_game().await {
                    LOG.warn(format!("One SD card per game: {}", err.message));
                }
            }
            .boxed(),
        );
        let promise = task.promise.clone();
        self.state().card_migration = Some(promise.clone());
        task.start();
        promise
    }

    async fn one_card_per_game(&self) -> ManagerResult<()> {
        // (nothing plays at the start; the bundled Dolphin's install that may run then touches no card)
        let (netplay_open, playbacks, moving) = {
            let state = self.state();
            (state.netplay_dolphin_instance.is_some(), state.playback_count(), state.moving_game_files)
        };
        if netplay_open || playbacks > 0 || self.brawlback_match() || moving {
            return Ok(());
        }
        let netplay = self.netplay_folder();
        let games_dir = self.games_folder();
        // A shared games folder (tools/staging) is never written: its cards' copies stay the profile's own.
        let shared = self.games_shared().await;
        let copies: Vec<_> = plan_card_copies(&netplay, &games_dir)
            .await
            .map_err(InstallError::from)?
            .into_iter()
            .filter(|c| !(shared && c.takes.is_some()))
            .collect();
        let links: Vec<String> = match self.emissary() {
            Some(emissary) => {
                let mut links = self.emissary_card_links();
                links.push(node_path::join(&[&emissary.maker_user_data(), "sd.raw"]));
                links
            }
            None => Vec::new(),
        };
        let say: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|message: &str| LOG.warn(message));
        for copy in copies {
            let bytes = stat_size_mtime(&copy.image).await.map_or(0, |(size, _)| size);
            let gb = gb(bytes);
            if let Some(takes) = &copy.takes {
                let result: ManagerResult<()> = async {
                    // The card's own files first (from the card as it came), then the copy in the card's place.
                    let written = takes.written.iter().map(written_hash).collect::<ManagerResult<Vec<_>>>()?;
                    record_card_in_place(&takes.card, &takes.original, &written).await?;
                    ppo_common::node_fs::rename(&copy.image, &takes.card).await.map_err(InstallError::from)?;
                    if let Some(own) = &takes.own {
                        let log = say.clone();
                        adopt_own_game(own.clone(), move |m: &str| log(m)).await.map_err(InstallError::from)?;
                    }
                    say(&format!("The SD card copy {} is now {}: {} ({gb} freed)", copy.dir, takes.card, copy.why));
                    Ok(())
                }
                .await;
                if let Err(err) = result {
                    say(&format!("Could not put {} in {}'s place: {}", copy.image, takes.card, err.message));
                    continue;
                }
            } else {
                // EmissaryRecomp's links to it go with it (they would keep its bytes).
                let id = file_id(&copy.image).await;
                if id.is_some() {
                    for link in &links {
                        if file_id(link).await == id {
                            let _ = rm_force(link).await;
                        }
                    }
                }
                if let Err(err) = rm_force(&copy.image).await {
                    say(&format!("Could not delete {}: {}", copy.image, err.message));
                    continue;
                }
                say(&format!("Deleted the SD card copy {} ({gb}): {}", copy.dir, copy.why));
            }
            let _ = node_rm_rf(&copy.dir).await;
        }
        self.one_pplus_card(&links, say.clone()).await?;
        let log = say.clone();
        if let Err(err) = release_own_games(&games_dir, move |m: &str| log(m)).await {
            say(&format!("The games that were the player's own copies: {}", node_error_text(&err)));
        }
        // An EmissaryRecomp link that is its card's last name holds a card nothing else has (one replaced since).
        for link in &links {
            if let Some((size, nlink)) = size_and_links(link).await {
                if nlink == 1 {
                    let _ = rm_force(link).await;
                    say(&format!("Deleted EmissaryRecomp's {link} ({}): no game has that card now", gb(size)));
                }
            }
        }
        Ok(())
    }

    /// P+'s copy (`pponline-sd/sd.raw`, made by installPluginOnSdCard) takes the place of P+'s card when it was made from
    /// the card as it is now (no other release's files on it), else is deleted with EmissaryRecomp's links to it.
    async fn one_pplus_card(&self, links: &[String], say: Arc<dyn Fn(&str) + Send + Sync>) -> ManagerResult<()> {
        let dir = patched_sd_card_folder(&self.netplay_folder());
        let image = node_path::join(&[&dir, "sd.raw"]);
        let Some((copy_size, _)) = stat_size_mtime(&image).await else {
            let _ = node_rm_rf(&dir).await;
            return Ok(());
        };
        let card = self.get_installation(DolphinLaunchType::Netplay).sd_card_image();
        let gb = gb(copy_size);
        let manifest: JsValue = match tokio::fs::read(node_path::join(&[&dir, "manifest.json"])).await {
            Ok(bytes) => ppo_common::js_json::parse(&String::from_utf8_lossy(&bytes)).unwrap_or(JsValue::Null),
            // none: deleted below
            Err(_) => JsValue::Null,
        };
        let src = stat_size_mtime(&card).await;
        let plugin = prop(&manifest, "plugin");
        let source = prop(&manifest, "source");
        let whole = 'whole: {
            if !manifest.truthy()
                || !prop(&manifest, "version").strict_equals(&JsValue::Number(1.0))
                || prop(&manifest, "variant").truthy()
                || src.is_none()
                || !matches!(prop(plugin, "sha256"), JsValue::String(_))
                || !matches!(prop(plugin, "sdPath"), JsValue::String(_))
            {
                break 'whole false;
            }
            let (src_size, src_mtime) = src.expect("checked above");
            let source_path = match prop(source, "path") {
                JsValue::Undefined | JsValue::Null => String::new(),
                JsValue::String(p) => p.clone(),
                other => {
                    return Err(InstallError::new(format!("The \"paths[0]\" argument must be of type string. {}", received(other)))
                        .with_code("ERR_INVALID_ARG_TYPE"))
                }
            };
            node_path::resolve(&[&source_path]) == node_path::resolve(&[&card])
                && prop(source, "size").strict_equals(&JsValue::Number(src_size as f64))
                && prop(source, "mtimeMs").strict_equals(&JsValue::Number(src_mtime))
                && copy_size == src_size
        };
        if whole {
            let result: ManagerResult<()> = async {
                let (JsValue::String(sd_path), JsValue::String(sha256)) = (prop(plugin, "sdPath"), prop(plugin, "sha256")) else {
                    unreachable!("checked above");
                };
                record_card_in_place(&card, &card, &[SdFileHash { sd_path: sd_path.clone(), sha256: sha256.clone() }]).await?;
                ppo_common::node_fs::rename(&image, &card).await.map_err(InstallError::from)?;
                say(&format!("P+'s SD card copy {image} is now {card} ({gb} freed)"));
                Ok(())
            }
            .await;
            if let Err(err) = result {
                say(&format!("Could not put {image} in {card}'s place: {}", err.message));
                return Ok(());
            }
        } else {
            let id = file_id(&image).await;
            if id.is_some() {
                for link in links {
                    if file_id(link).await == id {
                        let _ = rm_force(link).await;
                    }
                }
            }
            if let Err(err) = rm_force(&image).await {
                say(&format!("Could not delete {image}: {}", err.message));
                return Ok(());
            }
            say(&format!("Deleted P+'s SD card copy {image} ({gb}): not made from P+'s card as it is now"));
        }
        let _ = node_rm_rf(&dir).await;
        Ok(())
    }
}

/// `${err}` of what one_card.ts throws: a file call's `Error: <message>`, Node's `TypeError [<code>]: <message>` for
/// an argument of the wrong type, and a plain TypeError (a damaged file's value read as an object).
fn node_error_text(err: &NodeError) -> String {
    if err.syscall.is_some() {
        format!("Error: {}", err.message)
    } else if err.code.is_empty() {
        format!("TypeError: {}", err.message)
    } else {
        format!("TypeError [{}]: {}", err.code, err.message)
    }
}
