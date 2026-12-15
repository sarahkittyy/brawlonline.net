//! spectate/setup.ts: the spectate client, its spectator chat and their endpoints.
//!
//! What setup.ts took from the rest of the main process (the accounts manager, the Dolphin
//! manager, the settings manager) is taken here as the calls it made of them: `SpectateSetup`'s
//! closures and the `SpectateDolphin` and `SpectateSettings` traits, each with the TypeScript call
//! it stands for (PORT_NOTES.md "Needs from others"). `readHidden` and `writeHidden`
//! (social/shared_files.ts) are `ppo-social`'s.

use crate::chain::detach;
use crate::ipc::*;
use crate::js::truthy;
use crate::spectate_client::{SpectateClient, SpectateClientDeps};
use crate::spectator_chat::{SpectatorChat, SpectatorChatDeps};
use crate::types::WatchResult;
use crate::uid::Uid;
use futures::future::BoxFuture;
use ppo_common::constants::app_version;
use ppo_common::product::PRODUCT_SLUG;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use ppo_social::js::string_of;
use ppo_social::payload::payload_hash_error;
use serde::Serialize;
use ppo_social::shared_files::{read_hidden, write_hidden, HIDDEN_FILE};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

/// `import log from "electron-log"`
const LOG: Scope = Scope::new("");

/// The playback Dolphin's id in the Dolphin manager.
const PLAYBACK: &str = "playback";

/// dolphin/mods/plus_family.ts `MOD_RELEASE_PREFIX`.
const MOD_RELEASE_PREFIX: &str = "mod:";

/// What the spectate module calls of the Dolphin manager (`dolphinManager.<call>` in setup.ts).
pub trait SpectateDolphin: Send + Sync {
    /// `dolphinManager.spectateDir()`: `<playback User folder>/Spectate`. Its error is the one the
    /// TypeScript's call threw.
    fn spectate_dir(&self) -> IpcResult<String>;
    /// `dolphinManager.netplayOnlineDir()`.
    fn netplay_online_dir(&self) -> IpcResult<String>;
    /// `dolphinManager.writePlaybackChat(id, chat)`: false when the playback Dolphin is not open.
    fn write_playback_chat(&self, id: &str, chat: Option<Value>) -> BoxFuture<'static, IpcResult<bool>>;
    /// `dolphinManager.writePlaybackSpectators(id, list)`: false when it is not open.
    fn write_playback_spectators(&self, id: &str, list: Option<Value>) -> BoxFuture<'static, IpcResult<bool>>;
    /// `dolphinManager.launchPlaybackDolphin(id, replayComm, { pplusRelease })`.
    fn launch_playback_dolphin(&self, id: &str, comm: Value, pplus_release: Option<String>) -> BoxFuture<'static, IpcResult<()>>;
    /// `dolphinManager.playbackStatus(id)`: its status file, or null when it is not open.
    fn playback_status(&self, id: &str) -> BoxFuture<'static, Option<Value>>;
    /// `dolphinManager.isPlaybackOpen(id)`.
    fn is_playback_open(&self, id: &str) -> bool;
    /// `dolphinManager.closePlaybackDolphin(id)`.
    fn close_playback_dolphin(&self, id: &str);
}

/// What the spectate module calls of the settings manager.
pub trait SpectateSettings: Send + Sync {
    /// `settingsManager.getDisableChat()`
    fn get_disable_chat(&self) -> bool;
    /// `settingsManager.getCloseDolphinAfterSpectating()`
    fn get_close_dolphin_after_spectating(&self) -> bool;
    /// `settingsManager.onSettingChange("disableChat", listener)`: the listener lives as long as the app.
    fn on_disable_chat_change(&self, listener: Box<dyn Fn() + Send + Sync>);
}

/// What `setupSpectateIpc` took.
pub struct SpectateSetup {
    /// `accountsApi`: the accounts server's address; slashes at its end are dropped.
    pub accounts_api: String,
    /// `accountsManager.sessionToken(uid)`: the account's session token, or none.
    pub session_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    pub dolphin: Arc<dyn SpectateDolphin>,
    pub settings: Arc<dyn SpectateSettings>,
}

/// What a handler is given for a payload of `null` (the handlers take the plain value, where no
/// payload is `null`): a tagged value no bridge sends, which only [`destructure`] reads.
fn null_payload() -> Value {
    serde_json::json!({ "$ppo": "null" })
}

/// `async ({ first, ... }) =>`: destructuring a payload the page did not send, or `null`, throws.
fn destructure(payload: &Value, first: &str) -> IpcResult<()> {
    if payload.is_null() {
        return Err(IpcError::named("TypeError", format!("Cannot destructure property '{first}' of 'undefined' as it is undefined.")));
    }
    if *payload == null_payload() {
        return Err(IpcError::named("TypeError", format!("Cannot destructure property '{first}' of 'object null' as it is null.")));
    }
    Ok(())
}

/// `ipc_x.main!.handle(handler)` as utils/ipc.ts wraps it: after the handler, the payload is
/// written as JSON for its hash, which fails for a BigInt in it (the handler has run by then).
fn handle<O, F, Fut>(registry: &mut Registry, channel: &str, handler: F)
where
    O: Serialize + 'static,
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = IpcResult<O>> + Send + 'static,
{
    // (The bridge's value: `null` and no payload are two things there.)
    registry.handle_wire(channel, move |wire: Value| {
        let payload = if wire.is_null() { null_payload() } else { ppo_ipc::js::plain(wire) };
        let answer = handler(payload.clone());
        async move {
            let answer = answer.await?;
            if let Some(err) = payload_hash_error(&payload) {
                return Err(err);
            }
            Ok(answer)
        }
    });
}

