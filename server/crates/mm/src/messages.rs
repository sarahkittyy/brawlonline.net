//! The errors the server sends with a refused or ended ticket.
//!
//! The game shows them on one line in the character select's header, in its own font
//! (`docs/game-code.md` §6, "CSS status line"). That line fits about 640 font units at the
//! normal size, about 35 average characters or 21 of the widest ("W"); longer texts are
//! wrapped onto two smaller lines, and texts too long for those are cut. So every message
//! here is a short sentence that fits one line, measured in the game with the widest
//! connect code ("WWWW#999") where one is part of it. Keep new ones as short. A `\n` puts
//! the rest on the second of the two smaller lines (each must fit one line; the game's plugin
//! since 2026-10-29, older ones show it as "?").

/// Too many connections from one source address.
pub const TOO_MANY_CONNECTIONS: &str = "Too many connections. Try later.";
/// A packet that is not a ticket the server can read.
pub const INVALID_REQUEST: &str = "Invalid matchmaking request";
/// A message type the server does not know (an old or newer client).
pub const UNKNOWN_REQUEST: &str = "Your game needs an update.";
/// A mode number outside Slippi's list.
pub const UNKNOWN_MODE: &str = "Unknown game mode";
/// The ticket has no usable uid or play key.
pub const NOT_LOGGED_IN: &str = "Log in again in the launcher.";
/// The searched-for code does not parse.
pub const INVALID_CODE: &str = "Invalid connect code";
/// The game reached the server over IPv6 (peers cannot use the address).
pub const NEEDS_IPV4: &str = "Online play needs IPv4.";
/// The source address sent too many tickets.
pub const TOO_MANY_SEARCHES: &str = "Too many searches. Wait a moment.";
/// The uid is not an account.
pub const ACCOUNT_NOT_FOUND: &str = "Account not found. Log in again.";
/// The database could not be asked (or answered too late).
pub const UNAVAILABLE: &str = "Matchmaking unavailable. Try later.";
/// The play key does not match the account (rotated: password change, ban, admin).
pub const LOGIN_EXPIRED: &str = "Login expired. Log in again.";
/// The account sent tickets too fast.
pub const SEARCHING_TOO_OFTEN: &str = "Searching too often. Wait a moment.";
/// The account is banned.
pub const BANNED: &str = "This account is banned.";
/// A Ranked search during the account's Ranked cooldown (`common::ranked::COOLDOWN_FAULTS` sets
/// ended on its own end in a day), with the minutes left.
pub fn ranked_cooldown(minutes: i64) -> String {
    format!("Ranked cooldown: {minutes} min left\nYour PC or connection ended 3 sets")
}
/// A Ranked search during a cooldown for desyncs (`common::ranked::DESYNC_OPPONENTS`), in Sarah's
/// words (board card 1012), with what is left (`common::cooldown::left_in_words`). The CSS shows it
/// in red on its status line.
pub fn desync_cooldown(left: &str) -> String {
    format!("Ranked cooldown: {left}.\nSubmit a bug report.")
}
/// A Ranked search during any other cooldown (`pp-admin cooldown add`).
pub fn cooldown(left: &str) -> String {
    format!("Ranked cooldown: {left}.")
}
/// The account has no connect code yet.
pub const NO_CONNECT_CODE: &str = "Pick a connect code in the launcher.";
/// A Direct search for one's own code.
pub const OWN_CODE: &str = "That is your own connect code.";
/// The same account started a newer search.
pub const REPLACED: &str = "Replaced by a newer search.";
/// A connection that never sent a ticket.
pub const NO_REQUEST: &str = "No search received. Try again.";
/// An Unranked or Ranked ticket that found nobody within its time (`ticket_ttl`), on two lines
/// (2026-10-29, with Ranked's ping cap lowered to 150 ms).
pub const NO_OPPONENT: &str = "No opponent in range\nTry making a room";

/// A Wii's sign-in screen (`crate::wii_signin`) that stayed open for half an hour.
pub const CODE_RAN_OUT: &str = "The code ran out.";
/// A Wii that asked for too many codes.
pub const TOO_MANY_CODES: &str = "Too many codes. Wait a moment.";

