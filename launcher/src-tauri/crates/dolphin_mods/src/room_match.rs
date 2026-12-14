//! Which of the player's games plays a room, part by part (docs/design/brawl-mods.md §6.5). A room shows its disc's
//! hash and its SD card's: a different disc keeps the player out (a disc cannot be sent), a different SD card does
//! not (Dolphin gets the host's before the join, with the player's consent). A room from an older launcher has no
//! parts: then only a game with its exact build hash plays it. A room of the disc alone (no launcher, no card) is
//! played with the disc of any of the player's games on it (`disc_only`).
//!
//! The port of `mods/room_match.ts`. The builds in a `RoomMatch` are references into the list given (the original's
//! are the same objects).

use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_DISC;
use serde::Serialize;

use crate::types::{ModBuild, ModRoomBuild};

/// How one part of the player's game compares with the room's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PartMatch {
    /// The same.
    Same,
    /// Different, and fixable: an SD card is synced before the join.
    Differs,
    /// Different, and the room cannot be joined with it (the disc; a card on one side only).
    Wrong,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMatch<'a> {
    /// The player's game that plays the room (or the closest: the one to fix), if any.
    pub build: Option<&'a ModBuild>,
    /// The room can be joined with `build` (an SD card that differs is synced first).
    pub joinable: bool,
    pub disc: PartMatch,
    /// None: the room's game has no SD card, nor has `build`.
    pub sd: Option<PartMatch>,
    /// The room says its parts (a launcher from before them does not).
    pub has_parts: bool,
    /// The room plays the disc alone, and the player has it only in `build`, with a launcher or an SD card: joined
    /// with that disc alone (the launcher adds it as its own game, `ModsManager`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disc_only: Option<bool>,
    /// The player's games that can join the room, `build` first: every game on its disc with a card as the room's
    /// (the room list's "Joins with" menu: the player picks which Brawl mod joins).
    pub choices: Vec<&'a ModBuild>,
    /// `build` is surely the room's game: the player picked it, or it is the room's mod (the same launcher) or has
    /// the room's card, or it is the only one. Otherwise Join asks first.
    pub sure: bool,
}

/// The build hash of a disc played alone, no launcher and no SD card (`combineBuildHash`), by the disc's part: the
/// main process's, for a room to tell it plays the plain disc.
pub type DiscAloneHash<'f> = &'f dyn Fn(&str) -> Option<String>;

fn truthy(s: Option<&str>) -> bool {
    s.is_some_and(|s| !s.is_empty())
}

fn has_sd(b: &ModBuild) -> bool {
    truthy(b.sd_path.as_deref())
}

fn hash_is(b: &ModBuild, hash: &str) -> bool {
    b.hash.as_deref() == Some(hash)
}

fn parts_disc(b: &ModBuild) -> Option<&str> {
    b.parts.as_ref().and_then(Option::as_ref).map(|p| p.disc.as_str())
}

/// `b.sdPath ? b.parts?.sdCard ?? null : null`.
fn card_of(b: &ModBuild) -> Option<&str> {
    if !has_sd(b) {
        return None;
    }
    b.parts.as_ref().and_then(Option::as_ref).and_then(|p| p.sd_card.as_ref()).and_then(Option::as_deref)
}

fn built_in(b: &ModBuild) -> bool {
    b.built_in == Some(true)
}

/// The player's own games first, Brawl Online's (`builtIn`) after.
fn own_first<'a>(builds: Vec<&'a ModBuild>) -> Vec<&'a ModBuild> {
    let (mut own, ours): (Vec<_>, Vec<_>) = builds.into_iter().partition(|b| !built_in(b));
    own.extend(ours);
    own
}

