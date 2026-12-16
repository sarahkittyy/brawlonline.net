//! The Discord activity's channels (launcher/src/social/discord/ipc.ts).

/// Shows the activity on the player's Discord profile (null: none): `{ activity }` → `{ success: true }`
pub const DISCORD_SET_ACTIVITY: &str = "discord_setActivity";
/// What the Dolphins the launcher started show now: `{}` → `{ state: DiscordGameState }`
pub const DISCORD_GAME_STATE: &str = "discord_gameState";
