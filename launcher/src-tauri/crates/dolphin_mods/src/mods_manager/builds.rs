//! The player's games: the built-in and catalog games, adding, editing and removing a game, and
//! hashing (`refresh_built_in` to `log_games`, `do_hash`, `card_root`, `check_files`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt};
use ppo_common::js;
use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_DISC;
use ppo_dolphin_games::types::InstalledGame;
use serde_json::{Map, Value};

use super::*;
use crate::payload as pl;
use ppo_common::js_value::JsValue;
use crate::build_hash::{build_hash_key, compute_build_parts, sd_hash_key, BuildPaths, BUILD_HASH_VERSION};
use crate::build_hash_text::combine_build_hash;
use crate::card_codes::{card_codes_key, is_card_codes_game, read_card_codesets, same_card_codeset};
use crate::known_builds::{known_disc_name, known_mod_name};

/// `build.x` in a template literal: text as it is, `null`, `undefined`, numbers as JavaScript writes them.
pub(crate) fn tpl(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Some(v) if ppo_ipc::js::is_undefined(v) => "undefined".into(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => {
            let value = ppo_common::js_value::JsValue::from_wire(v.unwrap());
            match value {
                ppo_common::js_value::JsValue::Number(n) => js::number_to_string(n),
                ppo_common::js_value::JsValue::Array(_) => "[array]".into(),
                _ => "[object Object]".into(),
            }
        }
    }
}

/// `x ?? "-"` of a text.
fn or_dash(s: Option<&str>) -> String {
    s.unwrap_or("-").to_owned()
}

/// The build's three files (`Pick<ModBuild, "discPath" | "launcherPath" | "sdPath">`).
pub(crate) fn paths_of(b: &Obj) -> BuildPaths {
    BuildPaths {
        disc_path: text(b, "discPath").unwrap_or_default().to_owned(),
        launcher_path: text(b, "launcherPath").map(str::to_owned),
        sd_path: text(b, "sdPath").map(str::to_owned),
    }
}

/// Which built-in game a build is (`ModBuild.builtInGame`; absent on P+, the first one), or None.
pub(crate) fn built_in_game(b: &Obj) -> Option<String> {
    // A downloaded game of the catalog is `builtIn` too, and neither of these two.
    if truthy(b.get("builtIn")) && !truthy(b.get("catalogId")) {
        match b.get("builtInGame") {
            Some(v) if !is_nullish(Some(v)) => Some(tpl(Some(v))),
            _ => Some("pplus".into()),
        }
    } else {
        None
    }
}

/// A name for a build the player did not name: the known mod's or game's, else the launcher's file
/// name for a mod, else the disc's title.
pub fn auto_name(b: &Obj) -> String {
    if let Some(m) = known_mod_name(part_text(b, "launcher")).filter(|m| !m.is_empty()) {
        return m;
    }
    if let Some(launcher) = truthy_text(b, "launcherPath") {
        let base = node_path::basename(launcher);
        let bytes = base.as_bytes();
        if bytes.len() >= 4 {
            let tail = &bytes[bytes.len() - 4..];
            if tail.eq_ignore_ascii_case(b".dol") || tail.eq_ignore_ascii_case(b".elf") {
                return base[..base.len() - 4].to_owned();
            }
        }
        return base;
    }
    if let Some(name) = known_disc_name(part_text(b, "disc")) {
        return name;
    }
    match b.get("gameTitle") {
        Some(v) if !is_nullish(Some(v)) => tpl(Some(v)),
        _ => node_path::basename(text(b, "discPath").unwrap_or_default()),
    }
}

/// The build with `card_codes` as its card's codes (None: null): its hash follows at once when its files are
/// hashed (the codeset is not a file: the disc is not read again).
pub fn with_card_codes(build: &Obj, card_codes: Option<CardCodeset>) -> Obj {
    let mut next = build.clone();
    set(&mut next, "cardCodes", serde_json::to_value(&card_codes).unwrap_or(Value::Null));
    if truthy(next.get("parts")) {
        let mut parts = match next.get("parts") {
            Some(Value::Object(p)) => p.clone(),
            _ => Map::new(),
        };
        let codes = card_codes_key(text(&next, "launcherPath"), text(&next, "sdPath"), card_codes.as_ref());
        match codes {
            Some(codes) if !codes.is_empty() => set(&mut parts, "codes", Value::String(codes)),
            _ => del(&mut parts, "codes"),
        }
        set(&mut next, "parts", Value::Object(parts));
        let typed_parts = parts_of(&next).unwrap_or_default();
        set(&mut next, "hash", Value::String(combine_build_hash(&typed_parts)));
    }
    next
}

/// A build as a room shows it: its hash and name, and the parts rooms compare (docs/design/
/// brawl-mods.md §6.5), when it has them all: the disc, and the SD card's root ("" for none).
pub fn room_build(b: &Obj) -> ModRoomBuild {
    let mut out = ModRoomBuild { hash: text(b, "hash").unwrap_or_default().to_owned(), name: text(b, "name").unwrap_or_default().to_owned(), ..Default::default() };
    let sd_path = truthy_text(b, "sdPath");
    if truthy(b.get("parts")) && (sd_path.is_none() || truthy(b.get("parts").and_then(|p| p.get("sdCard")))) {
        out.disc = part_text(b, "disc").map(str::to_owned);
        out.disc_label = Some(crate::room_match::disc_label(&typed(b)));
        out.sd = Some(if sd_path.is_some() { part_text(b, "sdCard").unwrap_or_default().to_owned() } else { String::new() });
    }
    out
}

/// A file of a build the player added earlier: still where it was, or what to do about it.
async fn assert_build_file(build: &Obj, file: Option<&str>, what: &str) -> ModsResult<()> {
    let Some(file) = file.filter(|f| !f.is_empty()) else {
        return Ok(());
    };
    if !is_file(file).await {
        let name = tpl(build.get("name"));
        return Err(ModsError::new(format!(
            "Can't find the {what} for {name}: \"{}\" is no longer in {}. If you moved or renamed it, put it back, or remove {name} and add it again from where it is now.",
            node_path::basename(file),
            node_path::dirname(file)
        )));
    }
    Ok(())
}

async fn assert_file(file: Option<&str>, what: &str) -> ModsResult<()> {
    let Some(file) = file.filter(|f| !f.is_empty()) else {
        return Ok(());
    };
    if !is_file(file).await {
        return Err(ModsError::new(format!("The {what} was not found: {file}")));
    }
    Ok(())
}

/// A build's id.
pub(crate) fn id_of(b: &Obj) -> String {
    text(b, "id").unwrap_or_default().to_owned()
}

fn spawn_done(f: impl std::future::Future<Output = ()> + Send + 'static) -> Done {
    let handle = tokio::spawn(f);
    async move {
        let _ = handle.await;
    }
    .boxed()
    .shared()
}