/// Rooms (`docs/rooms-protocol.md`): a code that is no live room, or not a room code at all.
pub const ROOM_NOT_FOUND: &str = "Room not found.";
/// Rooms: every open slot is taken.
pub const ROOM_FULL: &str = "This room is full.";
/// Rooms: an invite-only room's code from a player who was never in it and has no accepted
/// launcher invite to it (`docs/design/rooms.md` §1.5).
pub const ROOM_INVITE_ONLY: &str = "This room is invite only.";
/// A join from a game of another build than the room's (`crate::games`): P+ and a mod of it,
/// or two mods.
pub const ROOM_OTHER_GAME: &str = "That room plays another game.";
/// A published ruleset of another build of the game than the room's (`Ruleset::game`: its stage
/// ids name other stages there).
pub const RULESET_OTHER_GAME: &str = "That ruleset is for another game.";
/// A `hello` or a ticket from a build of the game that is not in mm's games table.
pub fn unknown_game(folder: &str) -> String {
    if folder.is_empty() {
        "This game can't play online here.".into()
    } else {
        format!("This version of {folder}\ncan't play online here yet.")
    }
}
/// A mode a mod does not play (Ranked, the 2v2 queue).
pub fn mode_not_on(mode: &str, game: &str) -> String {
    format!("{mode} isn't on {game} yet.")
}
/// Direct: the other player's game is another build.
pub fn other_game(code: &str, game: &str) -> String {
    format!("{code} is playing\n{game}.")
}
/// Rooms: the host closed this player's slot (and the room refuses them from then on).
pub const REMOVED: &str = "Removed from the room.";
/// Rooms: a host-only request from someone else.
pub const HOST_ONLY: &str = "Only the host can do that.";
/// Rooms: slots and the Teams switch change between games only.
pub const BETWEEN_GAMES: &str = "Wait for the game to end.";
/// Rooms: the host tried to close their own slot.
pub const OWN_SLOT: &str = "You can't close your own slot.";
/// Rooms: closing this slot would leave fewer than two open.
pub const MIN_OPEN_SLOTS: &str = "At least 2 slots stay open.";
/// Rooms: a room request from a player who is in no room.
pub const NOT_IN_ROOM: &str = "You are not in a room.";
/// Rooms: a room game ticket from a player who is not in that room.
pub const NOT_A_MEMBER: &str = "You are not in this room.";
/// Rooms: a room game ticket for a room that is not starting a game.
pub const ROOM_NOT_STARTING: &str = "The room is not starting a game.";
/// Rooms: the game is starting, so the request has to wait.
pub const ROOM_STARTING: &str = "The game is starting.";
/// Rooms: the account created rooms too fast.
pub const ROOMS_TOO_OFTEN: &str = "Too many rooms. Wait a moment.";
/// Rooms: the account tried codes too fast.
pub const JOINS_TOO_OFTEN: &str = "Too many tries. Wait a moment.";
/// Rooms: one connection sent room requests too fast.
pub const TOO_MANY_REQUESTS: &str = "Too many requests. Wait a moment.";
/// Rooms: the server holds as many rooms as it allows.
pub const NO_ROOMS_LEFT: &str = "No rooms free. Try later.";
/// Rooms: a member left while the room's game was starting.
pub const PLAYER_LEFT: &str = "A player left the room.";
/// Slots, Teams, rules, the ruleset or the set's length while a set is on (the host ends it with
/// RULES > SET > End set, `room-set restart`).
pub const SET_ON: &str = "End the set first (RULES > SET).";
/// `room-set resume` before everyone of the set is back.
pub const SET_NOT_RESUMABLE: &str = "The set can't go on yet.";
/// `room-result` without a set game to report.
pub const NO_SET_GAME: &str = "No set game to report.";
/// The status line while a set waits for a player who left (a name too wide for the line:
/// "a player").
pub fn set_paused(name: &str) -> String {
    let full = format!("Set paused: {name} left");
    if full.chars().count() <= 36 && rough_width(&full) <= 640 {
        full
    } else {
        "Set paused: a player left".into()
    }
}
/// The status line when the set's players disagree about a game.
pub const SET_RESULTS_DIFFER: &str = "Set paused: results differ";
/// The status line once everyone is back after results that differed: the host replays the game
/// or ends the set.
pub const SET_HOST_DECIDES: &str = "Results differ: host decides";
/// The status line after a set until the next one starts: "alice wins the set 2-1" (a name too
/// wide for the line: "Set over: 2-1").
pub fn set_won(name: &str, won: u8, lost: u8) -> String {
    let full = format!("{name} wins the set {won}-{lost}");
    if full.chars().count() <= 36 && rough_width(&full) <= 640 {
        full
    } else {
        format!("Set over: {won}-{lost}")
    }
}
/// `room-best-of` for a ruleset whose stages can't make a set (fewer than two starters...).
pub const SETS_NOT_POSSIBLE: &str = "These stages can't play a set.";
/// `room-stages` without a starter (every ruleset strikes or draws from at least one).
pub const NO_STARTER_STAGE: &str = "Make at least one stage a starter.";
/// `room-stages` the ruleset can't play otherwise (a set's bans with too few stages...).
pub const STAGES_NOT_POSSIBLE: &str = "The room can't play these stages.";
/// `room-format` (the rules menu's MATCH SETUP page) its stages can't play: a strike pattern that
/// does not leave one starter, more bans than stages.
pub const FORMAT_NOT_POSSIBLE: &str = "The room's stages can't play that.";
/// The status line, nobody ready yet, when the room's ruleset plays a set (or strikes every game)
/// but the room does not make two sides (two players, or two teams of two): its games are single
/// games, on a random stage of the ruleset's (room-rules.md decision G). Nothing waits for it.
pub const SETS_NEED_TWO_SIDES: &str = "Sets need 1v1 or 2v2";
pub const STRIKES_NEED_TWO_SIDES: &str = "Strikes need 1v1 or 2v2";
/// The same with more players than two sides take (three, or four without two teams of two): a
/// set is played once the others sit out (their panels' SIT OUT). The user's wording, 2026-10-19.
pub const SETS_SIT_OUT: &str = "Sets require 2 or 4 players.";
pub const STRIKES_SIT_OUT: &str = "Strikes require 2 or 4 players.";
/// `room-ruleset` / a create with a code: no published ruleset has it.
pub const RULESET_NOT_FOUND: &str = "Ruleset not found.";
/// The ruleset lookup failed (the database).
pub const RULESETS_UNAVAILABLE: &str = "Rulesets unavailable. Try later.";
/// The same account opened a newer online connection (another game).
pub const SIGNED_IN_ELSEWHERE: &str = "Signed in from another game.";

