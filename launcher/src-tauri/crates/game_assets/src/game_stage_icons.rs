//! The stage select icons of the plugin games other than Project+.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_brawl_assets::node_path;
use ppo_brawl_assets::sources::{GameFileSource, SdSource};
use ppo_brawl_assets::stages::extract_stage_icons_of;
use ppo_common::game_stages::{game_known_stages, knows_game_stages};
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use ppo_core::Scope;
use ppo_ipc::{IpcError, IpcResult};
use ppo_common::js_value::{JsValue, OBJECT_PROTOTYPE_KEYS};
use serde_json::{Map, Value};

use crate::extractor::thrown;
use crate::js;

const LOG: Scope = Scope::new("game_assets");

/// A plugin game's card on this PC: the image and the build's folder on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCard {
    pub sd_path: String,
    pub folder: String,
}

/// `findCard`: the player's card of a game, `None` (null) without one. The game is the value the
/// page sent (a text, but for a payload of another shape: [`GameStageIcons::get_other`]).
pub type FindCard = Arc<dyn Fn(Value) -> BoxFuture<'static, IpcResult<Option<GameCard>>> + Send + Sync>;

/// `idle`: resolves when the theme is not being extracted.
pub type Idle = Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>;

/// A `FindCard` of an async closure.
pub fn find_card_fn<F, Fut>(f: F) -> FindCard
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = IpcResult<Option<GameCard>>> + Send + 'static,
{
    Arc::new(move |game| f(game).boxed())
}

/// What `get` resolves to: `Record<string, string> | null`. The JSON itself, since a card.json that
/// matches the card is handed on as it is (`Value::Null` is null).
pub type StageFiles = Value;

type Loading = Shared<BoxFuture<'static, IpcResult<StageFiles>>>;

/// The stage select icons of the plugin games other than Project+ (common/game_stages.ts), from the player's own card
/// of each: `<cache>/games/<game>/stages/<id>.png`, with `games/<game>/card.json` saying which card they came from
/// (read again when it changes). Project+'s are the theme's (ppo-brawl-assets' extract). In the theme's folder, which a new
/// extraction empties: the renderer asks again after one.
pub struct GameStageIcons {
    cache_dir: String,
    find_card: FindCard,
    /// Resolves when the theme is not being extracted (an extraction empties the folder first).
    idle: Idle,
    in_flight: Mutex<HashMap<String, Loading>>,
}

impl GameStageIcons {
    /// `new GameStageIcons(cacheDir, findCard, idle?)`.
    pub fn new(cache_dir: impl Into<String>, find_card: FindCard, idle: Option<Idle>) -> Arc<Self> {
        Arc::new(Self {
            cache_dir: cache_dir.into(),
            find_card,
            idle: idle.unwrap_or_else(|| Arc::new(|| async {}.boxed())),
            in_flight: Mutex::new(HashMap::new()),
        })
    }

    /// The game's icons by stage id (files in the cache), or null: Project+, a game without a table or a card.
    ///
    /// The work starts with the call and goes on if nobody waits for it; a call
    /// while the same game is read gets that read's answer. Needs the tokio runtime.
    pub fn get(self: &Arc<Self>, game: &str) -> impl Future<Output = IpcResult<StageFiles>> + Send + 'static {
        let mut in_flight = self.in_flight.lock().unwrap();
        if let Some(loading) = in_flight.get(game) {
            return loading.clone();
        }
        let this = self.clone();
        let name = game.to_string();
        let task = tokio::spawn(async move {
            let result = this.load(&name).await;
            this.in_flight.lock().unwrap().remove(&name);
            result
        });
        let loading: Loading = async move {
            match task.await {
                Ok(result) => result,
                Err(err) => Err(IpcError::new(err.to_string())),
            }
        }
        .boxed()
        .shared();
        in_flight.insert(game.to_string(), loading.clone());
        loading
    }

    /// `get(game)` of a game that is no text (`game` as the bridge sent it, `undefined` included):
    /// `load`'s test lets it through when the key `game` makes is a table's (`tableOf`: a falsy
    /// value is Project+'s, anything else its text, as `key in TABLES` takes it), and `findCard`
    /// is then called with it. No card is a value that is no text (the launcher's `findGameCard`
    /// compares ids with `===`), so the answer is null.
    pub async fn get_other(&self, game: &Value) -> IpcResult<StageFiles> {
        let value = JsValue::from_wire(game);
        if value == JsValue::Null {
            return Ok(Value::Null);
        }
        let key = if !value.truthy() || is_zero_bigint(game) { PPLUS_ONLINE_GAME.to_string() } else { string_of(&value) };
        // (A truthy value whose text is "" (`[]`, `[null]`) is looked up as "": no table's name. Only
        // a falsy game is Project+'s.)
        if !key.is_empty() && (knows_game_stages(key.as_str()) || OBJECT_PROTOTYPE_KEYS.contains(&key.as_str())) {
            (self.find_card)(game.clone()).await?;
        }
        Ok(Value::Null)
    }

    async fn load(&self, game: &str) -> IpcResult<StageFiles> {
        // (Only the games of the table: the id names a folder.)
        // (`key in TABLES`: the names every object has count too.)
        if game == PPLUS_ONLINE_GAME || !(knows_game_stages(game) || OBJECT_PROTOTYPE_KEYS.contains(&game)) {
            return Ok(Value::Null);
        }
        let Some(card) = (self.find_card)(Value::String(game.to_string())).await? else {
            return Ok(Value::Null);
        };
        let Ok(st) = js::stat_sync(&card.sd_path) else {
            return Ok(Value::Null);
        };
        (self.idle)().await;
        let cache_dir = self.cache_dir.clone();
        let game = game.to_string();
        js::blocking(move || read_card(&cache_dir, &game, &card, st)).await
    }
}

