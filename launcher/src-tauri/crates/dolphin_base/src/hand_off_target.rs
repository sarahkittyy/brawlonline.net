//! launcher/src/dolphin/hand_off_target.ts
//!
//! What the room hand-off (room_handoff.rs) takes instead of a room or connect code to have the game
//! create a room, or go to the Unranked, Ranked or 2v2 character select (Home's Play unranked / Play
//! ranked / Play 2v2), and the room codes' check.

pub const CREATE_ROOM: &str = "create";
pub const QUEUE_UNRANKED: &str = "unranked";
pub const QUEUE_RANKED: &str = "ranked";
/// The 2v2 queue (docs/design/2v2.md): the game opens its 2V2 character select (the player's party).
pub const QUEUE_TWOS: &str = "twos";

/// A launcher search of several games found the opponent (docs/design/every-game.md §6): that mode's character select,
/// as `QUEUE_UNRANKED` / `QUEUE_RANKED`, but its search waits on the character select, not in the waiting room
/// (training), since mm holds the pair for it; Ranked's starts by itself once a character is picked.
pub const QUEUE_UNRANKED_PAIRED: &str = "unranked-paired";
pub const QUEUE_RANKED_PAIRED: &str = "ranked-paired";

/// `QueueTarget`: one of the five queue targets.
pub fn is_queue_target(code: &str) -> bool {
    code == QUEUE_UNRANKED
        || code == QUEUE_RANKED
        || code == QUEUE_TWOS
        || code == QUEUE_UNRANKED_PAIRED
        || code == QUEUE_RANKED_PAIRED
}

/// `queueOf`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueOf {
    /// "unranked", "ranked" or "twos".
    pub queue: &'static str,
    pub paired: bool,
}

/// The queue a queue target opens (`join-room.json`'s `queue`) and whether a launcher search paired it already.
/// (`code` is a queue target: `is_queue_target`. Anything else comes back as an unpaired Unranked.)
pub fn queue_of(code: &str) -> QueueOf {
    match code {
        QUEUE_UNRANKED_PAIRED => QueueOf { queue: QUEUE_UNRANKED, paired: true },
        QUEUE_RANKED_PAIRED => QueueOf { queue: QUEUE_RANKED, paired: true },
        QUEUE_RANKED => QueueOf { queue: QUEUE_RANKED, paired: false },
        QUEUE_TWOS => QueueOf { queue: QUEUE_TWOS, paired: false },
        _ => QueueOf { queue: QUEUE_UNRANKED, paired: false },
    }
}

fn is_code_letter(c: u8) -> bool {
    b"BCDFGHJKLMNPQRSTVWXZ".contains(&c)
}

/// Room codes: 4 letters without vowels (and without Y).
pub fn is_room_code(code: &str) -> bool {
    code.len() == 4 && code.bytes().all(is_code_letter)
}

/// `/^[BCDFGHJKLMNPQRSTVWXZ]{n}$/` (ruleset codes have 6).
pub(crate) fn is_code_of(code: &str, letters: usize) -> bool {
    code.len() == letters && code.bytes().all(is_code_letter)
}

/// A typed room code with an O or a 0 read as the Q it is (bug report #643: SKQN typed as SKON gave
/// "Room not found" on every try): codes have no vowels and no digits, so neither can be in one.
/// Anything that does not become a room code that way comes back as it was.
pub fn correct_room_code(code: &str) -> String {
    let fixed = code.replace(['O', '0'], "Q");
    if fixed != code && is_room_code(&fixed) {
        fixed
    } else {
        code.to_string()
    }
}