/// Chat (`docs/chat-protocol.md`): a `chat-*` request from a connection whose `hello` had no
/// (valid) identity key.
pub const CHAT_UPDATE: &str = "Update the game to chat.";
/// Chat: the request names a group the sender is not in.
pub const CHAT_NOT_IN_GROUP: &str = "You are not in this chat.";
/// Chat: a box addressed to the sender or to someone who is not in the group.
pub const CHAT_NOT_A_MEMBER: &str = "That player isn't in this chat.";
/// Chat: a box addressed to a member that has not sent its group key yet.
pub const CHAT_NO_KEY: &str = "That player can't read chat yet.";
/// Chat: a request that does not parse (bad hex, lengths, uids, a report about oneself).
pub const CHAT_INVALID: &str = "Invalid chat message.";
/// Chat: more than 5 messages in 5 s or 30 in a minute.
pub const CHAT_TOO_FAST: &str = "You're sending messages too fast.";
/// Chat: more than 5 reports an hour.
pub const CHAT_REPORTS_TOO_OFTEN: &str = "Too many reports. Try later.";

/// Room status line: only the host is in the room. The code is already in the top window, so the
/// line stays short enough for the status line's large one-line text next to the room's buttons.
pub const ROOM_WAITING: &str = "Waiting for players";

