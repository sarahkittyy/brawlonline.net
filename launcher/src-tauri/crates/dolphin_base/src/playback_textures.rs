//! launcher/src/dolphin/playback_textures.ts
//!
//! Custom textures in the playback Dolphin (replays, highlights, spectating, renders). It has its
//! own User folder (`<userData>/playback/User`, render: `<userData>/render/User`), so it read HD
//! textures only from that folder's `Load/Textures`, which starts empty, with Graphics' custom
//! textures off by default: a player's texture pack showed in their games and never in their
//! replays. Now, when the netplay Dolphin has custom textures on, the playback Dolphin reads the
//! netplay User folder's `Load` (`General.LoadPath`) with custom textures on: the same pack the
//! game was played with. Both are command-line settings (netplay_args.rs), never written to an ini.

use crate::node_path;
use futures::future::BoxFuture;

/// `loadPath`: the netplay User folder's `Load`. `prefetch` false: Play has Prefetch Custom Textures
/// off, so playback doesn't load the whole pack into memory at boot either (its own default is on).
/// (`prefetch` is only ever `Some(false)` or `None`.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackTextures {
    pub load_path: String,
    pub prefetch: Option<bool>,
}

/// mods/mod_textures.ts `readHiresTexturesSetting` and `readCacheHiresTexturesSetting`, which
/// `findPlaybackTextures` imports: given by the mods crate (PORT_NOTES.md, "Needs from others").
pub trait GfxTextureSettings: Send + Sync {
    /// `[Settings] HiresTextures` in the GFX.ini of the User folder `user_folder`: true or false as
    /// written there, or `None` when it isn't.
    fn read_hires_textures_setting<'a>(&'a self, user_folder: &'a str) -> BoxFuture<'a, Option<bool>>;
    /// `[Settings] CacheHiresTextures`, or `None` when it isn't written.
    fn read_cache_hires_textures_setting<'a>(&'a self, user_folder: &'a str) -> BoxFuture<'a, Option<bool>>;
}

async fn has_entries(dir: &str) -> bool {
    match tokio::fs::read_dir(dir).await {
        Ok(mut entries) => matches!(entries.next_entry().await, Ok(Some(_))),
        Err(_) => false,
    }
}

/// The netplay User folder's `Load` when the netplay Dolphin has custom textures on (its GFX.ini;
/// Dolphin's default is off), else `None`. Also `None` when the playback User folder has textures of
/// its own in its `Load/Textures` (a player who set up the playback Dolphin by hand keeps it) or is
/// the netplay one (it reads that `Load` anyway).
pub async fn find_playback_textures(
    netplay_user_folder: &str,
    playback_user_folder: &str,
    settings: &dyn GfxTextureSettings,
) -> Option<PlaybackTextures> {
    let netplay_user = node_path::resolve(&[netplay_user_folder]);
    let playback_user = node_path::resolve(&[playback_user_folder]);
    if node_path::relative(&netplay_user, &playback_user).is_empty() {
        return None;
    }
    if settings.read_hires_textures_setting(&netplay_user).await != Some(true) {
        return None;
    }
    if has_entries(&node_path::join(&[&playback_user, "Load", "Textures"])).await {
        return None;
    }
    let load_path = node_path::join(&[&netplay_user, "Load"]);
    let prefetch = if settings.read_cache_hires_textures_setting(&netplay_user).await == Some(false) { Some(false) } else { None };
    Some(PlaybackTextures { load_path, prefetch })
}
