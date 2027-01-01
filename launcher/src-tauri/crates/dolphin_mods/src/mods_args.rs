//! Dolphin's command line for a Brawl Mods room or an offline game (docs/design/brawl-mods.md §3, §6.5).
//!
//! `--mods-room`'s JSON has its keys in the order `ModsManager` builds the object
//! (a host's `lobby` before its `codes`), which is what JSON.stringify writes.

use ppo_common::node_error::NodeError;
use ppo_common::node_path::resolve;
use ppo_common::test_mode::TestModeOptions;
use ppo_dolphin_base::netplay_args::LOGGING_CONFIG_ARGS;
use serde::{Deserialize, Serialize};

use crate::card_codes::CardCodesFiles;
use crate::code_keys::RoomCode;
use crate::mod_textures::ModTextures;
use crate::types::{ModRoomBuild, ModsController, ModsSdChoice};

/// A room's host: `{ host: true, build, public, controller, lobby?, codes?, codeKeys?, start_save?,
/// start_save_is_store? }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModsHostArg {
    /// Always true.
    pub host: bool,
    pub build: ModRoomBuild,
    /// `JSON.stringify`'s value of what the page sent (absent: undefined; the page sends a boolean).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<serde_json::Value>,
    pub controller: ModsController,
    /// The game waits for the host's Start (docs/design/room-lobby.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobby: Option<bool>,
    /// The codes every machine of the room runs (docs/design/room-codes.md); absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codes: Option<Vec<RoomCode>>,
    /// Each code's key (code_keys.rs), for joiners to find them in their own lists.
    #[serde(default, rename = "codeKeys", skip_serializing_if = "Option::is_none")]
    pub code_keys: Option<Vec<String>>,
    /// The folder of the save files the lobby's game starts from (room_save.rs; `build.save` is their key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_save: Option<String>,
    /// `start_save` is the host's store as it is: a host who starts the lobby alone plays the store itself (its
    /// Mii data and Brawl's collect.vff too). Without `start_save`: the store has no save, and the host's game keeps
    /// what it writes in it, with other players too (bug report #725).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_save_is_store: Option<bool>,
    /// A tournament set's key: the room is opened for that set (docs/design/tournaments.md §19.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tournament: Option<String>,
}

/// A joiner: `{ join, build, controller, sd_sync?, sd_listing?, starter?, codes?, start_save? }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModsJoinArg {
    pub join: String,
    pub build: ModRoomBuild,
    pub controller: ModsController,
    /// The player's answer to the SD card question, asked before Dolphin started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_sync: Option<ModsSdChoice>,
    /// A file with the room card's listing the launcher fetched for the question (MachineSession's SDSyncStep).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_listing: Option<String>,
    /// It boots with a lobby's players at its start, on these codes: the room's, from this player's own lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codes: Option<Vec<RoomCode>>,
    /// A starter's: the folder of the save files the lobby's game starts from, the room's (`build.save`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_save: Option<String>,
}

/// What Dolphin's `--mods-room` takes (the JSON of PPR_MODS_ROOM).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ModsRoomArg {
    Host(ModsHostArg),
    Join(ModsJoinArg),
}

/// Where a game played offline keeps its save (save_import.rs): a Wii game's store is its NAND, a GameCube game's
/// memory card is the store's `GC` folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModsOfflineSaves {
    #[serde(rename = "wiiNand")]
    WiiNand(String),
    #[serde(rename = "gcCard")]
    GcCard(String),
}

pub struct ModsArgsInput<'a> {
    /// Arguments selecting the User folder (`-u <User>`), shared with Play.
    pub user_args: &'a [String],
    pub disc_path: &'a str,
    pub launcher_path: Option<&'a str>,
    pub sd_path: Option<&'a str>,
    /// The mod's own Dolphin folder's HD textures (mod_textures.rs), or None for the User folder's.
    pub textures: Option<&'a ModTextures>,
    /// The card's codes copied out of it (card_codes.rs), for a build that boots with them.
    pub card_codes: Option<&'a CardCodesFiles>,
    /// The room to open or join; None: the game alone, offline, on `offline`'s save.
    pub room: Option<&'a ModsRoomArg>,
    pub offline: Option<&'a ModsOfflineSaves>,
    /// `active`, `harness_port` and `dolphin_extra_args` are read.
    pub test_mode: &'a TestModeOptions,
}

