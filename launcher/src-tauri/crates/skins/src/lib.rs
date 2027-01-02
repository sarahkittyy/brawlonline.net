//! The Skins tab (docs/design/skins.md): previews of a fighter's costumes rendered by the game
//! itself (a made-up replay the render Dolphin plays with `"preview": true`), a costume file tried
//! in a slot through an SD card overlay (the card is never written), and the Project+ HD textures.

pub mod align;
pub mod alt_memory;
pub mod art;
pub mod art_service;
pub mod bring_in;
pub mod build_online;
pub mod build_pictures;
pub mod brres_edit;
pub mod card_costumes;
pub mod card_list;
pub mod card_overlay;
pub mod card_writes;
pub mod checked;
pub mod costume_check;
pub mod costume_slots;
pub mod extra_slots;
pub mod fighters;
pub mod hd_textures;
pub mod import;
pub mod installs;
pub mod ipc;
pub mod library;
pub mod library_setup;
pub mod listing;
pub mod looked;
pub mod melee;
pub mod nucleus;
pub mod online;
pub mod own_mods;
pub mod pack;
pub mod portraits;
pub mod thumbnail_service;
pub mod thumbnails;
pub mod preview_replay;
pub mod preview_service;
pub mod replace;
pub mod setup;
pub mod sites;
pub mod stock;
pub mod stock_pictures;
pub mod texture_encode;
pub mod texture_packs;
pub mod texture_skins;
pub mod types;
