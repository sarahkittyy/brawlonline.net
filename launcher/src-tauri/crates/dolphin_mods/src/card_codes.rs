//! A game's Gecko codes from its SD card (docs/design/sd-only-mods.md): a mod that is only an SD card (Gecko OS's
//! `/codes/RSBE01.gct` + `/gameconfig.txt`, or a mod folder's `NETPLAY.GCT` / `RSBE01.GCT` + `gc.txt`) plays without a
//! launcher: Dolphin installs the codes at boot as Gecko OS did (CardCodes.cpp). The same rules as
//! tools/sdcard/card_codes.py.
//!
//! The port of `mods/card_codes.ts`. Card reads run on a blocking thread; each async function has a `_sync` twin.
//! Errors are `ppo_brawl_assets::js::Error` (the FAT reader's, and Node's file system errors through `Error::node`).

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;
use ppo_common::node_error::NodeError;
use ppo_common::node_path::join;

use crate::build_hash_text::card_codes_part;
use crate::save_import::blocking;
use crate::types::{CardCodeset, ModBuild};

/// The games whose codes a card can hold (Dolphin finds any game's hook; only Brawl's are tested).
const CARD_CODES_GAMES: [&str; 1] = ["RSBE01"];

/// Folders a mod's codes are never in (homebrew, Gecko OS's own, the Wii's).
const NOT_MOD_FOLDERS: [&str; 7] = ["apps", "codes", "config", "private", "wad", "wads", "riivolution"];
const ROOT_CONFIGS: [&str; 3] = ["/gameconfig.txt", "/codes/gameconfig.txt", "/config/gameconfig.txt"];
const FOLDER_CONFIGS: [&str; 2] = ["gc.txt", "gameconfig.txt"];

pub fn is_card_codes_game(game_id: Option<&str>) -> bool {
    game_id.is_some_and(|g| !g.is_empty() && CARD_CODES_GAMES.contains(&g.to_uppercase().as_str()))
}

fn present(s: Option<&str>) -> bool {
    s.is_some_and(|s| !s.is_empty())
}

/// The build boots with its card's codes: it has a card, a codeset was picked, and no launcher (a launcher brings
/// its own). (`Pick<ModBuild, "launcherPath" | "sdPath" | "cardCodes">`.)
pub fn active_card_codes<'a>(launcher_path: Option<&str>, sd_path: Option<&str>, card_codes: Option<&'a CardCodeset>) -> Option<&'a CardCodeset> {
    if !present(launcher_path) && present(sd_path) {
        card_codes
    } else {
        None
    }
}

/// [`active_card_codes`] of a build.
pub fn active_card_codes_of(build: &ModBuild) -> Option<&CardCodeset> {
    active_card_codes(build.launcher_path.as_deref(), build.sd_path.as_deref(), build.card_codes.as_ref().and_then(|c| c.as_ref()))
}

/// The codeset's part of the build hash (build_hash_text.rs), `None` for none.
pub fn card_codes_key(launcher_path: Option<&str>, sd_path: Option<&str>, card_codes: Option<&CardCodeset>) -> Option<String> {
    active_card_codes(launcher_path, sd_path, card_codes).map(card_codes_part)
}

pub fn same_card_codeset(a: Option<&CardCodeset>, b: Option<&CardCodeset>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.gct == b.gct && a.config == b.config,
        _ => false,
    }
}

struct Listed {
    path: String,
    is_directory: bool,
}

/// A folder's files and folders by lower-case name: their paths (a Map: a later name taking an earlier one's key
/// keeps its place).
fn listing(image: &mut FatImage, dir: &str) -> Vec<(String, Listed)> {
    let mut out: Vec<(String, Listed)> = Vec::new();
    for e in image.readdir(dir).unwrap_or_default() {
        if e.name == "." || e.name == ".." {
            continue;
        }
        let key = e.name.to_lowercase();
        let value = Listed { path: format!("{}/{}", if dir == "/" { "" } else { dir }, e.name), is_directory: e.is_directory };
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => out.push((key, value)),
        }
    }
    out
}

fn get<'a>(list: &'a [(String, Listed)], key: &str) -> Option<&'a Listed> {
    list.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// The card's codesets for the game, the one to use first: each mod folder's netplay codes (NETPLAY.GCT, else
