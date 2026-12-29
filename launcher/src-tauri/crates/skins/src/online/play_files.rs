//! What Play's card gets for the player's own skins online (docs/design/skins-library.md §8): each
//! skin in an extra CSS slot S also has its file under the name the game plugin's tag record gives
//! P+'s loader (skins.cpp), `pf/fighter/<folder>/Fit<Name>$E001E0<SS>.pac` (hex). A skin that may not
//! show online has none: its port plays the stock costume there. The game also opens these files for another
//! player's port, when that player plays the same skin (§8.1); a skin in the place of a costume has one for that
//! too, under a slot number no CSS slot has ([`REPLACED_SLOTS`]).
//!
//! They are virtual files of the card overlay (version 2): their bytes come from the library's file
//! when the game reads them. One fitted to another costume (§8.2) is not in the library, so the overlay holds it. A skin's pictures file ([`super::pictures`]) is not on the card:
//! `Online/skins.json` names it, and Dolphin copies it into the game's memory.

use crate::card_overlay::{CardFile, VirtualFile};
use crate::extra_slots::Placement;
use crate::fighters::by_kind;
use crate::library::{sha256_hex, LibrarySkin};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Room left free on the card whatever the skins, for the game's own writes in a Play session (they
/// go to the overlay and are dropped with it; P+ writes no replays to the card online).
pub const CARD_MARGIN: u64 = 8 * 1024 * 1024;

/// The marker of the player's own skin in CSS slot `slot`: the tag name's UTF-16 units in hex.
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
    /// It may show on this player's port online.
    pub online: bool,
    /// What other players' games know the skin by ([`LibrarySkin::ids`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ids: String,
    /// Its pictures file, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<PathBuf>,
}

/// The marker slots of skins in a costume's place start here: past every CSS slot (at most 50 a fighter).
pub const REPLACED_SLOTS: u32 = 0x80;

/// A skin in the place of costumes of the game's own, for the game to know it in another player's hands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplacedSlot {
    pub kind: u32,
    /// Its marker's slot, [`REPLACED_SLOTS`] or more.
    pub slot: u32,
    /// The CSS slots that show it on this machine.
    pub costumes: Vec<u32>,
    /// The slot whose costume the others see on a player who picks one of `costumes`; absent: that costume itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_slot: Option<u32>,
    pub ids: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<PathBuf>,
}

/// A skin as it plays online: its library entry, and its file where that is not the library's, fitted to the costume
/// the other machines play in its place (docs/design/skins-library.md §8.2).
#[derive(Debug, Clone)]
pub struct OnlineSkin {
    pub skin: LibrarySkin,
    pub fitted: Option<Vec<u8>>,
}

impl OnlineSkin {
    fn size(&self) -> u64 {
        self.fitted.as_ref().map_or(self.skin.size, |f| f.len() as u64)
    }

    fn ids(&self) -> String {
        self.fitted.as_ref().map_or_else(|| self.skin.ids(), |f| self.skin.ids_with(&sha256_hex(f)))
    }
}

/// Play's skin files and the slots the game is told about.
#[derive(Debug, Default)]
pub struct PlayFiles {
    pub virtual_files: Vec<VirtualFile>,
    /// The fitted ones.
    pub files: Vec<CardFile>,
    pub own: Vec<OwnSlot>,
    pub replaced: Vec<ReplacedSlot>,
    /// The library's skin (its SHA-256) in each of their slots, by fighter and slot.
    pub skins: BTreeMap<(u32, u32), String>,
}

