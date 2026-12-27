//! Other Games: what a
//! mod build is (the hashes of its disc, SD card and codes, which both players' launchers must
//! compute alike), Gecko code files and Dolphin's game ini sections, Wii and GameCube saves, SD
//! card listings, Dolphin's command lines for a room, the mods manager and its endpoints.
//!
//! The page's side of the channels is launcher/src/dolphin/mods/api.ts and ipc.ts. README.md says how
//! the crate is set up, the rules its values follow and the behaviours to know.

pub mod hash;
pub mod serde_js;

pub mod alt_etc;
pub mod build_hash;
pub mod build_hash_text;
pub mod card_codes;
pub mod code_keys;
pub mod code_rules;
pub mod codes;
pub mod controllers;
pub mod costume_files;
pub mod disc_info;
pub mod fighter_relocs;
pub mod folder_import;
pub mod gc_save;
pub mod ipc;
pub mod known_builds;
pub mod mod_textures;
pub mod mods_args;
pub mod mods_manager;
pub mod netplay_menu;
pub mod netplay_stages;
pub mod one_card;
pub mod payload;
pub mod online_release;
pub mod plus_family;
pub mod room_files;
pub mod room_match;
pub mod room_save;
pub mod room_stage;
pub mod save_import;
pub mod sd_hash;
pub mod sd_listing;
pub mod search_room;
pub mod setup;
pub mod stage_substages;
pub mod subspace_saves;
pub mod syringe_boot;
pub mod target_stages;
pub mod template_saves;
pub mod types;
pub mod wad;