/// `modReleaseKey(build)`: `${MOD_RELEASE_PREFIX}${buildId}` of whatever the server sent for the build.
fn mod_release_key(build: &Value) -> String {
    format!("{MOD_RELEASE_PREFIX}{}", string_of(build))
}

/// setup.ts. Its error is the one `dolphinManager.spectateDir()` threw at its first line: nothing
/// is registered then, as in the original.
pub fn setup(registry: &mut Registry, events: Events, deps: SpectateSetup) -> IpcResult<SpectateClient> {
    setup_with_http(registry, events, deps, None)
}

/// `setup` with the client the requests are made with (none: `ppo_common::node_fetch::global()`), as
/// `SpectateClientDeps::http`: the tests' stand-in server is not reached as a real one is.
pub fn setup_with_http(
    registry: &mut Registry,
    events: Events,
    deps: SpectateSetup,
    http: Option<Arc<ppo_http::undici::Fetch>>,
) -> IpcResult<SpectateClient> {
    let SpectateSetup { accounts_api, session_token, dolphin, settings } = deps;
    // Spectated games are a cache, not replays: cleared at every start (docs/design/spectating.md §6.1).
    let old = dolphin.spectate_dir()?;
    detach(async move {
        if let Err(err) = ppo_common::node_fs::rm(&old, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() }).await {
            LOG.warn(format!("spectate: could not clear the old games: Error: {}", err.message));
        }
    });

    let base_url = accounts_api.trim_end_matches('/').to_owned();
    let user_agent = format!("{PRODUCT_SLUG}-launcher/{}", app_version());
    let chat = {
        let (d1, d2, d3, d4, s) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), settings.clone());
        SpectatorChat::new(SpectatorChatDeps {
            base_url: base_url.clone(),
            user_agent: user_agent.clone(),
            get_token: session_token.clone(),
            write: Arc::new(move |file| d1.write_playback_chat(PLAYBACK, file)),
            write_list: Arc::new(move |list| d2.write_playback_spectators(PLAYBACK, list)),
            // The game's ignore list: the social client syncs it with the account.
            read_hidden: Arc::new(move || {
                let dir = d3.netplay_online_dir()?;
                Ok(Box::pin(async move { Ok(read_hidden(Path::new(&dir))) }) as BoxFuture<'static, IpcResult<Vec<String>>>)
            }),
            set_hidden: Arc::new(move |uid, hidden| {
                let d4 = d4.clone();
                Box::pin(async move {
                    let dir = d4.netplay_online_dir()?;
                    let dir = Path::new(&dir);
                    let mut list: Vec<String> = read_hidden(dir).into_iter().filter(|u| *u != uid).collect();
                    if hidden {
                        list.push(uid);
                    }
                    write_hidden(dir, &list, HIDDEN_FILE).await.map_err(|err| IpcError::new(err.to_string()))
                })
            }),
            disabled: Arc::new(move || s.get_disable_chat()),
            http: http.clone(),
        })
    };
    {
        let chat = chat.clone();
        settings.on_disable_chat_change(Box::new(move || chat.refresh()));
    }

    let client = {
        let (d1, d2, d3, d4, d5, s) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), settings.clone());
        SpectateClient::new(SpectateClientDeps {
            base_url,
            user_agent,
            get_token: session_token,
            spectate_dir: Arc::new(move || d1.spectate_dir()),
            // A mod's game plays on that mod's card (mod:<id>, as its replays do; docs/design/every-game.md).
            play: Arc::new(move |comm, build| {
                let release = truthy(build.as_ref()).then(|| mod_release_key(build.as_ref().expect("truthy")));
                d2.launch_playback_dolphin(PLAYBACK, comm, release)
            }),
            playback_status: Arc::new(move || d3.playback_status(PLAYBACK)),
            is_playback_open: Arc::new(move || d4.is_playback_open(PLAYBACK)),
            close_playback: Arc::new(move || {
                d5.close_playback_dolphin(PLAYBACK);
                Box::pin(async {})
            }),
            close_on_end: Arc::new(move || s.get_close_dolphin_after_spectating()),
            chat: Some(chat),
            http,
            sleep: None,
            now: None,
            timer: None,
        })
    };
    // The listener lives as long as the client: nothing takes it off.
    let _ = client.on_state(move |state| events.emit(SPECTATE_STATE_CHANGED_EVENT, json!({ "state": state })));

    let c = client.clone();
    handle(registry, SPECTATE_LIST, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "uid")?;
            Ok(json!({ "list": c.list(Uid::of(&payload, "uid")).await? }))
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_WATCH, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "uid")?;
            let result = match c.watch_value(Uid::of(&payload, "uid"), payload.get("stream")).await {
                Ok(result) => result,
                Err(err) => {
                    // log.error(err)
                    LOG.error(err.js_string());
                    WatchResult::refused(err.message.clone())
                }
            };
            Ok(json!({ "result": result }))
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_STOP, move |_: Value| {
        let c = c.clone();
        async move {
            c.stop();
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_GET_STATE, move |_: Value| {
        let c = c.clone();
        async move { Ok(json!({ "state": &*c.get_state() })) }
    });
    let c = client.clone();
    handle(registry, SPECTATE_SET_AUTO_PLAY, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "on")?;
            c.set_auto_play(payload.get("on").cloned());
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_SET_AUTO_PLAY_GAMES, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "games")?;
            c.set_auto_play_games(payload.get("games"))?;
            Ok(Success::OK)
        }
    });
    Ok(client)
}
