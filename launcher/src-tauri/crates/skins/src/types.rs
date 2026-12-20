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
    /// Made ahead while the tab is open (the video's bytes are not sent back); gives way to the
    /// player's own requests.
    #[serde(default)]
    pub prefetch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HdTexturesState {
    pub installed: bool,
    /// Dolphin's custom textures are on (they show in game).
    pub enabled: bool,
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
