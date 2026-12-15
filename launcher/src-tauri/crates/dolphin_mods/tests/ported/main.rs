//! The cases of `launcher/src/dolphin/mods/*.test.ts`, one module per test file, each test with
//! the original's name in snake_case.

#[path = "../common/mod.rs"]
mod common;

mod build_hash;
mod card_codes;
mod code_keys;
mod codes;
mod controllers;
mod disc_info;
mod fighter_relocs;
mod folder_import;
mod gc_save;
mod mod_textures;
mod mods_args;
mod mods_manager;
mod netplay_menu;
mod netplay_stages;
mod online_release;
mod plus_family;
mod room_files;
mod room_match;
mod room_save;
mod room_stage;
mod save_import;
mod sd_listing;
mod search_room;
mod stage_substages;
mod template_saves;
mod wad;