/// `throttleProgress(onProgress, intervalMs)` on JavaScript numbers.
fn throttle(on_progress: impl Fn(f64, f64) + Send + Sync + 'static, interval_ms: f64, now: Arc<dyn Fn() -> f64 + Send + Sync>) -> crate::build_hash::Progress {
    let last = Mutex::new(f64::NEG_INFINITY);
    Arc::new(move |done, total| {
        let t = now();
        let fire = {
            let mut last = last.lock().unwrap();
            if done == 0.0 || done >= total || t - *last >= interval_ms {
                *last = t;
                true
            } else {
                false
            }
        };
        if fire {
            on_progress(done, total);
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltInKind {
    PPlus,
    Brawl,
}

impl BuiltInKind {
    fn as_str(self) -> &'static str {
        match self {
            BuiltInKind::PPlus => "pplus",
            BuiltInKind::Brawl => "brawl",
        }
    }
}

/// `ownCopyOf`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnCopy {
    pub launcher_path: Option<String>,
    pub sd_path: String,
}

impl ModsManager {
    fn hashing_has(&self, id: &str) -> bool {
        self.state().hashing.contains_key(id)
    }

    /// Brawl Online's own Project+ in the list (`ModBuild.builtIn`; playable through Other Games with
    /// no setup): the Brawl disc set in Settings with the netplay User folder's P+ netplay launcher and
    /// SD card. Play writes our plugin into that one card (ppo-dolphin-install's sd_card_in_place.rs), and a start
    /// from here takes it off first, so this plays P+ itself, without our online menus. It comes
    /// once P+ is installed and the disc set, follows them when they change, and goes while one is
    /// missing (its save stays in its store, named by its hash). A game the player added with the
    /// same launcher and card (Add mod folder on the game files folder) becomes it. Run before the
    /// state is read (the tab's getState).
    pub fn refresh_built_in(&self) -> BoxFuture<'static, ()> {
        let mut st = self.state();
        let previous = st.built_in_refresh.clone();
        let this = self.clone();
        let next = spawn_done(async move {
            previous.await;
            if let Err(err) = this.do_refresh_built_in(BuiltInKind::PPlus).await {
                LOG.warn(format!("Project+ in Other Games: {err}"));
            }
            if let Err(err) = this.do_refresh_built_in(BuiltInKind::Brawl).await {
                LOG.warn(format!("Brawl in Other Games: {err}"));
            }
            if let Err(err) = this.do_refresh_catalog_games().await {
                LOG.warn(format!("The catalog's games in Other Games: {err}"));
            }
            if let Err(err) = this.follow_brawl_disc(None).await {
                LOG.warn(format!("Brawl mods on the Settings disc: {err}"));
            }
        });
        st.built_in_refresh = next.clone();
        next.boxed()
    }

    /// The Brawl disc set in Settings, once a game on it was checked as NTSC-U Brawl (Rev 1 or 2; the built-in P+ and
    /// Brawl are checked at start), else None.
    fn settings_brawl_disc(&self) -> Option<String> {
        let disc = self.iso_path()?;
        let checked = self.builds().iter().any(|b| same_path(text(b, "discPath"), Some(&disc)) && part_text(b, "disc") == Some(BRAWL_NTSC_U_DISC));
        checked.then_some(disc)
    }

    /// The player's Brawl mods play on the Brawl disc set in Settings, as the built-in and catalog games do: rooms take
    /// NTSC-U Rev 1 and Rev 2 as one disc in any format (BRAWL_NTSC_U_DISC), so a game whose disc was checked as Brawl
    /// moves to the Settings one with its hash, and a moved or deleted copy of Brawl breaks none of them. Another disc
    /// (another game, a PAL Brawl) stays the player's pick. `checking`: the game whose check runs this (others being
    /// checked are left to theirs).
    pub(crate) async fn follow_brawl_disc(&self, checking: Option<&str>) -> ModsResult<()> {
        let disc = self.settings_brawl_disc();
        let running = self.state().running;
        let Some(disc) = disc else {
            return Ok(());
        };
        if running || !is_file(&disc).await {
            return Ok(());
        }
        let moves = |this: &ModsManager, b: &Obj| {
            !truthy(b.get("builtIn"))
                && part_text(b, "disc") == Some(BRAWL_NTSC_U_DISC)
                && !same_path(text(b, "discPath"), Some(&disc))
                && (text(b, "id") == checking || !this.hashing_has(text(b, "id").unwrap_or_default()))
        };
        if !self.builds().iter().any(|b| moves(self, b)) {
            return Ok(());
        }
        // Its revision, which rooms show (the disc part is the same).
        let revision = self.read_disc_info(&disc).await?.revision;
        let this = self.clone();
        self.save_builds_with(|builds| {
            for b in builds.iter().filter(|b| moves(&this, b)) {
                LOG.info(format!("{} plays on the Brawl disc set in Settings: {disc} (was {})", tpl(b.get("name")), tpl(b.get("discPath"))));
            }
            builds
                .into_iter()
                .map(|b| {
                    if moves(&this, &b) {
                        let mut b = b;
                        set(&mut b, "discPath", Value::String(disc.clone()));
                        set(&mut b, "revision", num(revision));
                        b
                    } else {
                        b
                    }
                })
                .collect()
        })
        .await
    }

    /// The catalog's games whose files are on this computer (told at start and after each install, update and
    /// delete): each is a game of the list, on the Brawl disc set in Settings.
    pub fn set_catalog_games(&self, games: Vec<InstalledGame>, removed: Option<String>) -> BoxFuture<'static, ()> {
        {
            let mut st = self.state();
            if let Some(removed) = removed.filter(|r| !r.is_empty()) {
                st.removed_catalog.insert(removed);
            }
            for game in &games {
                st.removed_catalog.remove(&game.id);
            }
            st.catalog_games = Some(games);
        }
        self.refresh_built_in()
    }

    /// A game the player added that is a catalog game file for file (its card's root and its launcher are the
    /// catalog's, as last checked, and neither changed since), with both files still where they were picked: it is
    /// that game (ppo-dolphin-games' games.rs adopt).
    pub async fn own_copy_of(&self, card_root: Option<&str>, launcher_sha256: Option<&str>) -> ModsResult<Option<OwnCopy>> {
        for b in self.builds() {
            // A card-only game (launcherSha256 null): one of the player's games of that card alone.
            let card_root = card_root.filter(|c| !c.is_empty());
            if truthy(b.get("builtIn"))
                || truthy(b.get("catalogId"))
                || truthy_text(&b, "launcherPath").is_some() != launcher_sha256.is_some_and(|l| !l.is_empty())
                || truthy_text(&b, "sdPath").is_none()
                || card_root.is_none()
                || part_text(&b, "sdCard") != card_root
                || part_text(&b, "launcher") != launcher_sha256
            {
                continue;
            }
            let id = id_of(&b);
            let launcher = truthy_text(&b, "launcherPath");
            let sd = truthy_text(&b, "sdPath").unwrap_or_default();
            if self.hashing_has(&id) || (launcher.is_some() && !is_file(launcher.unwrap()).await) || !is_file(sd).await {
                continue;
            }
            // Written to since it was checked (a mod's settings, played offline): not the catalog's card any more.
            if text(&b, "sdHashKey").map(str::to_owned) != Some(sd_hash_key(text(&b, "sdPath")).await?)
                || text(&b, "hashKey").map(str::to_owned) != Some(build_hash_key(&paths_of(&b)).await?)
            {
                continue;
            }
            return Ok(Some(OwnCopy { launcher_path: text(&b, "launcherPath").map(str::to_owned), sd_path: sd.to_owned() }));
        }
        Ok(None)
    }

    /// The cards of the player's own games that are the catalog game `game` (its launcher file, or its card as the
    /// catalog has it, as last checked), whatever was written to them since: a download of that game copies what they
    /// have (ppo-dolphin-games' games.rs playerCards). Only cards still where they were picked.
    pub async fn player_cards_of(&self, card_root: Option<&str>, launcher_sha256: Option<&str>) -> Vec<String> {
        let mut cards: Vec<String> = Vec::new();
        for b in self.builds() {
            if truthy(b.get("builtIn")) || truthy(b.get("catalogId")) || truthy_text(&b, "sdPath").is_none() {
                continue;
            }
            let same_launcher = launcher_sha256.is_some_and(|l| !l.is_empty()) && part_text(&b, "launcher") == launcher_sha256;
            let same_card = card_root.is_some_and(|c| !c.is_empty()) && part_text(&b, "sdCard") == card_root;
            let sd = truthy_text(&b, "sdPath").unwrap_or_default().to_owned();
            if (same_launcher || same_card) && is_file(&sd).await && !cards.contains(&sd) {
                cards.push(sd);
            }
        }
        cards
    }

    /// The downloaded games of the catalog in the list (`ModBuild.catalogId`), as the two built-in games are: on the
    /// Settings disc, their files the launcher's own (or the player's own copy of the game, used where it is: that
    /// game of theirs becomes the catalog's, its codes and save kept). One Delete locally took off, one whose download
    /// did not finish, or all of them while no disc is set, leave the list (their room saves stay in their store, by
    /// their hash). One whose files are gone otherwise stays, `missing`, so the page says so and Play downloads it again
    /// (the player sees plainly that the folder is gone). A new release has other files: it is checked again.
    async fn do_refresh_catalog_games(&self) -> ModsResult<()> {
        let (running, games, removed) = {
            let st = self.state();
            (st.running, st.catalog_games.clone(), st.removed_catalog.clone())
        };
        let Some(games) = games else {
            return Ok(());
        };
        if running {
            return Ok(());
        }
        let disc_path = self.iso_path();
        let disc_ready = match &disc_path {
            Some(d) => is_file(d).await,
            None => false,
        };
        let before = self.builds();
        let stays = |b: &Obj| {
            let Some(catalog_id) = truthy_text(b, "catalogId") else {
                return true;
            };
            let game = games.iter().find(|g| g.id == catalog_id);
            disc_ready && match game {
                Some(game) => game.partial != Some(true),
                None => !removed.contains(catalog_id),
            }
        };
        let mut builds: Vec<Obj> = before.iter().filter(|b| stays(b)).cloned().collect();
        let mut changed = builds.len() != before.len();
        // Gone: its files (or its whole folder) deleted outside the launcher.
        builds = builds
            .into_iter()
            .map(|b| {
                let catalog_id = truthy_text(&b, "catalogId");
                let game = catalog_id.and_then(|id| games.iter().find(|g| g.id == id));
                let gone = catalog_id.is_some() && game.is_none_or(|g| g.missing == Some(true));
                if gone && !truthy(b.get("missing")) {
                    LOG.info(format!(
                        "{}'s files are gone: {}",
                        tpl(b.get("name")),
                        text(&b, "sdPath").or(text(&b, "launcherPath")).unwrap_or("")
                    ));
                    changed = true;
                    let mut b = b;
                    set(&mut b, "missing", Value::Bool(true));
                    return b;
                }
                b
            })
            .collect();
        let mut to_check: Vec<Obj> = Vec::new();
        for game in if disc_ready { games.iter().collect::<Vec<_>>() } else { Vec::new() } {
            if game.partial == Some(true) || game.missing == Some(true) {
                continue;
            }
            let current = builds.iter().find(|b| text(b, "catalogId") == Some(game.id.as_str())).cloned();
            // The player's own game whose files these are: it becomes the catalog's game (one row, never edited).
            let adopted = if current.is_some() {
                None
            } else {
                builds
                    .iter()
                    .find(|b| {
                        !truthy(b.get("builtIn"))
                            && !truthy(b.get("catalogId"))
                            && same_path(text(b, "launcherPath"), game.launcher_path.as_deref())
                            && same_path(text(b, "sdPath"), Some(&game.sd_path))
                    })
                    .cloned()
            };
            let base = current.clone().or_else(|| adopted.clone());
            if let Some(base) = &base {
                if self.hashing_has(&id_of(base)) {
                    continue;
                }
            }
            let name = format!("{} {}", game.name, game.release);
            let files_changed = match &base {
                None => true,
                Some(base) => {
                    current.as_ref().is_some_and(|c| text(c, "catalogRelease") != Some(game.release.as_str()))
                        || truthy(base.get("missing"))
                        || !same_path(text(base, "discPath"), disc_path.as_deref())
                        || !same_path(text(base, "launcherPath"), game.launcher_path.as_deref())
                        || !same_path(text(base, "sdPath"), Some(&game.sd_path))
                }
            };
            if let Some(current) = &current {
                if !files_changed && text(current, "name") == Some(name.as_str()) {
                    to_check.push(current.clone());
                    continue;
                }
            }
            if let Some(adopted) = &adopted {
                LOG.info(format!("{} is {name} file for file: it is that game now ({})", tpl(adopted.get("name")), game.sd_path));
            }
            let mut build: Obj = match &base {
                Some(base) => {
                    let mut kept = base.clone();
                    del(&mut kept, "missing");
                    kept
                }
                None => {
                    let mut fresh = Map::new();
                    set(&mut fresh, "id", Value::String(uuid::Uuid::new_v4().to_string()));
                    set(&mut fresh, "hash", Value::Null);
                    set(&mut fresh, "hashKey", Value::Null);
                    fresh
                }
            };
            set(&mut build, "name", Value::String(name.clone()));
            set(&mut build, "autoName", Value::Bool(false));
            set(&mut build, "builtIn", Value::Bool(true));
            set(&mut build, "catalogId", Value::String(game.id.clone()));
            set(&mut build, "catalogRelease", Value::String(game.release.clone()));
            set(&mut build, "discPath", str_or_null(disc_path.as_deref()));
            set(&mut build, "launcherPath", str_or_null(game.launcher_path.as_deref()));
            set(&mut build, "sdPath", Value::String(game.sd_path.clone()));
            // A card-only game: the catalog's codes on its card (docs/design/sd-only-mods.md).
            if game.launcher_path.as_deref().is_none_or(str::is_empty) {
                set(&mut build, "cardCodes", serde_json::to_value(&game.card_codes).unwrap_or(Value::Null));
            }
            if files_changed {
                set(&mut build, "hash", Value::Null);
                set(&mut build, "parts", Value::Null);
                set(&mut build, "hashKey", Value::Null);
                set(&mut build, "sdHashKey", Value::Null);
                if base.as_ref().is_none_or(|b| !same_path(text(b, "discPath"), disc_path.as_deref())) {
                    let info = self.read_disc_info(disc_path.as_deref().unwrap_or_default()).await?;
                    set_disc_info(&mut build, &info);
                }
            }
            let build_id = id_of(&build);
            builds = if base.is_some() {
                builds.into_iter().map(|b| if id_of(&b) == build_id { build.clone() } else { b }).collect()
            } else {
                let mut all = builds;
                all.push(build.clone());
                all
            };
            changed = true;
            to_check.push(build.clone());
            LOG.info(format!(
                "{name} is in Other Games{}: {}",
                base.as_ref().map(|b| format!(" (was {})", tpl(b.get("name")))).unwrap_or_default(),
                game.launcher_path.as_deref().unwrap_or("null")
            ));
        }
        if changed {
            self.save_builds(builds).await?;
        }
        for build in &to_check {
            self.check_built_in(build);
        }
        Ok(())
    }

    /// One of the built-in games: Brawl Online's own P+ (above), or Brawl itself (`builtInGame`
    /// "brawl"): the Brawl disc set in Settings alone, no launcher and no SD card, which plays with
    /// Dolphin's Gecko codes (the recommended ones: recommended_codes.json). A disc-only game of Brawl
    /// the player added (that file, or another of the same disc once checked) becomes it, with its
    /// codes and its save.
    async fn do_refresh_built_in(&self, kind: BuiltInKind) -> ModsResult<()> {
        if self.state().running {
            return Ok(());
        }
        let user = self.user();
        let disc_path = self.iso_path();
        let launcher_path = (kind == BuiltInKind::PPlus).then(|| node_path::join(&[&user, "Launcher", ppo_common::product::PPLUS_NETPLAY_LAUNCHER_DOL]));
        let sd_path = (kind == BuiltInKind::PPlus).then(|| node_path::join(&[&user, "Wii", "sd.raw"]));
        let label = if kind == BuiltInKind::PPlus { "Project+" } else { "Brawl" };
        let ready = match &disc_path {
            Some(disc) => {
                is_file(disc).await
                    && match &launcher_path {
                        Some(l) => is_file(l).await,
                        None => true,
                    }
                    && match &sd_path {
                        Some(s) => is_file(s).await,
                        None => true,
                    }
            }
            None => false,
        };
        let builds = self.builds();
        let player_games: Vec<&Obj> = builds.iter().filter(|b| !truthy(b.get("builtIn"))).collect();
        let current = builds.iter().find(|b| built_in_game(b).as_deref() == Some(kind.as_str())).cloned().or_else(|| {
            if kind == BuiltInKind::PPlus {
                player_games
                    .iter()
                    .find(|b| same_path(text(b, "launcherPath"), launcher_path.as_deref()) && same_path(text(b, "sdPath"), sd_path.as_deref()))
                    .map(|b| (*b).clone())
            } else {
                player_games
                    .iter()
                    .find(|b| {
                        truthy_text(b, "launcherPath").is_none()
                            && truthy_text(b, "sdPath").is_none()
                            && ((disc_path.is_some() && same_path(text(b, "discPath"), disc_path.as_deref())) || part_text(b, "disc") == Some(BRAWL_NTSC_U_DISC))
                    })
                    .map(|b| (*b).clone())
            }
        });
        if let Some(current) = &current {
            if self.hashing_has(&id_of(current)) {
                return Ok(());
            }
        }
        if !ready {
            if let Some(current) = current.as_ref().filter(|c| truthy(c.get("builtIn"))) {
                LOG.info(format!("{label} leaves Other Games: {}", if disc_path.is_some() { "its files are not there" } else { "no Brawl disc is set" }));
                let id = id_of(current);
                self.save_builds(builds.into_iter().filter(|b| id_of(b) != id).collect()).await?;
            }
            return Ok(());
        }
        let name = if kind == BuiltInKind::PPlus {
            format!("Project+ {}", ppo_dolphin_install::pplus_release::pplus_release().version)
        } else {
            known_disc_name(Some(BRAWL_NTSC_U_DISC)).unwrap_or_else(|| "Brawl".into())
        };
        let files_changed = match &current {
            None => true,
            Some(c) => {
                !same_path(text(c, "discPath"), disc_path.as_deref())
                    || !same_path(text(c, "launcherPath"), launcher_path.as_deref())
                    || !same_path(text(c, "sdPath"), sd_path.as_deref())
            }
        };
        if let Some(current) = &current {
            if truthy(current.get("builtIn")) && !files_changed && text(current, "name") == Some(name.as_str()) {
                self.check_built_in(current);
                return Ok(());
            }
        }
        let mut build: Obj = match &current {
            Some(current) => current.clone(),
            None => {
                let mut fresh = Map::new();
                set(&mut fresh, "id", Value::String(uuid::Uuid::new_v4().to_string()));
                fresh
            }
        };
        set(&mut build, "name", Value::String(name.clone()));
        set(&mut build, "autoName", Value::Bool(false));
        set(&mut build, "builtIn", Value::Bool(true));
        if kind == BuiltInKind::Brawl {
            set(&mut build, "builtInGame", Value::String("brawl".into()));
        }
        set(&mut build, "discPath", str_or_null(disc_path.as_deref()));
        set(&mut build, "launcherPath", str_or_null(launcher_path.as_deref()));
        set(&mut build, "sdPath", str_or_null(sd_path.as_deref()));
        if current.is_none() {
            set(&mut build, "hash", Value::Null);
            set(&mut build, "hashKey", Value::Null);
        }
        if files_changed {
            set(&mut build, "hash", Value::Null);
            set(&mut build, "parts", Value::Null);
            set(&mut build, "hashKey", Value::Null);
            if current.as_ref().is_none_or(|c| !same_path(text(c, "discPath"), disc_path.as_deref())) {
                let info = self.read_disc_info(disc_path.as_deref().unwrap_or_default()).await?;
                set_disc_info(&mut build, &info);
            }
        }
        // First in the list, P+ then Brawl. (Rooms take them last of the games on their disc:
        // room_match.rs.)
        let build_id = id_of(&build);
        let rest: Vec<Obj> = self.builds().into_iter().filter(|b| id_of(b) != build_id).collect();
        let (pplus, others): (Vec<Obj>, Vec<Obj>) = if kind == BuiltInKind::Brawl {
            rest.into_iter().partition(|b| built_in_game(b).as_deref() == Some("pplus"))
        } else {
            (Vec::new(), rest)
        };
        let mut list = pplus;
        list.push(build.clone());
        list.extend(others);
        self.save_builds(list).await?;
        LOG.info(format!(
            "{name} is in Other Games{}: {}, {user}",
            current.as_ref().map(|c| format!(" (was {})", tpl(c.get("name")))).unwrap_or_default(),
            disc_path.as_deref().unwrap_or("null")
        ));
        self.check_built_in(&build);
        Ok(())
    }

    /// The built-in P+ checked for the room list, as an added game is, unless Dolphin is open (a
    /// match would share the disk with the disc's read): then at the next refresh once it closes
    /// (the tab asks again), or at its first Host. Unchecked it has no parts, so no room listed it
    /// in its "Joins with", and it was checked only by a Host or a Join by code.
    fn check_built_in(&self, build: &Obj) {
        let id = id_of(build);
        if truthy(build.get("parts")) || self.hashing_has(&id) || self.0.dolphin.is_netplay_running() {
            return;
        }
        let name = tpl(build.get("name"));
        let job = self.hash_build(&id);
        tokio::spawn(async move {
            if let Err(err) = job.await {
                LOG.warn(format!("hashing {name}: {err}"));
            }
        });
    }

    pub async fn add_build(&self, input: ModBuildInput) -> ModsResult<Obj> {
        let input = JsValue::from_wire(&serde_json::to_value(&input).unwrap_or(Value::Null));
        self.add_build_js(&input).await
    }

    /// `addBuild` of the page's `input`, whatever it is (setup.rs): a field of another type is
    /// taken as JavaScript takes it (`assertFile` of a value that is no text fails, `cleanName` of
    /// one that is not iterable throws).
    pub async fn add_build_js(&self, input: &JsValue) -> ModsResult<Obj> {
        let disc = pl::read(input, "discPath")?;
        let (launcher, sd) = (pl::prop(input, "launcherPath"), pl::prop(input, "sdPath"));
        let same = self.builds().into_iter().find(|b| {
            matches!(&disc, JsValue::String(d) if text(b, "discPath") == Some(d.as_str()))
                && nullish_value(b, "launcherPath") == or_null(&launcher)
                && nullish_value(b, "sdPath") == or_null(&sd)
        });
        if let Some(same) = same {
            return Err(ModsError::new(format!("You already have this game: {}.", tpl(same.get("name")))));
        }
        assert_file_js(&disc, "disc image").await?;
        assert_file_js(&launcher, "launcher").await?;
        assert_file_js(&sd, "SD card image").await?;
        let info = self.read_disc_info(&pl::string_of(&disc)).await?;
        let mut base = Map::new();
        if let Some(disc) = pl::json_of(&disc)? {
            set(&mut base, "discPath", disc);
        }
        set(&mut base, "launcherPath", or_null(&launcher));
        set(&mut base, "sdPath", or_null(&sd));
        set(&mut base, "gameTitle", Value::String(info.title.clone()));
        set(&mut base, "parts", Value::Null);
        let named = clean_name(&pl::printable_chars(&pl::prop(input, "name"))?, "");
        let mut build = Map::new();
        let id = uuid::Uuid::new_v4().to_string();
        set(&mut build, "id", Value::String(id.clone()));
        set(&mut build, "name", Value::String(if named.is_empty() { auto_name(&base) } else { named.clone() }));
        set(&mut build, "autoName", Value::Bool(named.is_empty()));
        for (k, v) in base {
            set(&mut build, &k, v);
        }
        set(&mut build, "gameId", Value::String(info.game_id.clone()));
        set(&mut build, "revision", num(info.revision));
        set(&mut build, "platform", Value::String(info.platform.as_str().into()));
        set(&mut build, "titleId", str_or_null(info.title_id.as_deref()));
        // The codeset the player picked on the card; absent: the card's first, found when it is hashed.
        let card_codes = pl::prop(input, "cardCodes");
        if !card_codes.is_undefined() {
            set(&mut build, "cardCodes", pl::json_of(&card_codes)?.unwrap_or(Value::Null));
        }
        set(&mut build, "hash", Value::Null);
        set(&mut build, "hashKey", Value::Null);
        let mut list = self.builds();
        list.push(build.clone());
        self.save_builds(list).await?;
        let name = tpl(build.get("name"));
        {
            let (this, id, name) = (self.clone(), id.clone(), name.clone());
            tokio::spawn(async move {
                if let Err(err) = this.build_codes(&id).await {
                    LOG.warn(format!("codes of {name}: {err}"));
                }
            });
        }
        // Hashed at once (in the background): a known game or mod gets its name, and Host is quick.
        let job = self.hash_build(&id);
        let this = self.clone();
        tokio::spawn(async move {
            if let Err(err) = job.await {
                LOG.warn(format!("hashing {name}: {err}"));
                // A duplicate was said already ("duplicate"), and the game is gone.
                if this.build_by_id(&id).is_some() {
                    this.emit(ModsEvent::HashFailed { name, error: err.message });
                }
            }
        });
        Ok(build)
    }

    /// The pencil on a game (its name, disc, launcher or SD card). Changed files are hashed again in
    /// the background, as a new game is.
    pub async fn update_build(&self, id: &str, input: ModBuildPatch) -> ModsResult<Obj> {
        let input = JsValue::from_wire(&serde_json::to_value(&input).unwrap_or(Value::Null));
        self.update_build_js(id, &input).await
    }

    /// `updateBuild` with the page's `input`, whatever it is (setup.rs), taken as `add_build_js`
    /// takes it. A `cardCodes` that is no codeset reads as null.
    pub async fn update_build_js(&self, id: &str, input: &JsValue) -> ModsResult<Obj> {
        let current = self.find_build(id)?;
        if truthy(current.get("builtIn")) {
            return Err(ModsError::new(format!("{}'s files are Brawl Online's own. Change your Brawl disc in Settings.", tpl(current.get("name")))));
        }
        let mut next = current.clone();
        let mut files_changed = false;
        for key in ["discPath", "launcherPath", "sdPath"] {
            let value = pl::read(input, key)?;
            if value.is_undefined() {
                continue;
            }
            let given = or_null(&value);
            if given != nullish_value(&current, key) {
                let what = match key {
                    "discPath" => "disc image",
                    "sdPath" => "SD card image",
                    _ => "launcher",
                };
                assert_file_js(&value, what).await?;
                set(&mut next, key, given);
                set(&mut next, "hash", Value::Null);
                set(&mut next, "parts", Value::Null);
                set(&mut next, "hashKey", Value::Null);
                files_changed = true;
            }
        }
        if !truthy(next.get("discPath")) {
            return Err(ModsError::new("A build needs a disc image."));
        }
        if files_changed {
            // A hash running now is of the old files, and would be taken for the new ones' (hashBuild).
            if self.hashing_has(id) {
                return Err(ModsError::new("This game is still being checked. Change its files when that is done."));
            }
            let same = self.builds().into_iter().find(|b| {
                text(b, "id") != Some(id)
                    && b.get("discPath") == next.get("discPath")
                    && nullish_value(b, "launcherPath") == nullish_value(&next, "launcherPath")
                    && nullish_value(b, "sdPath") == nullish_value(&next, "sdPath")
            });
            if let Some(same) = same {
                return Err(ModsError::new(format!("You already have this game: {}.", tpl(same.get("name")))));
            }
        }
        if next.get("discPath") != current.get("discPath") {
            let info = self.read_disc_info(text(&next, "discPath").unwrap_or_default()).await?;
            set(&mut next, "gameId", Value::String(info.game_id.clone()));
            set(&mut next, "revision", num(info.revision));
            set(&mut next, "gameTitle", Value::String(info.title.clone()));
            set(&mut next, "platform", Value::String(info.platform.as_str().into()));
            set(&mut next, "titleId", str_or_null(info.title_id.as_deref()));
        }
        // The name after the files: an empty one (or an automatic one kept) follows the new files.
        let name = pl::prop(input, "name");
        if !name.is_undefined() {
            let named = clean_name(&pl::printable_chars(&name)?, "");
            let name = if named.is_empty() { auto_name(&next) } else { named.clone() };
            set(&mut next, "name", Value::String(name));
            set(&mut next, "autoName", Value::Bool(named.is_empty()));
        } else if truthy(next.get("autoName")) {
            let name = auto_name(&next);
            set(&mut next, "name", Value::String(name));
        }
        // The card's codes: the player's pick, or looked for again on other files (hashBuild).
        let card_codes = pl::prop(input, "cardCodes");
        if !card_codes.is_undefined() {
            let card_codes: Option<CardCodeset> = serde_json::from_value(card_codes.to_plain()).ok().flatten();
            let current_codes = typed(&current).card_codes.flatten();
            if !same_card_codeset(card_codes.as_ref(), current_codes.as_ref()) {
                next = with_card_codes(&next, card_codes.clone());
            }
        } else if files_changed {
            del(&mut next, "cardCodes");
        }
        self.replace_build(id, next.clone()).await?;
        if files_changed {
            let job = self.hash_build(id);
            let (this, id, name) = (self.clone(), id.to_owned(), tpl(next.get("name")));
            tokio::spawn(async move {
                if let Err(err) = job.await {
                    LOG.warn(format!("hashing {name}: {err}"));
                    if this.build_by_id(&id).is_some() {
                        this.emit(ModsEvent::HashFailed { name, error: err.message });
                    }
                }
            });
        }
        Ok(next)
    }

    pub async fn remove_build(&self, id: &str) -> ModsResult<()> {
        if let Some(build) = self.build_by_id(id) {
            if truthy(build.get("builtIn")) {
                return Err(ModsError::new(format!("{} is built into Brawl Online, so it stays in the list.", tpl(build.get("name")))));
            }
        }
        self.save_builds_with(|builds| builds.into_iter().filter(|b| text(b, "id") != Some(id)).collect()).await
    }

    /// `hashBuild(id)`: the card's root too.
    pub fn hash_build(&self, id: &str) -> BoxFuture<'static, ModsResult<Obj>> {
        self.hash_build_with(id, true)
    }

    /// Hashes the build when a part changed since (or it never was); the same promise while it runs. `card_root`
    /// false: the card's root is not taken again for a downloaded game that plays online (`cardWrittenOnline`), only
    /// what matches a room's game.
    pub fn hash_build_with(&self, id: &str, card_root: bool) -> BoxFuture<'static, ModsResult<Obj>> {
        let mut st = self.state();
        if let Some(running) = st.hashing.get(id).cloned() {
            // A check without the card's root running: the root after it.
            if card_root && st.hashing_without_root.contains(id) {
                drop(st);
                let (this, id) = (self.clone(), id.to_owned());
                return async move {
                    running.await?;
                    this.hash_build(&id).await
                }
                .boxed();
            }
            return running.boxed();
        }
        if !card_root {
            st.hashing_without_root.insert(id.to_owned());
        }
        let (tx, rx) = tokio::sync::oneshot::channel::<ModsResult<Obj>>();
        let job = rx.map(|r| r.unwrap_or_else(|_| Err(ModsError::new("The check stopped.")))).boxed().shared();
        st.hashing.insert(id.to_owned(), job.clone());
        drop(st);
        let (this, id) = (self.clone(), id.to_owned());
        tokio::spawn(async move {
            let result = this.do_hash(&id, card_root).await;
            let progress_gone = {
                let mut st = this.state();
                st.hashing.shift_remove(&id);
                st.hashing_without_root.remove(&id);
                st.hash_progress.shift_remove(&id).is_some()
            };
            if progress_gone {
                this.emit_state();
            }
            let _ = tx.send(result);
        });
        job.boxed()
    }

    /// A downloaded game that plays online: its one card is written by online play (our plugin and files, the game's
    /// own writes; ppo-dolphin-install's sd_card_in_place.rs), so its time changes after each, and its root (an 8 GB card read) is
    /// only worth taking for a room of that very game.
    fn card_written_online(&self, build: &Obj) -> bool {
        truthy(build.get("catalogId")) && truthy(build.get("plusFamily")) && self.0.dolphin.is_downloaded_card(text(build, "sdPath"))
    }

    /// Once per build hash version (settings `modsHashVersion`), at the first start of a launcher
    /// with a new one: hashes again, one at a time in the background, every game an older launcher
    /// hashed (`buildHashKey`'s version: v3 named a disc by its contents' SHA-1, v4 by its game data,
    /// 82db6b5e, v5 a USB Loader GX WBFS by its game data too, bug report #110). Rooms are matched by the stored hash, so without this a game added before the
    /// update showed every room of its disc as another disc until the player removed it and added it
    /// again. A game that fails then (its files missing: an unplugged drive) is hashed at its next
    /// Host or Join, as a game whose files changed always is.
    pub fn rehash_changed(&self) -> BoxFuture<'static, ()> {
        self.log_games();
        let version = self.settings_value().get("modsHashVersion").cloned();
        if version.as_ref().and_then(Value::as_str) == Some(BUILD_HASH_VERSION) {
            return self.state().rehashing.clone().boxed();
        }
        let this = self.clone();
        let next = spawn_done(async move {
            let run = async {
                for build in this.builds() {
                    if !truthy(build.get("hash")) || text(&build, "hashKey").is_some_and(|k| k.starts_with(&format!("{BUILD_HASH_VERSION}|"))) {
                        continue;
                    }
                    LOG.info(format!(
                        "{} was hashed by an older launcher ({}): hashing it again",
                        tpl(build.get("name")),
                        text(&build, "hashKey").unwrap_or("-")
                    ));
                    if let Err(err) = this.hash_build(&id_of(&build)).await {
                        LOG.warn(format!("hashing {} again: {err}", tpl(build.get("name"))));
                    }
                }
                this.0.settings.update_setting("modsHashVersion", Value::String(BUILD_HASH_VERSION.into())).await
            };
            if let Err(err) = run.await {
                LOG.warn(format!("hashing the games again: {err}"));
            }
        });
        self.state().rehashing = next.clone();
        next.boxed()
    }

    /// The build of mm's games table a game is, by its card and boot file (plus_family.rs): how the launcher knows a game
    /// the player added is REX or Cobalt, a plugin game (its colour, its queues), though no catalog game took it in.
    async fn plus_family_of(&self, build: &Obj) -> Option<String> {
        let sd = truthy_text(build, "sdPath")?;
        let boot = match self.0.dolphin.netplay_launcher_dol() {
            Ok(boot) => boot,
            Err(err) => {
                // Never in the way of the hash: the game is then a machine game, as before this check.
                LOG.warn(format!("which plugin game {} is: {err}", tpl(build.get("name"))));
                return None;
            }
        };
        let game = crate::plus_family::PlusFamilyGame { sd_path: Some(sd.to_owned()), launcher_path: text(build, "launcherPath").map(str::to_owned) };
        crate::plus_family::identify_plus_family_card(&game, &boot).await.map(|card| card.build.id.clone())
    }

    /// Once at start, after the games hashed again: which plugin game each game hashed by an older launcher is.
    pub async fn identify_plus_families(&self) -> ModsResult<()> {
        let rehashing = self.state().rehashing.clone();
        rehashing.await;
        for build in self.builds() {
            if !is_undef(build.get("plusFamily")) || !truthy(build.get("hash")) || truthy(build.get("missing")) {
                continue;
            }
            let plus_family = self.plus_family_of(&build).await;
            if let Some(family) = &plus_family {
                LOG.info(format!("{} is {family} of the games table", tpl(build.get("name"))));
            }
            let id = id_of(&build);
            let latest = self.build_by_id(&id);
            if latest.is_some_and(|l| is_undef(l.get("plusFamily"))) {
                self.save_builds_with(|builds| {
                    builds
                        .into_iter()
                        .map(|b| {
                            if text(&b, "id") == Some(id.as_str()) {
                                let mut b = b;
                                set(&mut b, "plusFamily", str_or_null(plus_family.as_deref()));
                                b
                            } else {
                                b
                            }
                        })
                        .collect()
                })
                .await?;
            }
        }
        self.emit_state();
        Ok(())
    }

    /// The player's games in the log at start, with their parts: which game a room picked, or why
    /// a folder went as a duplicate, can be read from a bug report (2026-11-01: a REX room offered
    /// to a REX player as "Start Dolphin with Project+ v3.2.1").
    fn log_games(&self) {
        let short = |hash: Option<&str>| hash.filter(|h| !h.is_empty()).map_or("-".to_owned(), |h| js::slice(h, 0, Some(8)));
        let builds = self.builds();
        LOG.info(format!("Other Games: {} game(s)", builds.len()));
        for b in &builds {
            LOG.info(format!(
                "  {}{}: hash {}, disc {} {}, launcher {} {}, SD card {} {}",
                tpl(b.get("name")),
                if truthy(b.get("builtIn")) { " (built in)" } else { "" },
                short(text(b, "hash")),
                short(part_text(b, "disc")),
                tpl(b.get("discPath")),
                short(part_text(b, "launcher")),
                or_nullish(b, "launcherPath"),
                short(part_text(b, "sdCard")),
                or_nullish(b, "sdPath"),
            ));
        }
    }

    /// The game as it is now (a Brawl mod on the Settings disc first) and its files that are no longer where the
    /// player picked them: Play opens its edit window on them (2026-12-02: a moved disc only said so in a line over
    /// the page).
    pub async fn check_files(&self, id: &str) -> ModsResult<ModBuildFiles> {
        if let Err(err) = self.follow_brawl_disc(None).await {
            LOG.warn(format!("Brawl mods on the Settings disc: {err}"));
        }
        let build = self.find_build(id)?;
        let mut missing = Vec::new();
        for (kind, key) in [(ModBuildFile::Disc, "discPath"), (ModBuildFile::Launcher, "launcherPath"), (ModBuildFile::Sd, "sdPath")] {
            if let Some(file) = truthy_text(&build, key) {
                if !is_file(file).await {
                    missing.push(kind);
                }
            }
        }
        Ok(ModBuildFiles { build: Value::Object(build), missing })
    }

    /// The codesets on an SD card for the game on `discPath` (the Add a game dialog's codes line).
    /// `cardCodesets` of the page's values (setup.rs): `samePath` resolves a disc path that is not
    /// falsy (refusing one that is no text) against each game's; DolphinTool is asked of its
    /// `String`; the card is opened as Node's `open` takes a path.
    pub async fn card_codesets_js(&self, sd_path: &JsValue, disc_path: &JsValue) -> ModsResult<Vec<CardCodeset>> {
        let mut known = None;
        for b in self.builds() {
            // (`samePath(b.discPath, discPath)`: a falsy one is the same as none; a build's is text.)
            let same = match text(&b, "discPath").filter(|d| !d.is_empty()) {
                None => pl::falsy(disc_path),
                Some(_) if pl::falsy(disc_path) => false,
                Some(_) => same_path(text(&b, "discPath"), Some(pl::path_text("paths[0]", disc_path)?)),
            };
            if same && truthy(b.get("gameId")) {
                known = Some(b);
                break;
            }
        }
        let game_id = match known {
            Some(known) => text(&known, "gameId").map(str::to_owned),
            None => Some(self.read_disc_info(&pl::string_of(disc_path)).await?.game_id),
        };
        let sd_path = pl::fs_path(sd_path)?;
        read_card_codesets(sd_path, game_id.as_deref()).await.map_err(|err| pl::fs_error_named(err.into(), sd_path))
    }

    pub async fn card_codesets(&self, sd_path: &str, disc_path: &str) -> ModsResult<Vec<CardCodeset>> {
        let known = self.builds().into_iter().find(|b| same_path(text(b, "discPath"), Some(disc_path)) && truthy(b.get("gameId")));
        let game_id = match known {
            Some(known) => text(&known, "gameId").map(str::to_owned),
            None => Some(self.read_disc_info(disc_path).await?.game_id),
        };
        Ok(read_card_codesets(sd_path, game_id.as_deref()).await?)
    }

    pub(crate) async fn do_hash(&self, id: &str, with_card_root: bool) -> ModsResult<Obj> {
        if let Err(err) = self.follow_brawl_disc(Some(id)).await {
            LOG.warn(format!("Brawl mods on the Settings disc: {err}"));
        }
        let mut build = self.find_build(id)?;
        assert_build_file(&build, text(&build, "discPath"), "game file").await?;
        assert_build_file(&build, text(&build, "launcherPath"), "launcher file").await?;
        assert_build_file(&build, text(&build, "sdPath"), "SD card image").await?;
        if is_undef(build.get("revision")) {
            // A game added before rooms named the disc's revision ("RSBE01 Rev 1"): its header again.
            let info = self.read_disc_info(text(&build, "discPath").unwrap_or_default()).await?;
            build = self.find_build(id)?;
            set(&mut build, "revision", num(info.revision));
            self.replace_build(id, build.clone()).await?;
        }
        if is_undef(build.get("cardCodes"))
            && truthy_text(&build, "sdPath").is_some()
            && truthy_text(&build, "launcherPath").is_none()
            && is_card_codes_game(text(&build, "gameId"))
        {
            // A mod that is only an SD card: the codes on it, the first codeset (docs/design/sd-only-mods.md).
            let sets = match read_card_codesets(text(&build, "sdPath").unwrap_or_default(), text(&build, "gameId")).await {
                Ok(sets) => Some(sets),
                Err(err) => {
                    LOG.warn(format!("looking for codes on {}'s SD card: {}", tpl(build.get("name")), ModsError::from(err)));
                    None
                }
            };
            if let Some(sets) = sets {
                LOG.info(format!(
                    "{}'s SD card: {}",
                    tpl(build.get("name")),
                    if sets.is_empty() { "no codes".to_owned() } else { sets.iter().map(|s| s.gct.clone()).collect::<Vec<_>>().join(", ") }
                ));
                build = with_card_codes(&self.find_build(id)?, sets.first().cloned());
                self.replace_build(id, build.clone()).await?;
            }
        }
        let key = build_hash_key(&paths_of(&build)).await?;
        let sd_key = sd_hash_key(text(&build, "sdPath")).await?;
        let sd_card_known = |b: &Obj| !is_nullish(b.get("parts").and_then(|p| p.get("sdCard"))) && truthy(b.get("parts"));
        let sd_current = truthy_text(&build, "sdPath").is_none() || (sd_card_known(&build) && text(&build, "sdHashKey") == Some(sd_key.as_str()));
        if truthy(build.get("hash")) && text(&build, "hashKey") == Some(key.as_str()) {
            if sd_current {
                return Ok(build);
            }
            // A card online play writes, checked for something other than a room of it: as it is.
            if !with_card_root && sd_card_known(&build) && self.card_written_online(&build) {
                return Ok(build);
            }
            // Only the SD card changed (or was never checked): its root, not the disc's hash again.
            let this = self.clone();
            let pid = id.to_owned();
            let sd_card = self
                .card_root(id, text(&build, "sdPath").unwrap_or_default(), Arc::new(move |done, total| this.set_hash_progress(&pid, Some(if total > 0.0 { done / total } else { 0.0 }))))
                .await?;
            let latest = self.find_build(id)?;
            if sd_hash_key(text(&latest, "sdPath")).await? != sd_key || text(&latest, "hashKey") != Some(key.as_str()) || !truthy(latest.get("parts")) {
                return Ok(latest);
            }
            let mut updated = latest.clone();
            let mut parts = match latest.get("parts") {
                Some(Value::Object(p)) => p.clone(),
                _ => Map::new(),
            };
            set(&mut parts, "sdCard", Value::String(sd_card));
            set(&mut updated, "parts", Value::Object(parts));
            set(&mut updated, "sdHashKey", Value::String(sd_key));
            self.replace_build(id, updated.clone()).await?;
            return Ok(updated);
        }
        let tool = self.tool().await?;
        // Until the disc's check reports (DolphinTool's SHA-1 of a compressed GameCube disc reports
        // nothing), the bar has no share.
        let disc_reports = Arc::new(AtomicBool::new(false));
        let disc_path = text(&build, "discPath").unwrap_or_default().to_owned();
        let disc_size = {
            let p = disc_path.clone();
            tokio::task::spawn_blocking(move || ppo_common::fs_stat::metadata(&p).map(|m| m.len() as f64).map_err(|e| NodeError::from_io(&e, "stat", &p)))
                .await
                .map_err(|_| ModsError::new("stat"))??
        };
        let progress = {
            let (this, pid, reports) = (self.clone(), id.to_owned(), disc_reports.clone());
            throttle(
                move |done, total| {
                    let fraction = if !reports.load(Ordering::SeqCst) && done < disc_size { None } else { Some(if total > 0.0 { done / total } else { 0.0 }) };
                    this.set_hash_progress(&pid, fraction);
                },
                200.0,
                self.0.now.clone(),
            )
        };
        let started = self.now();
        LOG.info(format!(
            "Hashing {}: {}, {}, {}",
            tpl(build.get("name")),
            tpl(build.get("discPath")),
            nullish_or(&build, "launcherPath", "no launcher"),
            nullish_or(&build, "sdPath", "no SD card")
        ));
        // Another game on the same disc file, checked as it is now (the built-in P+ and Brawl are on
        // the Settings disc): its disc part, not the whole disc read again. One being checked is
        // waited for (the two built-in games are checked at once at the launcher's first start), if it
        // started before this one: two never wait for each other.
        let same_disc = |this: &ModsManager| -> Vec<Obj> {
            this.builds().into_iter().filter(|b| text(b, "id") != Some(id) && same_path(text(b, "discPath"), Some(&disc_path))).collect()
        };
        let waits: Vec<HashJob> = {
            let st = self.state();
            let order: Vec<String> = st.hashing.keys().cloned().collect();
            let index = order.iter().position(|k| k == id).unwrap_or(0);
            let before: Vec<String> = order[..index].to_vec();
            same_disc(self).iter().filter(|b| before.contains(&id_of(b))).filter_map(|b| st.hashing.get(&id_of(b)).cloned()).collect()
        };
        for wait in waits {
            let _ = wait.await;
        }
        let known_disc = same_disc(self)
            .into_iter()
            .find(|b| truthy(b.get("parts").and_then(|p| p.get("disc"))) && truthy_text(b, "hashKey").is_some_and(|k| disc_key_of(k) == disc_key_of(&key)))
            .and_then(|b| part_text(&b, "disc").map(str::to_owned));
        if let Some(known) = &known_disc {
            LOG.info(format!("{}'s disc is the one checked for another game: {}", tpl(build.get("name")), js::slice(known, 0, Some(8))));
        }
        let digest: crate::build_hash::DiscDigest = {
            let (identity, tool, reports, known) = (self.0.disc_identity.clone(), tool.clone(), disc_reports.clone(), known_disc.clone());
            Arc::new(move |disc: String, on_disc: Option<crate::build_hash::Progress>| -> BoxFuture<'static, Result<String, NodeError>> {
                if let Some(known) = known.clone() {
                    return async move { Ok(known) }.boxed();
                }
                let reports = reports.clone();
                let progress: ByteProgress = Arc::new(move |done, of| {
                    reports.store(true, Ordering::SeqCst);
                    if let Some(on_disc) = &on_disc {
                        on_disc(done, of);
                    }
                });
                identity(tool.clone(), disc, Some(progress))
            })
        };
        let mut parts = compute_build_parts(&paths_of(&build), &digest, Some(progress)).await?;
        // The SD card's root, which rooms compare (docs/design/brawl-mods.md §6.5).
        parts.sd_card = Some(match truthy_text(&build, "sdPath") {
            Some(sd) => {
                let (this, pid) = (self.clone(), id.to_owned());
                Some(self.card_root(id, sd, Arc::new(move |done, total| this.set_hash_progress(&pid, Some(if total > 0.0 { done / total } else { 0.0 })))).await?)
            }
            None => None,
        });
        LOG.info(format!(
            "Hashed {} in {} s: disc {}, launcher {}, SD card {}",
            tpl(build.get("name")),
            js::to_fixed((self.now() - started) / 1000.0, 1),
            js::slice(&parts.disc, 0, Some(8)),
            or_dash(parts.launcher.as_deref().map(|l| js::slice(l, 0, Some(8))).as_deref()),
            or_dash(parts.sd_card.clone().flatten().as_deref().map(|l| js::slice(l, 0, Some(8))).as_deref()),
        ));
        // The card's codes are the build's latest pick (not a file: the pick may change without a hash).
        let now_build = self.find_build(id)?;
        let typed_now = typed(&now_build);
        if let Some(codes) = card_codes_key(typed_now.launcher_path.as_deref(), typed_now.sd_path.as_deref(), typed_now.card_codes.clone().flatten().as_ref()).filter(|c| !c.is_empty()) {
            parts.codes = Some(Some(codes));
        }
        let hash = combine_build_hash(&parts);
        // The build may have been edited meanwhile: keep the newest, with this hash if its parts are the same.
        let latest = self.find_build(id)?;
        let mut updated = latest.clone();
        if build_hash_key(&paths_of(&latest)).await? == key {
            // The same files as a game already in the list (another copy, an ISO and an RVZ of one
            // disc): this one goes again. Not one with another SD card: the build hash leaves the card
            // out, but rooms tell games by it, and a mod's second folder with the player's own card
            // (other music, other settings) is a game of its own (2026-11-01: a player's own P+ folder
            // went as Brawl Online's P+, taking its settings).
            let own_card = parts.sd_card.clone().flatten();
            let twin = self.builds().into_iter().find(|b| {
                let card = if truthy_text(b, "sdPath").is_some() { part_text(b, "sdCard").map(str::to_owned) } else { None };
                text(b, "id") != Some(id) && text(b, "hash") == Some(hash.as_str()) && card == own_card
            });
            // Not a game hashed before (by an older launcher: rehashChanged): two of the player's games
            // that are now one disc (Brawl Rev 1 and Rev 2) both stay, as they were added. Nor Brawl
            // Online's own P+, which stays beside a copy of it the player added from elsewhere.
            if let Some(twin) = twin {
                if !truthy(latest.get("hash")) && !truthy(latest.get("builtIn")) {
                    self.save_builds_with(|builds| builds.into_iter().filter(|b| text(b, "id") != Some(id)).collect()).await?;
                    let name = tpl(twin.get("name"));
                    self.emit(ModsEvent::Duplicate { name: name.clone() });
                    return Err(ModsError::new(format!("You already have this game: {name}.")));
                }
            }
            set(&mut updated, "hash", Value::String(hash.clone()));
            set(&mut updated, "parts", serde_json::to_value(&parts).unwrap_or(Value::Null));
            set(&mut updated, "hashKey", Value::String(key.clone()));
            set(&mut updated, "sdHashKey", Value::String(sd_key.clone()));
            let family = self.plus_family_of(&latest).await;
            set(&mut updated, "plusFamily", str_or_null(family.as_deref()));
            if truthy(updated.get("autoName")) {
                let name = auto_name(&updated);
                set(&mut updated, "name", Value::String(name));
            }
            // Hashed again by a newer launcher (its disc part changed): its save follows its hash.
            if let Some(old) = truthy_text(&latest, "hash").filter(|h| *h != hash) {
                let moved = match crate::save_import::move_save_store(&self.user(), old, &hash).await {
                    Ok(moved) => moved,
                    Err(err) => {
                        LOG.warn(format!("moving the save of {} to its new hash: {}", tpl(latest.get("name")), ModsError::from(err)));
                        false
                    }
                };
                if moved {
                    LOG.info(format!(
                        "The save of {} moved with its hash {} -> {}",
                        tpl(latest.get("name")),
                        js::slice(old, 0, Some(16)),
                        js::slice(&hash, 0, Some(16))
                    ));
                }
            }
        }
        self.replace_build(id, updated.clone()).await?;
        if truthy(updated.get("hash")) && updated.get("hash") != latest.get("hash") {
            if let Err(err) = self.import_save_near_build(&updated).await {
                LOG.warn(format!("importing the save of {}: {err}", tpl(updated.get("name"))));
            }
        }
        Ok(updated)
    }

    /// The SD card's root (DolphinTool sdhash), its hashes cached in the netplay User folder.
    async fn card_root(&self, id: &str, sd_path: &str, on_progress: crate::build_hash::Progress) -> ModsResult<String> {
        let started = self.now();
        let tool = self.tool().await?;
        let root = (self.0.sd_hash)(tool, sd_path.to_owned(), self.user(), Some(on_progress)).await?;
        let name = tpl(self.find_build(id)?.get("name"));
        LOG.info(format!("SD card of {name}: {} in {} s", js::slice(&root, 0, Some(12)), js::to_fixed((self.now() - started) / 1000.0, 1)));
        Ok(root)
    }

    /// Checks the games that could play the room (of its game ID, or all for a room that names
    /// none) before they are matched with it: one still being checked (just added) or never checked
    /// (its check failed) has no hash yet, so it never matched. A game checked since its files last
    /// changed is not read again.
    pub(crate) async fn hash_games_of(&self, room: &ModRoomBuild) {
        let game_id = room.disc_label.as_deref().map(|l| l.split(' ').next().unwrap_or_default().to_owned());
        for build in self.builds() {
            if let (Some(game_id), Some(own)) = (game_id.as_deref().filter(|g| !g.is_empty()), truthy_text(&build, "gameId")) {
                if own != game_id {
                    continue;
                }
            }
            if let Err(err) = self.hash_build_with(&id_of(&build), false).await {
                LOG.warn(format!("hashing {}: {err}", tpl(build.get("name"))));
            }
        }
    }
}

