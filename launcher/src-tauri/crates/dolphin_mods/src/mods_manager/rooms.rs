//! Rooms: join by code, the SD card question, host, join, lobbies, playing offline, launching and
//! closing, and Play's search room (`join_by_code`, `check_room_cards`, `host` to
//! `disc_alone_build`, `launch` to `start_polling`).

use std::sync::Arc;

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_common::js;
use ppo_common::node_path;
use serde_json::Value;

use super::builds::{built_in_game, id_of, room_build, tpl};
use super::*;
use crate::code_keys::{code_key_of, room_codes_from_codes, RoomCode};
use crate::code_rules::room_codes;
use crate::mods_args::{ModsHostArg, ModsJoinArg};
use crate::room_files::{read_mod_room_status, write_mod_room_request};
use crate::room_match::{match_room, PartMatch};
use crate::room_save::{clear_start_saves, is_brawl_title, pack_room_save, write_start_save, RoomSaveKind};
use crate::save_import::save_store_dir;
use crate::search_room::{search_move_target, search_room_slots_to_close, SearchRoom};
use crate::sd_listing::{check_room_card, compare_sd_listing, read_sd_listing};

/// What a lobby's starter boots its game with (docs/design/room-lobby.md): the room's codes from its own lists, and
/// the folder of the save the game starts from (room_save.rs: the host's, from the room), None for none.
#[derive(Debug, Clone)]
struct LobbyStart {
    codes: Vec<RoomCode>,
    save: Option<String>,
}

/// A lobby starter's part of the room argument.
fn starter_args(arg: &mut ModsJoinArg, start: &LobbyStart) {
    arg.starter = Some(true);
    if !start.codes.is_empty() {
        arg.codes = Some(start.codes.clone());
    }
    if let Some(save) = &start.save {
        arg.start_save = Some(save.clone());
    }
}

fn join_arg(code: &str, build: ModRoomBuild, controller: ModsController) -> ModsJoinArg {
    ModsJoinArg { join: code.to_owned(), build, controller, sd_sync: None, sd_listing: None, starter: None, codes: None, start_save: None }
}

/// `host_save`'s answer: `key` and `dir` are None (null) when no save was found anywhere, with `store`
/// true (bug report #725).
struct HostSave {
    key: Option<String>,
    dir: Option<String>,
    store: bool,
}

/// `{ buildId, code, uid }` of `moveSearch`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveSearchOptions {
    pub build_id: String,
    pub code: String,
    pub uid: String,
}

