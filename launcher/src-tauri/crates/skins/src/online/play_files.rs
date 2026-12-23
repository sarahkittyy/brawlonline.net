//! What Play's card gets for the player's own skins online (docs/design/skins-library.md §8): each
//! skin in an extra CSS slot S also has its file under the name the game plugin's tag record gives
//! P+'s loader (skins.cpp), `pf/fighter/<folder>/Fit<Name>$E001E0<SS>.pac` (hex). A skin that may not
//! show online has none: its port plays the stock costume there.
//!
//! They are virtual files of the card overlay (version 2): their bytes come from the library's file
//! when the game reads them. A skin's pictures file ([`super::pictures`]) is not on the card:
//! `Online/skins.json` names it, and Dolphin copies it into the game's memory.

use crate::card_overlay::VirtualFile;
use crate::extra_slots::Placement;
use crate::fighters::by_kind;
use crate::library::LibrarySkin;
use serde::{Deserialize, Serialize};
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
    /// Its pictures file, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<PathBuf>,
}

/// Play's skin files and the slots the game is told about.
#[derive(Debug, Default)]
pub struct PlayFiles {
    pub virtual_files: Vec<VirtualFile>,
    pub own: Vec<OwnSlot>,
}

/// The card files for `placed` (the library's skins in extra CSS slots this start, with their library
/// entries), within `room` bytes of the card. Every slot is told to the game, whose lock-in must carry
/// its base slot; one whose file finds no room, or that may not show online, plays its stock costume
/// there. `costume`, `pictures`: a skin's files by its SHA-256.
pub fn plan(
    root: &str,
    placed: &[(Placement, LibrarySkin)],
    costume: &dyn Fn(&str) -> PathBuf,
    pictures: &dyn Fn(&str) -> PathBuf,
    room: u64,
) -> PlayFiles {
    let mut out = PlayFiles::default();
    let mut used = 0u64;
    for (p, skin) in placed {
        let path = tag_path(root, p.kind, &own_marker(p.slot)).filter(|_| skin.checks.online());
        let size = u32::try_from(skin.size).ok().filter(|_| used + skin.size <= room);
        let online = match (path, size) {
            (Some(path), Some(size)) => {
                used += skin.size;
                out.virtual_files.push(VirtualFile { path, host: costume(&skin.sha256), size });
                true
            }
            _ => false,
        };
        let pictures = Some(pictures(&skin.sha256)).filter(|f: &PathBuf| ppo_common::fs_stat::exists(Path::new(f)));
        out.own.push(OwnSlot { kind: p.kind, slot: p.slot, base_slot: p.base_slot, online, pictures });
    }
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

    fn library_skin(sha256: &str, verdict: &str) -> LibrarySkin {
        serde_json::from_value(serde_json::json!({
            "sha256": sha256, "size": 1000, "build": "pplus", "fighter": 0, "kind": 0, "baseSlot": 2,
            "slot": 20, "fileNo": 50, "enabled": true, "name": "x", "source": { "kind": "file" }, "addedAt": 1,
            "checks": { "bones": "same", "unpacked": 2000, "fits": true, "verdict": verdict }
        }))
        .unwrap()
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
        let p = plan("/Project+", &placed, &costume, &pictures, 2000);
        let paths: Vec<&str> = p.virtual_files.iter().map(|v| v.path.as_str()).collect();
        assert_eq!(paths, ["/Project+/pf/fighter/mario/FitMario$E001E014.pac", "/Project+/pf/fighter/mario/FitMario$E001E016.pac"]);
        assert_eq!(p.virtual_files[0].host, costume(&shas[0]));
        let slot = |slot, online, pictures| OwnSlot { kind: 0, slot, base_slot: 2, online, pictures };
        assert_eq!(p.own, [slot(20, true, Some(pictures(&shas[0]))), slot(21, false, None), slot(22, true, None)]);
        // Room for one file: the other slot is still told, and plays its stock costume online.
        let p = plan("/Project+", &placed, &costume, &pictures, 1999);
        assert_eq!(p.virtual_files.len(), 1);
        assert_eq!(p.own[2], slot(22, false, None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
