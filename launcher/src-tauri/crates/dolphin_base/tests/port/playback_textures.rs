//! playback_textures.test.ts

use crate::support::{write, TempDir};
use futures::future::BoxFuture;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::playback_textures::{find_playback_textures, GfxTextureSettings, PlaybackTextures};

/// mods/mod_textures.ts `readGfxSwitch`, which the original imports (the mods crate's in the launcher).
struct GfxIni;

fn read_gfx_switch(user_folder: &str, key: &str) -> Option<bool> {
    let ini = std::fs::read_to_string(node_path::join(&[user_folder, "Config", "GFX.ini"])).unwrap_or_default();
    let mut section = String::new();
    for raw in ini.split('\n') {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            section = line[1..line.len() - 1].to_string();
            continue;
        }
        let name: String = line.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let Some(rest) = line[name.len()..].trim_start().strip_prefix('=') else {
            continue;
        };
        let value = rest.trim_start().split_whitespace().next().unwrap_or_default();
        if section == "Settings" && !name.is_empty() && !value.is_empty() && name.eq_ignore_ascii_case(key) {
            return Some(!value.eq_ignore_ascii_case("false") && value != "0");
        }
    }
    None
}

impl GfxTextureSettings for GfxIni {
    fn read_hires_textures_setting<'a>(&'a self, user_folder: &'a str) -> BoxFuture<'a, Option<bool>> {
        Box::pin(async move { read_gfx_switch(user_folder, "HiresTextures") })
    }

    fn read_cache_hires_textures_setting<'a>(&'a self, user_folder: &'a str) -> BoxFuture<'a, Option<bool>> {
        Box::pin(async move { read_gfx_switch(user_folder, "CacheHiresTextures") })
    }
}

struct Fixture {
    root: TempDir,
    netplay_user: String,
    playback_user: String,
}

impl Fixture {
    fn new() -> Self {
        let root = TempDir::new("playback-textures-");
        let netplay_user = root.join(&["netplay", "User"]);
        let playback_user = root.join(&["playback", "User"]);
        std::fs::create_dir_all(node_path::join(&[&netplay_user, "Load", "Textures"])).unwrap();
        std::fs::create_dir_all(node_path::join(&[&playback_user, "Load", "Textures"])).unwrap();
        Self { root, netplay_user, playback_user }
    }

    fn put(&self, rel: &str, data: &str) -> String {
        let p = self.root.join(&[rel]);
        std::fs::create_dir_all(node_path::dirname(&p)).unwrap();
        write(&p, data);
        p
    }

    async fn find(&self) -> Option<PlaybackTextures> {
        find_playback_textures(&self.netplay_user, &self.playback_user, &GfxIni).await
    }
}

// describe("findPlaybackTextures")

#[tokio::test]
async fn shares_the_netplay_user_folders_load_when_play_has_custom_textures_on() {
    let f = Fixture::new();
    f.put("netplay/User/Load/Textures/RSBE01/tex.png", "x");
    f.put("netplay/User/Config/GFX.ini", "[Hardware]\r\nVSync = False\r\n[Settings]\r\nHiresTextures = True\r\n");
    assert_eq!(
        f.find().await,
        Some(PlaybackTextures { load_path: node_path::join(&[&f.netplay_user, "Load"]), prefetch: None })
    );
}

#[tokio::test]
async fn leaves_plays_setting_alone_when_it_is_off_or_unset_dolphins_default_is_off() {
    let f = Fixture::new();
    f.put("netplay/User/Load/Textures/RSBE01/tex.png", "x");
    assert_eq!(f.find().await, None);
    f.put("netplay/User/Config/GFX.ini", "[Settings]\nHiresTextures = False\n");
    assert_eq!(f.find().await, None);
    f.put("netplay/User/Config/GFX.ini", "[Enhancements]\nHiresTextures = True\n");
    assert_eq!(f.find().await, None);
}

#[tokio::test]
async fn doesnt_prefetch_the_pack_when_play_doesnt_dolphins_default_is_on() {
    let f = Fixture::new();
    let load_path = node_path::join(&[&f.netplay_user, "Load"]);
    f.put("netplay/User/Config/GFX.ini", "[Settings]\nHiresTextures = True\nCacheHiresTextures = False\n");
    assert_eq!(f.find().await, Some(PlaybackTextures { load_path: load_path.clone(), prefetch: Some(false) }));
    f.put("netplay/User/Config/GFX.ini", "[Settings]\nCacheHiresTextures = True\nHiresTextures = True\n");
    assert_eq!(f.find().await, Some(PlaybackTextures { load_path, prefetch: None }));
}

#[tokio::test]
async fn keeps_textures_a_player_put_in_the_playback_user_folder_itself() {
    let f = Fixture::new();
    f.put("netplay/User/Config/GFX.ini", "[Settings]\nHiresTextures = True\n");
    f.put("playback/User/Load/Textures/RSBE01/tex.png", "x");
    assert_eq!(f.find().await, None);
}

#[tokio::test]
async fn never_passes_a_user_folder_its_own_load() {
    let f = Fixture::new();
    f.put("netplay/User/Config/GFX.ini", "[Settings]\nHiresTextures = True\n");
    assert_eq!(find_playback_textures(&f.netplay_user, &f.netplay_user, &GfxIni).await, None);
}
