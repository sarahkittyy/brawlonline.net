//! What a profile holds: the choices of each part of the Skins page.

use ppo_music::library::Library as Songs;
use ppo_music::setup::choices::MusicChoices;
use ppo_skins::library::choices::SkinChoice;
use ppo_skins::library::PPLUS;
use ppo_skins::texture_packs::PackId;
use ppo_stages::library::choices::StageChoices;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub skins: Vec<SkinChoice>,
    /// The texture packs that are on.
    pub textures: Vec<PackId>,
    pub stages: StageChoices,
    pub music: MusicChoices,
}

/// What is on in a profile, for the page: of what is still in the libraries.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct On {
    /// By their sha256.
    pub skins: Vec<String>,
    /// `<folder>/<name>`.
    pub textures: Vec<String>,
    pub stages: Vec<String>,
    /// The player's songs that play somewhere, by their ids.
    pub songs: Vec<String>,
}

/// What there is, to leave out of [`On`] what is gone.
pub struct There<'a> {
    pub skins: &'a BTreeSet<String>,
    pub textures: &'a BTreeSet<PackId>,
    pub stages: &'a BTreeSet<String>,
    pub songs: &'a Songs,
}

impl Choices {
    /// `build`: only what is on in that one.
    pub fn on(&self, there: &There, build: Option<&str>) -> On {
        let skin = |c: &&SkinChoice| match build {
            Some(PPLUS) => c.enabled,
            Some(b) => c.replaces.contains_key(b),
            None => c.on(),
        };
        let of = |b: &String| build.is_none_or(|w| w == b);
        let stages: BTreeSet<&String> = self.stages.on.iter().filter(|(b, _)| of(b)).flat_map(|(_, on)| on.values()).collect();
        let mut songs: BTreeSet<String> = self.music.games.iter().filter(|(b, _)| of(b)).flat_map(|(_, m)| m.songs(there.songs)).collect();
        songs.retain(|id| !self.music.songs_off.contains(id));
        On {
            skins: self.skins.iter().filter(skin).map(|c| c.sha256.clone()).filter(|s| there.skins.contains(s)).collect(),
            textures: self.textures.iter().filter(|p| there.textures.contains(p)).map(|p| format!("{}/{}", p.folder, p.name)).collect(),
            stages: stages.into_iter().filter(|s| there.stages.contains(*s)).cloned().collect(),
            songs: songs.into_iter().collect(),
        }
    }
}
