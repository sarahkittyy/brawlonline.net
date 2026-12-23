//! The character portraits and names of the BrawlEx mods, from the player's own card of each (AlephZeroChill's PR #92).

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_brawl_assets::mod_characters::extract_mod_characters;
use ppo_brawl_assets::node_path;
use ppo_brawl_assets::sources::{GameFileSource, SdSource};
use ppo_common::games_catalog::is_mod;
use ppo_core::Scope;
use ppo_ipc::{IpcError, IpcResult};
use serde_json::{json, Value};

use crate::extractor::thrown;
use crate::game_stage_icons::{FindCard, GameCard, Idle};
use crate::js;

const LOG: Scope = Scope::new("game_assets");

/// Bump when the extraction changes in a way that needs the cards read again.
const VERSION: u32 = 1;

type Loading = Shared<BoxFuture<'static, IpcResult<Value>>>;

/// `<cache>/games/<game>/characters/<card>/<kind>.png`, with `games/<game>/characters.json` saying which card they came
/// from (read again when it changes), as [`crate::game_stage_icons::GameStageIcons`] keeps the stages'. `<card>` is the
/// card's time, so that an updated mod's portraits have new addresses: the page keeps a picture it has shown by its
/// address.
pub struct GameCharacterIcons {
    cache_dir: String,
    find_card: FindCard,
    idle: Idle,
    in_flight: Mutex<HashMap<String, Loading>>,
}

impl GameCharacterIcons {
    pub fn new(cache_dir: impl Into<String>, find_card: FindCard, idle: Idle) -> Arc<Self> {
        Arc::new(Self { cache_dir: cache_dir.into(), find_card, idle, in_flight: Mutex::new(HashMap::new()) })
    }

    /// `{ kind: { file, name? } }`, or null without a card. Calls while a game's card is read get that read's answer.
    pub fn get(self: &Arc<Self>, game: &str) -> impl Future<Output = IpcResult<Value>> + Send + 'static {
        let mut in_flight = self.in_flight.lock().unwrap();
        if let Some(loading) = in_flight.get(game) {
            return loading.clone();
        }
        let (this, name) = (self.clone(), game.to_string());
        let task = tokio::spawn(async move {
            let result = this.load(&name).await;
            this.in_flight.lock().unwrap().remove(&name);
            result
        });
        let loading: Loading =
            async move { task.await.unwrap_or_else(|err| Err(IpcError::new(err.to_string()))) }.boxed().shared();
        in_flight.insert(game.to_string(), loading.clone());
        loading
    }

    async fn load(&self, game: &str) -> IpcResult<Value> {
        // (Only the table's games: the id names a folder.)
        if !is_mod(game) {
            return Ok(Value::Null);
        }
        let Some(card) = (self.find_card)(Value::from(game)).await? else { return Ok(Value::Null) };
        let Ok(st) = js::stat_sync(&card.sd_path) else { return Ok(Value::Null) };
        (self.idle)().await;
        let (cache_dir, game) = (self.cache_dir.clone(), game.to_string());
        js::blocking(move || read_card(&cache_dir, &game, &card, st)).await
    }
}

fn read_card(cache_dir: &str, game: &str, card: &GameCard, st: js::Stats) -> IpcResult<Value> {
    let saved_file = node_path::join(&[cache_dir, "games", game, "characters.json"]);
    let stamp = json!({ "version": VERSION, "path": card.sd_path, "size": st.size, "mtimeMs": st.mtime_ms });
    let or_null = |c: Value| if c.as_object().is_some_and(|c| !c.is_empty()) { c } else { Value::Null };
    if let Some(mut saved) = js::read_text_sync(&saved_file).and_then(|t| js::json_parse(&t)) {
        let current = stamp.as_object().unwrap().iter().all(|(k, v)| match v.as_f64() {
            Some(n) => saved.get(k).and_then(Value::as_f64) == Some(n),
            None => saved.get(k) == Some(v),
        });
        if current {
            return Ok(or_null(saved["characters"].take()));
        }
    }
    let started = std::time::Instant::now();
    let mut sd = SdSource::open_at(&card.sd_path, &format!("/{}/pf/", card.folder)).map_err(thrown)?;
    let folder = format!("games/{game}/characters");
    let card_folder = format!("{:x}", st.mtime_ms as i64);
    let mut write_file = |rel: &str, data: &[u8]| -> ppo_brawl_assets::Result<()> {
        let mut parts = vec![cache_dir];
        parts.extend(rel.split('/'));
        let full = node_path::join(&parts);
        js::mkdir_recursive_sync(&node_path::dirname(&full)).map_err(ppo_brawl_assets::Error::node)?;
        js::write_file_sync(&full, data).map_err(ppo_brawl_assets::Error::node)
    };
    let read = extract_mod_characters(&mut sd, &mut write_file, &format!("{folder}/{card_folder}"));
    sd.close().map_err(thrown)?;
    let read = read.map_err(thrown)?;
    let characters: serde_json::Map<String, Value> = read
        .characters
        .into_iter()
        .map(|(kind, c)| (kind.to_string(), c.name.map_or_else(|| json!({ "file": c.file }), |n| json!({ "file": c.file, "name": n }))))
        .collect();
    LOG.info(format!(
        "Read {} character icons of {game} in {} ms (none for {})",
        characters.len(),
        started.elapsed().as_millis(),
        read.missing.len()
    ));
    let mut next = stamp;
    next["characters"] = Value::Object(characters);
    js::mkdir_recursive_sync(&node_path::dirname(&saved_file)).map_err(js::node)?;
    js::write_file_sync(&saved_file, js::json_stringify_pretty(&next).as_bytes()).map_err(js::node)?;
    // (The portraits of the card as it was. One that cannot be deleted now is with the next change.)
    for old in std::fs::read_dir(node_path::join(&[cache_dir, "games", game, "characters"])).into_iter().flatten().flatten() {
        if old.file_name().to_string_lossy() != card_folder {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    Ok(or_null(next["characters"].take()))
}
