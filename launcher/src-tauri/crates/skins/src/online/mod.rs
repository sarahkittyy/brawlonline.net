//! The player's own skins in online matches (docs/design/skins-library.md §8): they show on this
//! player's machine alone, on their own port; every other machine plays the stock costume the skin
//! stands in for, and the match is the same on all of them.
//!
//! - [`play_files`]: the files Play's card gets for them (overlay v2's virtual files, marker names).
//! - [`online_files`]: `Online/skins.json` (launcher -> game).
//! - [`pictures`]: a skin's pictures file for the match (battle portrait, stock icon).

pub mod online_files;
pub mod pictures;
pub mod play_files;

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppo-skins-online-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ppo_common::fs_stat::create_dir_all(&dir).unwrap();
        dir
    }
}