/// Room status line: everyone but one player sits out (a game needs two who play).
pub const NEED_TWO_PLAYERS: &str = "Need 2 players";

/// `room-sit-out` for a set's player, or to bring in someone outside a set that is on: the set's
/// sides play it to the end.
pub const SET_SIT_OUT: &str = "Wait for the set to end.";
/// A room game ticket from a member who is not in that game (sitting out, or joined after it
/// started).
pub const NOT_IN_THIS_GAME: &str = "You are not in this game.";

/// Room status line: everyone is there, these players are not ready. When the names do not fit
/// the line, as many as fit and "+N" for the rest (display names can be 15 wide characters).
pub fn waiting_on(names: &[&str]) -> String {
    let fits = |s: &str| s.chars().count() <= 36 && rough_width(s) <= 640;
    for shown in (1..=names.len()).rev() {
        let mut s = format!("Waiting on: {}", names[..shown].join(", "));
        if shown < names.len() {
            s += &format!(" +{}", names.len() - shown);
        }
        if fits(&s) {
            return s;
        }
    }
    // Not even one name fits: cut it.
    let rest = if names.len() > 1 { format!(" +{}", names.len() - 1) } else { String::new() };
    let mut cut = String::from("Waiting on: ");
    for c in names.first().copied().unwrap_or("").chars() {
        if !fits(&format!("{cut}{c}...{rest}")) {
            break;
        }
        cut.push(c);
    }
    format!("{cut}...{rest}")
}

/// A rough upper bound of the game's text widths (font units at the normal size): every letter
/// counted as wide as the widest the messages use, so a message within 640 fits the line.
pub(crate) fn rough_width(s: &str) -> usize {
    s.chars()
        .map(|c| match c {
            'W' | 'M' | 'm' | 'w' => 32,
            'i' | 'l' | 'I' | '.' | ',' | '\'' | ' ' | '!' | ':' => 10,
            _ => 19,
        })
        .sum()
}

/// Room status line: Teams on, everyone on one colour.
pub const PICK_TEAMS: &str = "Pick different teams";
/// Room status line: a tournament set's room that staff hold for the stream: nothing starts in
/// it, whoever is ready.
pub const WAIT_FOR_STREAM: &str = "Wait for stream";
/// Room status line: a tournament set held because its players disagree about a game (after
/// [`SET_HOST_DECIDES`]).
pub const SET_TO_DECIDES: &str = "Results differ: TO decides";
/// Room status line: a tournament set's room whose set ended by staff's word, not by its games.
pub const SET_OVER: &str = "The set is over";
/// Room status line: the room plays; this player joined during the game or came back early.
pub const WAITING_FOR_GAME: &str = "Waiting for the game to end";
/// Room status line: this player is in the room's game.
pub const IN_GAME: &str = "In game";
/// Room status line: the members' tickets are coming in.
pub const STARTING_GAME: &str = "Starting the game";

/// 2v2 parties (`docs/design/2v2.md`): the party already has two players.
pub const PARTY_FULL: &str = "This party is full.";
/// 2v2: a room's code typed on the 2V2 character select's partner panel.
pub const NOT_A_PARTY: &str = "That's not a 2v2 party code.";
/// 2v2: joining a party whose players are in a 2v2 match.
pub const PARTY_IN_GAME: &str = "In a game. Try again after.";
/// 2v2: a room request a party has no use for (its settings, kicks, Teams, SIT OUT...).
pub const NOT_IN_A_PARTY: &str = "Not in a 2v2 party.";
/// A request a tournament set's room does not take (its slots, teams and set are the
/// tournament's). Not "Not in a tournament set.", which reads as if the player had to be in one.
pub const TOURNAMENT_SET: &str = "Disabled in a set.";
/// 2v2: a ticket naming a party the player is not in.
pub const NOT_IN_PARTY: &str = "You are not in this party.";
/// 2v2: a party ticket (the pair room's) while the party is not searching together.
pub const PARTY_NOT_SEARCHING: &str = "Your party is not searching.";
/// 2v2 party status line: everyone ready, its players search together.
pub const PARTY_SEARCHING: &str = "Searching for players";
/// 2v2 party status line: alone in the party.
pub const PARTY_ALONE: &str = "Press START to search";

