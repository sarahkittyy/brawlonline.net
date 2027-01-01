//! Mods of Project+ that play in the P+ online flow (docs/design/pplus-mods.md): P+'s own online
//! menus, matchmaking, rooms and gameplay rollback, with our plugin on the mod's SD card, instead
//! of a Brawl Mods room (the whole machine rolled back, the launcher holding the room).
//!
//! A P+Ex build (Cobalt, Project+ Ex) boots from P+'s own launcher files and differs in its folder
//! on the card; REX boots from launcher files of its own (the game's `launcherPath`). So a build is
//! known by its card (that folder and its codesets) and the file it boots. The key below is the
//! one the online core sends to mm (BrawlOnline/Online/GameBuild.h) and mm's games table lists
//! (server/config/games.json): only the releases listed there play, and two releases never meet.
//!
//! The table is the one in place (ppo_common::games_catalog): `server/config/games.json` as built, until the server
//! gives the one mm plays, so a new release's card is known with no new launcher.

use std::collections::HashMap;
use std::sync::Mutex;

use ppo_brawl_assets::fat32::FatImage;
use ppo_dolphin_install::paths::PLUGIN_FILE_NAME;
use serde::{Deserialize, Serialize};

use crate::hash::sha256_hex;

/// A build of mm's games table that plays in the P+ online flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlusFamilyBuild {
    /// mm's id of the build (server/config/games.json).
    pub id: String,
    pub name: String,
    /// Its folder on the SD card (P+'s is "Project+").
    pub folder: String,
    /// The hash parts of its keys, as mm's table lists them: one per file it may boot (P+'s
    /// Netplay Launcher, which Play boots, and its Offline Launcher; or the build's own two).
    pub codes: Vec<String>,
    /// It boots its own launcher (the game's `launcherPath`) instead of P+'s Netplay Launcher, and
    /// plays online with Dolphin's MMU emulation off, whatever its own game settings say (REX ships
    /// them on; docs/design/pplus-mods.md §3). Only ever `Some(true)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_launcher: Option<bool>,
    /// It boots P+'s Offline Launcher, online too: the codes its makers keep up (`RSBE01.GCT`, `BOOST.GCT`,
    /// `data.cmnu`), not the netplay copies of them its card has from P+ (docs/design/pplus-mods.md section 4).
    /// Only ever `Some(true)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offline_boot: Option<bool>,
    /// Its game in Other Games' catalog (`rex-raturdays-te`), and the catalog's release it is
    /// ("1.1.1"; none: the catalog's newest).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_release: Option<String>,
    /// An older release kept for its replays: mm plays it no more. Only ever `Some(true)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retired: Option<bool>,
}

impl PlusFamilyBuild {
    pub fn own_launcher(&self) -> bool {
        self.own_launcher == Some(true)
    }
    pub fn offline_boot(&self) -> bool {
        self.offline_boot == Some(true)
    }
    pub fn retired(&self) -> bool {
        self.retired == Some(true)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogEntry {
    id: String,
    name: String,
    folder: String,
    codes: Option<Vec<String>>,
    own_launcher: Option<bool>,
    offline_boot: Option<bool>,
    catalog_id: Option<String>,
    catalog_release: Option<String>,
    retired: Option<bool>,
}

#[derive(Deserialize)]
struct Catalog {
    games: Vec<CatalogEntry>,
}

/// `PLUS_FAMILY_BUILDS`: mm's games table itself (the one in place: games_catalog), without its
/// first entry, Project+, which Play starts. One list for mm and the launcher: a build is added
/// there (docs/design/pplus-mods.md section 6). What mm alone reads of an entry (its stage lists,
/// its modes, its layout) is left out.
pub fn plus_family_builds() -> &'static [PlusFamilyBuild] {
    // (made once per table: the list read before a new table stays as it was)
    static BUILDS: Mutex<Option<(&'static str, &'static [PlusFamilyBuild])>> = Mutex::new(None);
    let json = ppo_common::games_catalog::current_json();
    let mut builds = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    match *builds {
        Some((of, list)) if std::ptr::eq(of, json) => list,
        _ => {
            let list: &'static [PlusFamilyBuild] = Box::leak(builds_of(json).into_boxed_slice());
            *builds = Some((json, list));
            list
        }
    }
}

fn builds_of(json: &str) -> Vec<PlusFamilyBuild> {
    {
        // (games_catalog only puts in place a table that reads as one)
        let catalog: Catalog = serde_json::from_str(json).expect("the games table");
        let mut builds: Vec<PlusFamilyBuild> = catalog
            .games
            .into_iter()
            .skip(1)
            .map(|g| PlusFamilyBuild {
                id: g.id,
                name: g.name,
                folder: g.folder,
                codes: g.codes.unwrap_or_default(),
                own_launcher: g.own_launcher.filter(|v| *v),
                offline_boot: g.offline_boot.filter(|v| *v),
                catalog_id: g.catalog_id.filter(|v| !v.is_empty()),
                catalog_release: g.catalog_release.filter(|v| !v.is_empty()),
                retired: g.retired.filter(|v| *v),
            })
            .collect();
        // A retired release may have the codes of the release after it: that one is the card's build.
        builds.sort_by_key(|b| b.retired());
        builds
    }
}

/// The plain names of the catalog's games, by catalog id.
fn plain_name(catalog_id: &str) -> Option<&'static str> {
    match catalog_id {
        "vbrawl" => Some("Brawl"),
        "rex" => Some("REX"),
        "cobalt-x" => Some("Cobalt"),
        // REX Raturdays TE is called R+ since its 2026-12-10 release.
        "rex-raturdays-te" => Some("R+"),
        _ => None,
    }
}

