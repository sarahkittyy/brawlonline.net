//! A game's codes and its saves (`code_lists` to `build_codes`, `save_info` to `save_data_dir`,
//! `import_save_near_build` to `in_netplay_user`).

use ppo_common::node_path;
use serde_json::Value;

use super::builds::{id_of, tpl};
use super::*;
use crate::payload as pl;
use ppo_common::js_value::JsValue;
use crate::codes::{clean_codes, code_lists, dolphin_codes, own_dolphin_codes, parse_database_codes, recommended_codes, recommended_table, starting_codes, update_recommended, IniCodes};
use crate::disc_info::is_brawl_game_id;
use crate::save_import::{find_dolphin_save_near, find_own_dolphin_save, import_save, same_save, save_store_dir, summarize_save, title_data_dir, title_game_id, ImportSaveOptions, ImportSaveResult};

/// The codes object read as `ModBuildCodes` (an undefined value as absent).
pub(crate) fn typed_codes(codes: &Value) -> ModBuildCodes {
    serde_json::from_value(ppo_ipc::js::plain(codes.clone())).unwrap_or_default()
}

/// `{ codes, lists }` of `codeLists`: `codes` is the game's codes object as it is.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CodeListsAnswer {
    pub codes: Value,
    pub lists: ModCodeLists,
}

fn empty_codes() -> Value {
    serde_json::json!({ "on": [], "yours": [] })
}

impl ModsManager {
    /// A request to the running room (`mods_request`).
    pub async fn request(&self, request: ModRoomRequest) -> ModsResult<()> {
        let (running, running_id) = {
            let st = self.state();
            (st.running, st.running_build_id.clone())
        };
        if !running {
            return Err(ModsError::new("No Brawl Mods room is open."));
        }
        // Dolphin's own SD card question: as join's.
        let built_in = self.builds().into_iter().find(|b| text(b, "id") == running_id.as_deref()).is_some_and(|b| truthy(b.get("builtIn")));
        let keep_card = matches!(&request, ModRoomRequest::SdSync { choice } if choice == "overwrite") && built_in;
        let request = if keep_card { ModRoomRequest::SdSync { choice: "yes".into() } } else { request };
        crate::room_files::write_mod_room_request(&self.0.dolphin.netplay_online_dir(), request).await?;
        Ok(())
    }

    /// The game's codes, and the Codes dialog's lists: the player's own Dolphins' (Brawl Online's and
    /// their own), the recommended ones, and Dolphin's for the game (room-codes.md).
    pub async fn code_lists(&self, id: &str) -> ModsResult<CodeListsAnswer> {
        let codes = self.build_codes(id).await?;
        let build = self.find_build(id)?;
        let game_id = truthy_text(&build, "gameId");
        let (Some(game_id), None) = (game_id, truthy_text(&build, "launcherPath")) else {
            return Ok(CodeListsAnswer { codes, lists: ModCodeLists::default() });
        };
        let own = own_dolphin_codes(self.code_folders(), game_id, revision_of(&build)).await;
        let dolphin = dolphin_codes(game_id, revision_of(&build));
        let yours = typed_codes(&codes).yours;
        let lists = code_lists(&own, &dolphin, &yours, &recommended_codes(game_id, revision_of(&build), recommended_table()));
        Ok(CodeListsAnswer { codes, lists })
    }