/// The room's `status.room` read as `ModRoom`, field by field as optional reads of the object
/// Dolphin wrote: a field missing or of another type is its type's empty value (a slot's player
/// is there when the slot has a truthy `player`, whatever its fields).
fn status_room(status: Option<&Value>) -> Option<ModRoom> {
    let room = ppo_ipc::js::plain(status?.get("room")?.clone());
    let map = room.as_object()?;
    let text = |m: &Map<String, Value>, k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    let int = |m: &Map<String, Value>, k: &str| m.get(k).and_then(Value::as_f64).map(|n| n as i64).unwrap_or(0);
    let flag = |m: &Map<String, Value>, k: &str| m.get(k).and_then(Value::as_bool);
    let slots = map
        .get("slots")
        .and_then(Value::as_array)
        .map(|slots| {
            slots
                .iter()
                .filter_map(Value::as_object)
                .map(|s| ModRoomSlot {
                    slot: int(s, "slot"),
                    open: flag(s, "open").unwrap_or(false),
                    player: s.get("player").filter(|p| truthy(Some(p))).map(|p| {
                        let p = p.as_object().cloned().unwrap_or_default();
                        ModRoomPlayer {
                            display_name: text(&p, "displayName"),
                            connect_code: text(&p, "connectCode"),
                            controller: text(&p, "controller"),
                            connected: flag(&p, "connected").unwrap_or(false),
                            starter: flag(&p, "starter"),
                        }
                    }),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(ModRoom {
        code: text(map, "code"),
        public: flag(map, "public").unwrap_or(false),
        build: map.get("build").and_then(|b| serde_json::from_value(b.clone()).ok()).unwrap_or_default(),
        host: int(map, "host"),
        you: int(map, "you"),
        slots,
        lobby: flag(map, "lobby"),
        started: flag(map, "started"),
    })
}

impl ModsManager {
    pub async fn join_by_code(&self, options: ModsJoinByCodeOptions) -> ModsResult<ModsJoinResult> {
        let Some(code) = normalize_room_code(&options.code) else {
            return Err(ModsError::new("Enter the room's code."));
        };
        let room_value = match self.lookup_room(&options.uid, &code).await {
            Ok(Some(room)) => room,
            Ok(None) => return Err(ModsError::new("Room not found.")),
            // A P+ room's code (bug report #767): the page joins it as Home's room code box does.
            Err(err) if err.name == PPLUS_ROOM_ERROR => return Ok(ModsJoinResult::PplusRoom { code }),
            Err(err) => return Err(err),
        };
        let room = PublicModRoom::read(&room_value);
        // The player's game on the room's disc (another SD card is synced before the join), by its
        // hash of today's launcher.
        let rehashing = self.state().rehashing.clone();
        rehashing.await;
        self.hash_games_of(&room.build).await;
        let builds = self.typed_builds();
        let room_games = self.room_games();
        let chosen = room_games.get(&room.build.hash).and_then(Value::as_str).map(str::to_owned);
        let alone = |disc: &str| Some(disc_alone_hash(disc));
        let found = match_room(&room.build, &builds, Some(&alone), chosen.as_deref());
        let build = if found.joinable { found.build } else { None };
        let Some(build) = build else {
            // A game of the room's with a part that differs is named, not said to be missing (bug
            // report #158: "it says that I don't have any game matching this hash and yet it is the
            // EXACT same game/mod"), as the public rooms' list shows it.
            let closest = match found.build {
                Some(b) if found.has_parts => Some(ModsClosestGame {
                    build_id: b.id.clone(),
                    part: if found.disc == PartMatch::Wrong { "disc".into() } else { "sd".into() },
                    room_has_card: room.build.sd.as_deref().is_some_and(|s| !s.is_empty()),
                }),
                _ => None,
            };
            // Warn: kept in the main.log a bug report sends.
            LOG.warn(format!(
                "room {code} ({}, {}, card {}): no game plays it{}",
                room.build.name,
                room.build.disc_label.as_deref().unwrap_or("-"),
                room.build.sd.as_deref().map(|s| js::slice(s, 0, Some(12))).unwrap_or_else(|| "-".into()),
                match (&closest, found.build) {
                    (Some(c), Some(b)) => format!("; {}'s {} differs", b.name, c.part),
                    _ => String::new(),
                }
            ));
            return Ok(ModsJoinResult::NoGame {
                name: room.build.name.clone(),
                hash: room.build.hash.clone(),
                disc_label: room.build.disc_label.clone(),
                closest,
                room: Some(room_value),
            });
        };
        let join = ModsJoinOptions {
            build_id: build.id.clone(),
            code,
            uid: Some(options.uid.clone()),
            sd_sync: None,
            disc_only: found.disc_only.filter(|d| *d),
            search: None,
            trust_host: None,
        };
        let hook = self.0.join_hook.lock().unwrap().clone();
        match hook {
            Some(hook) => hook(join).await,
            None => self.join(join).await,
        }
    }

    /// What joining a room whose card is `roomRoot` would download with each game (the "Joins with"
    /// menu's sizes): the room card's listing fetched once and compared with each game's card, as
    /// the SD card question does at a join. A game without a card, or with the room's, is "same".
    pub async fn check_room_cards(&self, options: ModsRoomCardsOptions) -> ModsResult<Map<String, Value>> {
        let ModsRoomCardsOptions { uid, room_root, build_ids } = options;
        self.check_room_cards_js(uid, room_root, Ok(build_ids)).await
    }

    /// `check_room_cards` with the games' ids as setup.rs read them from the page's value: an
    /// error of theirs comes after the tool's path is asked for, where the loop over them starts.
    pub async fn check_room_cards_js(&self, uid: String, room_root: String, build_ids: ModsResult<Vec<String>>) -> ModsResult<Map<String, Value>> {
        let tool = self.tool().await?;
        let user_dir = self.user();
        let options = ModsRoomCardsOptions { uid, room_root, build_ids: build_ids? };
        type Listing = Shared<BoxFuture<'static, Result<Option<Vec<u8>>, ppo_common::node_error::NodeError>>>;
        let listing: Arc<std::sync::Mutex<Option<Listing>>> = Arc::new(std::sync::Mutex::new(None));
        let mut checks = Map::new();
        for id in &options.build_ids {
            let Some(build) = self.build_by_id(id) else {
                continue;
            };
            let sd_path = truthy_text(&build, "sdPath").map(str::to_owned);
            let own_root = if sd_path.is_some() { part_text(&build, "sdCard").map(str::to_owned) } else { None };
            let fetch = {
                let (this, listing, uid, root) = (self.clone(), listing.clone(), options.uid.clone(), options.room_root.clone());
                move || {
                    let shared = listing
                        .lock()
                        .unwrap()
                        .get_or_insert_with(|| {
                            let this = this.clone();
                            async move { this.room_listing(&uid, &root).await }.boxed().shared()
                        })
                        .clone();
                    shared
                }
            };
            let compare = {
                let (tool, sd, user_dir, root) = (tool.clone(), sd_path.clone().unwrap_or_default(), user_dir.clone(), options.room_root.clone());
                move |l: Vec<u8>| async move { compare_sd_listing(&tool, &sd, &user_dir, &l, &root).await }
            };
            let name = tpl(build.get("name"));
            let log = move |message: &str| LOG.warn(format!("{name}: {message}"));
            let check = check_room_card(own_root.as_deref(), &options.room_root, fetch, compare, Some(&log)).await;
            checks.insert(id.clone(), serde_json::to_value(&check).unwrap_or(Value::Null));
        }
        Ok(checks)
    }

    pub async fn host(&self, options: ModsHostOptions) -> ModsResult<()> {
        let public = ppo_common::js_value::JsValue::Bool(options.public);
        self.host_js(options, &public).await
    }

    /// `host` with the room's `public` as the page sent it (setup.rs; `options.public` is not read).
    pub async fn host_js(&self, options: ModsHostOptions, public: &ppo_common::js_value::JsValue) -> ModsResult<()> {
        // A tournament set's room (tournaments.md §19.5): only a set's key, and only codes Dolphin runs.
        let set = options.tournament.as_ref();
        let event_codes = set.map(|s| super::tournament::event_codes(&s.codes)).transpose()?;
        if set.is_some_and(|s| !super::tournament::is_set_key(&s.key)) {
            return Err(ModsError::new("That is not a tournament set."));
        }
        let source = if options.disc_only == Some(true) { id_of(&self.disc_alone_build(&options.build_id).await?) } else { options.build_id.clone() };
        let build = self.hash_build(&source).await?;
        let id = id_of(&build);
        let name = tpl(build.get("name"));
        // The game's codes, as the player left them: the room runs them on every machine (room-codes.md).
        // A tournament set's room runs the event's instead, whatever the game's own are.
        let codes = match event_codes {
            Some(codes) => codes,
            None => room_codes(Some(&super::codes_saves::typed_codes(&self.build_codes(&id).await?))),
        };
        if !codes.is_empty() {
            LOG.info(format!(
                "{name}'s room runs {} code(s): {}",
                codes.len(),
                codes.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", ")
            ));
        }
        // A lobby (Sarah's board, 2026-12-04, docs/design/room-lobby.md): its game waits for the host's Start, and the
        // members who can boot it start with the host, on inputs only. The codes' keys let them find the codes in their
        // own lists.
        // The save its game starts from, the host's (room_save.rs; bug reports #461, #485): the room lists its key.
        let save = match self.host_save(&build, options.uid.as_deref()).await {
            Ok(save) => save,
            Err(err) => {
                LOG.warn(format!("{name}'s room starts with no save: {err}"));
                None
            }
        };
        let mut room = room_build(&build);
        if let Some(key) = save.as_ref().and_then(|s| s.key.as_ref()).filter(|k| !k.is_empty()) {
            room.save = Some(key.clone());
        }
        let controller = self.launch_controller().await;
        // (Dolphin's argument is the object's JSON: a BigInt cannot be written.) A set's room is private.
        let public = if set.is_some() { Some(Value::Bool(false)) } else { crate::payload::json_of(public)? };
        let arg = ModsHostArg {
            host: true,
            build: room,
            public,
            controller,
            lobby: Some(true),
            code_keys: (!codes.is_empty()).then(|| {
                codes.iter().map(|c| code_key_of(&ModCode { name: c.name.clone(), kind: c.kind, lines: c.lines.clone(), author: None, notes: None })).collect()
            }),
            codes: (!codes.is_empty()).then(|| codes.clone()),
            start_save: save.as_ref().and_then(|s| s.dir.clone()).filter(|d| !d.is_empty()),
            start_save_is_store: save.as_ref().filter(|s| s.store).map(|_| true),
            tournament: set.map(|s| s.key.clone()),
        };
        self.launch(&build, Some(ModsRoomArg::Host(arg)), None).await?;
        if let Some(set) = set {
            self.state().tournament_key = Some(set.key.clone());
            self.emit_state();
        }
        if options.search == Some(true) {
            {
                let mut st = self.state();
                let search_id = self.0.next_id.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                st.search = Some(Search {
                    id: search_id,
                    closing: true,
                    asked_slot: 0,
                    asked_at: 0.0,
                    uid: options.uid.clone(),
                    list_at: 0.0,
                    listing: false,
                    seen: None,
                    moving: false,
                    start_at: None,
                });
            }
            self.emit_state();
        }
        // While Dolphin boots and opens the room: the card's listing, for joiners whose card differs.
        if let (Some(uid), Some(_)) = (options.uid.clone(), truthy_text(&build, "sdPath")) {
            let this = self.clone();
            let build = build.clone();
            tokio::spawn(async move {
                if let Err(err) = this.send_listing(&uid, &build).await {
                    LOG.warn(format!("SD card listing of {} not sent: {err}", tpl(build.get("name"))));
                }
            });
        }
        Ok(())
    }

    /// Puts the build's SD card listing on the server, once per card per run of the launcher.
    async fn send_listing(&self, uid: &str, build: &Obj) -> ModsResult<()> {
        let Some(root) = part_text(build, "sdCard").filter(|r| !r.is_empty()).map(str::to_owned) else {
            return Ok(());
        };
        let Some(sd_path) = truthy_text(build, "sdPath") else {
            return Ok(());
        };
        if self.state().listings_sent.contains(&root) {
            return Ok(());
        }
        let started = self.now();
        let read = read_sd_listing(&self.tool().await?, sd_path, &self.user()).await?;
        if read.root != root {
            // The card changed since it was hashed: the room shows the old root, so its listing is no use.
            LOG.warn(format!(
                "SD card of {} changed since it was checked ({} -> {})",
                tpl(build.get("name")),
                js::slice(&root, 0, Some(12)),
                js::slice(&read.root, 0, Some(12))
            ));
            return Ok(());
        }
        let size = read.listing.len() as f64;
        self.0.listings.upload(uid, &root, read.listing).await?;
        self.state().listings_sent.insert(root.clone());
        LOG.info(format!(
            "SD card listing of {} ({}, {} MB) sent in {} s",
            tpl(build.get("name")),
            js::slice(&root, 0, Some(12)),
            js::to_fixed(size / 1_048_576.0, 1),
            js::to_fixed((self.now() - started) / 1000.0, 1)
        ));
        Ok(())
    }

    /// What joining room `code` with `build` would download of the room's SD card, and the room's
    /// game's name.
    async fn check_card(&self, build: &Obj, code: &str, uid: Option<&str>) -> ModsResult<(ModSdCardCheck, Option<String>)> {
        let (Some(sd_path), Some(uid)) = (truthy_text(build, "sdPath").map(str::to_owned), uid) else {
            return Ok((ModSdCardCheck::Same, None));
        };
        let Some(room) = self.lookup_room(uid, code).await? else {
            return Err(ModsError::new("Room not found."));
        };
        let room = PublicModRoom::read(&room);
        let room_root = room.build.sd.clone().unwrap_or_default();
        let tool = self.tool().await?;
        let user_dir = self.user();
        let fetch = {
            let (this, uid, root) = (self.clone(), uid.to_owned(), room_root.clone());
            move || async move { this.room_listing(&uid, &root).await }
        };
        let compare = {
            let root = room_root.clone();
            move |listing: Vec<u8>| async move { compare_sd_listing(&tool, &sd_path, &user_dir, &listing, &root).await }
        };
        let log = |message: &str| LOG.warn(message.to_owned());
        let check = check_room_card(part_text(build, "sdCard"), &room_root, fetch, compare, Some(&log)).await;
        Ok((check, Some(room.build.name)))
    }

    /// The listing of the room card `root` from the accounts server, or the one fetched last when
    /// it is that card's and recent (the question, then the join its answer starts).
    async fn room_listing(&self, uid: &str, root: &str) -> Result<Option<Vec<u8>>, ppo_common::node_error::NodeError> {
        let now = self.now();
        if let Some(last) = self.state().last_listing.as_ref() {
            if last.uid == uid && last.root == root && now - last.at < LISTING_KEEP_MS {
                return Ok(Some(last.listing.clone()));
            }
        }
        let listing = self.0.listings.fetch(uid, root).await?;
        let at = self.now();
        self.state().last_listing = listing.as_ref().map(|l| LastListing { uid: uid.to_owned(), root: root.to_owned(), listing: l.clone(), at });
        Ok(listing)
    }

    /// A joiner's room card listing for Dolphin (`sd_listing`; 2026-11-14: SARA#694
    /// waited 70 s in a REX room for the players to send the 2.3 MB list at their upload's pace,
    /// right after this launcher had fetched the same list for the SD card question): written in the
    /// netplay User folder, one file for every join. Dolphin checks it against the room's card root,
    /// and asks the players as before when there is none or it does not match. None: none.
    async fn write_room_listing(&self, build: &Obj, code: &str, uid: Option<&str>) -> Option<String> {
        let (Some(_), Some(uid)) = (truthy_text(build, "sdPath"), uid) else {
            return None;
        };
        let attempt = async {
            let room = self.lookup_room(uid, code).await?;
            let root = room.map(|r| PublicModRoom::read(&r).build.sd).flatten().filter(|r| !r.is_empty());
            let Some(root) = root.filter(|r| Some(r.as_str()) != part_text(build, "sdCard")) else {
                return Ok(None);
            };
            let Some(listing) = self.room_listing(uid, &root).await? else {
                return Ok(None);
            };
            let file = node_path::join(&[&self.0.dolphin.netplay_online_dir(), "room-sd-listing.bin"]);
            let f = file.clone();
            tokio::task::spawn_blocking(move || -> ModsResult<()> {
                crate::save_import::mkdir_p(&node_path::dirname(&f))?;
                std::fs::write(&f, &listing).map_err(|e| ModsError::from(ppo_common::node_error::NodeError::from_io(&e, "open", &f)))
            })
            .await
            .map_err(|_| ModsError::new("write"))??;
            Ok::<_, ModsError>(Some(file))
        };
        match attempt.await {
            Ok(file) => file,
            Err(err) => {
                LOG.warn(format!("room {code}'s SD card listing for Dolphin: {err}"));
                None
            }
        }
    }

    pub async fn join(&self, options: ModsJoinOptions) -> ModsResult<ModsJoinResult> {
        let Some(code) = normalize_room_code(&options.code) else {
            return Err(ModsError::new("Enter the room's code."));
        };
        let build_id = if options.disc_only == Some(true) { id_of(&self.disc_alone_build(&options.build_id).await?) } else { options.build_id.clone() };
        let build = self.hash_build(&build_id).await?;
        let uid = options.uid.as_deref();
        // A card that differs from the room's: the player says yes before Dolphin starts.
        if options.sd_sync.is_none() {
            let (check, room_name) = self.check_card(&build, &code, uid).await?;
            if check != ModSdCardCheck::Same {
                LOG.info(format!(
                    "room {code}'s SD card differs from {}'s: {}",
                    tpl(build.get("name")),
                    match &check {
                        ModSdCardCheck::Differs { bytes, files, .. } => format!("{} bytes, {} files", js::number_to_string(*bytes), js::number_to_string(*files)),
                        _ => "no listing".into(),
                    }
                ));
                return Ok(ModsJoinResult::SdCard { build_id: id_of(&build), code, check, room_name });
            }
        }
        // Brawl Online's own P+ card is never written over: a room's card is for that room only.
        let sd_sync = if options.sd_sync == Some(ModsSdChoice::Overwrite) && truthy(build.get("builtIn")) { Some(ModsSdChoice::Yes) } else { options.sd_sync.clone() };
        // A lobby this player can boot with the others: nothing of the host's comes to its machine. Anything else loads
        // the host's game (docs/design/room-lobby.md): the player is asked first, unless they just said yes to the
        // host's SD card, whose question says as much.
        let room_value = match uid {
            Some(uid) => self.lookup_room(uid, &code).await.ok().flatten(),
            None => None,
        };
        let start = if sd_sync.is_some() { None } else { self.lobby_start(&build, room_value.as_ref(), uid).await? };
        let room = room_value.as_ref().map(PublicModRoom::read);
        // Play's join of a player waiting is a stranger's room: it never asks to load the host's game (the warning says
        // "never a stranger"). A room gone by now (a game without a card never looked it up), one already started, or one
        // whose codes this player lacks: the caller opens the player's own search room instead.
        let trust = options.trust_host == Some(true);
        if start.is_none() && !trust && sd_sync.is_none() && options.search == Some(true) {
            LOG.info(format!("room {code}: Play cannot start with the player waiting there ({})", if room.is_some() { "no lobby start" } else { "gone" }));
            return Err(ModsError::new("Room not found."));
        }
        if start.is_none() && !trust && sd_sync.is_none() {
            LOG.info(format!(
                "room {code}: joining would load the host's game ({}): asking",
                if room.as_ref().and_then(|r| r.started) == Some(false) { "a lobby this game cannot start" } else { "its game runs" }
            ));
            let room_name = room.as_ref().map(|r| r.build.name.clone()).filter(|n| !n.is_empty());
            return Ok(ModsJoinResult::Warning {
                build_id: id_of(&build),
                code,
                host_name: room.as_ref().and_then(|r| r.host_name.clone()).unwrap_or_default(),
                codes: room.as_ref().and_then(|r| r.build.codes.clone()).unwrap_or_default(),
                room_name,
                game_name: tpl(build.get("name")),
            });
        }
        let sd_listing = if sd_sync.is_some() { self.write_room_listing(&build, &code, uid).await } else { None };
        let controller = self.launch_controller().await;
        let mut arg = join_arg(&code, room_build(&build), controller);
        arg.sd_sync = sd_sync;
        arg.sd_listing = sd_listing;
        if let Some(start) = &start {
            starter_args(&mut arg, start);
        }
        self.launch(&build, Some(ModsRoomArg::Join(arg)), None).await?;
        if let (Some(true), Some(uid)) = (options.search, uid) {
            let at = self.now();
            self.state().move_back = Some(MoveBack { build_id: id_of(&build), uid: uid.to_owned(), at });
        }
        Ok(ModsJoinResult::Joining)
    }

    /// What this player boots a lobby's game with, when it can boot it with the others (docs/design/room-lobby.md): the
    /// room is a lobby that has not started, plays exactly this game (its build and SD card), and every one of its
    /// codes is in this player's own lists (the game's codes, the Codes dialog's lists, then the code database), found
    /// by its key. A room whose game starts from the host's save (`build.save`, room_save.rs) needs that save from the
    /// server, and for a Brawl game P+'s empty collect.vff here. None: it cannot, and joining loads the host's game after the start.
    async fn lobby_start(&self, build: &Obj, room_value: Option<&Value>, uid: Option<&str>) -> ModsResult<Option<LobbyStart>> {
        let Some(room_value) = room_value else {
            return Ok(None);
        };
        let room = PublicModRoom::read(room_value);
        if room.started != Some(false) || !truthy(build.get("hash")) {
            return Ok(None);
        }
        let own = room_build(build);
        if Some(room.build.hash.as_str()) != text(build, "hash") || own.sd.is_none() || room.build.sd != own.sd {
            return Ok(None);
        }
        let names = room.build.codes.clone().unwrap_or_default();
        if names.is_empty() {
            return Ok(self.with_room_save(build, &room, uid, Vec::new()).await);
        }
        let answer = self.code_lists(&id_of(build)).await?;
        let codes = super::codes_saves::typed_codes(&answer.codes);
        let mut local: Vec<ModCode> = codes.on.iter().map(ModOnCode::code).collect();
        local.extend(codes.yours.iter().cloned());
        local.extend(answer.lists.own.iter().cloned());
        local.extend(answer.lists.recommended.iter().cloned());
        local.extend(answer.lists.dolphin.iter().cloned());
        let keys = room.build.code_keys.as_deref();
        let mut found = room_codes_from_codes(Some(&names), keys, &local);
        if found.is_none() {
            let mut more = local.clone();
            more.extend(self.database_codes(&id_of(build)).await.unwrap_or_default());
            found = room_codes_from_codes(Some(&names), keys, &more);
        }
        match found {
            Some(found) => Ok(self.with_room_save(build, &room, uid, found).await),
            None => {
                LOG.info(format!("room {}'s codes are not all in this player's lists: it joins after the start", room.code));
                Ok(None)
            }
        }
    }

    /// A lobby start on `codes`, with the room's save (`build.save`) unpacked here; without one the game starts with
    /// none, as the host's does. None when the save can't be had.
    async fn with_room_save(&self, build: &Obj, room: &PublicModRoom, uid: Option<&str>, codes: Vec<RoomCode>) -> Option<LobbyStart> {
        let Some(key) = room.build.save.clone().filter(|k| !k.is_empty()) else {
            return Some(LobbyStart { codes, save: None });
        };
        let attempt = async {
            let Some(uid) = uid else {
                return Err(ModsError::new("not signed in"));
            };
            let user = self.user();
            let brawl = text(build, "platform") != Some("gamecube") && is_brawl_title(text(build, "titleId"));
            let vff = if brawl { (self.0.collect_vff)(user.clone()).await? } else { None };
            if brawl && vff.is_none() {
                return Err(ModsError::new("P+'s empty collect.vff is not in NetplaySave"));
            }
            let Some(pack) = self.0.room_saves.fetch(uid, &key).await? else {
                return Err(ModsError::new("the server does not have it"));
            };
            Ok(write_start_save(&user, pack, &key, vff).await?)
        };
        match attempt.await {
            Ok(dir) => Some(LobbyStart { codes, save: Some(dir) }),
            Err(err) => {
                LOG.warn(format!("room {}'s save: {err}: it joins after the start", room.code));
                None
            }
        }
    }

    /// The save the host's lobby starts from (room_save.rs), put on the server for its starters and unpacked here; None
    /// for none (the game makes its own). The host's own save of the game: its store (a Wii game's title folder, a
    /// GameCube game's memory card), which a catalog game's makers' save starts once; for a Brawl game with none yet, the
    /// catalog's, else for the built-in P+ P+'s own (`NetplaySave`), without collect.vff, for which every machine adds
    /// P+'s empty one. `store`: the save is the store's as it is (a host who starts alone plays the store itself). With
    /// no save anywhere, `key` and `dir` are None and `store` true: the store is empty, so the host's game keeps what it
    /// writes there (bug report #725: a GameCube game hosted with others never saved, its card thrown away at the end).
    async fn host_save(&self, build: &Obj, uid: Option<&str>) -> ModsResult<Option<HostSave>> {
        let (Some(uid), true) = (uid, truthy(build.get("hash"))) else {
            return Ok(None);
        };
        let id = id_of(build);
        let name = tpl(build.get("name"));
        // Reads the disc for a game added before the launcher kept its title.
        let own = self.save_data_dir(&id).await?;
        let gamecube = text(&self.find_build(&id)?, "platform") == Some("gamecube");
        let brawl = !gamecube && is_brawl_title(text(&self.find_build(&id)?, "titleId"));
        if brawl {
            if let Err(err) = self.seed_catalog_save(build).await {
                LOG.warn(format!("starting {name}'s save from its catalog's: {err}"));
            }
        }
        let user = self.user();
        // The mod's one Subspace save: in the store, or beside the save the room starts from while the store has none.
        let subspace = self.subspace_to_store(&id).await;
        let game_save = truthy_text(build, "catalogId").and_then(|cid| {
            self.state().catalog_games.as_ref().and_then(|games| games.iter().find(|g| g.id == cid).and_then(|g| g.save_dir.clone()))
        });
        let sources: Vec<Option<String>> = if brawl {
            let pplus_save = (built_in_game(build).as_deref() == Some("pplus")).then(|| {
                let mut parts = vec![user.as_str(), ppo_dolphin_install::pplus_release::NETPLAY_SAVE_DIR];
                parts.extend(ppo_dolphin_install::brawl_save::BRAWL_SAVE_DIR);
                node_path::join(&parts)
            });
            vec![Some(own.clone()), game_save, pplus_save]
        } else {
            vec![Some(own.clone())]
        };
        for source in sources {
            let Some(source) = source.filter(|s| !s.is_empty()) else {
                continue;
            };
            let with_subspace = match &subspace {
                Some(bytes) if source != own && ppo_common::fs_stat::metadata(&source).is_ok_and(|m| m.is_dir()) => match crate::subspace_saves::with_subspace(&user, &source, bytes.clone()).await {
                    Ok(dir) => Some(dir),
                    Err(err) => {
                        LOG.warn(format!("{name}'s room starts without the player's Subspace save: {}", err.message));
                        None
                    }
                },
                _ => None,
            };
            let from = with_subspace.as_ref().unwrap_or(&source);
            let Some(packed) = pack_room_save(from, if gamecube { RoomSaveKind::Gamecube } else { RoomSaveKind::Wii }).await? else {
                continue;
            };
            let vff = if brawl { (self.0.collect_vff)(user.clone()).await? } else { None };
            if brawl && vff.is_none() {
                LOG.warn(format!("{name}'s room starts with no save: P+'s empty collect.vff is not in NetplaySave"));
                return Ok(None);
            }
            let dir = write_start_save(&user, packed.pack.clone(), &packed.key, vff).await?;
            // The upload goes on while Dolphin opens the room, so Create room waits for no server (a stalled upload held it
            // until the upload failed, up to its 5 min timeout). A save that never gets there makes the members join after
            // the start, as any save the server lacks (withRoomSave).
            let started = self.now();
            let upload = self.0.room_saves.upload(uid, &packed.key, packed.pack.clone());
            {
                let (this, name) = (self.clone(), name.clone());
                tokio::spawn(async move {
                    match upload.await {
                        Ok(()) => LOG.info(format!("{name}'s room save is on the server ({} ms)", js::number_to_string(this.now() - started))),
                        Err(err) => LOG.warn(format!("{name}'s room save did not reach the server: {}: its members join after the start", ModsError::from(err))),
                    }
                });
            }
            LOG.info(format!("{name}'s room starts from the save in {source} ({} bytes packed)", packed.pack.len()));
            return Ok(Some(HostSave { key: Some(packed.key), dir: Some(dir), store: source == own }));
        }
        LOG.info(format!("{name}'s room starts with no save (none yet): the host's game keeps what it writes"));
        Ok(Some(HostSave { key: None, dir: None, store: true }))
    }

    /// Before a game starts on its build's store: the store's Subspace files are the mod's one save of it, as Home plays
    /// (subspace_saves.rs). With no save in the store, that save. A failure is logged and changes nothing.
    async fn subspace_to_store(&self, id: &str) -> Option<Vec<u8>> {
        let build = super::typed(&self.find_build(id).ok()?);
        let game = crate::subspace_saves::subspace_game(&build)?;
        let user = self.user();
        let store = save_store_dir(&user, build.hash.as_deref().filter(|h| !h.is_empty())?);
        let nand = self.0.dolphin.netplay_nand_root().await;
        match crate::subspace_saves::subspace_before_store(&user, &nand, &game, &store, |message| LOG.warn(message)).await {
            Ok(save) => save,
            Err(err) => {
                LOG.warn(format!("Subspace: {}'s save stays as it is: {}", build.name, err.message));
                None
            }
        }
    }

    /// "Play offline" (Other Games' right-click menu, on any game): the game alone in the netplay Dolphin, no room,
    /// nothing online. It plays the save its rooms play (the build's store, as `saveDataDir`): a Wii game's store is its
    /// NAND, so it never writes the User folder's NAND, whose Brawl save is P+'s; a GameCube game's card is the store's
    /// `GC`.
    pub async fn play_offline(&self, id: &str) -> ModsResult<()> {
        // (no room: the card's root is not needed)
        self.hash_build_with(id, false).await?;
        // Reads the disc's platform for a game added before the launcher kept it.
        let data = self.save_data_dir(id).await?;
        let build = self.find_build(id)?;
        let store = save_store_dir(&self.user(), text(&build, "hash").unwrap_or_default());
        let offline = if text(&build, "platform") == Some("gamecube") { ModsOfflineSaves::GcCard(data) } else { ModsOfflineSaves::WiiNand(store.clone()) };
        let folder = match &offline {
            ModsOfflineSaves::GcCard(d) | ModsOfflineSaves::WiiNand(d) => d.clone(),
        };
        tokio::task::spawn_blocking(move || crate::save_import::mkdir_p(&folder)).await.map_err(|_| ModsError::new("mkdir"))??;
        LOG.info(format!("{} offline, its save in {store}", tpl(build.get("name"))));
        self.launch(&build, None, Some(offline)).await
    }

    /// The player's game of `sourceId`'s disc alone, no launcher and no SD card, for a room of the
    /// plain disc (room_match.rs `disc_only`): added to the list the first time, with the disc's hash
    /// the source already has (the disc is not read again).
    async fn disc_alone_build(&self, source_id: &str) -> ModsResult<Obj> {
        let source = self.find_build(source_id)?;
        if let Some(same) = self
            .builds()
            .into_iter()
            .find(|b| b.get("discPath") == source.get("discPath") && truthy_text(b, "launcherPath").is_none() && truthy_text(b, "sdPath").is_none())
        {
            return Ok(same);
        }
        let mut base = Map::new();
        set(&mut base, "discPath", source.get("discPath").cloned().unwrap_or(undef()));
        set(&mut base, "launcherPath", Value::Null);
        set(&mut base, "sdPath", Value::Null);
        set(&mut base, "gameTitle", match source.get("gameTitle") {
            Some(v) if !is_nullish(Some(v)) => v.clone(),
            _ => Value::Null,
        });
        let known = truthy(source.get("parts")) && text(&source, "hashKey").is_some_and(|k| k.starts_with(&format!("{}|", crate::build_hash::BUILD_HASH_VERSION)));
        let parts = known.then(|| ModBuildParts {
            disc: part_text(&source, "disc").unwrap_or_default().to_owned(),
            launcher: None,
            sd: false,
            sd_card: Some(None),
            codes: None,
        });
        let mut named = base.clone();
        set(&mut named, "parts", serde_json::to_value(&parts).unwrap_or(Value::Null));
        let mut build = Map::new();
        set(&mut build, "id", Value::String(uuid::Uuid::new_v4().to_string()));
        set(&mut build, "name", Value::String(super::builds::auto_name(&named)));
        set(&mut build, "autoName", Value::Bool(true));
        for (k, v) in &base {
            set(&mut build, k, v.clone());
        }
        for key in ["gameId", "revision", "platform", "titleId"] {
            set(&mut build, key, source.get(key).cloned().unwrap_or(undef()));
        }
        set(&mut build, "parts", serde_json::to_value(&parts).unwrap_or(Value::Null));
        set(&mut build, "hash", parts.as_ref().map_or(Value::Null, |p| Value::String(crate::build_hash_text::combine_build_hash(p))));
        let hash_key = match &parts {
            Some(_) => Value::String(crate::build_hash::build_hash_key(&super::builds::paths_of(&base)).await?),
            None => Value::Null,
        };
        set(&mut build, "hashKey", hash_key);
        LOG.info(format!(
            "a room plays {}'s disc alone: added {} ({})",
            tpl(source.get("name")),
            tpl(build.get("name")),
            tpl(build.get("discPath"))
        ));
        let mut list = self.builds();
        list.push(build.clone());
        self.save_builds(list).await?;
        Ok(build)
    }

    /// The controller to start with, from Dolphin's settings as they are now.
    async fn launch_controller(&self) -> ModsController {
        self.refresh_controllers().await;
        self.controller()
    }

    async fn launch(&self, build: &Obj, room: Option<ModsRoomArg>, offline: Option<ModsOfflineSaves>) -> ModsResult<()> {
        if self.state().running {
            return Err(ModsError::new("Dolphin is already open. Close it first."));
        }
        // An open Dolphin without a game (Play's, or Configure's) closes first.
        if self.0.dolphin.is_netplay_running() && !self.0.dolphin.close_netplay_for_other_game().await? {
            return Err(ModsError::new(self.0.dolphin.netplay_open_message()));
        }
        if let Err(err) = self.seed_catalog_save(build).await {
            LOG.warn(format!("starting {}'s save from its catalog's: {err}", tpl(build.get("name"))));
        }
        // (A room's host did this as its save was packed; a joiner plays the host's.)
        if offline.is_some() {
            self.subspace_to_store(&id_of(build)).await;
        }
        // Lobbies' start saves from before (no Dolphin of this launcher runs now).
        let keep = match &room {
            Some(ModsRoomArg::Host(h)) => h.start_save.clone(),
            Some(ModsRoomArg::Join(j)) => j.start_save.clone(),
            None => None,
        };
        clear_start_saves(&self.user(), keep).await;
        // The room's file is the arg's JSON.stringify: a value the page sent as sdSync is written as
        // JSON writes it, or throws (a BigInt, a value that contains itself).
        let room = match room {
            Some(ModsRoomArg::Join(mut join)) => {
                if let Some(ModsSdChoice::Other(value)) = &join.sd_sync {
                    let written = crate::payload::json_of(&ppo_common::js_value::JsValue::from_wire(value))?;
                    join.sd_sync = Some(ModsSdChoice::Other(written.unwrap_or(Value::Null)));
                }
                Some(ModsRoomArg::Join(join))
            }
            other => other,
        };
        let this = self.clone();
        let on_close: OnClose = Arc::new(move || this.on_dolphin_closed());
        let has_room = room.is_some();
        self.0.dolphin.launch_mods_dolphin(Value::Object(build.clone()), room, on_close, offline).await?;
        {
            let mut st = self.state();
            st.running = true;
            st.offline = !has_room;
            st.running_build_id = Some(id_of(build));
            st.tournament_key = None;
            st.search = None;
            st.last_error = None;
            st.status = None;
            st.status_text = String::new();
        }
        // Offline there is no room file to read.
        if has_room {
            self.start_polling();
        }
        self.emit_state();
        Ok(())
    }

    /// (Boxed: it may open the search's room again, which launches a Dolphin whose close calls this.)
    fn on_dolphin_closed(&self) -> BoxFuture<'static, ()> {
        let this = self.clone();
        async move { this.on_dolphin_closed_now().await }.boxed()
    }

    async fn on_dolphin_closed_now(&self) {
        // Dolphin closes itself when a join fails before any game was shared: the reason is in the
        // room file it wrote last (perhaps after the last poll).
        let last = read_mod_room_status(&self.0.dolphin.netplay_online_dir()).await.map(|s| s.to_wire());
        let (waiters, back, last_error) = {
            let mut st = self.state();
            let status = last.or_else(|| st.status.clone());
            let error = status.as_ref().and_then(|s| s.get("error")).filter(|e| truthy(Some(e))).map(|e| tpl(Some(e)));
            let session_error = || {
                let session = status.as_ref().and_then(|s| s.get("session"));
                if session.and_then(|s| s.get("phase")).and_then(Value::as_str) == Some("error") {
                    session.and_then(|s| s.get("error")).filter(|e| truthy(Some(e))).map(|e| tpl(Some(e)))
                } else {
                    None
                }
            };
            st.last_error = error.or_else(session_error);
            st.running = false;
            st.offline = false;
            st.status = None;
            st.status_text = String::new();
            st.search = None;
            if let Some(timer) = st.poll_timer.take() {
                timer.abort();
            }
            let waiters = std::mem::take(&mut st.closed_waiters);
            // A search that moved to a room that was gone by then: its own room again, so the player stays in the search.
            let back = st.move_back.take();
            (waiters, back, st.last_error.clone())
        };
        for waiter in waiters {
            let _ = waiter.send(());
        }
        self.emit_state();
        if let (Some(back), Some(error)) = (back, last_error) {
            if self.now() - back.at < SEARCH_MOVE_BACK_MS {
                LOG.info(format!("the search's move failed ({error}): opening its own room again"));
                let this = self.clone();
                tokio::spawn(async move {
                    let options = ModsHostOptions { build_id: back.build_id, public: true, uid: Some(back.uid), search: Some(true), tournament: None, disc_only: None };
                    if let Err(err) = this.host(options).await {
                        LOG.warn(format!("the search's room could not be opened again: {err}"));
                    }
                });
            }
        }
    }

    /// A search's room moves to another search's room of the same game (search_room.rs `search_move_target`): only when
    /// that room is still there with a seat free and is exactly this game (its build and card), so the join asks
    /// nothing; then this room is left and that one joined. A join that fails opens this player's room again.
    pub async fn move_search(&self, options: MoveSearchOptions) -> ModsResult<()> {
        {
            let st = self.state();
            let closing = st.search.as_ref().map(|s| s.closing);
            if !st.running || closing != Some(false) || st.running_build_id.as_deref() != Some(options.build_id.as_str()) {
                return Ok(());
            }
        }
        let build = self.find_build(&options.build_id)?;
        let room_value = self.lookup_room(&options.uid, &options.code).await.ok().flatten();
        let sd: Option<String> = if truthy_text(&build, "sdPath").is_some() { part_text(&build, "sdCard").map(str::to_owned) } else { Some(String::new()) };
        let Some(room_value) = room_value else {
            return Ok(());
        };
        let room = PublicModRoom::read(&room_value);
        if !truthy(build.get("hash")) || sd.is_none() || Some(room.build.hash.as_str()) != text(&build, "hash") || room.build.sd != sd || room.players >= room.open {
            return Ok(());
        }
        // Only into a lobby it boots with the other player (docs/design/room-lobby.md): a move asks nothing.
        let start = self.lobby_start(&build, Some(&room_value), Some(&options.uid)).await?;
        let (running, searching, own_code) = {
            let st = self.state();
            (st.running, st.search.is_some(), st.status.as_ref().and_then(|s| s.get("room")).and_then(|r| r.get("code")).cloned())
        };
        let Some(start) = start else {
            return Ok(());
        };
        if !running || !searching {
            return Ok(());
        }
        LOG.info(format!(
            "the search's room {} moves to {}, another search's",
            own_code.filter(|c| !is_nullish(Some(c))).map(|c| tpl(Some(&c))).unwrap_or_else(|| "?".into()),
            room.code
        ));
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.state().closed_waiters.push(tx);
        let closed = async move {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(SEARCH_LEAVE_MS), rx).await;
        };
        write_mod_room_request(&self.0.dolphin.netplay_online_dir(), ModRoomRequest::Leave).await?;
        closed.await;
        if self.state().running {
            return Err(ModsError::new("Dolphin did not close."));
        }
        let at = self.now();
        self.state().move_back = Some(MoveBack { build_id: id_of(&build), uid: options.uid.clone(), at });
        let controller = self.launch_controller().await;
        let mut arg = join_arg(&room.code, room_build(&build), controller);
        starter_args(&mut arg, &start);
        self.launch(&build, Some(ModsRoomArg::Join(arg)), None).await
    }

    /// Two searches waiting alone, each in its own room of the very same game, become one room: while this search's room
    /// is alone with its slots closed, the public rooms are read every few seconds, and once another search's room of
    /// exactly its game has been listed a few seconds, the one of the two with the later code moves (search_room.rs
    /// `search_move_target`). Never a room of the player's own (one their Dolphin left behind, still listed).
    fn find_search_to_join(&self) {
        let builds = self.builds();
        let mut st = self.state();
        let running_id = st.running_build_id.clone();
        let build = builds.into_iter().find(|b| text(b, "id") == running_id.as_deref());
        let room = status_room(st.status.as_ref());
        let list_rooms = st.list_rooms.clone();
        let Some(search) = st.search.as_ref() else {
            return;
        };
        if search.closing || search.moving || search.listing || search.uid.is_none() || list_rooms.is_none() {
            return;
        }
        let (Some(room), Some(build)) = (room, build) else {
            return;
        };
        let Some(parts) = parts_of(&build).filter(|_| truthy(build.get("parts"))) else {
            return;
        };
        let Some(hash) = truthy_text(&build, "hash").map(str::to_owned) else {
            return;
        };
        if room.you != room.host || room.build.hash != hash {
            return;
        }
        let sd: Option<String> = if truthy_text(&build, "sdPath").is_some() { parts.sd_card.clone().flatten() } else { Some(String::new()) };
        let now = self.now();
        let Some(sd) = sd else {
            return;
        };
        if now - search.list_at < SEARCH_LIST_MS {
            return;
        }
        let own = SearchRoom {
            code: room.code.clone(),
            build: ModRoomBuild { hash: hash.clone(), disc: Some(parts.disc.clone()), sd: Some(sd), ..Default::default() },
            players: room.slots.iter().filter(|s| s.player.is_some()).count() as f64,
            open: room.slots.iter().filter(|s| s.open).count() as f64,
        };
        let search = st.search.as_mut().unwrap();
        search.list_at = now;
        search.listing = true;
        let search_id = search.id;
        let uid = search.uid.clone().unwrap_or_default();
        drop(st);
        let (this, list_rooms, build_id) = (self.clone(), list_rooms.unwrap(), id_of(&build));
        tokio::spawn(async move {
            match list_rooms(uid.clone()).await {
                Ok(rooms) => this.on_rooms_listed(search_id, &own, rooms, &uid, &build_id),
                Err(err) => LOG.warn(format!("reading the public rooms for the search: {err}")),
            }
            if let Some(search) = this.state().search.as_mut().filter(|s| s.id == search_id) {
                search.listing = false;
            }
        });
    }

    fn on_rooms_listed(&self, search_id: u64, own: &SearchRoom, rooms: Vec<Value>, uid: &str, build_id: &str) {
        let mut st = self.state();
        let Some(search) = st.search.as_mut().filter(|s| s.id == search_id) else {
            return;
        };
        let others: Vec<SearchRoom> = rooms
            .iter()
            .map(PublicModRoom::read)
            .filter(|r| r.host_uid.as_deref() != Some(uid))
            .map(|r| SearchRoom { code: r.code, build: r.build, players: r.players, open: r.open })
            .collect();
        let Some(target) = search_move_target(own, &others) else {
            search.seen = None;
            return;
        };
        let now = self.now();
        let target_code = target.code.clone();
        if search.seen.as_ref().map(|(c, _)| c.as_str()) != Some(target_code.as_str()) {
            search.seen = Some((target_code, now));
            return;
        }
        if now - search.seen.as_ref().unwrap().1 >= SEARCH_MOVE_AFTER_MS {
            search.moving = true;
            drop(st);
            let this = self.clone();
            let options = MoveSearchOptions { build_id: build_id.to_owned(), code: target_code.clone(), uid: uid.to_owned() };
            tokio::spawn(async move {
                if let Err(err) = this.move_search(options).await {
                    LOG.warn(format!("the search's room could not move to {target_code}: {err}"));
                }
                if let Some(search) = this.state().search.as_mut().filter(|s| s.id == search_id) {
                    search.moving = false;
                    search.seen = None;
                }
            });
        }
    }

    /// A search's lobby starts once a second player is in it (docs/design/room-lobby.md): asked again every few
    /// seconds until the room says it started.
    fn start_search_lobby(&self) {
        let mut st = self.state();
        let room = status_room(st.status.as_ref());
        let now = self.now();
        let Some(search) = st.search.as_mut() else {
            return;
        };
        let Some(room) = room else {
            return;
        };
        if room.you != room.host || room.lobby != Some(true) || room.started != Some(false) {
            return;
        }
        if room.slots.iter().filter(|s| s.player.is_some()).count() < 2 || now - search.start_at.unwrap_or(0.0) < SEARCH_SLOT_RETRY_MS {
            return;
        }
        search.start_at = Some(now);
        drop(st);
        LOG.info(format!("the search's lobby {} has two players: starting it", room.code));
        let dir = self.0.dolphin.netplay_online_dir();
        tokio::spawn(async move {
            if let Err(err) = write_mod_room_request(&dir, ModRoomRequest::Start).await {
                LOG.warn(format!("starting the search's lobby: {}", ModsError::from(err)));
            }
        });
    }

    /// A search's room: its next slot to close, asked once the last one shows closed (or after a while).
    fn close_search_slots(&self) {
        let mut st = self.state();
        let room = status_room(st.status.as_ref());
        let now = self.now();
        let Some(search) = st.search.as_mut().filter(|s| s.closing) else {
            return;
        };
        let Some(room) = room else {
            return;
        };
        let Some(slot) = search_room_slots_to_close(&room).first().copied() else {
            search.closing = false;
            drop(st);
            self.emit_state();
            return;
        };
        if search.asked_slot == slot && now - search.asked_at < SEARCH_SLOT_RETRY_MS {
            return;
        }
        search.asked_slot = slot;
        search.asked_at = now;
        drop(st);
        let dir = self.0.dolphin.netplay_online_dir();
        tokio::spawn(async move {
            if let Err(err) = write_mod_room_request(&dir, ModRoomRequest::Slot { slot, open: false }).await {
                LOG.warn(format!("closing the search room's slot {slot}: {}", ModsError::from(err)));
            }
        });
    }

    fn start_polling(&self) {
        let dir = self.0.dolphin.netplay_online_dir();
        let this = self.clone();
        let task = tokio::spawn(async move {
            let period = std::time::Duration::from_millis(POLL_MS);
            let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                let (this, dir) = (this.clone(), dir.clone());
                tokio::spawn(async move { this.poll_once(&dir).await });
            }
        });
        let mut st = self.state();
        if let Some(timer) = st.poll_timer.replace(task.abort_handle()) {
            timer.abort();
        }
    }

    async fn poll_once(&self, dir: &str) {
        let status = read_mod_room_status(dir).await;
        let text = match &status {
            Some(status) => {
                let mut copy = status.to_wire();
                if let Value::Object(map) = &mut copy {
                    map.insert("updatedAt".into(), Value::String(String::new()));
                }
                super::codes_saves::js_stringify(&copy)
            }
            None => String::new(),
        };
        let changed = {
            let mut st = self.state();
            if !st.running {
                return;
            }
            if text != st.status_text {
                st.status_text = text;
                st.status = status.as_ref().map(|s| s.to_wire());
                if st.status.as_ref().and_then(|s| s.get("room")).is_some_and(|r| truthy(Some(r))) {
                    // In a room: a move's join went through.
                    st.move_back = None;
                }
                true
            } else {
                false
            }
        };
        if changed {
            self.emit_state();
        }
        self.close_search_slots();
        self.start_search_lobby();
        self.find_search_to_join();
    }
}
