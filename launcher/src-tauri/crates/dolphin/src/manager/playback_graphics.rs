//! The playback Dolphin's picture (replays, highlights, spectating): as Play's. It has its own User
//! folder (`<userData>/playback/User`), whose GFX.ini starts empty, so a player who plays at 4K with
//! anti-aliasing watched their replays at 1x without (bug report #1149). Now each group of settings
//! below that Replay Dolphin's own GFX.ini doesn't set is the netplay Dolphin's. They are command-line
//! settings, as Play's textures are (playback_textures.rs), never written to an ini: what the player
//! picks in Settings > Replays > Replay Dolphin > Configure is written there, and stays.

use ppo_brawlback::ini_text::read_ini_value;

/// `[section] keys` of GFX.ini. A group goes together: its settings mean something only with each other,
/// so one of them set in the playback Dolphin leaves the whole group to it.
const GROUPS: &[(&str, &[&str])] = &[
    ("Settings", &["InternalResolution"]),
    ("Settings", &["MSAA", "SSAA"]),
    ("Enhancements", &["MaxAnisotropy", "ForceTextureFiltering"]),
    ("Enhancements", &["OutputResampling", "OutputResamplingSharpness"]),
    ("Enhancements", &["ForceTrueColor"]),
    ("Enhancements", &["DisableCopyFilter"]),
    ("Enhancements", &["ArbitraryMipmapDetection", "ArbitraryMipmapDetectionThreshold"]),
];

/// A number or a switch, as Dolphin writes these settings ("6", "0x00000004", "True", "14.0").
fn is_plain(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// The `-C` settings that give the playback Dolphin the netplay Dolphin's picture, from the text of each
/// one's GFX.ini.
pub(crate) fn play_picture_args(netplay_gfx: &str, playback_gfx: &str) -> Vec<String> {
    let mut args = Vec::new();
    for (section, keys) in GROUPS {
        if keys.iter().any(|key| read_ini_value(playback_gfx, section, key).is_some()) {
            continue;
        }
        for key in *keys {
            if let Some(value) = read_ini_value(netplay_gfx, section, key).filter(|v| is_plain(v)) {
                args.extend(["-C".to_owned(), format!("Graphics.{section}.{key}={value}")]);
            }
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The GFX.ini of bug report #1149's netplay Dolphin.
    const PLAY: &str = "[Enhancements]\r\nPostProcessingShader = \r\n[Hardware]\r\nVSync = True\r\n[Settings]\r\nInternalResolution = 6\r\nMSAA = 0x00000004\r\nSSAA = False\r\nHiresTextures = True\r\n";

    fn values(args: &[String]) -> Vec<&str> {
        assert!(args.chunks(2).all(|c| c.len() == 2 && c[0] == "-C"));
        args.chunks(2).map(|c| c[1].as_str()).collect()
    }

    #[test]
    fn replays_have_plays_picture_when_replay_dolphin_sets_none() {
        let args = play_picture_args(PLAY, "");
        assert_eq!(values(&args), ["Graphics.Settings.InternalResolution=6", "Graphics.Settings.MSAA=0x00000004", "Graphics.Settings.SSAA=False"]);
    }

    #[test]
    fn what_the_player_set_in_replay_dolphin_stays() {
        let args = play_picture_args(PLAY, "[Settings]\nInternalResolution = 2\n");
        assert_eq!(values(&args), ["Graphics.Settings.MSAA=0x00000004", "Graphics.Settings.SSAA=False"]);
        // (Its own MSAA with Play's SSAA would be neither's anti-aliasing.)
        let args = play_picture_args(PLAY, "[Settings]\nMSAA = 0x00000002\n");
        assert_eq!(values(&args), ["Graphics.Settings.InternalResolution=6"]);
    }

    #[test]
    fn plays_defaults_and_a_shared_user_folder_add_nothing() {
        assert!(play_picture_args("", "").is_empty());
        assert!(play_picture_args("[Settings]\nInternalResolution = \n", "").is_empty());
        assert!(play_picture_args(PLAY, PLAY).is_empty());
    }
}
