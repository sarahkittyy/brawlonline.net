//! The Skins tab (docs/design/skins.md): previews of a fighter's costumes rendered by the game
//! itself (a made-up replay the render Dolphin plays with `"preview": true`), a costume file tried
//! in a slot through an SD card overlay (the card is never written), and the Project+ HD textures.

pub mod card_overlay;
pub mod costume_slots;
pub mod hd_textures;
pub mod ipc;
pub mod preview_replay;
pub mod preview_service;
pub mod setup;
pub mod sync;
pub mod types;