    /// Keeps the game's codes, checked (cleanCodes): its next room runs the ones on. Not while its
    /// room is open: that room's games already run the codes it started with.
    /// `setCodes` with the page's `codes`, whatever they are (setup.rs): the game's checks, then
    /// cleanCodes' reads of them as JavaScript makes them (`codes.yours.map`, each code's
    /// `Array.from(c.name)` and `c.lines.map`), then `set_codes`. A code past those reads whose
    /// fields are of other types than ModCode's is refused with the registry's text (README.md).
    pub async fn set_codes_js(&self, id: &str, codes: &JsValue) -> ModsResult<Value> {
        let build = self.find_build(id)?;
        if truthy_text(&build, "launcherPath").is_some() {
            return Err(ModsError::new(format!("{} runs its own codes.", tpl(build.get("name")))));
        }
        {
            let st = self.state();
            if st.running && st.running_build_id.as_deref() == Some(id) {
                return Err(ModsError::new("Leave the room to change its codes."));
            }
        }
        // (The launcher's bundle names the lists `n.yours`, `n.on` and a code `a`.)
        let list = |v: JsValue, name: &str| -> ModsResult<Vec<JsValue>> {
            match v {
                JsValue::Array(items) => Ok(items),
                JsValue::Undefined | JsValue::Null => Err(pl::type_error(format!("Cannot read properties of {} (reading 'map')", pl::string_of(&v)))),
                _ => Err(pl::type_error(format!("{name}.map is not a function"))),
            }
        };
        let clean = |c: &JsValue, on: bool| -> ModsResult<Value> {
            let name = pl::printable_chars(&pl::read(c, "name")?)?;
            let lines = list(pl::prop(c, "lines"), "a.lines")?;
            let mut code = serde_json::Map::new();
            code.insert("name".into(), Value::String(name));
            code.insert("kind".into(), Value::String(if pl::prop(c, "kind") == JsValue::String("ar".into()) { "ar" } else { "gecko" }.into()));
            code.insert("lines".into(), Value::Array(lines.iter().map(JsValue::to_plain).collect()));
            for key in ["author", "notes"] {
                let v = pl::prop(c, key);
                if !pl::falsy(&v) {
                    code.insert(key.into(), v.to_plain());
                }
            }
            if on {
                code.insert("source".into(), pl::prop(c, "source").to_plain());
            }
            Ok(Value::Object(code))
        };
        let yours = list(pl::read(codes, "yours")?, "n.yours")?.iter().map(|c| clean(c, false)).collect::<ModsResult<Vec<_>>>()?;
        let on = list(pl::read(codes, "on")?, "n.on")?.iter().map(|c| clean(c, true)).collect::<ModsResult<Vec<_>>>()?;
        let typed: ModBuildCodes = serde_json::from_value(serde_json::json!({ "on": on, "yours": yours }))
            .map_err(|err| ModsError::new(format!("mods_setCodes: the payload is not what the endpoint takes: {err}")))?;
        self.set_codes(id, typed).await
    }

