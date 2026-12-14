//! Names for common discs and mods (docs/design/brawl-mods.md §4). Only names: an unknown disc or
//! mod plays the same way, under the name the player gave it.
//!
//! Discs by their part in a build (`disc_info.ts` discIdentity: a Wii disc's game data, in any
//! format); mods by the SHA-256 of their launcher file (their SD card is not part of a build: rooms
//! play the host's).
//!
//! The port of `mods/known_builds.ts`.

use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_DISC;

/// `KNOWN_DISCS`, in the object's order.
pub const KNOWN_DISCS: [(&str, &str); 3] = [
    (BRAWL_NTSC_U_DISC, "Super Smash Bros. Brawl (USA)"),
    ("8703334493028a1dbd8a72ce59914b2eed8d2ddd", "New Super Mario Bros. Wii (USA, Rev 2)"),
    ("479693e6d3100011f5941e40afaa6143e8750c1a", "Mario Kart Wii (USA)"),
];

/// The launcher's SHA-256 -> the mod's name.
pub const KNOWN_MODS: [(&str, &str); 3] = [
    // Brawl Minus v5.1.0 (Dolphin), as downloaded: Launcher/Minus Launcher.dol.
    ("aa96c0e3d5589fb09663231a41e6368bc8fd1bab6a7bcdfd44f05e7c0ecc0793", "Brawl Minus 5.1.0"),
    // REX Release 0½ Hotfix 1 (Dolphin), as downloaded: user/Launcher/*.elf.
    ("405d964ad21fdd3b7eaadc3043baae763e64a0ff1fe785155162943a3600df38", "REX 0½ Hotfix 1"),
    ("5a8a5364e60aca38f06846bf1ba38dd68a8b3a54f1a4dd0005a2e62a8bcb9048", "REX 0½ Hotfix 1 (offline launcher)"),
];

fn lookup(table: &[(&str, &'static str)], key: Option<&str>) -> Option<String> {
    let key = key.filter(|k| !k.is_empty())?;
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned())
}

pub fn known_disc_name(disc_sha1: Option<&str>) -> Option<String> {
    lookup(&KNOWN_DISCS, disc_sha1)
}

pub fn known_mod_name(launcher_sha256: Option<&str>) -> Option<String> {
    lookup(&KNOWN_MODS, launcher_sha256)
}