/// The player's game for a room: the one they picked for the room's mod (`chosen_id`), else the same disc with the
/// room's card, then the exact build, then the same disc with a card that differs, then the same disc at all, then
/// the same game (another revision, another dump: the one to fix).
pub fn match_room<'a>(room: &ModRoomBuild, builds: &'a [ModBuild], disc_alone: Option<DiscAloneHash<'_>>, chosen_id: Option<&str>) -> RoomMatch<'a> {
    let exact = builds.iter().find(|b| hash_is(b, &room.hash));
    let room_disc = match room.disc.as_deref() {
        Some(d) if !d.is_empty() => d,
        _ => {
            return RoomMatch {
                build: exact,
                joinable: exact.is_some(),
                disc: if exact.is_some() { PartMatch::Same } else { PartMatch::Wrong },
                sd: None,
                has_parts: false,
                disc_only: None,
                choices: exact.into_iter().collect(),
                sure: true,
            };
        }
    };
    let room_card = truthy(room.sd.as_deref());
    let room_sd = room.sd.as_deref().unwrap_or("");
    let has_room_card = |b: &ModBuild| room_card && card_of(b) == Some(room_sd);
    // Brawl Online's own P+ (`builtIn`, every player has it) after the player's own games: a REX room plays their
    // REX with its card's few differences, not P+ with all of REX's.
    let same_disc = own_first(builds.iter().filter(|b| parts_disc(b) == Some(room_disc)).collect());
    // The exact build (its launcher too) before any other game on the disc with a card: that one can be another
    // release of the mod, its whole card to download (bug #28).
    let best = same_disc
        .iter()
        .find(|b| has_room_card(b))
        .or_else(|| same_disc.iter().find(|b| hash_is(b, &room.hash)))
        .or_else(|| same_disc.iter().find(|b| room_card == has_sd(b)))
        .or_else(|| same_disc.first())
        .copied();
    let sd_of = |b: &ModBuild| -> Option<PartMatch> {
        let card = has_sd(b);
        if room_card && card {
            return Some(if card_of(b) == Some(room_sd) { PartMatch::Same } else { PartMatch::Differs });
        }
        (room_card != card).then_some(PartMatch::Wrong)
    };
    let chosen = match chosen_id {
        Some(id) if !id.is_empty() => same_disc.iter().find(|b| b.id == id && sd_of(b) != Some(PartMatch::Wrong)).copied(),
        _ => None,
    };
    // A room of the plain disc, and the player's games on it all have a card or a launcher (Brawl Online's P+ is on
    // every player's Brawl disc): its disc alone plays the room, no card to turn off by hand.
    if let Some(best) = best {
        if chosen.is_none() && !room_card && !hash_is(best, &room.hash) && disc_alone.and_then(|f| f(room_disc)).as_deref() == Some(room.hash.as_str()) {
            return RoomMatch {
                build: Some(best),
                joinable: true,
                disc: PartMatch::Same,
                sd: None,
                has_parts: true,
                disc_only: Some(true),
                choices: Vec::new(),
                sure: true,
            };
        }
    }
    if let Some(pick) = chosen.or(best) {
        let sd = sd_of(pick);
        // The others that can join it: the room's mod, then its card, then the rest (P+ last).
        let rank = |b: &ModBuild| if hash_is(b, &room.hash) { 0 } else if has_room_card(b) { 1 } else { 2 };
        let mut others: Vec<&ModBuild> = same_disc.iter().copied().filter(|b| !std::ptr::eq(*b, pick) && sd_of(b) != Some(PartMatch::Wrong)).collect();
        others.sort_by_key(|b| rank(b));
        let choices: Vec<&ModBuild> = if sd == Some(PartMatch::Wrong) { Vec::new() } else { std::iter::once(pick).chain(others).collect() };
        let sure = chosen.is_some() || hash_is(pick, &room.hash) || has_room_card(pick) || choices.len() <= 1;
        return RoomMatch { build: Some(pick), joinable: sd != Some(PartMatch::Wrong), disc: PartMatch::Same, sd, has_parts: true, disc_only: None, choices, sure };
    }
    // No game on that disc: the closest one is the one to fix (the exact build, then the same game ID with an SD
    // card as the room's: a REX room shows the player's REX, not their plain Brawl disc as "add an SD card").
    let game_id = room.disc_label.as_deref().map(|l| l.split(' ').next().unwrap_or(""));
    let of_game: Vec<&ModBuild> = match game_id {
        Some(id) if !id.is_empty() => builds.iter().filter(|b| b.game_id.as_ref().and_then(Option::as_deref) == Some(id)).collect(),
        _ => Vec::new(),
    };
    let same_game = own_first(of_game);
    let near = exact.or_else(|| same_game.iter().find(|b| room_card == has_sd(b)).copied()).or_else(|| same_game.first().copied());
    let mut sd = None;
    if let Some(near) = near {
        if room_card && has_sd(near) {
            sd = Some(if card_of(near) == Some(room_sd) { PartMatch::Same } else { PartMatch::Differs });
        } else if room_card != has_sd(near) {
            sd = Some(PartMatch::Wrong);
        }
    }
    RoomMatch { build: near, joinable: false, disc: PartMatch::Wrong, sd, has_parts: true, disc_only: None, choices: Vec::new(), sure: true }
}

/// "SMNE01 Rev 2": what a disc is, as rooms name it. NTSC-U Brawl's Rev 1 and Rev 2 are one disc in rooms
/// (`disc_info` disc_identity): "RSBE01".
pub fn disc_label(build: &ModBuild) -> String {
    let game_id = match build.game_id.as_ref().and_then(Option::as_deref) {
        Some(g) if !g.is_empty() => g,
        _ => return String::new(),
    };
    if parts_disc(build) == Some(BRAWL_NTSC_U_DISC) {
        return game_id.to_owned();
    }
    format!("{game_id} Rev {}", build.revision.flatten().unwrap_or(0))
}