/// A partner's search ended (`what`: "cancelled", "left", "joined") and with it this player's
/// ticket: "bob cancelled" (a name too wide for the line: "Your partner cancelled").
pub fn partner(name: &str, what: &str) -> String {
    let full = format!("{name} {what}");
    if full.chars().count() <= 36 && rough_width(&full) <= 640 {
        full
    } else {
        format!("Your partner {what}")
    }
}

/// A mode that is not built yet (Ranked, Teams, Party).
pub fn not_available(mode: &str) -> String {
    format!("{mode} isn't available yet.")
}

/// The game is older than the newest build (or the minimum version). A running Dolphin keeps its
/// build until it is closed, and the launcher updates only then.
pub fn update_to(latest: &str) -> String {
    format!("Close Dolphin and update to {latest}")
}

/// [`update_to`] for EmissaryRecomp: its own name, and its release's version (`v0.7.2`), not the
/// core's Brawl Online version, which the player never sees for it. Without the version while mm
/// has not read the release.
pub fn update_emissary_to(tag: Option<&str>) -> String {
    match tag {
        Some(tag) => format!("Close Emissary and update to {tag}"),
        None => "Close Emissary and update".into(),
    }
}

/// [`update_to`] for the PlayStation 3 port, which has no Dolphin to close.
pub fn update_ps3_to(latest: &str) -> String {
    format!("Update to {latest}")
}

/// [`update_to`] for a real Wii: its app downloads the update when it is opened, and the number
/// it shows is its own, not Brawl Online's version.
pub const UPDATE_WII: &str = "Reopen Brawl Online to update";

/// A Direct ticket whose opponent did not search within its time.
pub fn did_not_connect(code: &str) -> String {
    format!("{code} didn't connect in time.")
}

/// Two players matched again and again whose P2P connection kept failing.
pub fn cannot_connect(code: &str) -> String {
    format!("Couldn't connect to {code}.")
}