fn truthy(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

/// Dolphin splits `-C` values at '=': such a path would be cut short.
fn config_path(file: &str, what: &str) -> Result<String, NodeError> {
    let resolved = resolve(&[file]);
    if resolved.contains('=') {
        return Err(NodeError::plain(format!("The {what} path cannot contain \"=\": {resolved}")));
    }
    Ok(resolved)
}

/// Dolphin's command line for a Brawl Mods room: the build's SD card (or none), the mod folder's `Load` folder with
/// custom textures on when it has a pack for the game, the disc as the default ISO (a launcher `.dol` boots it), the
/// launcher or the disc itself as what to boot, and the room. Settings go in Dolphin's command-line config layer
/// (`-C`), not its ini files, so Play keeps P+'s. Offline (no room): the game's own save store instead of the User
/// folder's NAND, whose Brawl save is P+'s.
pub fn build_mods_dolphin_args(input: &ModsArgsInput<'_>) -> Result<Vec<String>, NodeError> {
    let mut args: Vec<String> = input.user_args.to_vec();
    args.extend(LOGGING_CONFIG_ARGS.iter().map(|s| (*s).to_owned()));
    let mut push = |items: &[&str]| args.extend(items.iter().map(|s| (*s).to_owned()));
    if let Some(sd) = truthy(input.sd_path) {
        let sd = config_path(sd, "SD card")?;
        push(&["-C", &format!("Dolphin.General.WiiSDCardPath={sd}"), "-C", "Dolphin.Core.WiiSDCard=True", "-C", "Dolphin.Core.WiiSDCardEnableFolderSync=False"]);
    } else {
        push(&["-C", "Dolphin.Core.WiiSDCard=False"]);
    }
    // A path with "=" would be cut short: the textures are left out rather than the room.
    if let Some(load) = input.textures.map(|t| resolve(&[&t.load_path])) {
        if !load.contains('=') {
            push(&["-C", &format!("Dolphin.General.LoadPath={load}"), "-C", "Graphics.Settings.HiresTextures=True"]);
        }
    }
    // The card's codes, installed at boot as Gecko OS did (Dolphin's CardCodes.cpp): only for the disc, not a launcher.
    if let (Some(codes), None) = (input.card_codes, truthy(input.launcher_path)) {
        push(&["-C", &format!("Dolphin.Core.CardCodes={}", config_path(&codes.gct, "codes")?)]);
        if let Some(config) = truthy(codes.config.as_deref()) {
            push(&["-C", &format!("Dolphin.Core.CardCodesConfig={}", config_path(config, "codes")?)]);
        }
    }
    let disc = config_path(input.disc_path, "disc")?;
    push(&["-C", &format!("Dolphin.Core.DefaultISO={disc}")]);
    let boot = truthy(input.launcher_path).map_or_else(|| disc.clone(), |l| resolve(&[l]));
    push(&["-e", &boot]);
    match (input.room, input.offline) {
        (Some(room), _) => push(&["--mods-room", &serde_json::to_string(room).expect("a room argument serializes")]),
        (None, Some(ModsOfflineSaves::WiiNand(nand))) => push(&["-C", &format!("Dolphin.General.NANDRootPath={}", config_path(nand, "save")?)]),
        // The override is the card's folder as it is (GCIFolderAPath would get a region folder added): a GCI folder card.
        (None, Some(ModsOfflineSaves::GcCard(card))) => {
            push(&["-C", "Dolphin.Core.SlotA=8", "-C", &format!("Dolphin.Core.GCIFolderAPathOverride={}", config_path(card, "save")?)])
        }
        (None, None) => {}
    }
    if input.test_mode.active {
        if let Some(port) = input.test_mode.harness_port {
            push(&["--harness-port", &port.to_string()]);
        }
        let extra: Vec<&str> = input.test_mode.dolphin_extra_args.iter().map(String::as_str).collect();
        push(&extra);
    }
    Ok(args)
}