/// The disc's header in a build (`gameId`, `revision`, `gameTitle`, `platform`, `titleId`).
pub(crate) fn set_disc_info(build: &mut Obj, info: &crate::disc_info::DiscInfo) {
    set(build, "gameId", Value::String(info.game_id.clone()));
    set(build, "revision", num(info.revision));
    set(build, "gameTitle", Value::String(info.title.clone()));
    set(build, "platform", Value::String(info.platform.as_str().into()));
    set(build, "titleId", str_or_null(info.title_id.as_deref()));
}

/// `b[key] ?? null` as a value.
/// `value || null` of a value the page sent, as a build keeps it.
fn or_null(v: &JsValue) -> Value {
    if pl::falsy(v) {
        Value::Null
    } else {
        v.to_wire()
    }
}

/// `assertFile` of a value the page sent: nothing to check for a falsy one; one that is no text is
/// no file (Node's `stat` refuses it, and the error is caught), named by its `String`.
async fn assert_file_js(file: &JsValue, what: &str) -> ModsResult<()> {
    match file {
        _ if pl::falsy(file) => Ok(()),
        JsValue::String(s) => assert_file(Some(s), what).await,
        other => Err(ModsError::new(format!("The {what} was not found: {}", pl::string_of(other)))),
    }
}

fn nullish_value(b: &Obj, key: &str) -> Value {
    match b.get(key) {
        Some(v) if !is_nullish(Some(v)) => v.clone(),
        _ => Value::Null,
    }
}

/// `${b[key] ?? "-"}`.
fn or_nullish(b: &Obj, key: &str) -> String {
    nullish_or(b, key, "-")
}

fn nullish_or(b: &Obj, key: &str, or: &str) -> String {
    match b.get(key) {
        Some(v) if !is_nullish(Some(v)) => tpl(Some(v)),
        _ => or.to_owned(),
    }
}

/// `Partial<ModBuildInput>`: a field absent (None), null (`Some(None)`) or given.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModBuildPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub disc_path: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub launcher_path: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub sd_path: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub card_codes: Option<Option<CardCodeset>>,
}
