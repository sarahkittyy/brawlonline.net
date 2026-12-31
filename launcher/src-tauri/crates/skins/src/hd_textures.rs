//! One-click HD textures (docs/design/skins.md §4): Project+'s, the P+ team's HD texture pack from their GitHub
//! release, and Cobalt X's, its makers' textures from our games store (tools/games/texture_pack.py). Each is unpacked
//! into its game's texture folder (`Load/Textures/RSBE01-pplus/Project+ HD` in the netplay User folder, card_list.rs:
//! `RSBE01` shows in every Brawl build) with Dolphin's custom textures turned on (GFX.ini `[Settings] HiresTextures`,
//! Graphics > Advanced > Load Custom Textures). Replays and renders read the same folders (playback_textures).
//!
//! The archive is never downloaded whole: only its texture entries are read out of it (Range
//! requests, remote_zip), each CRC-checked, so a stopped install continues where it was. The
//! archive's size and its file list (names, CRCs and sizes) are pinned, so a changed upload is refused.

use crate::card_list::texture_folder;
use crate::texture_packs::PackId;
use ppo_common::node_path;
use ppo_dolphin_install::fetch::AbortSignal;
use ppo_dolphin_install::remote_zip::{extract_remote_entries, open_remote_zip, ExtractItem, ExtractRemoteEntries, OpenRemoteZip, RemoteZip, ZipEntry};
use sha2::{Digest, Sha256};

pub struct HdPack {
    /// The game it is for (`BuildCard::id`).
    pub build: &'static str,
    /// Its name.
    pub game: &'static str,
    /// Its address; one without a host is a file of the games store.
    pub url: &'static str,
    pub size: u64,
    /// Where the textures are in it.
    pub prefix: &'static str,
    /// SHA-256 of its files under `prefix` as sorted "<name>\t<crc32>\t<size>" lines.
    pub listing: &'static str,
    /// The folder it goes in, in the game's own texture folder.
    pub folder: &'static str,
    /// What it takes unpacked, before it is there to measure.
    pub bytes: u64,
}

/// Project+ v3.2.1b's (also v3.2.0's and v3.2.1's: the same archive).
pub const PPLUS_HD_PACK: HdPack = HdPack {
    build: crate::library::PPLUS,
    game: "Project+",
    url: "https://github.com/Project-Plus-Development-Team/Project-Plus-Dolphin/releases/download/v3.2.1b/Project%2B.v3.2.1b.HD.Textures.zip",
    size: 270_342_223,
    prefix: "Project+ v3.2 HD Textures For Dolphin/Load/Textures/RSBE01/",
    listing: "990440b3e01592bda81e65f4ba9264440376d0638cb608c7322068d4ca48afac",
    folder: "Project+ HD",
    bytes: 602_603_376,
};

/// Cobalt X's. A newer one is a new file name in the store, which older launchers don't ask for.
pub const COBALT_HD_PACK: HdPack = HdPack {
    build: "cobalt-x",
    game: "Cobalt X",
    url: "textures/cobalt-x-hd-1.zip",
    size: 1_267_643_356,
    prefix: "",
    listing: "ed09a934d1fc8697f48cb59d12e39150a289cdaca78223a696ce2647030fd12d",
    folder: "Cobalt X HD",
    bytes: 1_615_839_596,
};

pub const HD_PACKS: [&HdPack; 2] = [&PPLUS_HD_PACK, &COBALT_HD_PACK];

/// The HD textures of a game.
pub fn hd_pack(build: &str) -> Option<&'static HdPack> {
    HD_PACKS.into_iter().find(|p| p.build == build)
}

impl HdPack {
    pub fn id(&self) -> PackId {
        PackId { folder: texture_folder(self.build), name: self.folder.into() }
    }

    /// `games`: the games store's address (its catalog's).
    fn address(&self, games: &str) -> String {
        if self.url.starts_with("https://") {
            return self.url.to_owned();
        }
        format!("{}/{}", games.rsplit_once('/').map_or(games, |(folder, _)| folder), self.url)
    }
}

/// Written in the pack's folder once every texture is there.
const DONE_FILE: &str = crate::texture_packs::PACK_FILE;

pub fn pack_folder(netplay_user: &str, pack: &HdPack) -> String {
    node_path::join(&[netplay_user, "Load", "Textures", &texture_folder(pack.build), pack.folder])
}

