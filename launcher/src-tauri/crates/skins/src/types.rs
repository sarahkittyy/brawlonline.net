//! What the page sends and gets (launcher/src/skins/types.ts).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinPreviewRequest {
    /// gmCharacterKind.
    pub kind: u32,
    /// The CSS costume (Masquerade's slot).
    pub slot: u32,
    /// A costume file (.pac) to show in that slot instead of the card's (a skin being tried).
    #[serde(default)]
    pub file: Option<String>,
}

/// A game's HD textures (hd_textures.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HdTexturesState {
    /// The game (`BuildCard::id`), and its name.
    pub build: String,
    pub game: String,
    pub installed: bool,
    /// The pack is on, and Dolphin's custom textures are (it shows in game).
    pub enabled: bool,
    /// The bytes it takes, or will once installed.
    pub size: u64,
    pub progress: HdTexturesProgress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HdTexturesPhase {
    Idle,
    Installing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HdTexturesProgress {
    pub state: HdTexturesPhase,
    pub current: u64,
    pub total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl HdTexturesProgress {
    pub fn idle() -> Self {
        HdTexturesProgress { state: HdTexturesPhase::Idle, current: 0, total: 0, error: None }
    }
}
