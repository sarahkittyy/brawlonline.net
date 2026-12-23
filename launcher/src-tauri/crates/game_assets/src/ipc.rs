//! The channels between the page and the module (launcher/src/game_assets/ipc.ts), and what each
//! takes and answers. The handlers are in setup.rs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::GameAssetsState;

// Handlers

/// `{}` → `{ state }`
pub const GET_GAME_ASSETS_STATE: &str = "gameAssets_getState";
/// `{}` → `{ state }`
pub const EXTRACT_GAME_ASSETS: &str = "gameAssets_extract";
/// `{ game }` → `{ stages }`
///
/// A plugin game's stage select icons (common/game_stages.ts), from the player's card of it: files in the asset
/// cache by stage id; null without a card of that game or a table of its stages. Project+'s are the manifest's.
pub const GET_GAME_STAGE_ICONS: &str = "gameAssets_getGameStageIcons";

/// `{ game }` → `{ characters }`
///
/// A BrawlEx mod's character portraits and names from the player's card of it, by `gmCharacterKind`:
/// `{ file, name? }`; null without a card of that game.
pub const GET_GAME_CHARACTER_ICONS: &str = "gameAssets_getGameCharacterIcons";

// Events

/// `{ state }`
pub const GAME_ASSETS_STATE_CHANGED_EVENT: &str = "gameAssets_stateChanged";

/// `{ state: GameAssetsState }`: the two state endpoints' answer and the event's payload.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateAnswer {
    pub state: GameAssetsState,
}

/// `{ game: string }`. What the page sent as `game` is kept as it came: one that is no text has no
/// stage icons.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GetGameStageIcons {
    #[serde(default)]
    pub game: Value,
}

/// `{ stages: Record<string, string> | null }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameStageIconsAnswer {
    pub stages: Value,
}