/// Direct, or a room's start: the other player's game cannot play this one (a different
/// `netcode`; bug report #406), `newer` when theirs is the newer. A name too wide for the line:
/// "A player".
pub fn netcode_differs(name: &str, newer: bool) -> String {
    let what = if newer { "newer" } else { "older" };
    let full = format!("{name} plays a {what} version");
    if full.chars().count() <= 36 && rough_width(&full) <= 640 {
        full
    } else {
        format!("A player plays a {what} version")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_fits_the_status_line() {
        let all = [
            TOO_MANY_CONNECTIONS.to_string(),
            INVALID_REQUEST.to_string(),
            UNKNOWN_REQUEST.to_string(),
            UNKNOWN_MODE.to_string(),
            NOT_LOGGED_IN.to_string(),
            INVALID_CODE.to_string(),
            NEEDS_IPV4.to_string(),
            TOO_MANY_SEARCHES.to_string(),
            ACCOUNT_NOT_FOUND.to_string(),
            UNAVAILABLE.to_string(),
            LOGIN_EXPIRED.to_string(),
            SEARCHING_TOO_OFTEN.to_string(),
            BANNED.to_string(),
            NO_CONNECT_CODE.to_string(),
            OWN_CODE.to_string(),
            REPLACED.to_string(),
            NO_REQUEST.to_string(),
            NO_OPPONENT.to_string(),
            not_available("Ranked"),
            not_available("Teams"),
            not_available("Party"),
            update_to("10.10.10"),
            update_ps3_to("10.10.10"),
            UPDATE_WII.to_string(),
            did_not_connect("WWWW#999"),
            cannot_connect("WWWW#999"),
            netcode_differs("WWWW#999", true),
            netcode_differs(&"W".repeat(15), false),
            ROOM_NOT_FOUND.to_string(),
            ROOM_FULL.to_string(),
            ROOM_INVITE_ONLY.to_string(),
            REMOVED.to_string(),
            HOST_ONLY.to_string(),
            BETWEEN_GAMES.to_string(),
            OWN_SLOT.to_string(),
            MIN_OPEN_SLOTS.to_string(),
            NOT_IN_ROOM.to_string(),
            NOT_A_MEMBER.to_string(),
            ROOM_NOT_STARTING.to_string(),
            ROOM_STARTING.to_string(),
            ROOMS_TOO_OFTEN.to_string(),
            JOINS_TOO_OFTEN.to_string(),
            TOO_MANY_REQUESTS.to_string(),
            NO_ROOMS_LEFT.to_string(),
            PLAYER_LEFT.to_string(),
            SET_ON.to_string(),
            TOURNAMENT_SET.to_string(),
            WAIT_FOR_STREAM.to_string(),
            SET_TO_DECIDES.to_string(),
            SET_NOT_RESUMABLE.to_string(),
            NO_SET_GAME.to_string(),
            set_paused(&"W".repeat(15)),
            set_paused("player1"),
            SET_RESULTS_DIFFER.to_string(),
            SET_HOST_DECIDES.to_string(),
            set_won(&"W".repeat(15), 4, 3),
            set_won("player1", 2, 1),
            set_won("WWWWWWWWWWWWWWW & WWWWWWWWWWWWWWW", 2, 0),
            SETS_NOT_POSSIBLE.to_string(),
            NO_STARTER_STAGE.to_string(),
            STAGES_NOT_POSSIBLE.to_string(),
            FORMAT_NOT_POSSIBLE.to_string(),
            SETS_NEED_TWO_SIDES.to_string(),
            STRIKES_NEED_TWO_SIDES.to_string(),
            SETS_SIT_OUT.to_string(),
            STRIKES_SIT_OUT.to_string(),
            RULESET_NOT_FOUND.to_string(),
            RULESETS_UNAVAILABLE.to_string(),
            SIGNED_IN_ELSEWHERE.to_string(),
            CHAT_UPDATE.to_string(),
            CHAT_NOT_IN_GROUP.to_string(),
            CHAT_NOT_A_MEMBER.to_string(),
            CHAT_NO_KEY.to_string(),
            CHAT_INVALID.to_string(),
            CHAT_TOO_FAST.to_string(),
            CHAT_REPORTS_TOO_OFTEN.to_string(),
            ROOM_WAITING.to_string(),
            NEED_TWO_PLAYERS.to_string(),
            SET_SIT_OUT.to_string(),
            NOT_IN_THIS_GAME.to_string(),
            waiting_on(&["WWWWWWWWWWWWWWW", "WWWWWWWWWWWWWWW", "WWWWWWWWWWWWWWW"]),
            PICK_TEAMS.to_string(),
            WAITING_FOR_GAME.to_string(),
            IN_GAME.to_string(),
            STARTING_GAME.to_string(),
            waiting_on(&["WW", "BO"]),
            waiting_on(&["WWWWWWWWWWWWWWW"]),
            waiting_on(&["player1", "player2", "player4"]),
            PARTY_FULL.to_string(),
            NOT_A_PARTY.to_string(),
            PARTY_IN_GAME.to_string(),
            NOT_IN_A_PARTY.to_string(),
            NOT_IN_PARTY.to_string(),
            PARTY_SEARCHING.to_string(),
            PARTY_ALONE.to_string(),
            partner(&"W".repeat(15), "cancelled"),
            partner("player1", "joined"),
            partner("WWWWWWWWWWWW", "left"),
        ];
        for m in all {
            assert!(m.lines().count() <= 2, "{m:?} is more than two lines");
            for line in m.lines() {
                assert!(line.chars().count() <= 36, "{line:?} is {} characters", line.chars().count());
                assert!(rough_width(line) <= 640, "{line:?} is about {} font units", rough_width(line));
            }
        }
    }
}
