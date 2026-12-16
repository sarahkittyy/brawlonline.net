//! Play's search on Home > Other Games (docs/design/play-anything.md section 5): rooms for two,
//! joined only by a game on the very same release, and two searches waiting alone in their own
//! rooms of it made one. The manager uses it for the room's slots, and the page has the same rules
//! (launcher/src/dolphin/mods/search_room.ts) for which room a search joins.

use std::cmp::Ordering;

use ppo_common::js::compare;
use serde::{Deserialize, Serialize};

use crate::types::{ModRoom, ModRoomBuild};

/// What a search matches rooms on: the build hash (disc, launcher, card or none) and the card's
/// root ("" for none).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchIdentity {
    pub hash: String,
    pub sd: String,
}

/// Whether a room plays exactly this game: the same build and the same card, so the same release
/// of a mod. A room from a launcher that does not say its parts is never sure to be.
pub fn room_is_exact(room: &ModRoomBuild, id: &SearchIdentity) -> bool {
    room.disc.as_deref().is_some_and(|d| !d.is_empty()) && room.sd.is_some() && room.hash == id.hash && room.sd.as_deref() == Some(id.sd.as_str())
}

/// A search's own room is for two: the slots its host closes once the room is open. One seat
/// stays beside the host's, the one a player already has or else the first free one; every other
/// free slot is closed. None for a room this player does not host.
pub fn search_room_slots_to_close(room: &ModRoom) -> Vec<i64> {
    if room.you != room.host {
        return Vec::new();
    }
    let others: Vec<_> = room.slots.iter().filter(|s| s.slot != room.host).collect();
    let mut free: Vec<i64> = others.iter().filter(|s| s.open && s.player.is_none()).map(|s| s.slot).collect();
    free.sort();
    if others.iter().any(|s| s.player.is_some()) {
        free
    } else {
        free.into_iter().skip(1).collect()
    }
}

/// A public room as a search sees it (`build` is `Pick<ModRoomBuild, "hash" | "disc" | "sd">`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchRoom {
    pub code: String,
    pub build: ModRoomBuild,
    #[serde(with = "crate::serde_js::number")]
    pub players: f64,
    #[serde(with = "crate::serde_js::number")]
    pub open: f64,
}

/// A room a search waits in alone: one player, room for one more, and two slots (the ones Play's
/// rooms have).
pub fn is_lone_search_room(players: f64, open: f64) -> bool {
    players == 1.0 && open == 2.0
}

/// The room a search waiting alone in its own room moves to (two searches alone in rooms of the
/// very same game become one room): another search's room of exactly its game where its player
/// waits alone. Of two such rooms the one with the later code moves to the other, so the two never
/// cross. Null when this room stays (it is not alone, its slots are not closed yet, or there is no
/// such room).
pub fn search_move_target<'a>(own: &SearchRoom, rooms: &'a [SearchRoom]) -> Option<&'a SearchRoom> {
    if !is_lone_search_room(own.players, own.open) || !own.build.disc.as_deref().is_some_and(|d| !d.is_empty()) {
        return None;
    }
    let sd = own.build.sd.as_ref()?;
    let id = SearchIdentity { hash: own.build.hash.clone(), sd: sd.clone() };
    let mut targets: Vec<&SearchRoom> = rooms
        .iter()
        .filter(|r| r.code != own.code && compare(&r.code, &own.code) == Ordering::Less && is_lone_search_room(r.players, r.open) && room_is_exact(&r.build, &id))
        .collect();
    targets.sort_by(|a, b| compare(&a.code, &b.code));
    targets.first().copied()
}