/// The card files for `placed` (the library's skins in extra CSS slots this start, with their library
/// entries), within `room` bytes of the card. Every slot is told to the game, whose lock-in must carry
/// its base slot; one whose file finds no room, or that may not show online, plays its stock costume
/// there. `replaced`: the skins in a costume's place, with the CSS slots that show them; they get what room is
/// left. A skin's `fallback` is what the others see of it, in both. `costume`, `pictures`: a skin's files by its SHA-256.
pub fn plan(
    root: &str,
    placed: &[(Placement, OnlineSkin)],
    replaced: &[(OnlineSkin, Vec<u32>)],
    costume: &dyn Fn(&str) -> PathBuf,
    pictures: &dyn Fn(&str) -> PathBuf,
    room: u64,
) -> PlayFiles {
    let mut out = PlayFiles::default();
    let (mut hosted, mut files) = (Vec::new(), Vec::new());
    let mut used = 0u64;
    let mut on_card = |kind: u32, slot: u32, of: &OnlineSkin| {
        let path = tag_path(root, kind, &own_marker(slot)).filter(|_| of.skin.checks.online());
        let size = u32::try_from(of.size()).ok().filter(|_| used + of.size() <= room);
        let (Some(path), Some(size)) = (path, size) else { return false };
        used += of.size();
        match &of.fitted {
            Some(data) => files.push(CardFile { path, data: data.clone() }),
            None => hosted.push(VirtualFile { path, host: costume(&of.skin.sha256), size }),
        }
        true
    };
    let pictures = |skin: &LibrarySkin| Some(pictures(&skin.sha256)).filter(|f: &PathBuf| ppo_common::fs_stat::exists(Path::new(f)));
    for (p, of) in placed {
        let online = on_card(p.kind, p.slot, of);
        let skin = &of.skin;
        out.skins.insert((p.kind, p.slot), skin.sha256.clone());
        out.own.push(OwnSlot { kind: p.kind, slot: p.slot, base_slot: skin.fallback.unwrap_or(p.base_slot), online, ids: of.ids(), pictures: pictures(skin) });
    }
    for ((of, costumes), slot) in replaced.iter().zip(REPLACED_SLOTS..) {
        let skin = &of.skin;
        if on_card(skin.kind, slot, of) {
            out.skins.insert((skin.kind, slot), skin.sha256.clone());
            let base_slot = skin.fallback.filter(|f| !costumes.contains(f));
            out.replaced.push(ReplacedSlot { kind: skin.kind, slot, costumes: costumes.clone(), base_slot, ids: of.ids(), pictures: pictures(skin) });
        }
    }
    (out.virtual_files, out.files) = (hosted, files);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::testing::temp_dir;

    #[test]
    fn markers_are_the_plugins() {
        // skins.cpp: E001, E000|slot.
        assert_eq!(own_marker(19), "E001E013");
        assert_eq!(tag_path("/Project+", 0, &own_marker(19)).unwrap(), "/Project+/pf/fighter/mario/FitMario$E001E013.pac");
    }

    fn library_skin(sha256: &str, verdict: &str) -> OnlineSkin {
        let skin = serde_json::from_value(serde_json::json!({
            "sha256": sha256, "size": 1000, "build": "pplus", "fighter": 0, "kind": 0, "baseSlot": 2,
            "slot": 20, "fileNo": 50, "enabled": true, "name": "x", "source": { "kind": "file" }, "addedAt": 1,
            "checks": { "bones": "same", "unpacked": 2000, "fits": true, "verdict": verdict }
        }))
        .unwrap();
        OnlineSkin { skin, fitted: None }
    }

    #[test]
    fn every_slot_is_told_and_the_safe_ones_get_a_file_within_the_room() {
        let dir = temp_dir("play-files");
        let shas = ["1".repeat(64), "2".repeat(64), "3".repeat(64)];
        let placement = |sha: &str, slot| Placement { sha256: sha.into(), kind: 0, slot, base_slot: 2, base_no: 2, file_no: 50, colour: 0 };
        let placed = vec![
            (placement(&shas[0], 20), library_skin(&shas[0], "safe")),
            (placement(&shas[1], 21), library_skin(&shas[1], "offlineOnly")),
            (placement(&shas[2], 22), library_skin(&shas[2], "safe")),
        ];
        let costume = |s: &str| dir.join(format!("{s}.pac"));
        let pictures = |s: &str| dir.join("pictures").join(format!("{s}.brres"));
        // Only the first has a pictures file.
        crate::online::pictures::write(&dir.join("pictures"), &shas[0], b"bres").unwrap();
        let p = plan("/Project+", &placed, &[], &costume, &pictures, 2000);
        let paths: Vec<&str> = p.virtual_files.iter().map(|v| v.path.as_str()).collect();
        assert_eq!(paths, ["/Project+/pf/fighter/mario/FitMario$E001E014.pac", "/Project+/pf/fighter/mario/FitMario$E001E016.pac"]);
        assert_eq!(p.virtual_files[0].host, costume(&shas[0]));
        let ids = |sha: &str| sha[..12].to_string();
        let slot = |slot: u32, online, pictures| OwnSlot { kind: 0, slot, base_slot: 2, online, ids: ids(&shas[slot as usize - 20]), pictures };
        assert_eq!(p.own, [slot(20, true, Some(pictures(&shas[0]))), slot(21, false, None), slot(22, true, None)]);
        // Room for one file: the other slot is still told, and plays its stock costume online.
        let p = plan("/Project+", &placed, &[], &costume, &pictures, 1999);
        assert_eq!(p.virtual_files.len(), 1);
        assert_eq!(p.own[2], slot(22, false, None));
        // One in the place of costumes 4 and 5: a file under a slot number no CSS slot has, while there is room.
        let replaced = [(library_skin(&shas[2], "safe"), vec![4, 5])];
        let p = plan("/Project+", &placed[..1], &replaced, &costume, &pictures, 2000);
        assert_eq!(p.virtual_files[1].path, "/Project+/pf/fighter/mario/FitMario$E001E080.pac");
        assert_eq!(p.replaced, [ReplacedSlot { kind: 0, slot: 0x80, costumes: vec![4, 5], base_slot: None, ids: ids(&shas[2]), pictures: None }]);
        assert!(plan("/Project+", &placed[..1], &replaced, &costume, &pictures, 1999).replaced.is_empty());
        // What the player wants the others to see; one of the costumes it is in the place of needs no word.
        let seen_as = |f| {
            let mut of = library_skin(&shas[2], "safe");
            of.skin.fallback = Some(f);
            of
        };
        let base = |f| {
            let p = plan("/Project+", &[(placement(&shas[2], 20), seen_as(f))], &[(seen_as(f), vec![4, 5])], &costume, &pictures, 2000);
            (p.own[0].base_slot, p.replaced[0].base_slot)
        };
        assert_eq!((base(7), base(4)), ((7, Some(7)), (4, None)));
        // One fitted to that costume is in the overlay itself, by its own size, and known by its own hash.
        let fitted = |size: usize| [(placement(&shas[2], 20), OnlineSkin { fitted: Some(vec![7; size]), ..seen_as(7) })];
        let p = plan("/Project+", &fitted(2000), &[], &costume, &pictures, 2000);
        assert!(p.virtual_files.is_empty() && p.files[0].path.ends_with("FitMario$E001E014.pac") && p.files[0].data == [7; 2000]);
        assert_eq!((p.own[0].online, p.own[0].ids.as_str()), (true, &sha256_hex(&[7; 2000])[..12]));
        assert!(!plan("/Project+", &fitted(2001), &[], &costume, &pictures, 2000).own[0].online);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