/// `Object.keys(value).length > 0 ? value : null` of a card.json's `stages`.
fn stages_or_null(stages: Option<&Value>) -> IpcResult<StageFiles> {
    let keys = match stages {
        None | Some(Value::Null) => {
            return Err(IpcError::named("TypeError", "Cannot convert undefined or null to object"));
        }
        Some(Value::Object(map)) => map.len(),
        Some(Value::Array(list)) => list.len(),
        // A text's keys are its UTF-16 units.
        Some(Value::String(s)) => s.encode_utf16().count(),
        Some(Value::Bool(_)) | Some(Value::Number(_)) => 0,
    };
    Ok(if keys > 0 { stages.cloned().unwrap_or(Value::Null) } else { Value::Null })
}

fn read_card(cache_dir: &str, game: &str, card: &GameCard, st: js::Stats) -> IpcResult<StageFiles> {
    let dir = format!("games/{game}");
    let saved_file = node_path::join(&[cache_dir, "games", game, "card.json"]);
    let saved = js::read_text_sync(&saved_file).and_then(|t| js::json_parse(&t));
    if let Some(saved) = saved.as_ref().filter(|saved| js::truthy(Some(saved))) {
        // saved.path === card.sdPath && saved.size === st.size && saved.mtimeMs === st.mtimeMs
        if saved.get("path").and_then(Value::as_str) == Some(card.sd_path.as_str())
            && saved.get("size").and_then(Value::as_f64) == Some(st.size)
            && saved.get("mtimeMs").and_then(Value::as_f64) == Some(st.mtime_ms)
        {
            return stages_or_null(saved.get("stages"));
        }
    }
    let started = ppo_common::js::date_now();
    let mut sd = SdSource::open_at(&card.sd_path, &format!("/{}/pf/", card.folder)).map_err(thrown)?;
    let mut stages = Map::new();
    let body = (|| -> IpcResult<()> {
        let mut write_file = |rel: &str, data: &[u8]| -> ppo_brawl_assets::Result<()> {
            let mut parts = vec![cache_dir];
            parts.extend(rel.split('/'));
            let full = node_path::join(&parts);
            js::mkdir_recursive_sync(&node_path::dirname(&full)).map_err(ppo_brawl_assets::Error::node)?;
            js::write_file_sync(&full, data).map_err(ppo_brawl_assets::Error::node)
        };
        let r = extract_stage_icons_of(
            Some(&mut sd as &mut dyn GameFileSource),
            &mut write_file,
            &game_known_stages(game),
            &format!("{dir}/stages"),
        )
        .map_err(thrown)?;
        for (id, e) in &r.stages {
            stages.insert(id.to_string(), Value::from(e.file.clone()));
        }
        if !r.missing.is_empty() {
            LOG.warn(format!("{game}'s stage icons not found: {}", r.missing.join(", ")));
        }
        Ok(())
    })();
    // finally: an error of the closing takes the place of what the body gave.
    sd.close().map_err(thrown)?;
    body?;
    let count = stages.len();
    let mut next = Map::new();
    next.insert("path".into(), Value::from(card.sd_path.clone()));
    next.insert("size".into(), js::json_number(st.size));
    next.insert("mtimeMs".into(), js::json_number(st.mtime_ms));
    next.insert("stages".into(), Value::Object(stages.clone()));
    js::mkdir_recursive_sync(&node_path::dirname(&saved_file)).map_err(js::node)?;
    js::write_file_sync(&saved_file, js::json_stringify_pretty(&Value::Object(next)).as_bytes()).map_err(js::node)?;
    LOG.info(format!("Read {count} stage icons of {game} in {} ms", ppo_common::js::number_to_string(ppo_common::js::date_now() - started)));
    Ok(if count > 0 { Value::Object(stages) } else { Value::Null })
}

/// A BigInt 0, which is falsy.
fn is_zero_bigint(game: &Value) -> bool {
    game.get(ppo_ipc::js::TAG).and_then(Value::as_str) == Some("bigint") && game.get("v").and_then(Value::as_str) == Some("0")
}

/// `String(game)` of a game that is no text: what `key in TABLES` looks for and the warning writes.
pub fn string_of(v: &JsValue) -> String {
    match v {
        JsValue::Undefined => "undefined".into(),
        JsValue::Null => "null".into(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) => ppo_common::js::number_to_string(*n),
        JsValue::String(s) => s.clone(),
        JsValue::Array(items) => items.iter().map(|item| if item.is_nullish() { String::new() } else { string_of(item) }).collect::<Vec<_>>().join(","),
        JsValue::Object(_) => "[object Object]".into(),
        // (A Date's and another object's text is no table's name.)
        JsValue::Date(_) => "[a Date]".into(),
        JsValue::Other(tagged) => match tagged.get(ppo_ipc::js::TAG).and_then(Value::as_str) {
            Some("bigint") => tagged.get("v").and_then(Value::as_str).unwrap_or_default().to_owned(),
            // A RegExp, a wrapper object (`new String("pplus")` is the key "pplus"), a cycle's place: ppo-common's.
            Some("regexp" | "booleanObject" | "numberObject" | "stringObject" | "bigintObject" | "ref") => ppo_common::js_payload::string_of(v),
            Some(kind) => format!("[object {kind}]"),
            None => String::new(),
        },
    }
}
