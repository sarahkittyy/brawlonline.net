//! The endpoints of the Wii page (launcher/src/wii_card/ipc.ts).

use crate::card::{self, Kind, Make};
use futures::future::BoxFuture;
use ppo_core::Scope;
use ppo_dolphin_install::fetch::{AbortController, Fetch, NodeFetch, Request, WithLocalFiles};
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use ppo_skins::card_list::PlayerFiles;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("wii-card");

/// `{}` → `{ version: string | null, code: string | null }`: Brawl Online's release for the Wii (null: none yet, or no
/// answer), and the account a card would be signed in as.
pub const WII_CARD_ABOUT: &str = "wiiCard_about";
/// `{ folder }` → `{ format: string | null }`: how the card picked is formatted, when a Wii can't read that.
pub const WII_CARD_FORMAT: &str = "wiiCard_format";
/// `{ online, lessLag, custom, folder }` → `{ folder, skins, leftOut: string[], signedIn }`
pub const WII_CARD_MAKE: &str = "wiiCard_make";
/// `{}` → `{ success: true }`: the one being made stops.
pub const WII_CARD_CANCEL: &str = "wiiCard_cancel";
/// To the page: `{ progress: number }` (0 to 1)
pub const WII_CARD_PROGRESS: &str = "wiiCard_progress";

/// The player's own files for a card.
#[derive(Default)]
pub struct Player {
    pub files: PlayerFiles,
    pub skins: usize,
    /// Skins there was no costume for.
    pub left_out: Vec<String>,
}

pub struct WiiCardSetup {
    /// Project+'s card on this PC.
    pub card: Arc<dyn Fn() -> PathBuf + Send + Sync>,
    /// For a card with Brawl Online, or one without.
    pub player: Arc<dyn Fn(bool) -> Result<Player, String> + Send + Sync>,
    /// user.json, when a player is logged in.
    pub user: Arc<dyn Fn() -> BoxFuture<'static, Option<Value>> + Send + Sync>,
    pub website: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MakePayload {
    online: bool,
    less_lag: bool,
    /// With the player's skins, stages and music.
    custom: bool,
    folder: String,
}

#[derive(Deserialize)]
struct FormatPayload {
    folder: PathBuf,
}

async fn wii_version(website: &str) -> Option<String> {
    let url = format!("{}/updates/launcher/latest-wii.yml", website.trim_end_matches('/'));
    let answer = NodeFetch.fetch(Request { url: &url, headers: &[], signal: None }).await.ok().filter(|r| r.ok())?;
    let text = answer.text().await.ok()?;
    text.lines().find_map(|l| l.strip_prefix("version: ")).map(|v| v.trim().to_owned())
}

pub fn setup(registry: &mut Registry, events: Events, deps: WiiCardSetup) {
    let deps = Arc::new(deps);
    let making: Arc<Mutex<Option<AbortController>>> = Arc::default();

    let d = deps.clone();
    registry.handle(WII_CARD_ABOUT, move |_: Empty| {
        let d = d.clone();
        async move {
            let (version, user) = futures::join!(wii_version(&d.website), (d.user)());
            let code = user.and_then(|u| u.get("connectCode")?.as_str().map(str::to_owned));
            Ok(json!({ "version": version, "code": code }))
        }
    });

    registry.handle(WII_CARD_FORMAT, |FormatPayload { folder }| async move {
        let format = tokio::task::spawn_blocking(move || card::wrong_format(&folder)).await.map_err(|e| IpcError::new(e.to_string()))?;
        if let Some(format) = &format {
            LOG.warn(format!("Wii SD card: the one picked is {format}, not FAT32"));
        }
        Ok(json!({ "format": format }))
    });

    let m = making.clone();
    registry.handle(WII_CARD_MAKE, move |MakePayload { online, less_lag, custom, folder }| {
        let (d, m, events) = (deps.clone(), m.clone(), events.clone());
        async move {
            let abort = AbortController::new();
            let signal = abort.signal();
            {
                let mut making = m.lock().unwrap();
                if making.is_some() {
                    return Err(IpcError::new("A Wii SD card is being made already"));
                }
                *making = Some(abort);
            }
            let told = Mutex::new(-1.0);
            let progress = |now: f64| {
                let mut told = told.lock().unwrap();
                if now - *told >= 0.005 || (now >= 1.0 && *told < 1.0) {
                    *told = now;
                    events.emit(WII_CARD_PROGRESS, json!({ "progress": now }));
                }
            };
            let work = async {
                let to = card::root_in(folder.as_ref());
                let p = d.player.clone();
                let Player { files, skins, left_out } =
                    tokio::task::spawn_blocking(move || if custom { p(online) } else { Ok(Player::default()) }).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
                let made = card::make(Make {
                    release: &card::official(),
                    website: &d.website,
                    // (file: zips, for a test set-up.)
                    fetch: &WithLocalFiles(&NodeFetch),
                    card: &(d.card)(),
                    player: files,
                    kind: Kind { online, less_lag },
                    user: if online { (d.user)().await } else { None },
                    to: &to,
                    signal: Some(&signal),
                    progress: &progress,
                })
                .await
                .map_err(|e| e.message)?;
                LOG.warn(format!(
                    "Wii SD card (online {online}, less lag {less_lag}, customization {custom}): {} files written, {} downloaded; {skins} skins; left out: {left_out:?}",
                    made.written, made.downloaded
                ));
                Ok(json!({ "folder": to, "skins": skins, "leftOut": left_out, "signedIn": made.signed_in }))
            };
            let result: Result<Value, String> = work.await;
            *m.lock().unwrap() = None;
            result.map_err(|e| {
                LOG.warn(format!("Wii SD card not made: {e}"));
                IpcError::new(e)
            })
        }
    });

    registry.handle(WII_CARD_CANCEL, move |_: Empty| {
        if let Some(abort) = making.lock().unwrap().as_ref() {
            abort.abort();
        }
        async { Ok(Success::OK) }
    });
}