fn is_release_word(word: &str) -> bool {
    // /^[vV]?\d[\d.]*$/
    let rest = word.strip_prefix(['v', 'V']).unwrap_or(word);
    let mut chars = rest.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_digit()) && chars.all(|c| c.is_ascii_digit() || c == '.')
}

/// What a search of several games calls a build, in the game (the games line, the waiting room's
/// banner, "Opponent found in", the switch's card) and the launcher's queue box: the game without
/// its release ("Cobalt", not "Cobalt 1.34"; docs/design/game-switch.md §4.6). A build of no
/// catalog game: its name less the release numbers at its end.
pub fn plain_build_name(name: &str, catalog_id: Option<&str>) -> String {
    if let Some(known) = catalog_id.filter(|c| !c.is_empty()).and_then(plain_name) {
        return known.to_owned();
    }
    let mut words: Vec<&str> = name.split(' ').collect();
    while words.len() > 1 && is_release_word(words[words.len() - 1]) {
        words.pop();
    }
    words.join(" ")
}

/// The codesets of a build's folder, in the key's order.
pub const CODESETS: [&str; 4] = ["NETPLAY.GCT", "NETBOOST.GCT", "RSBE01.GCT", "BOOST.GCT"];

/// Where a build's codesets may be, first to last: its folder, then each folder above it
/// ("ComboMode+/rsbe", "ComboMode+"). The key takes the first that has any (core GameBuild.h
/// CodeFolders): Combo Mode loads its files from "/ComboMode+/rsbe/" and its codes from
/// "/ComboMode+/"; every other build keeps both in one folder.
pub fn code_folders(folder: &str) -> Vec<String> {
    let parts: Vec<&str> = folder.split('/').collect();
    (0..parts.len()).map(|i| parts[..parts.len() - i].join("/")).collect()
}

/// The sha256 of each codeset (null: not there) of the first of `code_folders(folder)` that has any.
fn read_codesets(fat: &mut FatImage, folder: &str) -> ppo_brawl_assets::Result<Vec<Option<String>>> {
    let mut codesets: Vec<Option<String>> = CODESETS.iter().map(|_| None).collect();
    for codes in code_folders(folder) {
        codesets = Vec::new();
        for name in CODESETS {
            let p = format!("/{codes}/{name}");
            let entry = fat.stat(&p)?;
            codesets.push(match entry {
                Some(e) if !e.is_directory => Some(sha256_hex(&fat.read_file(&p)?)),
                _ => None,
            });
        }
        if codesets.iter().any(Option::is_some) {
            break;
        }
    }
    Ok(codesets)
}

/// The key of a build: `<folder>:<32 hex digits>`, the digits from the SHA-256 of "boot=<sha256>\n"
/// and "<NAME>=<sha256>\n" per codeset ("-" for a file that is not there). Empty for no folder.
pub fn game_key(folder: &str, boot_sha256: Option<&str>, codeset_sha256: &[Option<&str>]) -> String {
    if folder.is_empty() {
        return String::new();
    }
    let mut text = format!("boot={}\n", boot_sha256.filter(|s| !s.is_empty()).unwrap_or("-"));
    for (i, name) in CODESETS.iter().enumerate() {
        let sha = codeset_sha256.get(i).copied().flatten().filter(|s| !s.is_empty()).unwrap_or("-");
        text.push_str(&format!("{name}={sha}\n"));
    }
    format!("{folder}:{}", &sha256_hex(text.as_bytes())[..32])
}

fn game_key_of(folder: &str, boot: &str, codesets: &[Option<String>]) -> String {
    let refs: Vec<Option<&str>> = codesets.iter().map(|c| c.as_deref()).collect();
    game_key(folder, Some(boot), &refs)
}

