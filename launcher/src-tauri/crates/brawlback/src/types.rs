//! Brawlback crossplay (docs/design/brawlback-crossplay.md): the launcher signs in to Brawlback's
//! matchmaking with the player's Brawlback account, downloads Brawlback's own Dolphin as an add-on,
//! and searches there while the game searches Unranked in ours. The first match found cancels the
//! other search. A Brawlback match is played in Brawlback's Dolphin, on Project+'s unchanged card.
//!
//! The port of `types.ts` (the state the page gets is completed with the manager's port).

use serde::{Deserialize, Serialize};

pub const BRAWLBACK_NAME: &str = "Brawlback";
pub const BRAWLBACK_SITE_URL: &str = "https://brawlback.gg";

/// The delay, buffer frames and maximum ping of Brawlback's matches (Settings `brawlbackDelay`, `brawlbackBuffer`,
/// `brawlbackMaxPing`), with the choices Brawlback's own client offers (v1.0.2 MainView/shared.tsx: Delay 0-10f,
/// Rollback 1-10f, Maximum ping 75-300 ms, 150 by default). `None` = their Dolphin picks it (from the ping).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrawlbackLatency {
    /// Frames of input delay (the ticket's `input_delay_override`; not part of the session fingerprint).
    pub delay: Option<f64>,
    /// Frames the session may roll back (`rollback_window_override`, proposed to the server, settled per match).
    pub buffer: Option<f64>,
    /// The connection check declines a candidate above this.
    pub max_ping: f64,
}

pub const BRAWLBACK_DELAY_CHOICES: [u32; 11] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
pub const BRAWLBACK_BUFFER_CHOICES: [u32; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
pub const BRAWLBACK_MAX_PING_CHOICES: [u32; 8] = [75, 100, 125, 150, 175, 200, 250, 300];
/// Brawlback's own default for the highest ping a match may have.
pub const BRAWLBACK_DEFAULT_MAX_PING_MS: u32 = 150;
/// Brawlback's releases: its client, its Dolphin and its game configs in one zip per platform.
pub const BRAWLBACK_REPO: &str = "Brawlback-Team/brawlback-client";

/// The player's Brawlback account, as Brawlback's server names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrawlbackAccount {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

/// One download or copy in progress (bytes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrawlbackJob {
    /// dolphin: Brawlback's Dolphin from its release, the first time. update: a newer release of it
    /// over the installed one (looked for before every search, installed by itself). card: Project+'s unchanged SD
    /// card (copied from the one on this PC when that is byte for byte the release's, downloaded otherwise).
    /// disc: reading the Brawl disc image for its MD5.
    /// game: another game's files for a room (vanilla Brawl's SD card, out of Brawlback's release).
    pub kind: JobKind,
    pub phase: JobPhase,
    pub current: f64,
    pub total: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Dolphin,
    Update,
    Card,
    Disc,
    Game,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobPhase {
    Download,
    Unpack,
    Copy,
    Verify,
}

/// Whether the Settings disc plays with Brawlback's players (see types.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrawlbackDiscStatus {
    None,
    Unknown,
    Checking,
    Listed,
    Unlisted,
}

/// Where the link to Brawlback's server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrawlbackConnection {
    Off,
    Connecting,
    Online,
    Retrying,
}

/// The search on Brawlback's side. `checking`: a candidate opponent is being pinged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrawlbackQueue {
    Idle,
    Searching,
    Checking,
}

/// A match's phase (`BrawlbackMatch["phase"]`).
/// closing: our own game is closing first (one controller adapter, one game at a time).
/// starting: Brawlback's Dolphin is starting. connecting / synchronizing: what it reports.
/// playing: the game runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchPhase {
    Closing,
    Starting,
    Connecting,
    Synchronizing,
    Playing,
}

/// A match Brawlback's matchmaking made, played in Brawlback's Dolphin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrawlbackMatch {
    pub id: String,
    /// The other player(s), by their Brawlback display names.
    pub opponents: Vec<String>,
    pub phase: MatchPhase,
}

/// Whether this launcher can play a Brawlback room's game (see types.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrawlbackRoomPlayable {
    #[serde(rename = "yes")]
    Yes,
    #[serde(rename = "setUp")]
    SetUp,
    #[serde(rename = "download")]
    Download,
    #[serde(rename = "no")]
    No,
}

/// What stands between the player and crossplay, first one first (the card's state; see types.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BrawlbackStatus {
    Unsupported,
    SignedOut,
    SigningIn,
    NeedsDolphin,
    NeedsCard,
    NeedsDisc,
    DiscUnlisted,
    Outdated,
    Off,
    Ready,
}
