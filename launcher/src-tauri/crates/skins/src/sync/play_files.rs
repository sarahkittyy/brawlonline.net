//! What Play's card gets for skins online (docs/design/skins-sync.md): a file for every catalog skin
//! this launcher knows and for each of the player's own extra-slot skins, under the names the game
//! plugin's tag records give P+'s loader (skins.cpp):
//!
//! - catalog skin N: `pf/fighter/<folder>/Fit<Name>$E000E<N>>12>E<N&0xFFF>.pac` (hex, 4 digits each);
//! - the player's own skin in CSS slot S: `Fit<Name>$E001E0<SS>.pac`.
//!
//! Each skin's pictures file ([`super::pictures`]) is not on the card: `Online/skins.json` names it,
//! and Dolphin copies it into the game's memory for a port that plays the skin.
//!
//! They are virtual files of the card overlay (version 2): their bytes come from the library's or
//! the download cache's file when the game reads them, so a catalog skin fetched while the game runs
//! is there for the next game. The game opens a catalog skin's file only when this machine said it
//! has it, which [`PlayRecord`] and `Online/skins.json`'s `ready` decide.

use super::catalog::{catalog_id_of, online_ok, CatalogItem};
use crate::card_overlay::VirtualFile;
use crate::extra_slots::Placement;
use crate::fighters::by_kind;
use crate::library::LibrarySkin;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Room left free on the card whatever the skins, for the game's own writes in a Play session (they
/// go to the overlay and are dropped with it; P+ writes no replays to the card online). P+'s own
/// 2 GB card has about 47 MB free, so every MB here is a catalog skin fewer on the card.
pub const CARD_MARGIN: u64 = 8 * 1024 * 1024;
/// Files at most (Dolphin's overlay names at most 4096 host files).
pub const MAX_FILES: usize = 4000;

/// The marker of catalog skin `id`: the tag name's UTF-16 units in hex.
pub fn catalog_marker(id: u32) -> String {
    format!("E000{:04X}{:04X}", 0xE000 | ((id >> 12) & 0xFFF), 0xE000 | (id & 0xFFF))
}

/// The marker of the player's own skin in CSS slot `slot`.
pub fn own_marker(slot: u32) -> String {
    format!("E001{:04X}", 0xE000 | (slot & 0xFFF))
}

/// The card path P+'s loader opens for a tag `marker` of fighter `kind` under `root` ("/Project+").
pub fn tag_path(root: &str, kind: u32, marker: &str) -> Option<String> {
    let f = by_kind(kind)?;
    Some(format!("{root}/pf/fighter/{}/Fit{}${marker}.pac", f.folder, f.name))
}

/// One of this machine's extra CSS slots as the game's SKINS map takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnSlot {
    pub kind: u32,
    pub slot: u32,
    pub base_slot: u32,
    /// 0: a skin only this player has.
    pub catalog_id: u32,
    /// It may show on this player's port online.
    pub online: bool,
    /// Its pictures file, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<PathBuf>,
}

/// A catalog skin on Play's card: its id, fighter, base slot, and the file the card reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardSkin {
    pub catalog_id: u32,
    pub kind: u32,
    pub base_slot: u32,
    pub sha256: String,
    pub size: u64,
    pub host: PathBuf,
    /// Where its pictures file is or will be.
    #[serde(default)]
    pub pictures: PathBuf,
}

/// What the running Play's card has, `<userData>/skins/play-skins.json`, written at each Play start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRecord {
    pub own: Vec<OwnSlot>,
    pub catalog: Vec<CardSkin>,
}

impl PlayRecord {
    pub fn path(user_data: &Path) -> PathBuf {
        user_data.join("skins").join("play-skins.json")
    }