/// The key of the build in `folder` of the card `sd_path` booted from `boot_file` (as Dolphin's
/// GameBuild names it to mm), or null when the card or the boot file can't be read. Only read.
pub async fn card_key(sd_path: &str, folder: &str, boot_file: &str) -> Option<String> {
    let (sd_path, folder, boot_file) = (sd_path.to_owned(), folder.to_owned(), boot_file.to_owned());
    tokio::task::spawn_blocking(move || card_key_sync(&sd_path, &folder, &boot_file)).await.ok().flatten()
}

/// [`card_key`] on this thread.
pub fn card_key_sync(sd_path: &str, folder: &str, boot_file: &str) -> Option<String> {
    let boot_sha = sha256_hex(&std::fs::read(boot_file).ok()?);
    let mut fat = FatImage::open(sd_path).ok()?;
    let result = read_codesets(&mut fat, folder).ok().map(|c| game_key_of(folder, &boot_sha, &c));
    let _ = fat.close();
    result
}

/// Where our plugin goes on a build's card (sy_core loads every plugin of the folder).
pub fn plus_family_plugin_path(folder: &str) -> String {
    format!("/{folder}/pf/plugins/{PLUGIN_FILE_NAME}")
}

/// The launcher-managed copy of a mod's card with the plugin: `<netplay>/pponline-sd-<id>`.
pub fn plus_family_sd_card_folder(netplay_dir: &str, id: &str) -> String {
    ppo_common::node_path::join(&[netplay_dir, &format!("pponline-sd-{id}")])
}

/// A supported build's card, its key and the file it boots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlusFamilyCard {
    pub build: PlusFamilyBuild,
    pub key: String,
    pub boot_file: String,
}

/// `{ sdPath, launcherPath? }` of [`identify_plus_family_card`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlusFamilyGame {
    pub sd_path: Option<String>,
    pub launcher_path: Option<String>,
}

/// The file a build boots: the game's own launcher, P+'s Offline Launcher (beside the Netplay one, `pplus_boot_file`)
/// or P+'s Netplay Launcher.
fn boot_file_of(build: &PlusFamilyBuild, game: &PlusFamilyGame, pplus_boot_file: &str) -> Option<String> {
    let boot = if build.own_launcher() {
        game.launcher_path.clone()?
    } else if build.offline_boot() {
        ppo_common::node_path::join(&[&ppo_common::node_path::dirname(pplus_boot_file), ppo_common::product::PPLUS_OFFLINE_LAUNCHER_DOL])
    } else {
        pplus_boot_file.to_owned()
    };
    Some(boot).filter(|b| !b.is_empty())
}

/// Which supported mod of P+ a game is, or null: no card, a card that can't be read, P+'s own card,
/// another mod, or another release of a supported one. The game's card (`sdPath`) booted from P+'s
/// Netplay Launcher (`pplusBootFile`) or its Offline Launcher beside it (`offlineBoot`), or for a build
/// with launchers of its own from the game's (`launcherPath`). The files are only read.
pub async fn identify_plus_family_card(game: &PlusFamilyGame, pplus_boot_file: &str) -> Option<PlusFamilyCard> {
    identify_plus_family_card_in(plus_family_builds(), game, pplus_boot_file).await
}

/// [`identify_plus_family_card`] against another list of builds (the tests' stand-in for changing
/// a build's `codes` in place).
pub async fn identify_plus_family_card_in(
    builds: &[PlusFamilyBuild],
    game: &PlusFamilyGame,
    pplus_boot_file: &str,
) -> Option<PlusFamilyCard> {
    let (builds, game, boot) = (builds.to_vec(), game.clone(), pplus_boot_file.to_owned());
    tokio::task::spawn_blocking(move || identify_sync(&builds, &game, &boot)).await.ok().flatten()
}

fn identify_sync(builds: &[PlusFamilyBuild], game: &PlusFamilyGame, pplus_boot_file: &str) -> Option<PlusFamilyCard> {
    let sd_path = game.sd_path.as_deref().filter(|s| !s.is_empty())?;
    let mut fat = FatImage::open(sd_path).ok()?;
    let result = (|| -> Option<Option<PlusFamilyCard>> {
        let mut boot_sha: HashMap<String, String> = HashMap::new();
        for build in builds {
            let Some(boot_file) = boot_file_of(build, game, pplus_boot_file) else {
                continue;
            };
            let dir = fat.stat(&format!("/{}", build.folder)).ok()?;
            if !dir.is_some_and(|d| d.is_directory) {
                continue;
            }
            if !boot_sha.contains_key(&boot_file) {
                let boot = match std::fs::read(&boot_file) {
                    Ok(boot) => boot,
                    // (A P+ install without its Offline Launcher still has the builds on the Netplay one.)
                    Err(_) if build.offline_boot() => continue,
                    Err(_) => return None,
                };
                boot_sha.insert(boot_file.clone(), sha256_hex(&boot));
            }
            let codesets = read_codesets(&mut fat, &build.folder).ok()?;
            let key = game_key_of(&build.folder, &boot_sha[&boot_file], &codesets);
            if build.codes.iter().any(|code| key == format!("{}:{code}", build.folder)) {
                return Some(Some(PlusFamilyCard { build: build.clone(), key, boot_file }));
            }
        }
        Some(None)
    })()
    .flatten();
    let _ = fat.close();
    result
}