/// <ID>.GCT, with its gc.txt), folders in name order, then Gecko OS's /codes/<ID>.gct with the card's
/// gameconfig.txt.
pub fn find_card_codesets(image: &mut FatImage, game_id: &str) -> Vec<CardCodeset> {
    let id = game_id.to_lowercase();
    let mut root_config: Option<String> = None;
    for p in ROOT_CONFIGS {
        // (The original's stat never rejects: what cannot be read is not there.)
        if let Ok(Some(e)) = image.stat(p) {
            if !e.is_directory {
                root_config = Some(p.to_owned());
                break;
            }
        }
    }
    let mut out = Vec::new();
    let root = listing(image, "/");
    let mut names: Vec<&String> = root.iter().map(|(k, _)| k).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    for name in names {
        let folder = get(&root, name).expect("listed");
        if !folder.is_directory || NOT_MOD_FOLDERS.contains(&name.as_str()) {
            continue;
        }
        let files = listing(image, &folder.path);
        let gct = [get(&files, "netplay.gct"), get(&files, &format!("{id}.gct"))].into_iter().flatten().find(|f| !f.is_directory);
        let Some(gct) = gct else { continue };
        let config = FOLDER_CONFIGS.iter().filter_map(|c| get(&files, c)).find(|f| !f.is_directory);
        out.push(CardCodeset { gct: gct.path.clone(), config: config.map(|c| c.path.clone()).or_else(|| root_config.clone()) });
    }
    let codes = listing(image, "/codes");
    if let Some(c) = get(&codes, &format!("{id}.gct")).filter(|c| !c.is_directory) {
        out.push(CardCodeset { gct: c.path.clone(), config: root_config });
    }
    out
}

/// `try { ... } finally { await image.close() }`: a failed close is the answer.
fn with_image<T>(sd_path: &str, f: impl FnOnce(&mut FatImage) -> Result<T, Error>) -> Result<T, Error> {
    let mut image = FatImage::open(sd_path)?;
    let result = f(&mut image);
    let closed = image.close();
    let value = result?;
    closed?;
    Ok(value)
}

/// The codesets on the card at `sd_path`; none for a game whose codes no card holds.
pub async fn read_card_codesets(sd_path: &str, game_id: Option<&str>) -> Result<Vec<CardCodeset>, Error> {
    let (s, g) = (sd_path.to_owned(), game_id.map(str::to_owned));
    blocking(move || read_card_codesets_sync(&s, g.as_deref())).await
}

pub fn read_card_codesets_sync(sd_path: &str, game_id: Option<&str>) -> Result<Vec<CardCodeset>, Error> {
    if !is_card_codes_game(game_id) {
        return Ok(Vec::new());
    }
    with_image(sd_path, |image| Ok(find_card_codesets(image, game_id.unwrap_or_default())))
}

/// The files Dolphin's `Dolphin.Core.CardCodes` / `CardCodesConfig` take.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CardCodesFiles {
    pub gct: String,
    pub config: Option<String>,
}

/// Copies the codeset's files out of the card into `dir` (each launch: the card may have changed).
pub async fn extract_card_codes(sd_path: &str, codes: CardCodeset, dir: &str) -> Result<CardCodesFiles, Error> {
    let (s, d) = (sd_path.to_owned(), dir.to_owned());
    blocking(move || extract_card_codes_sync(&s, &codes, &d)).await
}

pub fn extract_card_codes_sync(sd_path: &str, codes: &CardCodeset, dir: &str) -> Result<CardCodesFiles, Error> {
    let write = |p: &str, data: &[u8]| std::fs::write(p, data).map_err(|e| Error::node(NodeError::from_io(&e, "open", p)));
    with_image(sd_path, |image| {
        crate::save_import::mkdir_p(dir).map_err(Error::node)?;
        let gct = join(&[dir, "card.gct"]);
        let data = image.read_file(&codes.gct)?;
        write(&gct, &data)?;
        let mut config = None;
        if let Some(c) = codes.config.as_deref().filter(|c| !c.is_empty()) {
            let p = join(&[dir, "card-config.txt"]);
            let data = image.read_file(c)?;
            write(&p, &data)?;
            config = Some(p);
        }
        Ok(CardCodesFiles { gct, config })
    })
}