/// The hash `listing` is of.
pub fn listing_hash(entries: &[ZipEntry], prefix: &str) -> String {
    let mut lines: Vec<String> = entries
        .iter()
        .filter(|e| e.name.starts_with(prefix) && !e.name.ends_with('/'))
        .map(|e| format!("{}\t{}\t{}", &e.name[prefix.len()..], e.crc32, e.size))
        .collect();
    lines.sort();
    Sha256::digest(lines.join("\n").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The pack's textures (.dds and .png) and where each goes in `dest`; a name that would leave `dest` is refused.
pub fn pack_items(zip: &RemoteZip, prefix: &str, dest: &str) -> Result<Vec<ExtractItem>, String> {
    let mut items = Vec::new();
    for entry in &zip.entries {
        let name = entry.name.to_lowercase();
        if !entry.name.starts_with(prefix) || !(name.ends_with(".dds") || name.ends_with(".png")) {
            continue;
        }
        let rel = &entry.name[prefix.len()..];
        let bad = rel.contains('\\')
            || rel.contains(':')
            || rel.split('/').any(|part| part.is_empty() || part == "." || part == "..");
        if bad {
            return Err(format!("The texture pack has a file it should not: {}", entry.name));
        }
        let mut parts = vec![dest];
        parts.extend(rel.split('/'));
        items.push(ExtractItem { entry: entry.clone(), file: node_path::join(&parts) });
    }
    Ok(items)
}

/// Where it is while it is off (texture_packs.rs `move_pack`).
fn off_folder(netplay_user: &str, pack: &HdPack) -> String {
    node_path::join(&[netplay_user, "Load", "TexturesOff", &texture_folder(pack.build), pack.folder])
}

/// The whole pack's folder, and whether it is where the games read it.
pub fn installed(netplay_user: &str, pack: &HdPack) -> Option<(String, bool)> {
    [(pack_folder(netplay_user, pack), true), (off_folder(netplay_user, pack), false)]
        .into_iter()
        .find(|(dir, _)| ppo_common::fs_stat::is_file(node_path::join(&[dir, DONE_FILE])))
}

/// The packs that are all there, with whether each is where the games read it.
pub fn all_installed(netplay_user: &str) -> Vec<(PackId, bool)> {
    HD_PACKS.into_iter().filter_map(|p| Some((p.id(), installed(netplay_user, p)?.1))).collect()
}

/// Downloads and unpacks a pack. `games`: the games store's address. `on_progress`: bytes of the archive read so far,
/// of the total.
pub async fn install_hd_textures(netplay_user: &str, pack: &HdPack, games: &str, signal: &AbortSignal, on_progress: &mut (dyn FnMut(u64, u64) + Send)) -> Result<(), String> {
    let url = pack.address(games);
    let zip = open_remote_zip(&url, OpenRemoteZip { fetch: None, signal: Some(signal) }).await.map_err(|e| e.message)?;
    if zip.size != pack.size || listing_hash(&zip.entries, pack.prefix) != pack.listing {
        return Err(format!("The {} HD textures to download are not the ones this launcher knows.", pack.game));
    }
    let dest = pack_folder(netplay_user, pack);
    ppo_common::fs_stat::create_dir_all_async(&dest).await.map_err(|e| e.to_string())?;
    let items = pack_items(&zip, pack.prefix, &dest)?;
    extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch: None, signal: Some(signal), on_progress: Some(on_progress) })
        .await
        .map_err(|e| e.message)?;
    let done = serde_json::json!({
        "url": url,
        "listing": pack.listing,
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    });
    tokio::fs::write(node_path::join(&[&dest, DONE_FILE]), done.to_string()).await.map_err(|e| e.to_string())
}

/// Deletes the pack (only its folder; another pack the player put in `Load/Textures` stays).
pub async fn remove_hd_textures(netplay_user: &str, pack: &HdPack) -> Result<(), String> {
    for dir in [pack_folder(netplay_user, pack), off_folder(netplay_user, pack)] {
        match tokio::fs::remove_dir_all(dir).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "Pack/Load/Textures/RSBE01/";

    fn entry(name: &str, crc32: u32) -> ZipEntry {
        ZipEntry { name: name.into(), method: 8, crc32, compressed_size: 10, size: 10, offset: 0 }
    }

    fn zip(entries: Vec<ZipEntry>) -> RemoteZip {
        RemoteZip { url: "x".into(), size: 1, entries }
    }

    #[test]
    fn takes_the_textures_under_the_prefix_only() {
        let z = zip(vec![entry("Pack/Instructions.txt", 1), entry(&format!("{P}notes.txt"), 1), entry(&format!("{P}a/tex1_1.dds"), 1), entry(&format!("{P}b/"), 1), entry(&format!("{P}tex1_2.png"), 1)]);
        let items = pack_items(&z, P, "/dest").unwrap();
        let files: Vec<&str> = items.iter().map(|i| i.file.as_str()).collect();
        assert_eq!(files, [node_path::join(&["/dest", "a", "tex1_1.dds"]), node_path::join(&["/dest", "tex1_2.png"])]);
    }

    #[test]
    fn each_games_pack_is_its_own() {
        let games = "https://brawlonline.net/downloads/games/catalog.json";
        assert_eq!(COBALT_HD_PACK.address(games), "https://brawlonline.net/downloads/games/textures/cobalt-x-hd-1.zip");
        assert_eq!(PPLUS_HD_PACK.address(games), PPLUS_HD_PACK.url);
        let dir = crate::online::testing::temp_dir("hd-packs");
        let user = dir.join("User").to_string_lossy().into_owned();
        let cobalt = pack_folder(&user, &COBALT_HD_PACK);
        std::fs::create_dir_all(&cobalt).unwrap();
        // (Half downloaded: not there yet.)
        assert_eq!(all_installed(&user), []);
        std::fs::write(node_path::join(&[&cobalt, DONE_FILE]), "{}").unwrap();
        assert_eq!(all_installed(&user), [(COBALT_HD_PACK.id(), true)]);
        assert!(installed(&user, &PPLUS_HD_PACK).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_names_that_leave_the_folder() {
        assert!(pack_items(&zip(vec![entry(&format!("{P}../evil.dds"), 1)]), P, "/dest").is_err());
        assert!(pack_items(&zip(vec![entry(&format!("{P}a\\..\\..\\evil.dds"), 1)]), P, "/dest").is_err());
        assert!(pack_items(&zip(vec![entry(&format!("{P}C:/evil.dds"), 1)]), P, "/dest").is_err());
    }

    #[test]
    fn hashes_the_file_list_in_any_order() {
        let a = vec![entry(&format!("{P}x.dds"), 5), entry(&format!("{P}y.dds"), 6)];
        let mut b = a.clone();
        b.reverse();
        assert_eq!(listing_hash(&a, P), listing_hash(&b, P));
        assert_ne!(listing_hash(&a, P), listing_hash(&[entry(&format!("{P}x.dds"), 7), a[1].clone()], P));
    }
}
