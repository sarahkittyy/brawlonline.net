//! The endpoints of the Wii page (launcher/src/wii_card/ipc.ts).

use crate::card::{self, Kind, Make};
use crate::drives;
use futures::future::BoxFuture;
use ppo_core::Scope;
use ppo_dolphin_install::fetch::{AbortController, NodeFetch, WithLocalFiles};
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use ppo_skins::card_list::PlayerFiles;
use ppo_skins::library_setup::ConsoleCard;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("wii-card");

/// `{ account }` → `{ code: string | null }`: the account a card would be signed in as.
pub const WII_CARD_ABOUT: &str = "wiiCard_about";
/// `{}` → `{ drives: { folder, name, bytes, wrongFormat: string | null }[] }`: the cards in this PC now.
pub const WII_CARD_DRIVES: &str = "wiiCard_drives";
/// `{ folder }` → `{ format: string | null }`: how the card picked is formatted, when a Wii can't read that.
pub const WII_CARD_FORMAT: &str = "wiiCard_format";
/// `{ online, lessLag, custom, profile, folder, account }` → `{ folder, skins, leftOut: string[], signedIn, lite }`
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
    /// Skins there was no slot or costume for.
    pub left_out: Vec<String>,
}

pub struct WiiCardSetup {
    /// Project+'s card on this PC.
    pub card: Arc<dyn Fn() -> PathBuf + Send + Sync>,
    /// For which card; what the profile of this id has (none: what is on now).
    pub player: Arc<dyn Fn(ConsoleCard, Option<String>) -> BoxFuture<'static, Result<Player, String>> + Send + Sync>,
    /// user.json, if there is one: the account that pressed Play last, not always the one logged in now.
    pub user: Arc<dyn Fn() -> BoxFuture<'static, Option<Value>> + Send + Sync>,
    pub website: String,
}

/// The account logged in on the page.
#[derive(Default, Deserialize)]
struct Account {
    uid: Option<String>,
    /// What its user.json has; none: the account server has not answered.
    user: Option<Value>,
}

impl Account {
    /// What a card is signed in with. user.json is only written at Play: after a switch of accounts it still is the
    /// other one's, and it stays after a logout.
    fn or_stored(self, stored: Option<Value>) -> Option<Value> {
        let uid = self.uid?;
        [self.user, stored].into_iter().flatten().find(|user| user.get("uid").and_then(Value::as_str) == Some(&uid))
    }
}

#[derive(Deserialize)]
struct AboutPayload {
    #[serde(default)]
    account: Account,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MakePayload {
    online: bool,
    less_lag: bool,
    /// With the player's skins, stages and music.
    custom: bool,
    /// Of which profile (ppo-profiles); none: the one that is on.
    #[serde(default)]
    profile: Option<String>,
    folder: String,
    #[serde(default)]
    account: Account,
}

#[derive(Deserialize)]
struct FormatPayload {
    folder: PathBuf,
}

pub fn setup(registry: &mut Registry, events: Events, deps: WiiCardSetup) {
    let deps = Arc::new(deps);
    let making: Arc<Mutex<Option<AbortController>>> = Arc::default();

    let d = deps.clone();
    registry.handle(WII_CARD_ABOUT, move |AboutPayload { account }| {
        let d = d.clone();
        async move {
            let code = account.or_stored((d.user)().await).and_then(|u| u.get("connectCode")?.as_str().map(str::to_owned));
            Ok(json!({ "code": code }))
        }
    });

    registry.handle(WII_CARD_DRIVES, |_: Empty| async move {
        let drives = tokio::task::spawn_blocking(drives::cards).await.map_err(|e| IpcError::new(e.to_string()))?;
        Ok(json!({ "drives": drives }))
    });

    registry.handle(WII_CARD_FORMAT, |FormatPayload { folder }| async move {
        let format = tokio::task::spawn_blocking(move || card::wrong_format(&folder)).await.map_err(|e| IpcError::new(e.to_string()))?;
        if let Some(format) = &format {
            LOG.warn(format!("Wii SD card: the one picked is {format}, not FAT32"));
        }
        Ok(json!({ "format": format }))
    });

    let m = making.clone();
    registry.handle(WII_CARD_MAKE, move |MakePayload { online, less_lag, custom, profile, folder, account }| {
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
                // (A Mac's or Linux' card is a folder of the system's: it is no less the card itself.)
                let picked = PathBuf::from(folder);
                let (to, on_card) = tokio::task::spawn_blocking(move || match drives::cards().iter().any(|d| d.folder == picked) {
                    true => (picked, true),
                    false => {
                        let to = card::root_in(&picked);
                        let on_card = to.parent().is_none();
                        (to, on_card)
                    }
                })
                .await
                .map_err(|e| e.to_string())?;
                // (file: zips, for a test set-up.)
                let fetch = WithLocalFiles(&NodeFetch);
                let Player { files, skins, left_out } = match custom {
                    true => {
                        let slots = !online || card::knows_slots(&d.website, less_lag, &fetch, Some(&signal)).await.map_err(|e| e.message)?;
                        (d.player)(ConsoleCard { online, slots }, profile).await?
                    }
                    false => Player::default(),
                };
                let made = card::make(Make {
                    release: &card::official(),
                    lite: &card::official_lite(),
                    website: &d.website,
                    fetch: &fetch,
                    card: &(d.card)(),
                    player: files,
                    kind: Kind { online, less_lag },
                    user: if online { account.or_stored((d.user)().await) } else { None },
                    to: &to,
                    signal: Some(&signal),
                    free_bytes: None,
                    progress: &progress,
                })
                .await
                .map_err(|e| e.message)?;
                LOG.warn(format!(
                    "Wii SD card (online {online}, less lag {less_lag}, customization {custom}, Wii Lite {}): {} files written, {} downloaded; {skins} skins; left out: {left_out:?}",
                    made.lite, made.written, made.downloaded
                ));
                Ok(json!({ "folder": to, "skins": skins, "leftOut": left_out, "signedIn": made.signed_in, "lite": made.lite, "onCard": on_card }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_signed_in_as_the_account_logged_in_now() {
        let user = |uid: &str, key: &str| Some(json!({ "uid": uid, "playKey": key }));
        let of = |uid: Option<&str>, sent, stored| Account { uid: uid.map(str::to_owned), user: sent }.or_stored(stored);
        // Switched from u1, which played last.
        assert_eq!(of(Some("u2"), user("u2", "b"), user("u1", "a")), user("u2", "b"));
        assert_eq!(of(Some("u2"), None, user("u1", "a")), None);
        // The server does not answer: what is stored, if it is this account's.
        assert_eq!(of(Some("u1"), None, user("u1", "a")), user("u1", "a"));
        // A new play key, before the next Play.
        assert_eq!(of(Some("u1"), user("u1", "new"), user("u1", "a")), user("u1", "new"));
        // Logged out.
        assert_eq!(of(None, None, user("u1", "a")), None);
    }
}