/// Prefix for a supported mod's key in playback / render release maps (DolphinManager): keeps a
/// mod's build id (`mod:cobalt-1.34`, `mod:rex-0.5`) distinct from Project+ release strings.
pub const MOD_RELEASE_PREFIX: &str = "mod:";

pub fn mod_release_key(build_id: &str) -> String {
    format!("{MOD_RELEASE_PREFIX}{build_id}")
}

pub fn mod_id_from_release(release: Option<&str>) -> Option<String> {
    release.and_then(|r| r.strip_prefix(MOD_RELEASE_PREFIX)).map(str::to_owned)
}

/// `<folder>` and `<code>` of `<folder>:<code>`, or None for none, or a ":" at its start or not there.
fn split_game_build(game_build: Option<&str>) -> Option<(&str, &str)> {
    let game_build = game_build.filter(|g| !g.is_empty())?;
    let at = game_build.find(':')?;
    if at == 0 {
        return None;
    }
    Some((&game_build[..at], &game_build[at + 1..]))
}

/// The supported mod entry a replay was recorded on, from its game build (`<folder>:<hash>`,
/// ppo-replays' replay_format.rs `gameBuild`), or null for Project+, recordings with no build, or an unlisted
/// mod release.
pub fn replay_mod_build(game_build: Option<&str>) -> Option<&'static PlusFamilyBuild> {
    let (folder, code) = split_game_build(game_build)?;
    if folder == "Project+" {
        return None;
    }
    plus_family_builds().iter().find(|b| b.folder == folder && b.codes.iter().any(|c| c == code))
}

/// The mod a replay was recorded on, from its game build (`<folder>:<hash>`): the supported
/// build's name, else the folder; null for Project+ itself and for recordings that name no build.
pub fn replay_mod_name(game_build: Option<&str>) -> Option<String> {
    let (folder, _) = split_game_build(game_build)?;
    if folder == "Project+" {
        return None;
    }
    Some(replay_mod_build(game_build).map(|b| b.name.clone()).unwrap_or_else(|| folder.to_owned()))
}

/// What `replayPlaysOn` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplayPlaysOn {
    pub release: Option<String>,
    #[serde(rename = "mod")]
    pub is_mod: bool,
}

/// What a replay plays on, from its header (`gameBuild`, `pplusRelease`): `release` null is the
/// launcher's own Project+ release (`current`), else the release or the mod it was recorded on.
/// `mod`: a mod of Project+'s, which no card of the playback Dolphin has, so it is not played or
/// rendered at all, on any release.
pub fn replay_plays_on(game_build: Option<&str>, pplus_release: Option<&str>, current: &str) -> ReplayPlaysOn {
    if let Some(name) = replay_mod_name(game_build) {
        return ReplayPlaysOn { release: Some(name), is_mod: true };
    }
    ReplayPlaysOn {
        release: if pplus_release == Some(current) { None } else { pplus_release.map(str::to_owned) },
        is_mod: false,
    }
}

/// `{ file, text }` of [`plus_family_game_settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameSettingsFile {
    pub file: String,
    pub text: String,
}

/// Dolphin's game settings for a build that boots its own launcher (`ownLauncher`), written into
/// the User folder before it starts: `GameSettings/ID-<boot file's name>.ini` (Dolphin names an
/// executable's settings so, ConfigManager.cpp) with MMU emulation off. A game settings file
/// outranks the command line, and REX's own turn it on: its online play runs with it off (the
/// game plugin's Wi-Fi bypass reads through null pointers that only an MMU-off Dolphin forgives).
/// Null for any other build.
pub fn plus_family_game_settings(card: &PlusFamilyCard) -> Option<GameSettingsFile> {
    if !card.build.own_launcher() {
        return None;
    }
    let name = ppo_common::node_path::basename(&card.boot_file);
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => &name[..],
    };
    Some(GameSettingsFile {
        file: ppo_common::node_path::join(&["GameSettings", &format!("ID-{stem}.ini")]),
        text: "[Core]\nCPUThread = True\nMMU = False\n".to_owned(),
    })
}

/// The supported build with mm's id `id`, or null.
pub fn plus_family_build(id: &str) -> Option<&'static PlusFamilyBuild> {
    plus_family_builds().iter().find(|b| b.id == id)
}