    pub async fn set_codes(&self, id: &str, codes: ModBuildCodes) -> ModsResult<Value> {
        let build = self.find_build(id)?;
        if truthy_text(&build, "launcherPath").is_some() {
            return Err(ModsError::new(format!("{} runs its own codes.", tpl(build.get("name")))));
        }
        {
            let st = self.state();
            if st.running && st.running_build_id.as_deref() == Some(id) {
                return Err(ModsError::new("Leave the room to change its codes."));
            }
        }
        let kept = match build.get("codes") {
            Some(v) if !is_nullish(Some(v)) => v.clone(),
            _ => empty_codes(),
        };
        let checked = clean_codes(&codes);
        // Changed by hand: a launcher with other recommended codes leaves them as they are from now on.
        let checked_value = serde_json::to_value(&checked).unwrap_or(Value::Null);
        let same = js_stringify(&Value::Array(vec![checked_value["on"].clone(), checked_value["yours"].clone()]))
            == js_stringify(&Value::Array(vec![kept.get("on").cloned().unwrap_or(undef()), kept.get("yours").cloned().unwrap_or(undef())]));
        let mut clean = match checked_value {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        set(&mut clean, "changed", if same { kept.get("changed").cloned().unwrap_or(undef()) } else { Value::Bool(true) });
        if truthy(kept.get("recommended")) {
            set(&mut clean, "recommended", kept.get("recommended").cloned().unwrap_or(Value::Null));
        }
        let clean = Value::Object(clean);
        let stored = clean.clone();
        self.save_builds_with(|builds| {
            builds
                .into_iter()
                .map(|b| {
                    if text(&b, "id") == Some(id) {
                        let mut b = b;
                        set(&mut b, "codes", stored.clone());
                        b
                    } else {
                        b
                    }
                })
                .collect()
        })
        .await?;
        Ok(clean)
    }

    /// The code database's codes for the game (none for a game it doesn't have).
    pub async fn database_codes(&self, id: &str) -> ModsResult<Vec<ModCode>> {
        let build = self.find_build(id)?;
        let (Some(game_id), None) = (truthy_text(&build, "gameId"), truthy_text(&build, "launcherPath")) else {
            return Ok(Vec::new());
        };
        let text = self.code_database(game_id).await?;
        Ok(match text.filter(|t| !t.is_empty()) {
            Some(text) => parse_database_codes(&text),
            None => Vec::new(),
        })
    }

    /// Every game's codes looked at once (in the background at start): a game added before codes
    /// starts with the ones on in the player's own Dolphin, and one whose codes the player never
    /// changed takes this launcher's recommended ones, so its Codes button shows them.
    pub async fn seed_codes(&self) {
        for build in self.builds() {
            if truthy_text(&build, "launcherPath").is_none() && truthy(build.get("gameId")) {
                if let Err(err) = self.build_codes(&id_of(&build)).await {
                    LOG.warn(format!("codes of {}: {err}", tpl(build.get("name"))));
                }
            }
        }
    }

    /// Brawl Online's Dolphin (the netplay User folder), then the player's own.
    fn code_folders(&self) -> Vec<String> {
        let mut folders = vec![self.user()];
        folders.extend((self.0.own_dolphin_folders)());
        folders
    }

    /// The game's codes; the first time, the ones on in the player's own Dolphins and the recommended
    /// ones (kept from then); this launcher's recommended ones while the player never changed them.
    pub(crate) async fn build_codes(&self, id: &str) -> ModsResult<Value> {
        let build = self.find_build(id)?;
        // A mod booted by its launcher (P+'s too) has its own Gecko code handler where Dolphin's goes:
        // its codes are the mod's. (The built-in Brawl is its disc alone: it runs room codes.)
        if truthy_text(&build, "launcherPath").is_some() {
            return Ok(empty_codes());
        }
        let game_id = truthy_text(&build, "gameId").map(str::to_owned);
        let recommended = game_id.as_deref().map(|g| recommended_codes(g, revision_of(&build), recommended_table())).unwrap_or_default();
        if let Some(stored) = build.get("codes").filter(|v| truthy(Some(v))) {
            return match update_recommended(&typed_codes(stored), &recommended) {
                None => Ok(stored.clone()),
                Some(codes) => {
                    let names: Vec<String> = codes.on.iter().map(|c| c.name.clone()).collect();
                    LOG.info(format!(
                        "{} takes the recommended codes: {}",
                        tpl(build.get("name")),
                        if names.is_empty() { "none".to_owned() } else { names.join(", ") }
                    ));
                    let value = serde_json::to_value(&codes).unwrap_or(Value::Null);
                    let stored = value.clone();
                    self.save_builds_with(|builds| {
                        builds
                            .into_iter()
                            .map(|b| {
                                if text(&b, "id") == Some(id) {
                                    let mut b = b;
                                    set(&mut b, "codes", stored.clone());
                                    b
                                } else {
                                    b
                                }
                            })
                            .collect()
                    })
                    .await?;
                    Ok(value)
                }
            };
        }
        let Some(game_id) = game_id else {
            return Ok(empty_codes());
        };
        // Not for Brawl: its inis hold an old P+ netplay setup's codes, which no mod's room wants.
        let brawl = is_brawl_game_id(Some(&game_id));
        let none = IniCodes::default();
        let codes = if brawl {
            starting_codes(&none, &none, &recommended)
        } else {
            let own = own_dolphin_codes(self.code_folders(), &game_id, revision_of(&build)).await;
            starting_codes(&own.ini, &dolphin_codes(&game_id, revision_of(&build)), &recommended)
        };
        if !codes.on.is_empty() {
            let names: Vec<String> = codes.on.iter().map(|c| format!("{} ({})", c.name, source_name(c.source))).collect();
            LOG.info(format!("{} starts with the codes: {}", tpl(build.get("name")), names.join(", ")));
        }
        let value = serde_json::to_value(&codes).unwrap_or(Value::Null);
        let stored = value.clone();
        let mut kept: Option<Value> = None;
        let saved = {
            let latest = self.build_by_id(id);
            match latest {
                Some(latest) if !truthy(latest.get("codes")) => true,
                Some(latest) => {
                    kept = latest.get("codes").cloned();
                    false
                }
                None => false,
            }
        };
        if saved {
            self.save_builds_with(|builds| {
                builds
                    .into_iter()
                    .map(|b| {
                        if text(&b, "id") == Some(id) {
                            let mut b = b;
                            set(&mut b, "codes", stored.clone());
                            b
                        } else {
                            b
                        }
                    })
                    .collect()
            })
            .await?;
        }
        Ok(kept.filter(|k| !is_nullish(Some(k))).unwrap_or(value))
    }

    pub async fn save_info(&self, id: &str) -> ModsResult<Option<ModSaveInfo>> {
        let build = self.find_build(id)?;
        if !truthy(build.get("hash")) {
            return Ok(None);
        }
        let folder = self.save_data_dir(id).await?;
        if text(&build, "platform") == Some("gamecube") {
            let save = crate::gc_save::summarize_gc_save(&folder).await?;
            return Ok(Some(ModSaveInfo { folder: save.folder, files: save.files, bytes: save.bytes, modified: save.modified, own_dolphin: None }));
        }
        let save = summarize_save(&folder).await?;
        // (saveDataDir may have read the title ID just now.)
        let current = self.find_build(id)?;
        // A mod's own Dolphin first: a portable one (Cobalt's) is not where Dolphin keeps its User
        // folder, and its save is the one the player set the mod's rules in (a Discord report,
        // 2026-11-02, Cobalt: "it had no items and fs off but when i run it with brawl online it had
        // fs meter still", after removing and adding the game again, which keeps its save).
        let near = self.save_near_build(&current).await.ok().flatten();
        let own = match near {
            Some(near) => {
                let summary = summarize_save(&near).await?;
                Some(ModOwnDolphinSave { folder: summary.folder, files: summary.files, bytes: summary.bytes, modified: summary.modified, near: Some(true) })
            }
            None => find_own_dolphin_save((self.0.own_dolphin_folders)(), text(&current, "titleId").unwrap_or_default())
                .await
                .ok()
                .flatten()
                .map(|s| ModOwnDolphinSave { folder: s.folder, files: s.files, bytes: s.bytes, modified: s.modified, near: None }),
        };
        let own = match own {
            Some(own) if !same_save(&own.folder, &folder).await? => Some(own),
            _ => None,
        };
        Ok(Some(ModSaveInfo { folder: save.folder, files: save.files, bytes: save.bytes, modified: save.modified, own_dolphin: Some(own) }))
    }

    /// The save's folder, made if it is not there yet (an empty one plays as no save).
    pub async fn save_folder(&self, id: &str) -> ModsResult<String> {
        let folder = self.save_data_dir(id).await?;
        let f = folder.clone();
        tokio::task::spawn_blocking(move || crate::save_import::mkdir_p(&f)).await.map_err(|_| ModsError::new("mkdir"))??;
        Ok(folder)
    }

    /// `importSave` with the page's `source`, whatever it is (setup.rs): Node's `stat` of it refuses
    /// one that is no text, after the game's checks.
    pub async fn import_save_js(&self, id: &str, source: &JsValue) -> ModsResult<ImportSaveResult> {
        if self.state().running {
            return Err(ModsError::new("Close the room first: its game saves when it closes, and would undo the import."));
        }
        self.save_data_dir(id).await?;
        self.find_build(id)?;
        let source = pl::fs_path(source)?.to_owned();
        self.import_save(id, &source).await.map_err(|err| pl::fs_error_named(err, &source))
    }

    pub async fn import_save(&self, id: &str, source: &str) -> ModsResult<ImportSaveResult> {
        // A room's game writes its save back when it closes, over an import made meanwhile.
        if self.state().running {
            return Err(ModsError::new("Close the room first: its game saves when it closes, and would undo the import."));
        }
        let folder = self.save_data_dir(id).await?;
        let build = self.find_build(id)?;
        let user = self.user();
        let hash = text(&build, "hash").unwrap_or_default().to_owned();
        let result = if text(&build, "platform") == Some("gamecube") {
            crate::gc_save::import_gc_save(crate::gc_save::ImportGcSaveOptions {
                source: source.to_owned(),
                game_id: text(&build, "gameId").unwrap_or_default().to_owned(),
                user_folder: user,
                build_hash: hash,
                now: None,
            })
            .await?
        } else {
            import_save(ImportSaveOptions { source: source.to_owned(), title_id: text(&build, "titleId").unwrap_or_default().to_owned(), user_folder: user, build_hash: hash, now: None }).await?
        };
        LOG.info(format!(
            "Imported a save of {} ({} files) into {folder}{}",
            tpl(build.get("name")),
            ppo_common::js::number_to_string(result.save.files),
            result.backup.as_ref().map(|b| format!("; the one before is in {b}")).unwrap_or_default()
        ));
        Ok(result)
    }

    /// The build's save folder in its store: a Wii game's `title/<hi>/<lo>/data`, a GameCube game's
    /// memory card (`GC`, its `.gci` files). The disc's title ID (Wii) or game ID (GameCube) is read
    /// from its header for a game added before the launcher kept it.
    pub(crate) async fn save_data_dir(&self, id: &str) -> ModsResult<String> {
        let mut build = self.find_build(id)?;
        if !truthy(build.get("hash")) {
            return Err(ModsError::new(format!("{} is still being checked. Try again when that is done.", tpl(build.get("name")))));
        }
        let gamecube = text(&build, "platform") == Some("gamecube");
        if if gamecube { !truthy(build.get("gameId")) } else { !truthy(build.get("titleId")) } {
            let info = self.read_disc_info(text(&build, "discPath").unwrap_or_default()).await?;
            build = self.find_build(id)?;
            set(&mut build, "gameId", Value::String(info.game_id.clone()));
            set(&mut build, "titleId", str_or_null(info.title_id.as_deref()));
            set(&mut build, "platform", Value::String(info.platform.as_str().into()));
            self.replace_build(id, build.clone()).await?;
        }
        let hash = text(&build, "hash").unwrap_or_default();
        if text(&build, "platform") == Some("gamecube") {
            return Ok(crate::gc_save::gc_save_dir(&self.user(), hash));
        }
        Ok(title_data_dir(&save_store_dir(&self.user(), hash), text(&build, "titleId").unwrap_or_default())?)
    }

    /// A Wii game with no save in its store yet starts from the one in the Dolphin folder its
    /// launcher or SD card is in, when there is one: the save the player has played the mod with
    /// (bug report #144), and a plain disc the one in the player's own Dolphin (bug report #193).
    /// Without it the room's game made a new save, its rules and unlocks the game's defaults. A store with a save is left alone, as is any game while a room runs (its
    /// game writes its save back when it closes).
    pub(crate) async fn import_save_near_build(&self, build: &Obj) -> ModsResult<()> {
        let (Some(title_id), Some(hash)) = (truthy_text(build, "titleId"), truthy_text(build, "hash")) else {
            return Ok(());
        };
        if text(build, "platform") != Some("wii") || self.state().running {
            return Ok(());
        }
        let user = self.user();
        if summarize_save(&title_data_dir(&save_store_dir(&user, hash), title_id)?).await?.files > 0.0 {
            return Ok(());
        }
        let mut source = self.save_near_build(build).await?;
        // Else a plain disc's save in the player's own Dolphin (bug report #193). Not for Brawl, whose
        // save there is mostly a P+ card's (name tags, controls), which no build starts from.
        if source.is_none()
            && truthy_text(build, "launcherPath").is_none()
            && truthy_text(build, "sdPath").is_none()
            && !is_brawl_game_id(Some(&title_game_id(title_id)?))
        {
            source = find_own_dolphin_save((self.0.own_dolphin_folders)(), title_id).await?.map(|s| s.folder);
        }
        let Some(source) = source.filter(|s| !self.in_netplay_user(s)) else {
            return Ok(());
        };
        let result = import_save(ImportSaveOptions { source: source.clone(), title_id: title_id.to_owned(), user_folder: user, build_hash: hash.to_owned(), now: None }).await?;
        LOG.warn(format!(
            "{} starts from the save in its Dolphin folder: {source} ({} files)",
            tpl(build.get("name")),
            ppo_common::js::number_to_string(result.save.files)
        ));
        Ok(())
    }

    /// A catalog game's save store starts from the catalog's save of it, its makers' own (their rules: items off), once
    /// (`CATALOG_SAVE_MARK`). Before the catalog had saves a game's first room made a new save with Brawl's own rules
    /// (so items were on), so a store's save from before is replaced too, once, and kept in SaveBackups. The player's
    /// own copy of a game (`own`) keeps the save it came with (`importSaveNearBuild`); the catalog's goes in only when
    /// its store has none.
    pub(crate) async fn seed_catalog_save(&self, build: &Obj) -> ModsResult<()> {
        let game = truthy_text(build, "catalogId").and_then(|id| self.state().catalog_games.as_ref().and_then(|games| games.iter().find(|g| g.id == id).cloned()));
        let Some(game) = game else {
            return Ok(());
        };
        let (Some(save_dir), Some(hash), Some(title_id)) = (game.save_dir.clone().filter(|s| !s.is_empty()), truthy_text(build, "hash"), truthy_text(build, "titleId")) else {
            return Ok(());
        };
        if text(build, "platform") != Some("wii") {
            return Ok(());
        }
        let user = self.user();
        let store = save_store_dir(&user, hash);
        let mark = node_path::join(&[&store, CATALOG_SAVE_MARK]);
        if is_file(&mark).await {
            return Ok(());
        }
        let current = summarize_save(&title_data_dir(&store, title_id)?).await?;
        if game.own == Some(true) && current.files > 0.0 {
            LOG.info(format!(
                "{} keeps the save of the player's own copy ({} files)",
                tpl(build.get("name")),
                ppo_common::js::number_to_string(current.files)
            ));
        } else {
            let result = import_save(ImportSaveOptions { source: save_dir, title_id: title_id.to_owned(), user_folder: user, build_hash: hash.to_owned(), now: None }).await?;
            LOG.warn(format!(
                "{} starts from its catalog's save ({} files){}",
                tpl(build.get("name")),
                ppo_common::js::number_to_string(result.save.files),
                result.backup.as_ref().map(|b| format!("; the save it had is in {b}")).unwrap_or_default()
            ));
        }
        let (s, m, text) = (store.clone(), mark.clone(), format!("{}\n", game.id));
        tokio::task::spawn_blocking(move || -> ModsResult<()> {
            crate::save_import::mkdir_p(&s)?;
            std::fs::write(&m, text.as_bytes()).map_err(|e| ModsError::from(ppo_common::node_error::NodeError::from_io(&e, "open", &m)))
        })
        .await
        .map_err(|_| ModsError::new("write"))??;
        Ok(())
    }

    /// The save in the Dolphin folder the build's launcher or SD card is in (`findDolphinSaveNear`),
    /// None for none. Not P+'s own save (a card in the netplay User folder): no build starts from it
    /// (template_saves.rs).
    pub(crate) async fn save_near_build(&self, build: &Obj) -> ModsResult<Option<String>> {
        let Some(title_id) = truthy_text(build, "titleId") else {
            return Ok(None);
        };
        if text(build, "platform") == Some("gamecube") {
            return Ok(None);
        }
        let files = vec![text(build, "launcherPath").map(str::to_owned), text(build, "sdPath").map(str::to_owned)];
        let source = find_dolphin_save_near(files, title_id).await?;
        Ok(source.filter(|s| !self.in_netplay_user(s)))
    }

    fn in_netplay_user(&self, file: &str) -> bool {
        let from_user = node_path::relative(&self.user(), file);
        !(from_user.starts_with("..") || node_path::is_absolute(&from_user))
    }
}

fn source_name(source: ModCodeSource) -> &'static str {
    match source {
        ModCodeSource::Yours => "yours",
        ModCodeSource::Own => "own",
        ModCodeSource::Recommended => "recommended",
        ModCodeSource::Dolphin => "dolphin",
        ModCodeSource::Database => "database",
    }
}

/// `JSON.stringify(value)` of a value in the bridge's form (an undefined array item is `null`, an
/// undefined field left out).
pub(crate) fn js_stringify(value: &Value) -> String {
    fn plain(v: &Value) -> Value {
        match v {
            Value::Array(items) => Value::Array(items.iter().map(|i| if ppo_ipc::js::is_undefined(i) { Value::Null } else { plain(i) }).collect()),
            Value::Object(_) if ppo_ipc::js::is_undefined(v) => Value::Null,
            Value::Object(map) => Value::Object(map.iter().filter(|(_, x)| !ppo_ipc::js::is_undefined(x)).map(|(k, x)| (k.clone(), plain(x))).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&plain(value)).unwrap_or_default()
}