    pub fn load(user_data: &Path) -> PlayRecord {
        std::fs::read(Self::path(user_data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, user_data: &Path) -> std::io::Result<()> {
        let path = Self::path(user_data);
        if let Some(dir) = path.parent() {
            ppo_common::fs_stat::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, &path)
    }
}

/// Play's skin files and the record of them.
#[derive(Debug, Default)]
pub struct PlayFiles {
    pub virtual_files: Vec<VirtualFile>,
    pub record: PlayRecord,
}

/// Where a skin's files are (or will be) on this machine, by costume SHA-256: in the library, in
/// the download cache, and its pictures file.
pub struct Hosts<'a> {
    pub library: &'a dyn Fn(&str) -> PathBuf,
    pub cache: &'a dyn Fn(&str) -> PathBuf,
    pub pictures: &'a dyn Fn(&str) -> PathBuf,
}

/// The card files for `placed` (the library's skins in extra CSS slots this start, with their
/// library entries) and every usable entry of `catalog`, within `room` bytes of the card: the
/// player's own first, then the catalog skins players have on most (`ranks`, in_use: 0 the most
/// used), then the catalog skins this machine has (library or cache), then the rest, newest first.
pub fn plan(
    root: &str,
    placed: &[(Placement, LibrarySkin)],
    catalog: &[CatalogItem],
    hosts: &Hosts,
    ranks: &HashMap<u32, usize>,
    room: u64,
) -> PlayFiles {
    let (library_file, cache_file, pictures_file) = (hosts.library, hosts.cache, hosts.pictures);
    let mut out = PlayFiles::default();
    let mut used = 0u64;
    let mut ids: HashSet<u32> = HashSet::new();
    let mut add = |out: &mut PlayFiles, path: String, host: PathBuf, size: u64| -> bool {
        if out.virtual_files.len() >= MAX_FILES || used + size > room || size > u64::from(u32::MAX) {
            return false;
        }
        used += size;
        out.virtual_files.push(VirtualFile { path, host, size: size as u32 });
        true
    };
    for (p, skin) in placed {
        let catalog_id = catalog_id_of(skin).unwrap_or(0);
        let host = library_file(&skin.sha256);
        let (marker, online) = if catalog_id != 0 { (catalog_marker(catalog_id), true) } else { (own_marker(p.slot), online_ok(skin)) };
        let Some(path) = tag_path(root, p.kind, &marker) else { continue };
        if catalog_id != 0 && !ids.insert(catalog_id) {
            // (the same catalog skin twice: its file is there already)
        } else if !add(&mut out, path, host.clone(), skin.size) {
            continue;
        }
        let pictures = pictures_file(&skin.sha256);
        let have_pictures = ppo_common::fs_stat::exists(&pictures).then(|| pictures.clone());
        out.record.own.push(OwnSlot { kind: p.kind, slot: p.slot, base_slot: p.base_slot, catalog_id, online, pictures: have_pictures });
        if catalog_id != 0 {
            out.record.catalog.push(CardSkin { catalog_id, kind: p.kind, base_slot: p.base_slot, sha256: skin.sha256.clone(), size: skin.size, host, pictures });
        }
    }
    let mut order: Vec<(bool, &CatalogItem, PathBuf)> = catalog
        .iter()
        .filter(|i| i.usable() && !ids.contains(&i.id))
        .map(|i| {
            let lib = library_file(&i.costume.sha256);
            if ppo_common::fs_stat::exists(&lib) {
                (true, i, lib)
            } else {
                let cached = cache_file(&i.costume.sha256);
                (ppo_common::fs_stat::exists(&cached), i, cached)
            }
        })
        .collect();
    order.sort_by_key(|(have, i, _)| (ranks.get(&i.id).copied().unwrap_or(usize::MAX), std::cmp::Reverse(*have), std::cmp::Reverse((i.added_at, i.id))));
    for (_, item, host) in order {
        let Some(kind) = item.kind() else { continue };
        let Some(path) = tag_path(root, kind, &catalog_marker(item.id)) else { continue };
        if !ids.insert(item.id) || !add(&mut out, path, host.clone(), item.costume.size) {
            continue;
        }
        out.record.catalog.push(CardSkin {
            catalog_id: item.id,
            kind,
            base_slot: u32::from(item.base_slot),
            sha256: item.costume.sha256.clone(),
            size: item.costume.size,
            host,
            pictures: pictures_file(&item.costume.sha256),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::catalog::tests::item;
    use crate::sync::testing::temp_dir;

    #[test]
    fn markers_are_the_plugins() {
        // skins.cpp: E000, E000|(id>>12 & 0xFFF), E000|(id & 0xFFF); E001, E000|slot.
        assert_eq!(catalog_marker(5), "E000E000E005");
        assert_eq!(catalog_marker(0x12345), "E000E012E345");
        assert_eq!(catalog_marker(0xFF_FFFF), "E000EFFFEFFF");
        assert_eq!(own_marker(19), "E001E013");
        assert_eq!(tag_path("/Project+", 0, &catalog_marker(5)).unwrap(), "/Project+/pf/fighter/mario/FitMario$E000E000E005.pac");
    }

    fn library_skin(sha256: &str, source: serde_json::Value) -> LibrarySkin {
        serde_json::from_value(serde_json::json!({
            "sha256": sha256, "size": 1000, "build": "pplus", "fighter": 0, "kind": 0, "baseSlot": 2,
            "slot": 20, "fileNo": 50, "enabled": true, "name": "x", "source": source, "addedAt": 1,
            "checks": { "bones": "same", "unpacked": 2000, "fits": true }
        }))
        .unwrap()
    }

    #[test]
    fn own_skins_then_had_catalog_skins_then_newest_within_the_room() {
        let dir = temp_dir("play-files");
        let lib = dir.join("library");
        let cache = dir.join("cache");
        ppo_common::fs_stat::create_dir_all(&lib).unwrap();
        ppo_common::fs_stat::create_dir_all(&cache).unwrap();
        let a = item(1, 0, 1, b"a");
        let b = item(2, 7, 0, b"b");
        let c = item(3, 0, 4, b"c");
        std::fs::write(cache.join(format!("{}.pac", a.costume.sha256)), b"a").unwrap();
        let own_sha = "1".repeat(64);
        let cat_sha = c.costume.sha256.clone();
        let placement = |sha: &str, slot| Placement { sha256: sha.into(), kind: 0, slot, base_slot: 2, base_no: 2, file_no: 50, colour: 0 };
        let placed = vec![
            (placement(&own_sha, 20), library_skin(&own_sha, serde_json::json!({ "kind": "file" }))),
            (placement(&cat_sha, 21), library_skin(&cat_sha, serde_json::json!({ "kind": "catalog", "id": 3 }))),
        ];
        let lf = |s: &str| lib.join(format!("{s}.pac"));
        let cf = |s: &str| cache.join(format!("{s}.pac"));
        let pf = |s: &str| dir.join("pictures").join(format!("{s}.brres"));
        // The own skin has a pictures file, the others none yet.
        crate::sync::pictures::write(&dir.join("pictures"), &own_sha, b"bres").unwrap();
        let none = HashMap::new();
        let hosts = Hosts { library: &lf, cache: &cf, pictures: &pf };
        let p = plan("/Project+", &placed, &[a.clone(), b.clone(), c.clone()], &hosts, &none, 1000 + 1000 + 1 + 1);
        let paths: Vec<&str> = p.virtual_files.iter().map(|v| v.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "/Project+/pf/fighter/mario/FitMario$E001E014.pac",
                "/Project+/pf/fighter/mario/FitMario$E000E000E003.pac",
                "/Project+/pf/fighter/mario/FitMario$E000E000E001.pac",
                "/Project+/pf/fighter/fox/FitFox$E000E000E002.pac",
            ]
        );
        assert_eq!(p.virtual_files[2].host, cf(&a.costume.sha256));
        assert_eq!(p.virtual_files[1].host, lf(&cat_sha));
        assert_eq!(p.record.catalog[1].pictures, pf(&a.costume.sha256), "where it will be");
        assert_eq!(
            p.record.own,
            vec![
                OwnSlot { kind: 0, slot: 20, base_slot: 2, catalog_id: 0, online: true, pictures: Some(pf(&own_sha)) },
                OwnSlot { kind: 0, slot: 21, base_slot: 2, catalog_id: 3, online: true, pictures: None },
            ]
        );
        let ids: Vec<u32> = p.record.catalog.iter().map(|c| c.catalog_id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
        // No room past the own ones and the one had: the newest not had is left out.
        let p = plan("/Project+", &placed, &[a.clone(), b.clone(), c.clone()], &hosts, &none, 2001);
        assert_eq!(p.record.catalog.iter().map(|c| c.catalog_id).collect::<Vec<_>>(), vec![3, 1]);
        // Skin 2, which players have on, comes before the one this machine has.
        let ranks: HashMap<u32, usize> = [(2, 0)].into_iter().collect();
        let p2 = plan("/Project+", &placed, &[a.clone(), b.clone(), c.clone()], &hosts, &ranks, 2001);
        assert_eq!(p2.record.catalog.iter().map(|c| c.catalog_id).collect::<Vec<_>>(), vec![3, 2]);
        p.record.save(&dir).unwrap();
        assert_eq!(PlayRecord::load(&dir), p.record);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
