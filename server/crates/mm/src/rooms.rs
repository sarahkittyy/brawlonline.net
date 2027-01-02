//! Rooms: the room model, free of I/O (`docs/rooms-protocol.md`, decisions in
//! `docs/design/rooms.md`).
//!
//! A room is in memory: it exists while someone is in it, and its code is free again as soon as it
//! is empty. A restart of mm (every deploy) drops every member's online connection; so that the
//! rooms are still there when their games connect again (bug report #178, 2026-10-28: a deploy in
//! the middle of a room's game, and after it "Room not found."), mm saves them when it is stopped
//! ([`RoomBook::save`]) and the next mm puts them back ([`RoomBook::restore`]): each member keeps
//! their slot for [`RoomsConfig::restore_grace`] and gets it back by joining the room again, as
//! their game does by itself after a dropped connection. A member who has not come back by then
//! leaves, as a dropped connection does. The saved form is the serde form of [`Room`]: a field
//! added to it (or to [`Member`], [`MemberInfo`], [`Phase`], `SetProgress`) needs a
//! `#[serde(default)]` for the rooms an older mm saved, or they are lost (logged) at that deploy.
//!
//! Members are online connections ([`crate::engine`] state `Online`): one per account. A room has
//! four slots; a slot is the in-game port and stays the same for the life of the room. A new room
//! has slots 1-2 open and 3-4 closed. A member either plays or sits out (the panel's SIT OUT, and
//! everyone outside a set that is on). The game starts by itself once at least two members play,
//! every one of them is ready and nobody is still in the last game; empty open slots wait for
//! nobody (players join them during a game and play the next). Then each player of the game sends
//! a room game ticket (`create-ticket`, mode 3, the room code as `search.connectCode`) from its
//! P2P port, and once all are in, each gets one `get-ticket-resp` listing all of them, ports =
//! slots.
//!
//! [`RoomBook`] sends the room messages to members itself (`Output::Send`). Answers to tickets go
//! through the engine, which owns ticket connections: [`RoomBook::ticket`] returns them, and
//! tickets that have to fail (a start that timed out, a member who left) wait in
//! [`RoomBook::take_failed_tickets`]. Rooms whose players changed wait in
//! [`RoomBook::take_changed`], so the engine can keep each room's chat group in step
//! ([`crate::chat`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::{SocketAddrV4, SocketAddrV6};
use std::time::{Duration, Instant};

use chrono::Utc;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use common::proto::{GetTicketResp, Player, GET_TICKET_RESP};
use common::ratelimit::{RateLimiter, Window};
use common::rooms::{
    self, PublicRoom, RoomError, RoomLeft, RoomMember, RoomMode, RoomPlayer, RoomRequest, RoomSlot, RoomStart,
    RoomState, RoomStatus, RoomUnreachable, ROOM_SLOTS, TEAM_COUNT,
};
use uuid::Uuid;

use crate::engine::{ConnId, Output, RulesetFetch};
use crate::messages as msg;
use crate::room_set::{self, SetProgress};
use crate::ruleset::ModeRules;
use common::rules::{all_know, MatchRules, Ruleset, StageChoice, StageLists, NO_MAX_AURA_RELEASE};

#[derive(Debug, Clone)]
pub struct RoomsConfig {
    /// How long a starting room waits for every member's game ticket.
    pub start_timeout: Duration,
    /// A game that has not ended (every player back on the room's CSS) after this long is taken to
    /// be over, so a lost `room-back` cannot hold a room in game forever.
    pub game_max: Duration,
    /// Live rooms at most (memory bound; each account is in one room at most anyway).
    pub max_rooms: usize,
    /// Rooms created per account.
    pub create_windows: Vec<Window>,
    /// 2v2 parties created per account (one comes with every visit to the 2V2 character select).
    pub party_windows: Vec<Window>,
    /// Join attempts per account (counted before the code is looked up, so codes cannot be
    /// guessed quickly).
    pub join_windows: Vec<Window>,
    /// Room requests per connection, all kinds together.
    pub request_windows: Vec<Window>,
    /// Stages and items sent with a room's game (Direct's: rooms play like Direct).
    pub rules: ModeRules,
    /// P+'s casual list (Unranked's stages): what a room on P+ default's stage lists draws its
    /// single games' random stages from ([`RoomBook::random_stages`]; empty: the lists themselves).
    pub casual: Vec<u16>,
    /// The same for a room of a mod of P+ (`crate::games`), by the game's id: its name, its
    /// Direct rules and the stages of its default ruleset (none: P+'s).
    pub games: HashMap<String, GameDefaults>,
    /// Rooms put back after a restart ([`RoomBook::restore`]) keep each member's slot this long for
    /// their game to join again.
    pub restore_grace: Duration,
    /// The same for a member whose online connection dropped ([`RoomBook::hold`]).
    pub drop_grace: Duration,
    /// For this long after mm started, a join by a code no room has waits for the tournaments'
    /// rooms: after a crash accounts asks for them again a second later, with their old codes,
    /// and the players' games may be back before that.
    pub settle: Duration,
}

/// A mod's default ruleset's name: "<game> default" as P+'s "P+ default" ("Default" when that is
/// longer than a ruleset's name can be).
fn default_name(game: &str) -> String {
    let name = format!("{game} default");
    if name.chars().count() <= common::rules::MAX_RULESET_NAME_LEN {
        name
    } else {
        "Default".into()
    }
}

/// What a room of a mod of P+ plays until its host picks a ruleset ([`RoomsConfig::games`]).
#[derive(Debug, Clone, Default)]
pub struct GameDefaults {
    pub name: String,
    pub rules: ModeRules,
    pub starters: Vec<u16>,
    pub counterpicks: Vec<u16>,
    /// Its casual list (its Unranked stages), as [`RoomsConfig::casual`].
    pub casual: Vec<u16>,
    /// What its stages can do with hazards (`common::rooms::Layout::hazards`): a room's rules are
    /// played as they can be ([`common::rooms::hazards_for`]).
    pub hazards: u8,
    /// Every stage its stage select offers (`crate::games::Game::stage_select`; empty: not known).
    pub stage_select: Vec<u16>,
    /// Its Ranked plays the MK stage clause (vBrawl): so does its default ruleset, whose sets and
    /// struck games are its rooms' striking (board card, 2026-12-13). The same for the Ice
    /// Climbers clause and the ledge grab limit (2026-12-22).
    pub mk_stage_clause: bool,
    pub ics_fd_clause: bool,
    pub ledge_grab_limit: u8,
    /// Lucario's 999% taunt is off in its rooms, whatever their ruleset (`crate::games::Game::no_max_aura`).
    pub no_max_aura: bool,
}

impl Default for RoomsConfig {
    fn default() -> Self {
        let minute = Duration::from_secs(60);
        RoomsConfig {
            start_timeout: Duration::from_secs(15),
            game_max: Duration::from_secs(30 * 60),
            max_rooms: 10_000,
            create_windows: vec![Window::new(5, minute), Window::new(30, Duration::from_secs(3600))],
            party_windows: vec![Window::new(20, minute), Window::new(300, Duration::from_secs(3600))],
            join_windows: vec![Window::new(10, minute), Window::new(60, Duration::from_secs(3600))],
            request_windows: vec![Window::new(40, Duration::from_secs(10))],
            rules: ModeRules::default(),
            casual: Vec::new(),
            games: HashMap::new(),
            settle: Duration::ZERO,
            restore_grace: Duration::from_secs(60),
            drop_grace: Duration::from_secs(60),
        }
    }
}

/// An [`Instant`] saved with a room ([`RoomBook::save`]) as the seconds before the save, and put
/// back as that long before the restore (the restart itself is not counted).
mod ago {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::{Duration, Instant};

    pub fn serialize<S: Serializer>(t: &Instant, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(t.elapsed().as_secs_f64())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Instant, D::Error> {
        let secs = f64::deserialize(d)?;
        let ago = Duration::from_secs_f64(if secs.is_finite() { secs.clamp(0.0, 86_400.0) } else { 0.0 });
        let now = Instant::now();
        Ok(now.checked_sub(ago).unwrap_or(now))
    }
}

/// How long a member may be shown on the last game's results screen ([`RoomBook::tick`]): their game
/// leaves it by itself after 30 s.
const RESULTS_MAX: Duration = Duration::from_secs(90);
/// How long after a room's game is over a member may still be watching it ([`RoomBook::tick`]).
const WATCH_AFTER_GAME: Duration = Duration::from_secs(30);
/// A room game without a set counts as played with the room's ruleset (`ruleset_plays`) when it
/// lasted this long from its start (loading included): a quick quit does not count.
const COUNT_GAME_AFTER: Duration = Duration::from_secs(30);

/// Who a member is (from the verified account).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberInfo {
    pub uid: Uuid,
    pub display_name: String,
    pub connect_code: String,
    /// The name the account gives the rooms of this kind it hosts (`users.room_name` or
    /// `users.mods_room_name`): a room it creates gets it.
    pub room_name: Option<String>,
    /// The member's game plays a 2v2 party's pair room (its `hello`'s `pairRoom`).
    #[serde(default)]
    pub pair_room: bool,
    /// Which games it can play ([`common::client_engine::netcode`] of its `hello`): a room game
    /// starts only with players of the same one (bug report #406). A room saved by an mm from
    /// before the field: the member's `hello` puts it back when they are back.
    #[serde(default = "netcode_before_field")]
    pub netcode: u32,
    /// Its game's release (`appVersion`, parsed), for the rules it knows
    /// ([`MatchRules::for_releases`]). A room saved by an mm from before the field: 0.0.0, until
    /// the member's `hello`.
    #[serde(default)]
    pub release: (u64, u64, u64),
    /// The build of the game the member's Dolphin runs (`crate::games`: a mod's id, empty for
    /// P+): a room takes only members of its own.
    #[serde(default)]
    pub game: String,
    /// Plays on a real Wii (its `hello`'s platform).
    #[serde(default)]
    pub wii: bool,
}

fn netcode_before_field() -> u32 {
    common::client_engine::NETCODE_BEFORE_FIELD
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Member {
    conn: ConnId,
    info: MemberInfo,
    /// Join order (host hand-over goes to the earliest).
    joined: u64,
    ready: bool,
    team: u8,
    character: Option<u8>,
    costume: Option<u8>,
    /// The skin of the pick, as the other members may know it (common::rooms::valid_skin).
    skin: Option<String>,
    /// The stock count picked on the panel (stock control), with the lock-in.
    stocks: Option<u8>,
    /// The HP picked on the panel (a stamina match), with the lock-in.
    hp: Option<u16>,
    in_game: bool,
    /// The room's games this member won since they joined (set games too): their panel's win stars
    /// (bug report #196). Leaving the room ends it; joining again starts at 0.
    #[serde(default)]
    wins: u16,
    /// The panel's SIT OUT: the room's games start without this member until they play again.
    sitting_out: bool,
    /// `room-watch` `want` (2026-10-19, `docs/design/rooms.md` §1.3): the room's games this member
    /// is not in go to their game ([`RoomBook::watch_targets`]).
    watch: bool,
    /// `room-watch` `watching`: their game shows one of the room's games now, since then. The
    /// room's next game does not wait for them ([`Room::playing`]).
    #[serde(skip)]
    watching: Option<Instant>,
    /// `room-results`: their game shows the last game's results screen, since then. The next game
    /// waits for them as for anyone not ready; the others see where they are.
    #[serde(skip)]
    results: Option<Instant>,
    /// Their online connection dropped and their slot is kept for them ([`RoomBook::hold`]): the
    /// room's games start without them until they are back.
    #[serde(skip)]
    dropped: bool,
    /// Their connection dropped during the room's game, so their `room-back` may be lost: the game
    /// is over once the others are back ([`RoomBook::maybe_game_over`]).
    #[serde(default)]
    cut: bool,
    /// A 2v2 party: the member's 2v2 ticket (its connection) while it searches.
    #[serde(skip)]
    search: Option<ConnId>,
    /// A 2v2 party: the member's party ticket for the pair room ([`RoomBook::pair_ticket`]), until
    /// the partner's is in too.
    #[serde(skip)]
    pair: Option<StartTicket>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StartTicket {
    conn: ConnId,
    addr: SocketAddrV4,
    /// Where the game's IPv6 probe came from (`common::probe6`), if it sent one.
    #[serde(default)]
    addr6: Option<SocketAddrV6>,
    lan: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Phase {
    Waiting,
    /// `players`: the slots (0-3) that play this game, the others sit it out; `host`: the game's
    /// host (the session's decider), one of them.
    Starting {
        match_id: String,
        #[serde(with = "ago")]
        since: Instant,
        tickets: BTreeMap<usize, StartTicket>,
        players: Vec<usize>,
        host: usize,
    },
    /// `unreachable`: the pairs of slots (1-4, lower first) that reported they could not connect
    /// to each other (`room-unreachable`), each told to the room once. `players`: the game's
    /// players (slot, account). `set`: the session plays the room's set (its games are counted as
    /// they are reported, not when it ends). `wins`: the games each slot won in it, as its players
    /// report them with `room-back` (the lowest report per slot: one player's game cannot raise
    /// another's count), added to the members' wins when the game is over.
    InGame {
        #[serde(with = "ago")]
        since: Instant,
        match_id: String,
        unreachable: BTreeSet<[u8; 2]>,
        players: Vec<(usize, Uuid)>,
        set: bool,
        #[serde(default)]
        wins: Option<[u8; ROOM_SLOTS]>,
    },
}

/// What makes a room a tournament set's ([`common::rooms::TournamentRoomSpec`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Tourney {
    key: String,
    sides: [Vec<Uuid>; 2],
    held: bool,
    /// Held because its players disagree about a game.
    #[serde(default)]
    disputed: bool,
    /// The games each side has as the tournament counts them, who won the last one and the
    /// stage each side last won on, where the tournament knows.
    score: [u8; 2],
    #[serde(default)]
    last_winner: Option<u8>,
    #[serde(default)]
    won_on: [Option<u16>; 2],
    /// The ruleset it was made with: changed by its host, the room says so.
    original: Ruleset,
    /// The games the room itself counted, in order.
    #[serde(default)]
    games: Vec<rooms::TournamentGame>,
    /// The stage of the game last quit in it, while no game was counted since.
    #[serde(default)]
    quit_stage: Option<u16>,
    /// Each side's characters in the game being played.
    #[serde(default)]
    chars: [Vec<u8>; 2],
    /// The first game of the session the room is in was counted or quit: its players are on their
    /// way back, or go on in the same session.
    #[serde(default)]
    settled: bool,
    /// The tournament asks for the room no more (the set has its result): nothing starts in it,
    /// it closes when its players have left, and until then it can be the room of their next set
    /// against each other, or of this one opened again ([`Room::plays_again`]).
    #[serde(default)]
    over: bool,
    /// When each member last asked the room anything.
    #[serde(skip)]
    active: HashMap<Uuid, Instant>,
    /// The set as its players' games still have it, in a room made again after mm crashed while
    /// they played ([`Room::late_set`]), until both have reported that game.
    #[serde(skip)]
    late: Option<SetProgress>,
}

/// Who a room is listed to and joinable by, as its create asks (`RoomRequest::Create`): none of them is a private room.
#[derive(Debug, Clone, Copy, Default)]
struct Listing {
    public: bool,
    friends: bool,
    invite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Room {
    code: String,
    /// The name its host gave it (`docs/design/rooms.md` §1.4): the creator's at the start, then
    /// the host's whenever the host renames (the room keeps it when the host leaves).
    name: Option<String>,
    public: bool,
    /// With `public` off: friends only, listed to the friends of its players
    /// (`docs/design/friends.md`). The host's PUBLIC / FRIENDS / PRIVATE button.
    #[serde(default)]
    friends: bool,
    /// With `public` off: invite only (`docs/design/rooms.md` §1.5, Sarah's board 2026-12-17), never
    /// listed and joinable only by the players in `allowed`. The button goes PUBLIC, FRIENDS,
    /// INVITE, PRIVATE.
    #[serde(default)]
    invite: bool,
    /// Who may join it while it is invite only: everyone who has been in it (a player who left
    /// or dropped comes back, a set that waits gets its player back) and every player whose
    /// launcher invite to it was accepted ([`RoomBook::allow_invited`]). Kept for the room's life.
    #[serde(default)]
    allowed: HashSet<Uuid>,
    teams: bool,
    /// With `teams`: every player in their team's costume (P+'s plain team battle), else P+'s
    /// rainbow team battle (any costume, a team glow). The host's FFA / TEAMS button goes FFA,
    /// TEAMS, rainbow TEAMS, RANDOM, rainbow RANDOM, FFA (Sarah's board, 2026-12-01).
    team_colors: bool,
    /// With `teams`: RANDOM, P+'s random teams (the fourth TEAMS option of its VERSUS), in the
    /// teams' costumes with `team_colors` (Sarah's board, 2026-12-01), else in the rainbow team
    /// battle. mm deals the teams ([`Room::deal_teams`]) when the host picks it and after each
    /// game; a set's once before it and again after it (Sarah's board, 2026-11-30). The players
    /// see them on the CSS and can change them as in TEAMS.
    #[serde(default)]
    random_teams: bool,
    open: [bool; ROOM_SLOTS],
    slots: [Option<Member>; ROOM_SLOTS],
    /// Slot index (0-3) of the host.
    host: usize,
    phase: Phase,
    #[serde(with = "ago")]
    created: Instant,
    /// Rooms created before this one since mm started, plus one: the `n` of its chat group
    /// `room-<CODE>-<n>`, so a code used again later is another group.
    serial: u64,
    /// What the room plays (`docs/design/room-rules.md`): P+'s default with Direct's rules when it
    /// is created, a published ruleset (`ruleset_code`), or custom rules (the host's `room-rules`;
    /// `based_on` names the published one they were made from). Every game is played with them.
    ruleset: Ruleset,
    ruleset_code: Option<String>,
    based_on: Option<String>,
    /// The ruleset's set (`room_set.rs`): kept across the room's games until someone wins it, or
    /// the host restarts it; a finished one stays (its result shown) until the next set starts or
    /// the rules, ruleset or players change (room-rules.md B).
    set: Option<SetProgress>,
    /// While a set waits for a player who left the room is private (room-rules.md A): whether it
    /// was public before, to go back to when the set goes on.
    public_before_pause: Option<bool>,
    /// With `public_before_pause`: whether it was friends only.
    #[serde(default)]
    friends_before_pause: Option<bool>,
    /// The ports (bits) that pick the next game's stage, as the last game's players reported it
    /// with `room-back` (none from an older Dolphin: the players' games keep their own); a player
    /// who left is taken out. `pick_owed`: the last game left someone a pick, so a game its
    /// pickers sit out (or left) gives it to one of its players.
    pickers: Option<u8>,
    pick_owed: bool,
    /// Draws the player who picks when the pickers do not play (the same for the whole time
    /// between two games, so the room's CSS and the start agree).
    pick_draw: usize,
    /// When its last game was over (every player back): a member still marked watching long
    /// after that (their game never said it stopped) is waited for again ([`RoomBook::tick`]).
    #[serde(skip)]
    game_over_at: Option<Instant>,
    /// A 2v2 party (`docs/design/2v2.md`): two slots, private, no settings, never a room game. Its
    /// players search the 2v2 queue together once all are ready ([`Room::party_status`]).
    #[serde(default)]
    twos: bool,
    /// A tournament set's room (`docs/design/tournaments.md` §10.1): kept while empty, only its
    /// set's players in it, their slots and teams fixed, the set's length the tournament's.
    #[serde(default)]
    tournament: Option<Tourney>,
    /// The build of the game the room plays: its creator's ([`MemberInfo::game`]; empty: P+).
    #[serde(default)]
    game: String,
}

impl Room {
    fn members(&self) -> impl Iterator<Item = (usize, &Member)> {
        self.slots.iter().enumerate().filter_map(|(i, m)| m.as_ref().map(|m| (i, m)))
    }
    fn player_count(&self) -> usize {
        self.slots.iter().filter(|m| m.is_some()).count()
    }
    /// A 2v2 party whose two players both search and whose games both play the pair room
    /// (`RoomState::pair_room`): their party tickets are matched with each other.
    fn pair_ready(&self) -> bool {
        self.twos
            && self.player_count() == 2
            && self.members().all(|(_, m)| m.info.pair_room && m.search.is_some() && !m.in_game)
    }
    fn open_count(&self) -> usize {
        self.open.iter().filter(|o| **o).count()
    }
    fn slot_of(&self, conn: ConnId) -> Option<usize> {
        self.members().find(|(_, m)| m.conn == conn).map(|(i, _)| i)
    }
    /// Sits out the room's games: by choice, or outside the sides of a set that is on (they play
    /// it to the end).
    fn sits_out(&self, m: &Member) -> bool {
        m.sitting_out || self.set.as_ref().is_some_and(|s| s.on() && s.side_of(m.info.uid).is_none())
    }
    /// Played the room's game going on: one who is back on the CSS before the others (`room-back`,
    /// no longer `in_game`) still never watches it (2026-10-24: a player whose room game ended
    /// was suddenly spectating their own room).
    fn played_game(&self, m: &Member) -> bool {
        matches!(&self.phase, Phase::InGame { players, .. } if players.iter().any(|(_, uid)| *uid == m.info.uid))
    }
    /// The slots of the members who play the next game.
    /// A member watching the room's game (a few seconds behind its players) is not waited for (the
    /// user's, 2026-10-19: a game never blocks on them): the next game starts without them. The same
    /// for one whose connection dropped.
    fn playing(&self) -> Vec<usize> {
        let plays = |m: &Member| !self.sits_out(m) && m.watching.is_none() && !m.dropped;
        self.members().filter(|(_, m)| plays(m)).map(|(i, _)| i).collect()
    }
    /// From the players (the open slots while fewer than two play: what the room is for). A
    /// tournament set's room is what its set is, however many are in it yet: 1v1, or two teams.
    fn mode(&self) -> RoomMode {
        if let Some(t) = &self.tournament {
            return if t.sides[0].len() > 1 { RoomMode::Teams } else { RoomMode::OneVsOne };
        }
        let n = self.playing().len();
        RoomMode::of(if n >= 2 { n } else { self.open_count() }, self.teams)
    }
    fn free_slot(&self) -> Option<usize> {
        (0..ROOM_SLOTS).find(|&i| self.open[i] && self.slots[i].is_none())
    }
    fn status(&self) -> RoomStatus {
        if self.twos {
            return self.party_status();
        }
        match self.phase {
            Phase::Waiting => RoomStatus::Waiting,
            Phase::Starting { .. } => RoomStatus::Starting,
            Phase::InGame { .. } => RoomStatus::InGame,
        }
    }
    /// Teams on with three or more players and everyone on one colour (`docs/design/rooms.md` #12).
    fn one_colour(&self) -> bool {
        if self.mode() != RoomMode::Teams {
            return false;
        }
        let mut teams = self.members().filter(|(_, m)| !self.sits_out(m) && !m.dropped).map(|(_, m)| m.team);
        let Some(first) = teams.next() else { return false };
        teams.all(|t| t == first)
    }
    /// RANDOM teams: deals everyone who plays (all but those who sit out) onto two teams, as P+'s
    /// random teams do (`Teams.asm`, "Assign Teams randomises colour & order": the first player and
    /// a random partner, two random colours of red, blue and green): two players on a colour each,
    /// three as a random two against one (P+ gives each their own team), four as a random two
    /// against two. Two who are teammates now (the last game's, or the last deal's) are never dealt
    /// together again (Sarah's board, 2026-11-30).
    fn deal_teams(&mut self) {
        if !(self.teams && self.random_teams) {
            return;
        }
        let players: Vec<usize> = self.members().filter(|(_, m)| !self.sits_out(m)).map(|(i, _)| i).collect();
        // Every way to split them, as the first team (the others are the second).
        let splits: Vec<Vec<usize>> = match players.len() {
            2 => vec![vec![players[0]]],
            3 => (0..3).map(|k| players.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, &i)| i).collect()).collect(),
            4 => (1..4).map(|k| vec![players[0], players[k]]).collect(),
            _ => return,
        };
        let together_now = |a: usize, b: usize| {
            matches!((self.slots[a].as_ref(), self.slots[b].as_ref()), (Some(a), Some(b)) if a.team == b.team)
        };
        let pairs_of = |first: &[usize]| -> [Vec<usize>; 2] {
            [first.to_vec(), players.iter().copied().filter(|i| !first.contains(i)).collect()]
        };
        let fresh: Vec<&Vec<usize>> = splits
            .iter()
            .filter(|first| pairs_of(first).iter().all(|t| !matches!(t.as_slice(), [a, b] if together_now(*a, *b))))
            .collect();
        let mut rng = rand::thread_rng();
        // Two teams of two now rule out one split, as two against one; any split when everyone is
        // on one team (none is fresh then).
        let first = fresh.choose(&mut rng).copied().or_else(|| splits.choose(&mut rng)).cloned().unwrap_or_default();
        let mut colours = [0u8, 1, 2];
        colours.shuffle(&mut rng);
        for (k, team) in pairs_of(&first).iter().enumerate() {
            for &i in team {
                if let Some(m) = self.slots[i].as_mut() {
                    m.team = colours[k];
                }
            }
        }
    }
    /// RANDOM teams, back from a game: a new deal, except in a set that goes on (its sides play it
    /// to the end; the game that ends it deals again).
    fn deal_after_game(&mut self) {
        if self.teams && self.random_teams && !self.set_on() {
            tracing::info!(code = %self.code, "room random teams dealt");
            self.deal_teams();
        }
    }
    /// RANDOM teams: puts the member in `slot` on the team with fewer of the others who play (a
    /// random one when they are as many; a colour nobody has when the others are all on one).
    fn onto_smaller_team(&mut self, slot: usize) {
        if !(self.teams && self.random_teams) {
            return;
        }
        let mut count = [0usize; TEAM_COUNT as usize];
        for (i, m) in self.members() {
            if i != slot && !self.sits_out(m) {
                count[m.team as usize] += 1;
            }
        }
        let used: Vec<u8> = (0..TEAM_COUNT).filter(|&t| count[t as usize] > 0).collect();
        let fewest = used.iter().map(|&t| count[t as usize]).min().unwrap_or(0);
        let choices: Vec<u8> = match used.len() {
            0 => return,
            1 => (0..TEAM_COUNT).filter(|&t| t != used[0]).collect(),
            _ => used.into_iter().filter(|&t| count[t as usize] == fewest).collect(),
        };
        let Some(&team) = choices.choose(&mut rand::thread_rng()) else { return };
        if let Some(m) = self.slots[slot].as_mut() {
            m.team = team;
        }
    }
    /// Two or more play, all of them ready, and nobody is still in the last game. Empty open slots
    /// and the members who sit out are not waited for.
    /// A playing member other than `me` whose game plays a newer netcode than `me`'s
    /// (`MemberInfo::netcode`): `me` cannot play the room's game with them.
    fn newer_netcode_than(&self, me: usize) -> Option<&Member> {
        let mine = self.slots[me].as_ref()?.info.netcode;
        self.playing()
            .into_iter()
            .filter(|&i| i != me)
            .filter_map(|i| self.slots[i].as_ref())
            .find(|m| m.info.netcode > mine)
    }

    fn can_start(&self) -> bool {
        let playing = self.playing();
        !self.twos
            && matches!(self.phase, Phase::Waiting)
            && playing.len() >= 2
            && playing.iter().all(|&i| self.slots[i].as_ref().is_some_and(|m| m.ready))
            && self.members().all(|(_, m)| !m.in_game)
            && !self.one_colour()
            && !self.set.as_ref().is_some_and(|s| s.paused())
            && !self.tourney_waits()
    }

    /// A tournament set's room where nothing starts: held, a side's player missing (or their
    /// connection dropped, though their slot is kept: [`RoomBook::hold`]), or the set is over (by
    /// the room's count or the tournament's).
    fn tourney_waits(&self) -> bool {
        let Some(t) = &self.tournament else { return false };
        let need = t.original.best_of / 2 + 1;
        t.held
            || t.over
            || self.members().filter(|(_, m)| !m.dropped).count() < t.sides[0].len() + t.sides[1].len()
            || t.score.iter().any(|&w| w >= need)
            || self.set.as_ref().is_some_and(|s| s.finished)
    }

    /// A 2v2 party: in a 2v2 match while any of its players is in one; searching once every player
    /// is ready (or already searching); else waiting.
    fn party_status(&self) -> RoomStatus {
        if self.members().any(|(_, m)| m.in_game) {
            RoomStatus::InGame
        } else if self.members().all(|(_, m)| m.ready || m.search.is_some()) {
            RoomStatus::Searching
        } else {
            RoomStatus::Waiting
        }
    }

    /// The game's host (the session's decider): the room's host when they play it, else its
    /// earliest-joined player.
    fn game_host(&self, players: &[usize]) -> usize {
        if players.contains(&self.host) {
            return self.host;
        }
        players
            .iter()
            .copied()
            .min_by_key(|&i| self.slots[i].as_ref().map_or(u64::MAX, |m| m.joined))
            .unwrap_or(self.host)
    }

    /// The loser picks: the ports that pick the stage of a game `players` play. The last game's
    /// pickers who play it; when none does (they sit out or left), one of its players at random
    /// (the user's, 2026-10-18). `None`: the players' games decide (no report from them, or the
    /// ruleset leaves no stage to the loser).
    /// Anyone picks: every player of the game, game 1 too (never one who sits out).
    fn next_pickers(&self, players: &[usize]) -> Option<u8> {
        let mask = players.iter().fold(0u8, |m, &i| m | 1 << i);
        if self.ruleset.anyone_picks() {
            return Some(mask);
        }
        let loser_picks = self.ruleset.best_of == 0
            && matches!(self.ruleset.stage_choice, StageChoice::LoserPicks | StageChoice::LoserPicksList);
        let reported = self.pickers.filter(|_| loser_picks)?;
        Some(match reported & mask {
            0 if self.pick_owed && !players.is_empty() => 1 << players[self.pick_draw % players.len()],
            q => q,
        })
    }

    /// A set that waits for a player makes the room private; when it goes on (or ends) the room
    /// is public (or friends only) again if it was.
    fn settle_privacy(&mut self) {
        let waiting = self.set.as_ref().is_some_and(|s| s.paused() && !s.away.is_empty());
        match (waiting, self.public_before_pause) {
            (true, None) => {
                self.public_before_pause = Some(self.public);
                self.friends_before_pause = Some(self.friends);
                self.public = false;
                self.friends = false;
            }
            (false, Some(was)) => {
                self.public = was;
                self.friends = self.friends_before_pause.take().unwrap_or(false) && !was;
                self.public_before_pause = None;
            }
            _ => {}
        }
    }

    /// The host changed what the room plays: no longer the published ruleset (it becomes custom,
    /// based on it, decision 13); a finished set's score goes; and nobody starts under rules they
    /// did not see (room-rules.md #5).
    fn edited(&mut self) {
        if self.ruleset_code.take().is_some() {
            self.based_on = Some(format!("{} v{}", self.ruleset.name, self.ruleset.version));
        }
        self.ruleset.name = "Custom".into();
        self.ruleset.version = 0;
        self.ruleset.by.clear();
        self.set = None;
        for m in self.slots.iter_mut().flatten() {
            m.ready = false;
        }
    }

    /// The room's ruleset with sets of `best_of` (0: none; played when the room makes two sides);
    /// a ruleset without a strike pattern gets Ranked's ([1, 2, 1] over five starters), and
    /// turning a set on gives the winner Ranked's two bans and Dave's rule.
    fn with_best_of(&self, best_of: u8) -> Result<Ruleset, &'static str> {
        sets_of(&self.ruleset, best_of, &self.code)
    }
}

/// The slot and team of an account in a tournament set's room. Singles: slots 1 and 2. Doubles:
/// the first side in slots 1 and 2, the second in 3 and 4.
fn seat_in(sides: &[Vec<Uuid>; 2], uid: Uuid) -> Option<(usize, u8)> {
    let doubles = sides[0].len() > 1;
    (0..2).find_map(|side| {
        let at = sides[side].iter().position(|u| *u == uid)?;
        Some((if doubles { side * 2 + at } else { side }, side as u8))
    })
}

/// [`Room::with_best_of`] of any ruleset (`code`: the room, for the log).
fn sets_of(ruleset: &Ruleset, best_of: u8, code: &str) -> Result<Ruleset, &'static str> {
    let mut r = ruleset.clone();
    if best_of > 0 {
        if r.strikes.is_empty() {
            r.strikes = room_set::default_strikes(r.stages.starters.len());
        }
        if r.best_of == 0 {
            r.bans = 2.min(r.stages.all().count().saturating_sub(2) as u8);
            r.dsr = true;
        }
    }
    r.best_of = best_of;
    r.normalize();
    r.validate().map_err(|e| {
        tracing::debug!(%code, "best of {best_of}: {e}");
        msg::SETS_NOT_POSSIBLE
    })?;
    Ok(r)
}

impl Room {
    /// The room's ruleset with the host's stages from the game's STAGE SWITCH, and the loser's
    /// choice between any stage and the list (only between those two: strike and random are the
    /// launcher's). A strike pattern that no longer fits the starters becomes the default one.
    fn with_stages(&self, stages: StageLists, choice: Option<StageChoice>) -> Result<Ruleset, &'static str> {
        if stages.starters.is_empty() {
            return Err(msg::NO_STARTER_STAGE);
        }
        let mut r = self.ruleset.clone();
        r.stages = stages;
        let loser_picks = |c: StageChoice| matches!(c, StageChoice::LoserPicks | StageChoice::LoserPicksList);
        if let Some(c) = choice.filter(|&c| loser_picks(c) && loser_picks(r.stage_choice) && r.best_of == 0) {
            r.stage_choice = c;
        }
        if r.strikes_used() {
            let fits = r.strikes.iter().map(|&n| n as usize).sum::<usize>() + 1 == r.stages.starters.len();
            if !fits {
                r.strikes = room_set::default_strikes(r.stages.starters.len());
            }
        }
        r.normalize();
        r.validate().map_err(|e| {
            tracing::debug!(code = %self.code, "stages: {e}");
            msg::STAGES_NOT_POSSIBLE
        })?;
        Ok(r)
    }

    /// The room's ruleset with the host's MATCH SETUP page (`room-format`, docs/design/special-rules.md
    /// §4): the stage choice (no set only), the strike pattern, the bans and DSR (a set only) and
    /// alternate stages, normalized as a published ruleset is; one that does not fit its stages
    /// (a pattern that does not leave one starter, more bans than stages) is refused.
    fn with_format(&self, f: &rooms::RoomFormat) -> Result<Ruleset, &'static str> {
        let mut r = self.ruleset.clone();
        if r.best_of == 0 {
            r.stage_choice = f.stage_choice;
        }
        r.strikes = f.strikes.clone();
        r.bans = f.bans;
        r.dsr = f.dsr;
        r.alternate_stages = f.alternate_stages;
        if r.strikes_used() && r.strikes.is_empty() {
            r.strikes = room_set::default_strikes(r.stages.starters.len());
        }
        r.normalize();
        r.validate().map_err(|e| {
            tracing::debug!(code = %self.code, "format: {e}");
            msg::FORMAT_NOT_POSSIBLE
        })?;
        Ok(r)
    }

    /// The room's two sides, when it makes two (room-rules.md decision G): two players (a 1v1,
    /// whatever the Teams switch), or four on two teams of two (Teams on). A set or a struck game
    /// is played between them; any other room plays single games.
    fn set_sides(&self) -> Option<[Vec<room_set::Seat>; 2]> {
        self.sides_of(&self.playing())
    }

    /// The two sides `players` (slots) make, as [`Self::set_sides`].
    fn sides_of(&self, players: &[usize]) -> Option<[Vec<room_set::Seat>; 2]> {
        let seat =
            |i: usize, m: &Member| room_set::Seat { slot: i, uid: m.info.uid, name: m.info.display_name.clone() };
        let members: Vec<(usize, &Member)> =
            players.iter().filter_map(|&i| self.slots[i].as_ref().map(|m| (i, m))).collect();
        match members.as_slice() {
            [(a, ma), (b, mb)] => Some([vec![seat(*a, ma)], vec![seat(*b, mb)]]),
            [_, _, _, _] if self.teams => {
                let mut teams: Vec<(u8, Vec<room_set::Seat>)> = Vec::new();
                for (i, m) in &members {
                    match teams.iter_mut().find(|(t, _)| *t == m.team) {
                        Some((_, seats)) => seats.push(seat(*i, m)),
                        None => teams.push((m.team, vec![seat(*i, m)])),
                    }
                }
                match <[_; 2]>::try_from(teams) {
                    Ok([(_, a), (_, b)]) if a.len() == 2 && b.len() == 2 => Some([a, b]),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// mm crashed during a game of a tournament's set: the players' games played on, and their
    /// room, made again, has no set yet. The set that game is of, from the tournament's score, for
    /// their reports of it.
    fn late_set(&mut self) -> Option<SetProgress> {
        if self.set.is_some() || !matches!(self.phase, Phase::Waiting) {
            return None;
        }
        let sides = self.set_sides()?;
        let best_of = self.ruleset.best_of;
        let t = self.tournament.as_mut().filter(|t| !t.over && best_of > 0)?;
        let mut set = SetProgress::new(best_of, sides, 0);
        set.set_wins(t.score, t.last_winner, t.won_on);
        match t.late.take() {
            Some(late) if late.wins == set.wins && late.sides == set.sides => Some(late),
            _ => Some(set),
        }
    }

    /// The ruleset plays a set and the room makes two sides.
    fn plays_set(&self) -> bool {
        self.ruleset.best_of > 0 && self.set_sides().is_some()
    }

    /// The ruleset plays a set or strikes every game, but the room does not make two sides: the
    /// status line's note (its games are single games, nothing waits).
    fn two_sides_note(&self) -> Option<&'static str> {
        if self.set_sides().is_some() {
            return None;
        }
        // More players than two sides take: the others can sit out.
        let more = self.playing().len() > 2;
        if self.ruleset.best_of > 0 {
            Some(if more { msg::SETS_SIT_OUT } else { msg::SETS_NEED_TWO_SIDES })
        } else if room_set::strikes_every_game(&self.ruleset) {
            Some(if more { msg::STRIKES_SIT_OUT } else { msg::STRIKES_NEED_TWO_SIDES })
        } else {
            None
        }
    }

    /// The set is on and the room plays it: slots, Teams and rules wait for it.
    fn set_on(&self) -> bool {
        self.set.as_ref().is_some_and(|s| s.on())
    }

    /// Game 1 of a set is a blind pick (room-rules.md §2): the others' characters stay hidden.
    fn blind(&self) -> bool {
        self.plays_set() && self.set.as_ref().is_none_or(|s| s.finished || s.game == 1)
    }

    /// A tournament set's room: whether its host changed what the tournament gave it.
    fn altered(&self) -> Option<bool> {
        let t = self.tournament.as_ref()?;
        Some(self.ruleset.canonical_json() != t.original.canonical_json())
    }

    /// An empty slot of a doubles tournament set's room: the team of the side it is kept for (the
    /// first side in slots 1 and 2, the second in 3 and 4, [`seat_in`]).
    fn kept_team(&self, slot: usize) -> Option<u8> {
        let t = self.tournament.as_ref().filter(|t| t.sides[0].len() > 1)?;
        (self.slots[slot].is_none() && slot < t.sides[0].len() + t.sides[1].len()).then_some((slot / 2) as u8)
    }

    /// A tournament set's room: the slot and team that are this account's.
    fn tourney_seat(&self, uid: Uuid) -> Option<(usize, u8)> {
        seat_in(&self.tournament.as_ref()?.sides, uid)
    }

    /// The room of a set that is over, with players still in it, for a set of the same players
    /// (their next one, as a grand final's reset, or the same set opened again).
    fn plays_again(&self, spec: &rooms::TournamentRoomSpec) -> bool {
        let sorted = |side: &[Uuid]| {
            let mut side = side.to_vec();
            side.sort();
            side
        };
        let pair = |sides: &[Vec<Uuid>; 2]| {
            let mut pair = [sorted(&sides[0]), sorted(&sides[1])];
            pair.sort();
            pair
        };
        self.tournament.as_ref().is_some_and(|t| t.over && pair(&t.sides) == pair(&spec.sides)) && self.game == spec.game
    }

    /// The games a member has won, as the room shows them. In a tournament set's room: their
    /// side's in the set, with what staff or the players set, not only what was played here.
    fn wins_of(&self, m: &Member) -> u16 {
        let Some(t) = self.tournament.as_ref().filter(|t| !t.over || self.set.is_some()) else { return m.wins };
        let Some((_, side)) = seat_in(&t.sides, m.info.uid) else { return m.wins };
        self.set.as_ref().map_or(t.score, |s| s.wins)[side as usize] as u16
    }

    fn ruleset_view(&self) -> rooms::RoomRuleset {
        rooms::RoomRuleset {
            code: self.ruleset_code.clone(),
            name: match self.altered() {
                Some(false) => rooms::TOURNAMENT_RULESET.to_string(),
                Some(true) => rooms::ALTERED_RULESET.to_string(),
                None => self.ruleset.name.clone(),
            },
            version: self.ruleset.version,
            by: self.ruleset.by.clone(),
            based_on: self.based_on.clone(),
            best_of: self.ruleset.best_of,
            stage_choice: self.ruleset.stage_choice,
            stages: self.ruleset.stages.clone(),
            alternate_stages: self.ruleset.alternate_stages,
            strikes: self.ruleset.strikes.clone(),
            bans: self.ruleset.bans,
            dsr: self.ruleset.dsr,
            rules: None,
        }
    }

    /// Custom rules: the host edited a published ruleset or P+ default ([`Self::edited`]).
    fn custom(&self) -> bool {
        self.ruleset_code.is_none() && (self.based_on.is_some() || self.ruleset.name == "Custom")
    }

    fn status_text(&self, me: &Member) -> String {
        if self.twos {
            return match self.party_status() {
                RoomStatus::InGame if me.in_game => msg::IN_GAME.into(),
                RoomStatus::InGame => msg::WAITING_FOR_GAME.into(),
                RoomStatus::Searching => msg::PARTY_SEARCHING.into(),
                _ if self.player_count() == 1 => msg::PARTY_ALONE.into(),
                _ => {
                    let waiting: Vec<&str> = self
                        .members()
                        .filter(|(_, m)| !m.ready && m.search.is_none())
                        .map(|(_, m)| m.info.display_name.as_str())
                        .collect();
                    msg::waiting_on(&waiting)
                }
            };
        }
        match &self.phase {
            Phase::Starting { .. } => msg::STARTING_GAME.into(),
            Phase::InGame { .. } if me.in_game => msg::IN_GAME.into(),
            Phase::InGame { .. } => msg::WAITING_FOR_GAME.into(),
            Phase::Waiting => {
                let players = self.player_count();
                let playing = self.playing();
                // A tournament's set that staff hold: nothing starts, whoever is ready.
                if let Some(t) = self.tournament.as_ref().filter(|t| t.held) {
                    return if t.disputed { msg::SET_TO_DECIDES } else { msg::WAIT_FOR_STREAM }.into();
                }
                if let Some(set) = self.set.as_ref().filter(|s| s.paused()) {
                    let view = set.view();
                    return match view.waiting_for {
                        Some(name) => msg::set_paused(&name),
                        None if view.can_resume => msg::SET_HOST_DECIDES.into(),
                        None => msg::SET_RESULTS_DIFFER.into(),
                    };
                }
                // After a set: its result until someone readies for the next one (decision B).
                if let Some((set, w)) = self.set.as_ref().and_then(|s| s.winner.map(|w| (s, w))) {
                    // (A tournament's set has no next one: its result stays.)
                    if self.tournament.is_some() || self.members().all(|(_, m)| !m.ready) {
                        return msg::set_won(&set.side_name(w), set.wins[w], set.wins[1 - w]);
                    }
                }
                if self.tournament.as_ref().is_some_and(|t| t.over) {
                    msg::SET_OVER.to_string()
                } else if players == 1 {
                    msg::ROOM_WAITING.to_string()
                } else if playing.len() < 2 {
                    let dropped: Vec<&str> = self
                        .members()
                        .filter(|(_, m)| m.dropped && !self.sits_out(m))
                        .map(|(_, m)| m.info.display_name.as_str())
                        .collect();
                    if dropped.is_empty() {
                        msg::NEED_TWO_PLAYERS.into()
                    } else {
                        msg::waiting_on(&dropped)
                    }
                } else if self.one_colour() {
                    msg::PICK_TEAMS.into()
                } else {
                    // The players not ready yet, and anyone still in the last game.
                    // (and who of them is still on its results screen)
                    let waiting: Vec<String> = self
                        .members()
                        .filter(|(i, m)| m.in_game || (!m.ready && playing.contains(i)))
                        .map(|(_, m)| match m.results {
                            Some(_) => format!("{} (results)", m.info.display_name),
                            None => m.info.display_name.clone(),
                        })
                        .collect();
                    let waiting: Vec<&str> = waiting.iter().map(String::as_str).collect();
                    let none_ready = playing.iter().all(|&i| self.slots[i].as_ref().is_some_and(|m| !m.ready));
                    if waiting.is_empty() {
                        msg::STARTING_GAME.into()
                    } else if let Some(note) = self.two_sides_note().filter(|_| none_ready) {
                        // Nobody ready yet: why this room plays single games.
                        note.into()
                    } else {
                        msg::waiting_on(&waiting)
                    }
                }
            }
        }
    }

    fn state_for(&self, slot: usize) -> Option<RoomState> {
        let me = self.slots[slot].as_ref()?;
        let blind = self.blind();
        Some(RoomState {
            kind: rooms::ROOM_STATE.into(),
            code: self.code.clone(),
            public: self.public,
            friends: self.friends && !self.public,
            invite: self.invite && !self.public,
            teams: self.teams,
            team_colors: self.teams && self.team_colors,
            random_teams: self.teams && self.random_teams,
            mode: self.mode(),
            status: self.status(),
            you: slot as u8 + 1,
            host: self.host as u8 + 1,
            slots: (0..ROOM_SLOTS)
                .map(|i| RoomSlot {
                    slot: i as u8 + 1,
                    open: self.open[i],
                    host: i == self.host,
                    player: self.slots[i].as_ref().map(|m| RoomPlayer {
                        display_name: m.info.display_name.clone(),
                        connect_code: m.info.connect_code.clone(),
                        ready: m.ready || m.search.is_some(),
                        team: m.team,
                        // The coin placed on the CSS, before the player readies too (the user's,
                        // 2026-10-18; `docs/design/rooms.md` #15 showed only the lock-in), but not
                        // to the others in game 1 of a set (a blind pick).
                        character: m.character.filter(|_| !blind || i == slot),
                        costume: m.costume.filter(|_| !blind || i == slot),
                        skin: m.skin.clone().filter(|_| !blind || i == slot),
                        // Only with the rules' stock control (a pick left from before it was
                        // turned off shows nothing and plays nothing).
                        stocks: m
                            .stocks
                            .filter(|_| m.ready && (!blind || i == slot) && self.ruleset.rules.stock_control),
                        hp: m.hp.filter(|_| {
                            m.ready
                                && (!blind || i == slot)
                                && self.ruleset.rules.special.stamina == common::rules::Stamina::Stamina
                        }),
                        in_game: m.in_game,
                        // Not in a 2v2 party (its games are the 2v2 queue's, not the party's).
                        wins: if self.twos { 0 } else { self.wins_of(m) },
                        sitting_out: self.sits_out(m),
                        watching: m.watching.is_some(),
                        results: m.results.is_some(),
                        pair_room: self.twos && m.info.pair_room,
                    }),
                    team: self.kept_team(i),
                })
                .collect(),
            status_text: self.status_text(me),
            // (what this member's game knows of them: it refuses rules with a key it doesn't know)
            rules: self.ruleset.rules.for_releases([me.info.release]),
            ruleset: self.ruleset_view(),
            set: self.set.as_ref().map(|s| s.view()),
            pickers: if self.twos { None } else { self.next_pickers(&self.playing()) },
            room_kind: match &self.tournament {
                Some(_) => Some(rooms::TOURNAMENT.to_string()),
                None => self.twos.then(|| rooms::TWOS.to_string()),
            },
            pair_room: self.pair_ready(),
        })
    }

    fn public_entry(&self, games: &HashMap<String, GameDefaults>) -> PublicRoom {
        let host = self.slots[self.host].as_ref().map(|m| m.info.display_name.clone()).unwrap_or_default();
        PublicRoom {
            code: self.code.clone(),
            host,
            players: self.player_count(),
            open_slots: self.open_count(),
            mode: self.mode(),
            status: if matches!(self.phase, Phase::Waiting) { RoomStatus::Waiting } else { RoomStatus::InGame },
            names: self.members().map(|(_, m)| m.info.display_name.clone()).collect(),
            uids: self.members().map(|(_, m)| m.info.uid.to_string()).collect(),
            countries: Vec::new(),
            mains: Vec::new(),
            main_icons: Vec::new(),
            main_icon_labels: Vec::new(),
            badges: Vec::new(),
            wii: if self.members().any(|(_, m)| m.info.wii) {
                self.members().map(|(_, m)| m.info.wii).collect()
            } else {
                Vec::new()
            },
            joinable: self.free_slot().is_some(),
            // Custom rules have no code to look them up by: the list carries them (a published
            // ruleset's are shown by its code, P+ default's not at all).
            ruleset: rooms::RoomRuleset {
                rules: self.custom().then(|| self.ruleset.rules.clone()),
                ..self.ruleset_view()
            },
            name: self.name.clone(),
            friends: self.friends && !self.public,
            game: (!self.game.is_empty()).then(|| self.game.clone()),
            game_name: games.get(&self.game).map(|g| g.name.clone()),
        }
    }
}

/// What a room game ticket did.
#[derive(Debug, Default)]
pub struct TicketOutcome {
    /// The same member's earlier ticket for this start (it is replaced).
    pub replaced: Option<ConnId>,
    /// Every member's ticket is in: answer each of these connections with its response.
    pub matched: Vec<(ConnId, GetTicketResp)>,
    /// Every member's ticket is in: the game to record in `mm_matches` (match history).
    pub record: Option<RoomRecord>,
}

/// A room's game as `mm_matches` records it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomRecord {
    pub match_id: String,
    /// In slot order.
    pub players: Vec<Uuid>,
    /// The room's host (the session's decider).
    pub host: Uuid,
    pub stages: Vec<u16>,
    pub room: common::db::MatchRoom,
    /// The build of the game the room plays ([`MemberInfo::game`]).
    pub game: String,
}

pub struct RoomBook {
    cfg: RoomsConfig,
    rooms: HashMap<String, Room>,
    /// Online connection → the code of its room.
    member_of: HashMap<ConnId, String>,
    /// Room game ticket connection → the code of its room.
    ticket_of: HashMap<ConnId, String>,
    failed_tickets: Vec<(ConnId, String)>,
    /// [`Self::take_watch_stops`].
    watch_stops: Vec<ConnId>,
    /// Rooms whose players changed (code, serial), for [`Self::take_changed`].
    changed: Vec<(String, u64)>,
    join_seq: u64,
    match_counter: u64,
    room_counter: u64,
    create_limiter: RateLimiter<Uuid>,
    join_limiter: RateLimiter<Uuid>,
    request_limiter: RateLimiter<ConnId>,
    /// Members whose slot is kept until their game joins again, after a restart ([`Self::restore`])
    /// or after their connection dropped ([`Self::hold`]): the stand-in connection in their slot (no
    /// real connection has it) → the room's code and until when the slot is kept.
    away: HashMap<ConnId, (String, Instant)>,
    /// The next stand-in connection: they count down from `ConnId::MAX` (real ones count up from 1).
    next_away: ConnId,
    party_limiter: RateLimiter<Uuid>,
    /// 2v2 ticket connection → the code of its player's party.
    search_of: HashMap<ConnId, String>,
    /// Party ticket connection (the pair room's) → the code of its player's party.
    pair_of: HashMap<ConnId, String>,
    /// 2v2 parties that closed when their only player joined another one: the code → that player
    /// and when. Two players who enter each other's codes at once: the second join finds the
    /// first's party gone, its player already in the joiner's own, and is a no-op ([`Self::join`]).
    moved: HashMap<String, (Uuid, Instant)>,
    /// When this mm was first asked anything, and the joins that wait ([`RoomsConfig::settle`]).
    born: Option<Instant>,
    early: Vec<(ConnId, MemberInfo, String)>,
}

/// The pair room's stage (`docs/design/2v2.md`, "The pair room"): P+'s Training Room (srStageKind
/// 0x37), the waiting room's own.
pub const PAIR_ROOM_STAGE: u16 = 0x37;

/// The pair room's rules: a time match with no time limit (P+'s TIME LIMIT "infinite": it plays
/// on forever, no stocks; Sarah's, 2026-11-03), no items (the game makes its Sandbag), the rest
/// P+'s defaults. A ruleset cannot have it (`MatchRules::validate`): only the pair room plays it.
pub fn pair_room_rules() -> MatchRules {
    MatchRules { style: common::rules::Style::Time, time_minutes: 0, ..MatchRules::default() }
}

/// How long a party's code is remembered after its player moved to another party ([`RoomBook::moved`]).
const MOVED_MEMORY: Duration = Duration::from_secs(60);

/// A stage of `ruleset` (its starters, counterpicks or hazard stages) that a build's stage select
/// `select` lacks: such a ruleset is another build's, whatever its `game` says. `select` empty: the
/// build lists none, any stage goes.
pub fn stage_outside(ruleset: &Ruleset, select: &[u16]) -> Option<u16> {
    if select.is_empty() {
        return None;
    }
    let stages = ruleset.stages.starters.iter().chain(&ruleset.stages.counterpicks);
    stages.chain(&ruleset.rules.hazard_stages).find(|s| !select.contains(s)).copied()
}

fn send(out: &mut Vec<Output>, conn: ConnId, m: &impl serde::Serialize) {
    let json = serde_json::to_string(m).expect("room messages serialize");
    out.push(Output::Send { conn, json });
}

fn room_error(out: &mut Vec<Output>, conn: ConnId, op: &str, error: &str) {
    send(out, conn, &RoomError { kind: rooms::ROOM_ERROR.into(), op: op.into(), error: error.into() });
}

impl RoomBook {
    /// The mods' defaults from a new games table (`Input::GamesTable`): rooms made from now on take them; a room of a
    /// game the table no longer has keeps P+'s.
    pub fn set_games(&mut self, games: HashMap<String, GameDefaults>) {
        self.cfg.games = games;
    }

    pub fn new(cfg: RoomsConfig) -> Self {
        let cfg_party_windows = cfg.party_windows.clone();
        RoomBook {
            create_limiter: RateLimiter::new(&cfg.create_windows),
            join_limiter: RateLimiter::new(&cfg.join_windows),
            request_limiter: RateLimiter::new(&cfg.request_windows),
            cfg,
            rooms: HashMap::new(),
            member_of: HashMap::new(),
            ticket_of: HashMap::new(),
            failed_tickets: Vec::new(),
            watch_stops: Vec::new(),
            changed: Vec::new(),
            join_seq: 0,
            match_counter: 0,
            room_counter: 0,
            away: HashMap::new(),
            next_away: ConnId::MAX,
            party_limiter: RateLimiter::new(&cfg_party_windows),
            search_of: HashMap::new(),
            pair_of: HashMap::new(),
            moved: HashMap::new(),
            born: None,
            early: Vec::new(),
        }
    }

    /// mm has only just started ([`RoomsConfig::settle`]).
    fn settling(&mut self, now: Instant) -> bool {
        now.saturating_duration_since(*self.born.get_or_insert(now)) < self.cfg.settle
    }

    /// The joins that waited for the tournaments' rooms, tried again.
    fn join_early(&mut self, now: Instant, out: &mut Vec<Output>) {
        let settling = self.settling(now);
        for (conn, who, code) in std::mem::take(&mut self.early) {
            let known = rooms::parse_typed_room_code(&code).is_some_and(|code| self.rooms.contains_key(&code));
            if settling && !known {
                self.early.push((conn, who, code));
            } else if let Err(e) = self.join(now, conn, &who, &code, out) {
                room_error(out, conn, rooms::ROOM_JOIN, e);
            }
        }
    }

    /// Every room, to put back after mm restarts ([`Self::restore`]): mm saves them when it is
    /// stopped (`server.rs`).
    pub fn save(&self) -> serde_json::Value {
        let rooms: Vec<serde_json::Value> = self
            .rooms
            .values()
            .filter_map(|r| match serde_json::to_value(r) {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::error!(code = %r.code, "room not saved: {e}");
                    None
                }
            })
            .collect();
        serde_json::Value::Array(rooms)
    }

    /// Puts back the rooms the last mm saved ([`Self::save`]), before anyone is online: every
    /// member's slot is kept for [`RoomsConfig::restore_grace`] (`away`) and is theirs again when
    /// their game joins the room. A start under way is called off (its tickets went with the old
    /// mm); a game under way goes on, and is over when its players are back on the room's CSS as
    /// usual. Rooms that cannot be read are logged and left out.
    pub fn restore(&mut self, now: Instant, saved: serde_json::Value) {
        let serde_json::Value::Array(saved) = saved else {
            tracing::error!("saved rooms are not a list: none put back");
            return;
        };
        for v in saved {
            let mut room: Room = match serde_json::from_value(v) {
                Ok(r) => r,
                Err(e) => {
                    tracing::error!("a saved room could not be read: {e}");
                    continue;
                }
            };
            if room.player_count() == 0 {
                continue;
            }
            // A tournament set's room, and the tournament's list came first and made the set a new
            // one: the room with the players in it is the set's. An empty new one goes; one that
            // someone is in already stays the set's, and nothing more starts in this one.
            if let Some(key) = room.tournament.as_ref().filter(|t| !t.over).map(|t| t.key.clone()) {
                let made = self
                    .rooms
                    .values()
                    .find(|r| r.tournament.as_ref().is_some_and(|t| t.key == key && !t.over))
                    .map(|r| (r.code.clone(), r.player_count()));
                match made {
                    Some((code, 0)) => {
                        self.rooms.remove(&code);
                    }
                    Some(_) => {
                        if let Some(t) = room.tournament.as_mut() {
                            t.over = true;
                        }
                        room.set = None;
                    }
                    None => {}
                }
            }
            if self.rooms.contains_key(&room.code) {
                continue;
            }
            if matches!(room.phase, Phase::Starting { .. }) {
                room.phase = Phase::Waiting;
            }
            let until = now + self.cfg.restore_grace;
            for m in room.slots.iter_mut().flatten() {
                m.conn = self.next_away;
                self.next_away -= 1;
                m.ready = false;
                m.watch = false;
                m.watching = None;
                m.results = None;
                m.search = None;
                if room.twos {
                    m.in_game = false;
                }
                self.away.insert(m.conn, (room.code.clone(), until));
                self.join_seq = self.join_seq.max(m.joined);
            }
            self.room_counter = self.room_counter.max(room.serial);
            tracing::info!(
                code = %room.code,
                players = room.player_count(),
                in_game = matches!(room.phase, Phase::InGame { .. }),
                set = ?room.set.as_ref().map(|s| (s.game, s.wins)),
                "room put back after the restart"
            );
            self.rooms.insert(room.code.clone(), room);
        }
    }

    pub fn room_count(&self) -> usize {
        self.rooms.len()
    }

    /// A live room has this code (Brawl Mods rooms take codes no P+ room has).
    pub fn has_code(&self, code: &str) -> bool {
        self.rooms.contains_key(code)
    }

    /// The code of the room this online connection is in.
    pub fn room_of(&self, conn: ConnId) -> Option<&str> {
        self.member_of.get(&conn).map(String::as_str)
    }

    /// Tickets that have to be answered with an error (and closed) by the engine.
    pub fn take_failed_tickets(&mut self) -> Vec<(ConnId, String)> {
        std::mem::take(&mut self.failed_tickets)
    }

    /// The rooms whose players changed since the last call, as (code, serial), each once, in the
    /// order they changed. A room that closed is in it too (and is gone from [`Self::players`]).
    pub fn take_changed(&mut self) -> Vec<(String, u64)> {
        let mut changed = std::mem::take(&mut self.changed);
        let mut seen = HashSet::new();
        changed.retain(|c| seen.insert(c.clone()));
        changed
    }

    /// The online connections and accounts of a room's players in joining order, if the room
    /// with this code is still the one with this serial.
    pub fn players(&self, code: &str, serial: u64) -> Vec<(ConnId, Uuid)> {
        let Some(room) = self.rooms.get(code).filter(|r| r.serial == serial) else { return Vec::new() };
        let mut players: Vec<&Member> =
            room.members().map(|(_, m)| m).filter(|m| !self.away.contains_key(&m.conn)).collect();
        players.sort_by_key(|m| m.joined);
        players.into_iter().map(|m| (m.conn, m.info.uid)).collect()
    }

    /// Public rooms for the launcher: joinable first, then waiting before in game, then fuller,
    /// then older.
    pub fn public_rooms(&self, limit: usize) -> Vec<PublicRoom> {
        let mut list: Vec<(&Room, PublicRoom)> =
            // (Not one whose every player's connection dropped: nobody is there to play.)
            self.rooms
                .values()
                .filter(|r| r.public && r.members().any(|(_, m)| !m.dropped))
                .map(|r| (r, r.public_entry(&self.cfg.games)))
                .collect();
        list.sort_by(|(ra, a), (rb, b)| {
            b.joinable
                .cmp(&a.joinable)
                .then((a.status != RoomStatus::Waiting).cmp(&(b.status != RoomStatus::Waiting)))
                .then(b.players.cmp(&a.players))
                .then(ra.created.cmp(&rb.created))
                .then(a.code.cmp(&b.code))
        });
        list.into_iter().take(limit).map(|(_, p)| p).collect()
    }

    /// A launcher invite to `code` was accepted (accounts, `POST /room-invite` on the status
    /// listener): `uid` may join it while it is invite only (`docs/design/rooms.md` §1.5). Any
    /// room: one made invite only later still lets them in. False when there is no such room.
    pub fn allow_invited(&mut self, code: &str, uid: Uuid) -> bool {
        let Some(code) = rooms::parse_typed_room_code(code) else { return false };
        let Some(room) = self.rooms.get_mut(&code) else { return false };
        if room.allowed.insert(uid) {
            tracing::info!(%code, %uid, "room invite accepted");
        }
        true
    }

    /// Friends-only rooms ([`MmStatus::friend_rooms`](common::rooms::MmStatus::friend_rooms)), in
    /// the order of [`Self::public_rooms`]: accounts lists each to the friends of its players.
    pub fn friend_rooms(&self, limit: usize) -> Vec<PublicRoom> {
        let mut list: Vec<(&Room, PublicRoom)> = self
            .rooms
            .values()
            .filter(|r| !r.public && r.friends && !r.twos)
            .map(|r| (r, r.public_entry(&self.cfg.games)))
            .collect();
        list.sort_by(|(ra, a), (rb, b)| {
            b.joinable
                .cmp(&a.joinable)
                .then((a.status != RoomStatus::Waiting).cmp(&(b.status != RoomStatus::Waiting)))
                .then(b.players.cmp(&a.players))
                .then(ra.created.cmp(&rb.created))
                .then(a.code.cmp(&b.code))
        });
        list.into_iter().take(limit).map(|(_, p)| p).collect()
    }

    /// Every room player's room ([`MmStatus::members`](common::rooms::MmStatus::members)), at most
    /// `limit` players.
    pub fn member_rooms(&self, limit: usize) -> Vec<RoomMember> {
        let mut list = Vec::new();
        for room in self.rooms.values() {
            let entry = room.public_entry(&self.cfg.games);
            for (i, m) in room.members() {
                if list.len() >= limit {
                    return list;
                }
                list.push(RoomMember {
                    uid: m.info.uid.to_string(),
                    code: entry.code.clone(),
                    players: entry.players,
                    open_slots: entry.open_slots,
                    mode: entry.mode,
                    status: entry.status,
                    joinable: entry.joinable && room.tournament.is_none(),
                    host: i == room.host,
                    name: entry.name.clone(),
                    twos: room.twos,
                });
            }
        }
        list
    }

    /// The next game's pickers changed (someone sits out, plays again, joins or left): whoever
    /// gained or lost the pick readies again, since their lock-in said whether they pick (the
    /// game's STAGE_PENDING).
    /// P+ default, a room's ruleset until the host picks one: [`Ruleset::default`] with the server's
    /// match rules and P+'s alternate stages on, as Direct (the user's, 2026-10-27, bug report #164:
    /// players hold L/R/Z on the loser's pick). Not in `Ruleset::default`, which fills a published
    /// ruleset's missing keys: every ruleset written without `alternateStages` keeps it off.
    /// A room of a mod of P+ (`game`, `crate::games`) plays that mod's Direct rules, and its own
    /// starters and counterpicks when it has some (the strikes then fit its starters), under the
    /// mod's name ("Cobalt 1.34 default", as the launcher's "Cobalt 1.34 default rules").
    /// Its stage lists are the game's Ranked ones (a set on it strikes and counterpicks as P+'s
    /// always did); its single games' random stages come from the game's casual list
    /// ([`RoomBook::random_stages`]).
    fn pplus_default(&self, game: &str) -> Ruleset {
        let Some(g) = self.cfg.games.get(game) else {
            return Ruleset {
                rules: self.cfg.rules.rules.clone(),
                alternate_stages: true,
                game: game.into(),
                ..Default::default()
            };
        };
        let mut r = Ruleset {
            name: default_name(&g.name),
            rules: g.rules.rules.clone(),
            alternate_stages: true,
            game: game.into(),
            ..Default::default()
        };
        r.rules.mk_stage_clause |= g.mk_stage_clause;
        r.rules.ics_fd_clause |= g.ics_fd_clause;
        if r.rules.ledge_grab_limit == 0 {
            r.rules.ledge_grab_limit = g.ledge_grab_limit;
        }
        if !g.starters.is_empty() {
            r.strikes = room_set::default_strikes(g.starters.len());
            r.stages = StageLists { starters: g.starters.clone(), counterpicks: g.counterpicks.clone() };
        }
        r
    }

    /// The stages a room's game draws a random stage from (its ticket's `stages`): its ruleset's
    /// lists, but a room on its game's default stage lists (no published ruleset, the lists as the
    /// default has them) draws its single games' stages from the game's casual list, as Unranked
    /// and Direct do (Sarah's board, 2026-12-08: a room's random stages are the casual ones; a set
    /// on the default keeps the Ranked lists, as P+'s always did). A set, strikes and a loser who
    /// picks from the list play the lists themselves.
    fn random_stages(&self, room: &Room) -> Vec<u16> {
        let r = &room.ruleset;
        let lists: Vec<u16> = r.stages.all().collect();
        let single = r.best_of == 0
            && !room.set.as_ref().is_some_and(|s| s.on())
            && matches!(r.stage_choice, StageChoice::LoserPicks | StageChoice::Random | StageChoice::AnyonePicks);
        if !single || room.ruleset_code.is_some() || room.based_on.is_some() {
            return lists;
        }
        if r.stages != self.pplus_default(&room.game).stages {
            return lists;
        }
        let casual = self.cfg.games.get(&room.game).map_or(&self.cfg.casual, |g| &g.casual);
        if casual.is_empty() {
            lists
        } else {
            casual.clone()
        }
    }

    /// The build of the game a room plays (empty: P+).
    pub fn game_of(&self, code: &str) -> Option<&str> {
        self.rooms.get(code).map(|r| r.game.as_str())
    }

    /// A room's items bitfield: its game's.
    fn items_of(&self, game: &str) -> u32 {
        self.cfg.games.get(game).map_or(self.cfg.rules.items, |g| g.rules.items)
    }

    fn settle_pickers(&mut self, code: &str, before: Option<u8>) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        if !matches!(room.phase, Phase::Waiting) {
            return;
        }
        let changed = before.unwrap_or(0) ^ room.next_pickers(&room.playing()).unwrap_or(0);
        for (i, slot) in room.slots.iter_mut().enumerate() {
            if let Some(m) = slot.as_mut().filter(|m| m.ready && changed & (1 << i) != 0) {
                tracing::info!(%code, slot = i + 1, "room stage pick moved: ready taken back");
                m.ready = false;
            }
        }
    }

    fn pickers_now(&self, code: &str) -> Option<u8> {
        self.rooms.get(code).and_then(|r| r.next_pickers(&r.playing()))
    }

    fn broadcast(&self, code: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get(code) else { return };
        for (slot, m) in room.members() {
            if let Some(state) = room.state_for(slot) {
                send(out, m.conn, &state);
            }
        }
    }

    /// One `room-*` request from an online connection.
    pub fn request(&mut self, now: Instant, conn: ConnId, who: &MemberInfo, req: RoomRequest, out: &mut Vec<Output>) {
        let op = req.op();
        if self.request_limiter.check(&conn, now).is_err() {
            return room_error(out, conn, op, msg::TOO_MANY_REQUESTS);
        }
        // A sign of life in a tournament set's room: what a player does, not what their game
        // sends by itself.
        let by_hand = !matches!(
            req,
            RoomRequest::Step { .. }
                | RoomRequest::Result { .. }
                | RoomRequest::Unreachable { .. }
                | RoomRequest::RulesetList
                | RoomRequest::Watch { .. }
                | RoomRequest::Results { .. }
        );
        if let (true, Some(t)) = (
            by_hand,
            self.member_of.get(&conn).and_then(|c| self.rooms.get_mut(c)).and_then(|r| r.tournament.as_mut()),
        ) {
            t.active.insert(who.uid, now);
        }
        if matches!(req, RoomRequest::Create { .. } | RoomRequest::Join { .. } | RoomRequest::Leave) {
            self.early.retain(|(waits, ..)| *waits != conn);
        }
        let result = match req {
            RoomRequest::Create { public, friends, invite, ruleset, remembered } => {
                let invite = invite && !public;
                let friends = friends && !public && !invite;
                self.create(now, conn, who, Listing { public, friends, invite }, false, out).map(|()| {
                    // The room is there at once with its build's default; the ruleset follows its
                    // lookup (one of the room's build: apply_ruleset).
                    if ruleset.is_some() || remembered {
                        if let Some(room) = self.member_of.get(&conn).cloned() {
                            out.push(Output::FetchRuleset(RulesetFetch {
                                conn,
                                uid: who.uid,
                                room,
                                code: ruleset,
                                op: rooms::ROOM_CREATE,
                                remember: false,
                                game: who.game.clone(),
                            }));
                        }
                    }
                })
            }
            RoomRequest::CreateTwos => self.create(now, conn, who, Listing::default(), true, out),
            RoomRequest::Ruleset { code } => self.ruleset_request(conn, who, code, out),
            RoomRequest::RulesetList => {
                // Only rulesets the room's build can play (as `apply_ruleset` takes them): its own
                // game's, with stages its stage select has.
                let game = self.member_of.get(&conn).and_then(|c| self.game_of(c)).unwrap_or(&who.game).to_string();
                let stages = self.cfg.games.get(&game).map(|g| g.stage_select.clone()).unwrap_or_default();
                out.push(Output::FetchRulesetList { conn, uid: who.uid, game, stages });
                Ok(())
            }
            RoomRequest::Join { code } => match self.join(now, conn, who, &code, out) {
                Err(e) if e == msg::ROOM_NOT_FOUND && self.settling(now) => {
                    self.early.push((conn, who.clone(), code));
                    Ok(())
                }
                joined => joined,
            },
            RoomRequest::Leave => match self.member_of.get(&conn).cloned() {
                Some(code) => {
                    self.leave(now, &code, conn, None, true, out);
                    Ok(())
                }
                None => Err(msg::NOT_IN_ROOM),
            },
            other => self.change(now, conn, other, out),
        };
        if let Err(e) = result {
            tracing::debug!(conn, op, "room request refused: {e}");
            room_error(out, conn, op, e);
        }
    }

    fn create(
        &mut self,
        now: Instant,
        conn: ConnId,
        who: &MemberInfo,
        listing: Listing,
        twos: bool,
        out: &mut Vec<Output>,
    ) -> Result<(), &'static str> {
        let limiter = if twos { &mut self.party_limiter } else { &mut self.create_limiter };
        if limiter.check(&who.uid, now).is_err() {
            return Err(msg::ROOMS_TOO_OFTEN);
        }
        if self.rooms.len() >= self.cfg.max_rooms {
            return Err(msg::NO_ROOMS_LEFT);
        }
        let mut rng = rand::thread_rng();
        let code = (0..64)
            .map(|_| rooms::random_room_code(&mut rng))
            .find(|c| !self.rooms.contains_key(c))
            .ok_or(msg::NO_ROOMS_LEFT)?;
        // (A 2v2 party has no game to watch.)
        let watch = !twos && self.wants_watch(conn);
        self.give_up_holds(now, who.uid, out);
        if let Some(old) = self.member_of.get(&conn).cloned() {
            self.leave(now, &old, conn, None, true, out);
        }
        self.join_seq += 1;
        self.room_counter += 1;
        let mut slots: [Option<Member>; ROOM_SLOTS] = Default::default();
        slots[0] = Some(Member {
            conn,
            info: who.clone(),
            joined: self.join_seq,
            ready: false,
            team: 0,
            character: None,
            costume: None,
            skin: None,
            stocks: None,
            hp: None,
            in_game: false,
            wins: 0,
            sitting_out: false,
            watch,
            watching: None,
            results: None,
            dropped: false,
            cut: false,
            search: None,
            pair: None,
        });
        if twos {
            tracing::info!(%code, player = %who.connect_code, "2v2 party created");
        } else {
            let Listing { public, friends, invite } = listing;
            tracing::info!(%code, host = %who.connect_code, public, friends, invite, "room created");
        }
        self.rooms.insert(
            code.clone(),
            Room {
                code: code.clone(),
                name: who.room_name.clone(),
                public: listing.public,
                friends: listing.friends,
                invite: listing.invite,
                allowed: HashSet::from([who.uid]),
                teams: false,
                team_colors: false,
                random_teams: false,
                open: [true, true, false, false],
                slots,
                host: 0,
                phase: Phase::Waiting,
                created: now,
                serial: self.room_counter,
                ruleset: self.pplus_default(&who.game),
                ruleset_code: None,
                based_on: None,
                set: None,
                public_before_pause: None,
                friends_before_pause: None,
                pickers: None,
                pick_owed: false,
                pick_draw: 0,
                game_over_at: None,
                twos,
                tournament: None,
                game: who.game.clone(),
            },
        );
        self.changed.push((code.clone(), self.room_counter));
        self.member_of.insert(conn, code.clone());
        self.broadcast(&code, out);
        Ok(())
    }

    fn join(
        &mut self,
        now: Instant,
        conn: ConnId,
        who: &MemberInfo,
        typed: &str,
        out: &mut Vec<Output>,
    ) -> Result<(), &'static str> {
        if self.join_limiter.check(&who.uid, now).is_err() {
            return Err(msg::JOINS_TOO_OFTEN);
        }
        let code = rooms::parse_typed_room_code(typed).ok_or(msg::ROOM_NOT_FOUND)?;
        let mine = self.member_of.get(&conn).cloned();
        let in_party = mine.as_ref().and_then(|c| self.rooms.get(c)).is_some_and(|r| r.twos);
        let Some(room) = self.rooms.get(&code) else {
            // Two players who entered each other's party codes at once: the first join moved its
            // player into the other's party, whose own code is gone; this second join finds that
            // player already beside it. Nothing to do: the answer is the party's state.
            let moved_here = self.moved.get(&code).is_some_and(|(uid, at)| {
                now.saturating_duration_since(*at) < MOVED_MEMORY
                    && mine
                        .as_ref()
                        .and_then(|c| self.rooms.get(c))
                        .is_some_and(|r| r.twos && r.members().any(|(_, m)| m.info.uid == *uid))
            });
            if let (true, Some(mine)) = (moved_here, mine) {
                tracing::info!(%code, party = %mine, player = %who.connect_code, "2v2 party joined both ways at once");
                self.broadcast(&mine, out);
                return Ok(());
            }
            return Err(msg::ROOM_NOT_FOUND);
        };
        // The 2V2 character select's partner panel takes 2v2 party codes only.
        if in_party && !room.twos {
            return Err(msg::NOT_A_PARTY);
        }
        // A room plays one build of the game: its creator's.
        if room.game != who.game {
            return Err(msg::ROOM_OTHER_GAME);
        }
        if room.slot_of(conn).is_some() {
            // Already in it: the answer is the state, as for a join.
            self.broadcast(&code, out);
            return Ok(());
        }
        // Back after mm restarted or their connection dropped: their own slot, as it was
        // (`restore`, `hold`).
        let back = room
            .members()
            .find(|(_, m)| m.info.uid == who.uid && self.away.contains_key(&m.conn))
            .map(|(i, m)| (i, m.conn));
        if let Some((slot, stand_in)) = back {
            if let Some(old) = self.member_of.get(&conn).cloned() {
                self.leave(now, &old, conn, None, true, out);
            }
            self.away.remove(&stand_in);
            let before = self.pickers_now(&code);
            let Some(room) = self.rooms.get_mut(&code) else { return Err(msg::ROOM_NOT_FOUND) };
            let Some(m) = room.slots[slot].as_mut() else { return Err(msg::ROOM_NOT_FOUND) };
            m.conn = conn;
            m.info = who.clone();
            let why = if std::mem::take(&mut m.dropped) { "the connection dropped" } else { "the restart" };
            tracing::info!(%code, player = %who.connect_code, slot = slot + 1, "back in the room after {why}");
            self.changed.push((code.clone(), room.serial));
            self.member_of.insert(conn, code.clone());
            self.settle_pickers(&code, before);
            self.broadcast(&code, out);
            return Ok(());
        }
        if room.twos {
            if room.members().any(|(_, m)| m.in_game) {
                return Err(msg::PARTY_IN_GAME);
            }
            if room.free_slot().is_none() {
                return Err(msg::PARTY_FULL);
            }
        }
        // Invite only (rooms.md §1.5): its code lets in only who was in it or was invited to it.
        if room.invite && !room.public && !room.allowed.contains(&who.uid) {
            tracing::info!(%code, player = %who.connect_code, "room join refused: invite only");
            return Err(msg::ROOM_INVITE_ONLY);
        }
        // A set that waits keeps its missing players' slots for them (room-rules.md A).
        let reserved = room.set.as_ref().map(|s| s.reserved()).unwrap_or_default();
        let seat = match &room.tournament {
            Some(_) => Some(room.tourney_seat(who.uid).ok_or(msg::ROOM_NOT_FOUND)?),
            None => None,
        };
        let slot = match (seat, reserved.iter().find(|(kept, uid)| *uid == who.uid && room.open[*kept])) {
            (Some((own, _)), _) if room.slots[own].is_none() => own,
            (Some(_), _) => return Err(msg::ROOM_FULL),
            (None, Some((kept, _))) if room.slots[*kept].is_none() => *kept,
            _ => (0..ROOM_SLOTS)
                .find(|&i| room.open[i] && room.slots[i].is_none() && !reserved.iter().any(|(k, _)| *k == i))
                .ok_or(msg::ROOM_FULL)?,
        };
        let watch = !room.twos && self.wants_watch(conn);
        self.give_up_holds(now, who.uid, out);
        if let Some(old) = self.member_of.get(&conn).cloned() {
            let alone_in_party = self.rooms.get(&old).is_some_and(|r| r.twos && r.player_count() == 1);
            self.leave(now, &old, conn, None, true, out);
            if alone_in_party {
                self.moved.retain(|_, (_, at)| now.saturating_duration_since(*at) < MOVED_MEMORY);
                self.moved.insert(old, (who.uid, now));
            }
        }
        // A party searching without this player: its search stops, everyone readies again together.
        self.stop_party_search(&code, &msg::partner(&who.display_name, "joined"), out);
        let before = self.pickers_now(&code);
        self.join_seq += 1;
        let seq = self.join_seq;
        let Some(room) = self.rooms.get_mut(&code) else { return Err(msg::ROOM_NOT_FOUND) };
        room.slots[slot] = Some(Member {
            conn,
            info: who.clone(),
            joined: seq,
            ready: false,
            // Default colours by slot: red, blue, green, red (a valid split for 4). A tournament
            // set's sides are its teams.
            team: seat.map_or(slot as u8 % TEAM_COUNT, |(_, team)| team),
            character: None,
            costume: None,
            skin: None,
            stocks: None,
            hp: None,
            in_game: false,
            wins: 0,
            // Joiners play (the user's, 2026-10-18): the next game waits for them to ready.
            sitting_out: false,
            watch,
            watching: None,
            results: None,
            dropped: false,
            cut: false,
            search: None,
            pair: None,
        });
        // RANDOM teams: the new player goes on the smaller team (Sarah's board, 2026-11-30).
        room.onto_smaller_team(slot);
        tracing::info!(%code, player = %who.connect_code, slot = slot + 1, "joined room");
        if room.player_count() == 1 {
            // The first one into a room that was kept empty is its host.
            room.host = slot;
        }
        if let Some(t) = room.tournament.as_mut() {
            t.active.insert(who.uid, now);
        }
        room.allowed.insert(who.uid);
        if let Some(set) = room.set.as_mut() {
            if set.back(who.uid) {
                tracing::info!(%code, game = set.game, "room set goes on");
            }
        }
        room.settle_privacy();
        self.changed.push((code.clone(), room.serial));
        self.member_of.insert(conn, code.clone());
        self.settle_pickers(&code, before);
        self.broadcast(&code, out);
        Ok(())
    }

    /// Removes a member. `reason` goes to the member in `room-left` (with `notify`); a member whose
    /// connection is gone is not told.
    fn leave(
        &mut self,
        now: Instant,
        code: &str,
        conn: ConnId,
        reason: Option<&str>,
        notify: bool,
        out: &mut Vec<Output>,
    ) {
        self.member_of.remove(&conn);
        self.away.remove(&conn);
        let before = self.pickers_now(code);
        if notify {
            send(
                out,
                conn,
                &RoomLeft { kind: rooms::ROOM_LEFT.into(), code: code.into(), reason: reason.map(String::from) },
            );
        }
        let Some(room) = self.rooms.get_mut(code) else { return };
        let Some(slot) = room.slot_of(conn) else { return };
        let gone = room.slots[slot].take();
        // The host closed their slot: an invite-only room no longer lets them back in.
        if let (Some(m), true) = (gone.as_ref(), reason == Some(msg::REMOVED) || reason == Some(msg::BANNED)) {
            room.allowed.remove(&m.info.uid);
        }
        if gone.as_ref().is_some_and(|m| m.watch) {
            self.watch_stops.push(conn);
        }
        if room.twos {
            // A 2v2 party: the leaver's search is over, and so is the partner's (they search
            // together or not at all).
            if let Some(t) = gone.as_ref().and_then(|m| m.search) {
                self.search_of.remove(&t);
                self.failed_tickets.push((t, msg::NOT_IN_PARTY.into()));
            }
            if let Some(t) = gone.as_ref().and_then(|m| m.pair.as_ref()) {
                self.pair_of.remove(&t.conn);
                self.failed_tickets.push((t.conn, msg::NOT_IN_PARTY.into()));
            }
            let why = msg::partner(gone.as_ref().map_or("Your partner", |m| m.info.display_name.as_str()), "left");
            for m in room.slots.iter_mut().flatten() {
                if let Some(t) = m.search.take() {
                    self.search_of.remove(&t);
                    self.failed_tickets.push((t, why.clone()));
                }
                if let Some(t) = m.pair.take() {
                    self.pair_of.remove(&t.conn);
                    self.failed_tickets.push((t.conn, why.clone()));
                }
                m.ready = false;
            }
        }
        if let (Some(set), Some(m)) = (room.set.as_mut(), gone.as_ref()) {
            if let Some(side) = set.side_of(m.info.uid) {
                if !set.on() {
                    // Another player after this set: the next one starts from 0-0 (decision B). A
                    // tournament's set has no next one: its result stays.
                    if room.tournament.is_none() {
                        room.set = None;
                    }
                } else if reason == Some(msg::REMOVED) || reason == Some(msg::BANNED) {
                    // The host closed their slot, or the account was banned: their side forfeits
                    // the set (decision A) instead of the set waiting for them.
                    set.forfeit(side);
                    tracing::info!(%code, side, "room set forfeited");
                } else if set.left(m.info.uid) {
                    tracing::info!(%code, side, game = set.game - 1, "room set game lost by leaving");
                    if let Some(t) = room.tournament.as_mut() {
                        let game =
                            rooms::TournamentGame { winner: 1 - side as u8, stage: None, characters: t.chars.clone() };
                        t.games.push(game);
                        t.quit_stage = None;
                        t.settled = true;
                    }
                }
            }
        }
        room.settle_privacy();
        // A picker who left picks nothing (the pick is owed to the next game's players).
        if let Some(p) = room.pickers.as_mut() {
            *p &= !(1 << slot);
        }
        self.changed.push((code.to_string(), room.serial));
        tracing::info!(
            %code,
            player = gone.as_ref().map(|m| m.info.connect_code.as_str()).unwrap_or(""),
            slot = slot + 1,
            reason = reason.unwrap_or("left"),
            "left room"
        );
        if room.player_count() == 0 {
            if let Phase::Starting { tickets, .. } = &room.phase {
                for t in tickets.values() {
                    self.ticket_of.remove(&t.conn);
                    self.failed_tickets.push((t.conn, msg::PLAYER_LEFT.into()));
                }
            }
            for (c, room_code) in self.ticket_of.clone() {
                if room_code == code {
                    self.ticket_of.remove(&c);
                }
            }
            if room.tournament.as_ref().is_some_and(|t| !t.over) {
                // Kept for its set's players until the tournament stops asking for it.
                room.phase = Phase::Waiting;
                return;
            }
            self.rooms.remove(code);
            tracing::info!(%code, "room closed");
            return;
        }
        if slot == room.host {
            // The earliest-joined player takes over (`docs/design/rooms.md` #9).
            if let Some((next, m)) = room.members().min_by_key(|(_, m)| m.joined) {
                tracing::info!(%code, host = %m.info.connect_code, "room host handed over");
                room.host = next;
            }
        }
        // A start waits only for its players' tickets: someone who sits it out may leave.
        let (starting, in_game) = (
            matches!(&room.phase, Phase::Starting { players, .. } if players.contains(&slot)),
            matches!(room.phase, Phase::InGame { .. }),
        );
        if starting {
            self.cancel_start(code, msg::PLAYER_LEFT, out);
        } else if in_game {
            self.maybe_game_over(now, code, out);
        }
        self.settle_pickers(code, before);
        self.broadcast(code, out);
        self.maybe_start(now, code, out);
    }

    /// A 2v2 party's search stops (a player joined it): every player's 2v2 ticket fails with `why`
    /// and every ready goes, so its players ready up again together.
    fn stop_party_search(&mut self, code: &str, why: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get_mut(code).filter(|r| r.twos) else { return };
        let mut stopped = false;
        for m in room.slots.iter_mut().flatten() {
            if let Some(t) = m.search.take() {
                self.search_of.remove(&t);
                self.failed_tickets.push((t, why.into()));
                stopped = true;
            }
            stopped |= std::mem::take(&mut m.ready);
        }
        self.end_pair(code, why);
        if stopped {
            tracing::info!(%code, "2v2 party search stopped: {why}");
            self.broadcast(code, out);
        }
    }

    /// The number of players in a 2v2 party (its players search together: a party's tickets are
    /// one unit once this many are in), `None` if no such party.
    pub fn party_size(&self, code: &str) -> Option<usize> {
        self.rooms.get(code).filter(|r| r.twos).map(|r| r.player_count())
    }

    /// A verified 2v2 ticket (`create-ticket` mode 5) naming party `code`: the player searches with
    /// it from now on (ready, out of their last match). `Err`: the refusal.
    pub fn party_ticket(
        &mut self,
        ticket: ConnId,
        uid: Uuid,
        code: &str,
        out: &mut Vec<Output>,
    ) -> Result<(), &'static str> {
        let room = self.rooms.get_mut(code).filter(|r| r.twos).ok_or(msg::ROOM_NOT_FOUND)?;
        let slot = room.members().find(|(_, m)| m.info.uid == uid).map(|(i, _)| i).ok_or(msg::NOT_IN_PARTY)?;
        let m = room.slots[slot].as_mut().ok_or(msg::NOT_IN_PARTY)?;
        if let Some(old) = m.search.replace(ticket) {
            self.search_of.remove(&old);
        }
        m.ready = true;
        m.in_game = false;
        self.search_of.insert(ticket, code.to_string());
        tracing::info!(%code, slot = slot + 1, player = %m.info.connect_code, "2v2 party player searching");
        self.broadcast(code, out);
        Ok(())
    }

    /// A 2v2 party's tickets were matched (`uids` its players in the match): they are in it until
    /// they search again or are back on the party's CSS (`room-back`).
    pub fn party_matched(&mut self, code: &str, uids: &[Uuid], out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get_mut(code).filter(|r| r.twos) else { return };
        for m in room.slots.iter_mut().flatten().filter(|m| uids.contains(&m.info.uid)) {
            if let Some(t) = m.search.take() {
                self.search_of.remove(&t);
            }
            m.ready = false;
            m.in_game = true;
        }
        self.end_pair(code, msg::PARTY_IN_GAME);
        self.broadcast(code, out);
    }

    /// A 2v2 ticket ended unmatched (cancelled, failed, its game gone): its player stops searching,
    /// and so does their partner, whose ticket fails ("bob cancelled").
    fn party_ticket_gone(&mut self, ticket: ConnId, out: &mut Vec<Output>) {
        let Some(code) = self.search_of.remove(&ticket) else { return };
        let Some(room) = self.rooms.get_mut(&code) else { return };
        let Some(name) =
            room.members().find(|(_, m)| m.search == Some(ticket)).map(|(_, m)| m.info.display_name.clone())
        else {
            return;
        };
        let why = msg::partner(&name, "cancelled");
        for m in room.slots.iter_mut().flatten() {
            if m.search == Some(ticket) {
                m.search = None;
            } else if let Some(t) = m.search.take() {
                self.search_of.remove(&t);
                self.failed_tickets.push((t, why.clone()));
            }
            m.ready = false;
        }
        self.end_pair(&code, &why);
        tracing::info!(%code, "2v2 party search ended: {name}'s ticket");
        self.broadcast(&code, out);
    }

    /// A party's pair room is over before both of its tickets were in (its search stopped, a
    /// player left or went into a match): the party tickets still waiting fail with `why`.
    fn end_pair(&mut self, code: &str, why: &str) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        for m in room.slots.iter_mut().flatten() {
            if let Some(t) = m.pair.take() {
                self.pair_of.remove(&t.conn);
                self.failed_tickets.push((t.conn, why.to_string()));
            }
        }
    }

    /// Whether `code` is a 2v2 party: a room game ticket (mode 3) naming one is a party ticket
    /// ([`Self::pair_ticket`]).
    pub fn is_party(&self, code: &str) -> bool {
        self.rooms.get(code).is_some_and(|r| r.twos)
    }

    /// A verified party ticket (`create-ticket` mode 3 naming the player's 2v2 party; `docs/design/
    /// 2v2.md`, "The pair room"): while both players of the party search, their games connect to
    /// each other and play the waiting room together. Once both players' tickets are in, each gets
    /// a `get-ticket-resp` with the two of them on their slots' ports, the party's host deciding,
    /// the Training Room as the only stage and the pair room's rules. Nothing of it is recorded:
    /// it is no match (no history, no live game, no chat group). `Err`: the refusal (the game
    /// waits on alone).
    pub fn pair_ticket(
        &mut self,
        conn: ConnId,
        addr: SocketAddrV4,
        addr6: Option<SocketAddrV6>,
        lan: String,
        uid: Uuid,
        code: &str,
    ) -> Result<TicketOutcome, &'static str> {
        let room = self.rooms.get_mut(code).filter(|r| r.twos).ok_or(msg::ROOM_NOT_FOUND)?;
        let slot = room.members().find(|(_, m)| m.info.uid == uid).map(|(i, _)| i).ok_or(msg::NOT_IN_PARTY)?;
        if !room.pair_ready() {
            return Err(msg::PARTY_NOT_SEARCHING);
        }
        let mut outcome = TicketOutcome::default();
        let m = room.slots[slot].as_mut().ok_or(msg::NOT_IN_PARTY)?;
        if let Some(old) = m.pair.replace(StartTicket { conn, addr, addr6, lan }) {
            if old.conn != conn {
                self.pair_of.remove(&old.conn);
                outcome.replaced = Some(old.conn);
            }
        }
        self.pair_of.insert(conn, code.to_string());
        if !room.members().all(|(_, m)| m.pair.is_some()) {
            tracing::info!(%code, slot = slot + 1, "2v2 pair room: party ticket waiting");
            return Ok(outcome);
        }
        self.match_counter += 1;
        let match_id = format!(
            "mode.pair-{code}-{}-{:x}",
            Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            self.match_counter
        );
        let tickets: Vec<(usize, StartTicket)> =
            room.slots.iter_mut().enumerate().filter_map(|(i, m)| Some((i, m.as_mut()?.pair.take()?))).collect();
        let players: Vec<Player> = tickets
            .iter()
            .filter_map(|(i, t)| {
                let m = room.slots[*i].as_ref()?;
                Some(Player {
                    uid: m.info.uid.to_string(),
                    display_name: m.info.display_name.clone(),
                    connect_code: m.info.connect_code.clone(),
                    port: *i as u8 + 1,
                    is_local_player: false,
                    ip_address: t.addr.to_string(),
                    ip_address_lan: t.lan.clone(),
                    ip_address6: t.addr6.map(common::probe6::endpoint_text),
                    chat_messages: common::DEFAULT_CHAT_MESSAGES.iter().map(|s| s.to_string()).collect(),
                    rank: None,
                    is_bot: false,
                })
            })
            .collect();
        for (i, t) in &tickets {
            let mut ps = players.clone();
            for p in &mut ps {
                p.is_local_player = p.port as usize == i + 1;
            }
            outcome.matched.push((
                t.conn,
                GetTicketResp {
                    kind: GET_TICKET_RESP.into(),
                    match_id: Some(match_id.clone()),
                    is_host: Some(*i == room.host),
                    players: Some(ps),
                    stages: Some(vec![PAIR_ROOM_STAGE]),
                    items: Some(0),
                    rules: Some(pair_room_rules()),
                    ..Default::default()
                },
            ));
            self.pair_of.remove(&t.conn);
        }
        tracing::info!(
            %code,
            %match_id,
            players = ?players.iter().map(|p| format!("{}@{}", p.connect_code, p.ip_address)).collect::<Vec<_>>(),
            "2v2 pair room matched"
        );
        Ok(outcome)
    }

    /// A party ticket's connection went away (answered, cancelled, its game gone).
    fn pair_ticket_gone(&mut self, ticket: ConnId) {
        let Some(code) = self.pair_of.remove(&ticket) else { return };
        let Some(room) = self.rooms.get_mut(&code) else { return };
        for m in room.slots.iter_mut().flatten() {
            if m.pair.as_ref().is_some_and(|t| t.conn == ticket) {
                m.pair = None;
            }
        }
    }

    /// Requests that change a room the connection is in.
    fn change(
        &mut self,
        now: Instant,
        conn: ConnId,
        req: RoomRequest,
        out: &mut Vec<Output>,
    ) -> Result<(), &'static str> {
        let code = self.member_of.get(&conn).cloned().ok_or(msg::NOT_IN_ROOM)?;
        let before = self.pickers_now(&code);
        let room = self.rooms.get_mut(&code).ok_or(msg::NOT_IN_ROOM)?;
        let me = room.slot_of(conn).ok_or(msg::NOT_IN_ROOM)?;
        let is_host = me == room.host;
        let waiting = matches!(room.phase, Phase::Waiting);
        let starting = matches!(room.phase, Phase::Starting { .. });
        let mut kick: Option<ConnId> = None;
        // A tournament set's room: its slots, teams, set and its length are the tournament's. The
        // rules are the host's to change, as in any room.
        if room.tournament.is_some()
            && matches!(
                req,
                RoomRequest::Slot { .. }
                    | RoomRequest::Teams { .. }
                    | RoomRequest::Public { .. }
                    | RoomRequest::SitOut { .. }
                    | RoomRequest::Team { .. }
                    | RoomRequest::Set { .. }
                    | RoomRequest::BestOf { .. }
            )
        {
            return Err(msg::TOURNAMENT_SET);
        }
        // A 2v2 party has no settings, slots, teams or sets: its players ready up and come back.
        if room.twos {
            let m = room.slots[me].as_mut().ok_or(msg::NOT_IN_ROOM)?;
            match req {
                RoomRequest::Ready { ready, character, costume, skin, .. } => {
                    if m.in_game {
                        return Err(msg::BETWEEN_GAMES);
                    }
                    // A player searching stays searching until their ticket ends: their game's
                    // own coin moves change only what the partner sees.
                    m.ready = ready || m.search.is_some();
                    m.character = character;
                    m.costume = costume;
                    m.skin = skin;
                }
                RoomRequest::Back { .. } => m.in_game = false,
                RoomRequest::Results { on } => m.results = on.then(|| m.results.unwrap_or(now)),
                _ => return Err(msg::NOT_IN_A_PARTY),
            }
            self.broadcast(&code, out);
            return Ok(());
        }
        match req {
            RoomRequest::Slot { slot, open } => {
                let s = slot as usize - 1;
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if !waiting {
                    return Err(msg::BETWEEN_GAMES);
                }
                // Closing the held slot of a set player who left forfeits the set for their side
                // (decision A); a 1v1 room keeps its two slots open.
                let held = room
                    .set
                    .as_ref()
                    .and_then(|x| x.reserved().iter().find(|(k, _)| *k == s).and_then(|(_, uid)| x.side_of(*uid)));
                if let (false, Some(side), true) = (open, held, room.slots[s].is_none()) {
                    if let Some(set) = room.set.as_mut() {
                        set.forfeit(side);
                    }
                    tracing::info!(%code, side, "room set forfeited (held slot closed)");
                    if room.open_count() > 2 {
                        room.open[s] = false;
                    }
                    room.settle_privacy();
                    self.broadcast(&code, out);
                    return Ok(());
                }
                // Closing a set player's slot (a kick) forfeits the set; anything else waits for it.
                let kicks_a_set_player = !open
                    && room.slots[s]
                        .as_ref()
                        .is_some_and(|m| room.set.as_ref().is_some_and(|x| x.side_of(m.info.uid).is_some()));
                if room.set_on() && !kicks_a_set_player {
                    return Err(msg::SET_ON);
                }
                if open {
                    room.open[s] = true;
                } else if room.open[s] {
                    if s == me {
                        return Err(msg::OWN_SLOT);
                    }
                    // Closing an occupied slot removes its player, who may join again once a slot
                    // is open (`docs/design/rooms.md` #10). With two open the slot stays open: the
                    // host of a 1v1 room can remove a player too (player feedback 2026-10-12).
                    kick = room.slots[s].as_ref().map(|m| m.conn);
                    if room.open_count() > 2 {
                        room.open[s] = false;
                    } else if kick.is_none() {
                        return Err(msg::MIN_OPEN_SLOTS);
                    }
                }
            }
            RoomRequest::Teams { on, colors, random } => {
                // RANDOM in the teams' costumes or in the rainbow team battle (Sarah's board,
                // 2026-12-01; the rainbow one only before it).
                let random = on && random;
                let colors = on && colors;
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if !waiting {
                    return Err(msg::BETWEEN_GAMES);
                }
                if room.set_on() {
                    return Err(msg::SET_ON);
                }
                if room.teams != on || room.team_colors != colors || room.random_teams != random {
                    let was_random = room.teams && room.random_teams;
                    room.teams = on;
                    room.team_colors = colors;
                    room.random_teams = random;
                    room.set = None;
                    // Everyone's lock-in was made for the other mode (with the team colours, a
                    // costume of the team's; with RANDOM, another team).
                    for m in room.slots.iter_mut().flatten() {
                        m.ready = false;
                    }
                    // Picking RANDOM deals, also when the host goes round to it again. From one
                    // RANDOM to the other only the costumes change: the teams stay.
                    if random && !was_random {
                        tracing::info!(%code, "room random teams dealt");
                        room.deal_teams();
                    }
                }
            }
            RoomRequest::Public { public, friends, invite } => {
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                let invite = invite && !public;
                let friends = friends && !public && !invite;
                room.public = public;
                room.friends = friends;
                // A set that waits leaves it as it is: an invite-only room already lets the
                // player it waits for back, and no one else.
                room.invite = invite;
                // The host's choice while a set waits is the one the room goes back to.
                if room.public_before_pause.is_some() {
                    room.public_before_pause = Some(public);
                    room.friends_before_pause = Some(friends);
                    room.public = false;
                    room.friends = false;
                }
            }
            RoomRequest::Ready { ready, character, costume, skin, stocks, hp } => {
                if starting {
                    return Err(msg::ROOM_STARTING);
                }
                let outside_set = room.slots[me].as_ref().is_some_and(|m| !m.sitting_out && room.sits_out(m));
                let m = room.slots[me].as_mut().ok_or(msg::NOT_IN_ROOM)?;
                if m.in_game {
                    return Err(msg::BETWEEN_GAMES);
                }
                if ready && outside_set {
                    return Err(msg::SET_SIT_OUT);
                }
                // A game that cannot play a newer one in the room (bug report #406): refused (red on
                // the CSS), as a game too old to play; the host can sit it out.
                if ready {
                    if let Some(newer) = room.newer_netcode_than(me) {
                        let text = msg::netcode_differs(&newer.info.display_name, true);
                        tracing::info!(%code, slot = me + 1, "ready refused: netcode older than a player's");
                        room_error(out, conn, rooms::ROOM_READY, &text);
                        return Ok(());
                    }
                }
                let m = room.slots[me].as_mut().ok_or(msg::NOT_IN_ROOM)?;
                // Ready or not, the coin's character (none: in the hand), shown to the others.
                m.ready = ready;
                m.character = character;
                m.costume = costume;
                m.skin = skin;
                m.stocks = stocks.filter(|_| ready);
                m.hp = hp.filter(|_| ready);
                // A ready plays (the game sends `room-sit-out` first; an older one only readies),
                // and is back from watching.
                if ready {
                    m.sitting_out = false;
                    m.watching = None;
                    m.results = None;
                }
            }
            RoomRequest::SitOut { slot, sit_out } => {
                let s = slot as usize - 1;
                if s != me && !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if starting {
                    return Err(msg::ROOM_STARTING);
                }
                let m = room.slots[s].as_ref().ok_or(msg::INVALID_REQUEST)?;
                if m.in_game {
                    return Err(msg::BETWEEN_GAMES);
                }
                // A set that is on is played by its sides to the end; everyone else waits for it.
                if room.set_on() {
                    return Err(msg::SET_SIT_OUT);
                }
                let m = room.slots[s].as_mut().ok_or(msg::INVALID_REQUEST)?;
                let back = m.sitting_out && !sit_out;
                if m.sitting_out != sit_out {
                    tracing::info!(%code, slot, sit_out, by = me + 1, "room sit out");
                }
                m.sitting_out = sit_out;
                if sit_out {
                    m.ready = false;
                }
                // RANDOM teams: back to playing, onto the smaller team, as a new player.
                if back {
                    room.onto_smaller_team(s);
                }
            }
            RoomRequest::Results { on } => {
                let m = room.slots[me].as_mut().ok_or(msg::NOT_IN_ROOM)?;
                m.results = on.then(|| m.results.unwrap_or(now));
                // Their game shows the results, not the CSS: no ready from before stays.
                if on {
                    m.ready = false;
                }
            }
            RoomRequest::Watch { want, watching } => {
                let played = room.slots[me].as_ref().is_some_and(|m| room.played_game(m));
                let m = room.slots[me].as_mut().ok_or(msg::NOT_IN_ROOM)?;
                if let Some(w) = want {
                    if m.watch && !w {
                        self.watch_stops.push(conn);
                    }
                    m.watch = w;
                }
                let Some(w) = watching else {
                    // Nothing the room shows changed.
                    return Ok(());
                };
                if w != m.watching.is_some() {
                    tracing::info!(%code, slot = me + 1, watching = w, "room watch");
                }
                // A player of the game is in it (or played it), not watching it.
                let since = m.watching.unwrap_or(now);
                m.watching = (w && !m.in_game && !played).then_some(since);
                // Their game shows the match, not the CSS: no ready from before stays.
                if m.watching.is_some() {
                    m.ready = false;
                }
            }
            RoomRequest::Team { team } => {
                if starting {
                    return Err(msg::ROOM_STARTING);
                }
                let m = room.slots[me].as_mut().ok_or(msg::NOT_IN_ROOM)?;
                if m.in_game {
                    return Err(msg::BETWEEN_GAMES);
                }
                m.team = team.min(TEAM_COUNT - 1);
            }
            RoomRequest::Back { pickers, wins } => {
                // Only a player of the game knows who picks next (the last to come back saw the
                // game end); of its pickers, those who left the room meanwhile pick nothing.
                let still_here = match &room.phase {
                    Phase::InGame { players, .. } => players
                        .iter()
                        .filter(|(i, uid)| room.slots[*i].as_ref().is_some_and(|m| m.info.uid == *uid))
                        .fold(0u8, |bits, (i, _)| bits | 1 << i),
                    _ => 0,
                };
                let played = room.slots[me].as_ref().is_some_and(|m| m.in_game);
                if let Some(m) = room.slots[me].as_mut() {
                    if m.in_game {
                        if let Some(p) = pickers {
                            room.pickers = Some(p & still_here);
                            room.pick_owed = p != 0;
                            room.pick_draw = rand::random();
                        }
                    }
                    m.in_game = false;
                    m.cut = false;
                }
                // The games each slot won (bug report #196): every player's game saw the same
                // games end, but one that left the session early saw fewer, so the lowest count.
                if let (true, Some(w), Phase::InGame { wins: room_wins, .. }) = (played, wins, &mut room.phase) {
                    let both = room_wins.map_or(w, |r| std::array::from_fn(|i| r[i].min(w[i])));
                    *room_wins = Some(both);
                }
                self.maybe_game_over(now, &code, out);
            }
            RoomRequest::Rules { rules } => {
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if !waiting {
                    return Err(msg::BETWEEN_GAMES);
                }
                if room.set_on() {
                    return Err(msg::SET_ON);
                }
                // The game's rules menu has no line for the Ice Climbers clause or the ledge grab
                // limit (set in the launcher only): an edit there keeps the room's.
                let mut rules = rules;
                rules.ics_fd_clause = room.ruleset.rules.ics_fd_clause;
                rules.ledge_grab_limit = room.ruleset.rules.ledge_grab_limit;
                if room.ruleset.rules != rules {
                    room.ruleset.rules = rules;
                    room.edited();
                }
            }
            RoomRequest::BestOf { best_of } => {
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if !waiting {
                    return Err(msg::BETWEEN_GAMES);
                }
                if room.set_on() {
                    return Err(msg::SET_ON);
                }
                if room.ruleset.best_of != best_of {
                    room.ruleset = room.with_best_of(best_of)?;
                    tracing::info!(%code, best_of, "room best of");
                    room.edited();
                }
            }
            RoomRequest::Stages { stages, stage_choice } => {
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if !waiting {
                    return Err(msg::BETWEEN_GAMES);
                }
                if room.set_on() {
                    return Err(msg::SET_ON);
                }
                let r = room.with_stages(stages, stage_choice)?;
                if r != room.ruleset {
                    tracing::info!(%code, stages = ?r.stages, choice = ?r.stage_choice, "room stages");
                    room.ruleset = r;
                    room.edited();
                }
            }
            RoomRequest::Format(f) => {
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                if !waiting {
                    return Err(msg::BETWEEN_GAMES);
                }
                if room.set_on() {
                    return Err(msg::SET_ON);
                }
                let r = room.with_format(&f)?;
                if r != room.ruleset {
                    tracing::info!(%code, choice = ?r.stage_choice, strikes = ?r.strikes, bans = r.bans, dsr = r.dsr,
                        alternates = r.alternate_stages, "room format");
                    room.ruleset = r;
                    room.edited();
                }
            }
            RoomRequest::Result { game, winner_side, stage } => {
                let uid = room.slots[me].as_ref().map(|m| m.info.uid).ok_or(msg::NOT_IN_ROOM)?;
                let mut late = room.late_set();
                let set = late.as_mut().or(room.set.as_mut()).ok_or(msg::NO_SET_GAME)?;
                let reported = set.report(uid, game, winner_side, stage);
                if let (Some(set), Some(t)) = (late, room.tournament.as_mut()) {
                    match reported {
                        room_set::Reported::Waiting | room_set::Reported::Ignored => t.late = Some(set),
                        _ => room.set = Some(set),
                    }
                }
                match reported {
                    room_set::Reported::Ignored => return Err(msg::NO_SET_GAME),
                    r => {
                        tracing::info!(%code, game, winner_side, stage, ?r, "set game reported");
                        // Each game of the set the players agree on (a quit or a runback is not one).
                        if let (room_set::Reported::Counted, Some(ruleset)) = (r, &room.ruleset_code) {
                            out.push(Output::RulesetPlayed { code: ruleset.clone() });
                        }
                        if let Some(t) = room.tournament.as_mut() {
                            match r {
                                room_set::Reported::Counted => {
                                    // A draw is a game of nobody's.
                                    if winner_side <= 1 {
                                        t.games.push(rooms::TournamentGame {
                                            winner: winner_side,
                                            stage: Some(stage),
                                            characters: t.chars.clone(),
                                        });
                                    }
                                    t.quit_stage = None;
                                    t.settled = true;
                                }
                                room_set::Reported::Voided => {
                                    t.quit_stage = Some(stage);
                                    t.settled = true;
                                }
                                // Played, but not counted: its players can say who won it.
                                room_set::Reported::Differ => t.quit_stage = Some(stage),
                                _ => {}
                            }
                            // The tournament ended the set while this game was played: no next
                            // one (the players' games end the session when the set is gone).
                            if t.over && t.settled && room.set.as_ref().is_some_and(|s| s.on()) {
                                room.set = None;
                            }
                        }
                    }
                }
            }
            RoomRequest::Set { resume } => {
                if !is_host {
                    return Err(msg::HOST_ONLY);
                }
                // End set also works between a running set's games: its session is on the CSS or
                // the stage select (the game's match not started, room-step); never in a match.
                // The players' games end the session when the set is gone from room-state.
                let between_set_games = !resume
                    && matches!(room.phase, Phase::InGame { .. })
                    && room.set.as_ref().is_some_and(|s| s.on() && !s.steps.match_started);
                if !waiting && !between_set_games {
                    return Err(msg::BETWEEN_GAMES);
                }
                // `resume`: results that differed, the game is played again. `restart` (RULES > SET >
                // End set): any set ends with no result; the games played stay as played, nobody
                // wins it, and the next all-ready starts a new one.
                let can_resume = room.set.as_ref().is_some_and(|s| s.view().can_resume);
                if resume {
                    if !can_resume {
                        return Err(msg::SET_NOT_RESUMABLE);
                    }
                    if let Some(s) = room.set.as_mut() {
                        s.replay_game();
                    }
                } else {
                    room.set = None;
                    room.settle_privacy();
                }
                for m in room.slots.iter_mut().flatten() {
                    m.ready = false;
                }
            }
            RoomRequest::Step { game, actions, match_started } => {
                let uid = room.slots[me].as_ref().map(|m| m.info.uid).ok_or(msg::NOT_IN_ROOM)?;
                let set = room.set.as_mut().ok_or(msg::NO_SET_GAME)?;
                if set.report_steps(uid, game, actions, match_started) {
                    tracing::debug!(%code, game, match_started, "set steps");
                }
                // Kept for the next ticket; nothing the room shows changed.
                return Ok(());
            }
            RoomRequest::Unreachable { match_id, slots } => {
                // Another game's report (it ended meanwhile) changes nothing.
                let from = me as u8 + 1;
                let codes: Vec<String> = room
                    .slots
                    .iter()
                    .map(|m| m.as_ref().map_or_else(|| "?".to_string(), |m| m.info.connect_code.clone()))
                    .collect();
                let Phase::InGame { match_id: current, unreachable, .. } = &mut room.phase else {
                    return Ok(());
                };
                if *current != match_id {
                    return Ok(());
                }
                let mut new = false;
                for slot in slots.into_iter().filter(|s| *s != from) {
                    let pair = [from.min(slot), from.max(slot)];
                    if unreachable.insert(pair) {
                        new = true;
                        tracing::info!(
                            %code,
                            %match_id,
                            a = %codes[pair[0] as usize - 1],
                            b = %codes[pair[1] as usize - 1],
                            reporter = %codes[me],
                            "room pair could not connect"
                        );
                    }
                }
                if new {
                    let m = RoomUnreachable {
                        kind: rooms::ROOM_UNREACHABLE.into(),
                        code: code.clone(),
                        match_id,
                        pairs: unreachable.iter().copied().collect(),
                    };
                    for (_, member) in room.members() {
                        send(out, member.conn, &m);
                    }
                }
                // Nothing the room's state shows changed.
                return Ok(());
            }
            RoomRequest::Create { .. }
            | RoomRequest::CreateTwos
            | RoomRequest::Join { .. }
            | RoomRequest::Leave
            | RoomRequest::Ruleset { .. }
            | RoomRequest::RulesetList => {
                unreachable!("handled in request()")
            }
        }
        if let Some(k) = kick {
            // Broadcasts the new state (without the kicked player) too.
            self.leave(now, &code, k, Some(msg::REMOVED), true, out);
        } else {
            self.settle_pickers(&code, before);
            self.broadcast(&code, out);
            self.maybe_start(now, &code, out);
        }
        Ok(())
    }

    /// `room-ruleset`: the host plays a published ruleset (looked up first) or P+'s default.
    fn ruleset_request(
        &mut self,
        conn: ConnId,
        who: &MemberInfo,
        code: Option<String>,
        out: &mut Vec<Output>,
    ) -> Result<(), &'static str> {
        let room_code = self.member_of.get(&conn).cloned().ok_or(msg::NOT_IN_ROOM)?;
        let room = self.rooms.get(&room_code).ok_or(msg::NOT_IN_ROOM)?;
        if room.twos {
            return Err(msg::NOT_IN_A_PARTY);
        }
        if room.slot_of(conn) != Some(room.host) {
            return Err(msg::HOST_ONLY);
        }
        if !matches!(room.phase, Phase::Waiting) {
            return Err(msg::BETWEEN_GAMES);
        }
        if room.set_on() {
            return Err(msg::SET_ON);
        }
        let game = room.game.clone();
        match code {
            None => {
                let default = self.pplus_default(self.game_of(&room_code).unwrap_or_default());
                self.apply_ruleset(&room_code, default, None, out)?;
                // P+'s default becomes the remembered choice too (decision 12).
                out.push(Output::FetchRuleset(RulesetFetch {
                    conn,
                    uid: who.uid,
                    room: room_code,
                    code: None,
                    op: rooms::ROOM_RULESET,
                    remember: true,
                    game,
                }));
                Ok(())
            }
            Some(code) => {
                out.push(Output::FetchRuleset(RulesetFetch {
                    conn,
                    uid: who.uid,
                    room: room_code,
                    code: Some(code),
                    op: rooms::ROOM_RULESET,
                    remember: true,
                    game,
                }));
                Ok(())
            }
        }
    }

    /// A ruleset lookup's answer: the room plays it (if it is still waiting and its host asked).
    pub fn ruleset_fetched(
        &mut self,
        f: RulesetFetch,
        result: Result<Option<(String, Ruleset)>, String>,
        out: &mut Vec<Output>,
    ) {
        let error = match result {
            // Clearing the remembered ruleset (P+'s default) has nothing to apply.
            Ok(None) if f.code.is_none() => return,
            Ok(Some((code, ruleset))) => match self.apply_ruleset(&f.room, ruleset, Some(code), out) {
                Ok(()) => return,
                Err(e) => e,
            },
            Ok(None) => msg::RULESET_NOT_FOUND,
            Err(e) => {
                tracing::warn!(room = %f.room, "ruleset lookup failed: {e}");
                msg::RULESETS_UNAVAILABLE
            }
        };
        if self.member_of.get(&f.conn) == Some(&f.room) {
            room_error(out, f.conn, f.op, error);
        }
    }

    /// The room plays `ruleset` from now on: a published one (`code`), or P+'s default (`None`).
    /// Like a rules change it takes back every ready; it waits for a set that is on.
    pub fn apply_ruleset(
        &mut self,
        room_code: &str,
        ruleset: Ruleset,
        code: Option<String>,
        out: &mut Vec<Output>,
    ) -> Result<(), &'static str> {
        let room = self.rooms.get_mut(room_code).ok_or(msg::ROOM_NOT_FOUND)?;
        if !matches!(room.phase, Phase::Waiting) {
            return Err(msg::BETWEEN_GAMES);
        }
        if room.set_on() {
            return Err(msg::SET_ON);
        }
        // A ruleset's stage ids are of one build of the game (`Ruleset::game`): a room plays its
        // own build's only.
        if ruleset.game != room.game {
            return Err(msg::RULESET_OTHER_GAME);
        }
        // ... and only stages that build's stage select has: a ruleset marked as the build's that
        // holds another build's numbers (P+'s) is another game's too.
        if let Some(select) = self.cfg.games.get(&room.game).map(|g| &g.stage_select) {
            if let Some(s) = stage_outside(&ruleset, select) {
                tracing::info!(code = %room_code, game = %room.game, stage = s, "room ruleset: a stage the build lacks");
                return Err(msg::RULESET_OTHER_GAME);
            }
        }
        tracing::info!(code = %room_code, ruleset = ?code, name = %ruleset.name, "room ruleset");
        // A tournament's set keeps its length whatever the ruleset's.
        let ruleset = match &room.tournament {
            Some(t) => sets_of(&ruleset, t.original.best_of, room_code)?,
            None => ruleset,
        };
        room.ruleset = ruleset;
        room.ruleset_code = code;
        room.based_on = None;
        room.set = None;
        for m in room.slots.iter_mut().flatten() {
            m.ready = false;
        }
        self.broadcast(room_code, out);
        Ok(())
    }

    /// Back to waiting once nobody is still in the game. A game without a set that lasted
    /// [`COUNT_GAME_AFTER`] counts as played with the room's published ruleset. A player whose
    /// connection dropped during the game is not waited for once another player is back from it
    /// (`Member::cut`).
    fn maybe_game_over(&mut self, now: Instant, code: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        let one_back = room.members().any(|(_, m)| !m.in_game && !m.cut && room.played_game(m));
        let over = room.members().all(|(_, m)| !m.in_game || (m.cut && one_back));
        if matches!(room.phase, Phase::InGame { .. }) && over {
            for m in room.slots.iter_mut().flatten() {
                m.in_game = false;
                m.cut = false;
            }
            tracing::info!(%code, "room game over");
            if let (Phase::InGame { since, set: false, .. }, Some(ruleset)) = (&room.phase, &room.ruleset_code) {
                if now.saturating_duration_since(*since) >= COUNT_GAME_AFTER {
                    out.push(Output::RulesetPlayed { code: ruleset.clone() });
                }
            }
            // Each player of the game still in their slot gets the games they won in it.
            if let Phase::InGame { players, wins: Some(wins), .. } = &room.phase {
                for (i, uid) in players {
                    if let Some(m) = room.slots[*i].as_mut().filter(|m| m.info.uid == *uid) {
                        m.wins = m.wins.saturating_add(wins[*i] as u16);
                    }
                }
            }
            room.phase = Phase::Waiting;
            room.game_over_at = Some(Instant::now());
            // What is left of a tournament's set that ended while this game was played.
            if room.tournament.as_ref().is_some_and(|t| t.over) && room.set_on() {
                room.set = None;
            }
            room.deal_after_game();
        }
    }

    /// The room games to send to watchers now: each member who wants them (`room-watch` `want`)
    /// and did not play their room's game, with that game's match id. The live book sends each one
    /// that game's kept chunks, also after the game is over (the upload runs behind the players).
    pub fn watch_targets(&self) -> Vec<(ConnId, String)> {
        let mut v = Vec::new();
        for room in self.rooms.values() {
            let Phase::InGame { match_id, .. } = &room.phase else { continue };
            for (_, m) in room.members() {
                if m.watch && !m.in_game && !room.played_game(m) {
                    v.push((m.conn, match_id.clone()));
                }
            }
        }
        v
    }

    /// Members whose watch stopped (`want: false`, or they left the room) since the last call.
    pub fn take_watch_stops(&mut self) -> Vec<ConnId> {
        std::mem::take(&mut self.watch_stops)
    }

    /// The tournament rooms whose players are in a session, with its match id.
    pub fn tournament_games(&self) -> Vec<(String, String)> {
        let of = |(code, room): (&String, &Room)| match &room.phase {
            Phase::InGame { match_id, .. } if room.tournament.is_some() => Some((code.clone(), match_id.clone())),
            _ => None,
        };
        self.rooms.iter().filter_map(of).collect()
    }

    /// The characters of the game a tournament room's session is in, by its stream: they can
    /// change from one game to the next without the room starting anything. A side not wholly
    /// known keeps the ones it has.
    pub fn game_characters(&mut self, code: &str, characters: &HashMap<Uuid, u8>) {
        let Some(t) = self.rooms.get_mut(code).and_then(|r| r.tournament.as_mut()) else { return };
        for (side, chars) in t.sides.iter().zip(t.chars.iter_mut()) {
            let of = |uid: &Uuid| characters.get(uid).copied();
            if let Some(known) = side.iter().map(of).collect::<Option<Vec<u8>>>().filter(|k| !k.is_empty()) {
                *chars = known;
            }
        }
    }

    /// The rooms accounts wants kept for tournaments' sets, the whole list. The ones missing are
    /// made (empty), or are the room the same players are still in from a set that is over
    /// ([`Room::plays_again`]). The ones there take their hold and their count from it. The ones no
    /// longer asked for are over: empty they close, with players in them they show their result
    /// and start nothing until those have left. A room whose set has other players now (staff put
    /// a substitute in) is closed and made again for them.
    pub fn reconcile_tournaments(&mut self, now: Instant, specs: Vec<rooms::TournamentRoomSpec>, out: &mut Vec<Output>) {
        let wanted: HashMap<&str, &[Vec<Uuid>; 2]> = specs.iter().map(|s| (s.key.as_str(), &s.sides)).collect();
        // (the room, whether its set goes on with other players)
        let over: Vec<(String, bool)> = self
            .rooms
            .values()
            .filter_map(|r| {
                let t = r.tournament.as_ref().filter(|t| !t.over)?;
                match wanted.get(t.key.as_str()) {
                    Some(sides) if **sides == t.sides => None,
                    other => Some((r.code.clone(), other.is_some())),
                }
            })
            .collect();
        for (code, moved) in over {
            if !moved {
                self.release_tournament(now, &code, out);
                continue;
            }
            let conns: Vec<ConnId> =
                self.rooms.get(&code).map(|r| r.members().map(|(_, m)| m.conn).collect()).unwrap_or_default();
            for conn in conns {
                // A slot kept after a restart for a member who is not back has nobody to tell.
                let here = self.away.remove(&conn).is_none();
                self.leave(now, &code, conn, None, here, out);
            }
            self.rooms.remove(&code);
            tracing::info!(%code, "tournament set's room closed: the set has other players");
        }
        for spec in specs {
            let players = spec.sides[0].len();
            let mut all: Vec<Uuid> = spec.sides.iter().flatten().copied().collect();
            all.sort();
            all.dedup();
            if !(1..=2).contains(&players) || spec.sides[1].len() != players || all.len() != 2 * players {
                tracing::warn!(key = %spec.key, "tournament room refused: its sides are not two of one or two players");
                continue;
            }
            let its = |r: &&Room| r.tournament.as_ref().is_some_and(|t| t.key == spec.key && !t.over);
            let existing = self.rooms.values().find(its);
            if let Some(code) = existing.map(|r| r.code.clone()) {
                let Some(room) = self.rooms.get_mut(&code) else { continue };
                let waiting = matches!(room.phase, Phase::Waiting);
                let starting = matches!(room.phase, Phase::Starting { .. });
                // The set's session between two of its games: its players' games are on their
                // own CSS or the stage strikes, the next match not started (what End set takes).
                let between = matches!(room.phase, Phase::InGame { set: true, .. })
                    && room.set.as_ref().is_some_and(|s| s.on() && !s.steps.match_started);
                let Some(t) = room.tournament.as_mut() else { continue };
                let mut changed = (t.held, t.disputed) != (spec.held, spec.disputed);
                (t.held, t.disputed) = (spec.held, spec.disputed);
                // A score from before a game the room has counted since waits for the next one.
                let current = spec.counted.is_none_or(|counted| counted as usize == t.games.len());
                if current {
                    // The game that was quit has a winner now: the next one was not played yet.
                    if t.score != spec.score {
                        t.quit_stage = None;
                    }
                    t.score = spec.score;
                    t.last_winner = spec.last_winner;
                    t.won_on = spec.won_on;
                }
                // The session ends between games (below), or a start is called off.
                let mut end_session = false;
                let mut cancel: Option<&'static str> = None;
                // Between games the room's set takes the tournament's count. A set the room
                // finished and the tournament did not (staff took a game back) is played on as a
                // new one from that count. A start not connected yet takes it too: the session it
                // starts is given the set then.
                if let (true, Some(set)) = (current, room.set.as_mut()) {
                    if set.wins != spec.score && (waiting || starting) {
                        tracing::info!(%code, score = ?spec.score, "tournament counts the set differently");
                        if set.finished && waiting {
                            room.set = None;
                        } else {
                            set.set_wins(spec.score, spec.last_winner, spec.won_on);
                            // A score that is the whole set: nothing more is played in it.
                            if set.finished && starting {
                                cancel = Some(msg::TOURNAMENT_SET);
                            }
                        }
                        if waiting {
                            for m in room.slots.iter_mut().flatten() {
                                m.ready = false;
                            }
                        }
                        changed = true;
                    } else if set.wins != spec.score && between {
                        // The players' games play the set's games in one session and keep its
                        // score themselves: a score staff or the players set reaches them only
                        // in a new session.
                        end_session = true;
                    }
                }
                // Held: nothing starts, the session's next game neither (it needs no start).
                if spec.held {
                    if between {
                        end_session = true;
                    } else if starting {
                        cancel = Some(if spec.disputed { msg::SET_TO_DECIDES } else { msg::WAIT_FOR_STREAM });
                    }
                }
                if end_session {
                    // As End set does between games (never in a match): the set is gone from the
                    // room's state, so its players' games end the session and come back to the
                    // room's CSS, where the next game starts from the tournament's count, with
                    // its last winner and the stages won on (strikes, bans, "no stage you won
                    // on"), once nothing holds it.
                    tracing::info!(%code, score = ?spec.score, held = spec.held,
                        "tournament set's session ends between games: the room follows the tournament");
                    room.set = None;
                    if let Some(t) = room.tournament.as_mut() {
                        t.settled = true;
                    }
                    for m in room.slots.iter_mut().flatten() {
                        m.ready = false;
                    }
                    changed = true;
                }
                if let Some(why) = cancel {
                    self.cancel_start(&code, why, out);
                    changed = true;
                }
                if changed {
                    self.broadcast(&code, out);
                    self.maybe_start(now, &code, out);
                }
                continue;
            }
            // No ruleset: the game's default with its match rules (a set's strikes, bans and
            // Dave's rule come with its length). A ruleset of another game is refused, as a room's.
            let basis = spec.ruleset.clone().unwrap_or_else(|| self.pplus_default(&spec.game));
            if basis.game != spec.game {
                tracing::warn!(key = %spec.key, game = %spec.game, "tournament room refused: its ruleset is another game's");
                continue;
            }
            let ruleset = match sets_of(&basis, spec.best_of, &spec.key) {
                Ok(r) if spec.best_of > 0 => r,
                _ => {
                    tracing::warn!(key = %spec.key, best_of = spec.best_of, "tournament room refused: its ruleset has no such set");
                    continue;
                }
            };
            // Its players are still in the room of a set that is over, against each other: that
            // room again, this set's own if it is there (staff opened the set again).
            let was = self
                .rooms
                .values()
                .filter(|r| r.plays_again(&spec))
                .max_by_key(|r| (r.tournament.as_ref().is_some_and(|t| t.key == spec.key), r.serial))
                .map(|r| r.code.clone());
            if let Some(code) = was {
                self.play_again(now, &code, spec, ruleset, out);
                continue;
            }
            if self.rooms.len() >= self.cfg.max_rooms {
                tracing::warn!(key = %spec.key, "tournament room refused: no rooms left");
                continue;
            }
            let mut rng = rand::thread_rng();
            let had = spec.code.as_deref().and_then(rooms::parse_room_code);
            let Some(code) = had
                .into_iter()
                .chain((0..64).map(|_| rooms::random_room_code(&mut rng)))
                .find(|c| !self.rooms.contains_key(c))
            else {
                continue;
            };
            self.room_counter += 1;
            let mut open = [false; ROOM_SLOTS];
            for slot in open.iter_mut().take(2 * players) {
                *slot = true;
            }
            tracing::info!(%code, key = %spec.key, held = spec.held, "tournament set's room made");
            self.rooms.insert(
                code.clone(),
                Room {
                    code: code.clone(),
                    name: None,
                    public: false,
                    friends: false,
                    teams: players == 2,
                    team_colors: false,
                    open,
                    slots: Default::default(),
                    host: 0,
                    phase: Phase::Waiting,
                    created: now,
                    serial: self.room_counter,
                    ruleset: ruleset.clone(),
                    ruleset_code: None,
                    based_on: None,
                    set: None,
                    public_before_pause: None,
                    friends_before_pause: None,
                    pickers: None,
                    pick_owed: false,
                    pick_draw: 0,
                    game_over_at: None,
                    twos: false,
                    invite: false,
                    allowed: all.iter().copied().collect(),
                    random_teams: false,
                    game: spec.game.clone(),
                    tournament: Some(Tourney {
                        key: spec.key,
                        sides: spec.sides,
                        held: spec.held,
                        disputed: spec.disputed,
                        score: spec.score,
                        last_winner: spec.last_winner,
                        won_on: spec.won_on,
                        original: ruleset,
                        games: Vec::new(),
                        quit_stage: None,
                        chars: Default::default(),
                        settled: false,
                        over: false,
                        active: HashMap::new(),
                        late: None,
                    }),
                },
            );
        }
        self.join_early(now, out);
    }

    /// The room of a set that is over becomes the one of its players' next set against each other
    /// (a grand final's reset), or of the same set, which staff opened again: what the room
    /// counted for it before stays counted.
    fn play_again(
        &mut self,
        now: Instant,
        code: &str,
        spec: rooms::TournamentRoomSpec,
        ruleset: Ruleset,
        out: &mut Vec<Output>,
    ) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        // Its players are still in the last game or on their way back from it: in a moment.
        if !matches!(room.phase, Phase::Waiting) {
            return;
        }
        let Some(t) = room.tournament.as_mut() else { return };
        let same = t.key == spec.key;
        if !same {
            t.key = spec.key;
            t.original = ruleset.clone();
            t.games.clear();
            t.chars = Default::default();
        }
        (t.held, t.disputed, t.score) = (spec.held, spec.disputed, spec.score);
        (t.last_winner, t.won_on) = (spec.last_winner, spec.won_on);
        (t.over, t.settled, t.quit_stage) = (false, false, None);
        t.sides = spec.sides;
        // Their sides may be the other way round now: each in their own slot.
        let host = room.slots[room.host].as_ref().map(|m| m.info.uid);
        let mut seated: [Option<Member>; ROOM_SLOTS] = Default::default();
        for mut m in std::mem::take(&mut room.slots).into_iter().flatten() {
            if let Some((slot, team)) = seat_in(&t.sides, m.info.uid) {
                (m.ready, m.team) = (false, team);
                if !same {
                    m.wins = 0;
                }
                seated[slot] = Some(m);
            }
        }
        room.slots = seated;
        let host_at = room.members().find(|(_, m)| Some(m.info.uid) == host).map(|(at, _)| at);
        if let Some(at) = host_at {
            room.host = at;
        }
        room.set = None;
        (room.pickers, room.pick_owed) = (None, false);
        if !same {
            (room.ruleset, room.ruleset_code, room.based_on) = (ruleset, None, None);
        }
        let key = room.tournament.as_ref().map(|t| t.key.as_str()).unwrap_or_default();
        tracing::info!(%code, %key, same, "tournament set's room: its players play in it again");
        self.changed.push((code.to_string(), room.serial));
        self.broadcast(code, out);
        self.maybe_start(now, code, out);
    }

    /// A tournament set's room whose set is over (or gone): empty, it closes; with players in it,
    /// it stays as it is until they leave, and no game starts in it. (It was an ordinary room from
    /// then on until 2026-12-30: two players who were still in it, or who met there again, played
    /// their next set in it, and the tournament knew nothing of it.)
    fn release_tournament(&mut self, now: Instant, code: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        let Some(t) = room.tournament.as_mut() else { return };
        if room.slots.iter().all(|m| m.is_none()) {
            self.rooms.remove(code);
            tracing::info!(%code, "tournament set's room closed");
            return;
        }
        tracing::info!(%code, key = %t.key, "tournament set's room: the set is over");
        t.over = true;
        // A set the tournament ended otherwise (staff's word, a forfeit) is not played on here: it
        // goes now, or when the game being played is over. A finished one stays as its result.
        let in_match = matches!(room.phase, Phase::InGame { .. })
            && room.set.as_ref().is_none_or(|s| s.steps.match_started);
        if room.set.as_ref().is_some_and(|s| s.on()) && !in_match {
            room.set = None;
        }
        let starting = matches!(room.phase, Phase::Starting { .. });
        for m in room.slots.iter_mut().flatten() {
            m.ready = false;
        }
        self.changed.push((code.to_string(), room.serial));
        if starting {
            self.cancel_start(code, msg::SET_OVER, out);
        }
        self.broadcast(code, out);
        self.maybe_start(now, code, out);
    }

    /// The tournament sets' rooms, for accounts ([`common::rooms::MmStatus::tournament_rooms`]).
    pub fn tournament_status(&self, now: Instant) -> Vec<rooms::TournamentRoomStatus> {
        let mut rooms: Vec<rooms::TournamentRoomStatus> = self
            .rooms
            .values()
            .filter_map(|room| {
                let t = room.tournament.as_ref().filter(|t| !t.over)?;
                Some(rooms::TournamentRoomStatus {
                    key: t.key.clone(),
                    code: room.code.clone(),
                    // (Not one whose connection dropped: their slot is kept, they are not there.)
                    here: room.members().filter(|(_, m)| !m.dropped).map(|(_, m)| m.info.uid).collect(),
                    ready: room.members().filter(|(_, m)| m.ready).map(|(_, m)| m.info.uid).collect(),
                    idle: room
                        .members()
                        .filter_map(|(_, m)| {
                            let at = t.active.get(&m.info.uid)?;
                            Some((m.info.uid, now.saturating_duration_since(*at).as_secs()))
                        })
                        .collect(),
                    waiting: matches!(room.phase, Phase::Waiting),
                    starting: matches!(room.phase, Phase::Starting { .. }),
                    // A set's games are one session: from its second game on (or a quit one's
                    // replay) it is the match's start that says one is being played.
                    playing: matches!(room.phase, Phase::InGame { .. })
                        && (!t.settled || room.set.as_ref().is_some_and(|s| s.on() && s.steps.match_started)),
                    wins: room.set.as_ref().map_or([0, 0], |s| s.wins),
                    games: t.games.clone(),
                    quit_stage: t.quit_stage,
                    altered: room.altered().unwrap_or(false),
                })
            })
            .collect();
        rooms.sort_by(|a, b| a.key.cmp(&b.key));
        rooms
    }

    /// The connection's `room-watch` `want` in the room it is in now. A member who goes straight
    /// from one room to another keeps it: the game sends `want` once per connection, so a new
    /// member's `false` left a player who joined a room from inside another never watching its
    /// games (Sarah's board, 2026-11-24: a player sitting out was not brought in to spectate
    /// when the others' game started).
    fn wants_watch(&self, conn: ConnId) -> bool {
        let Some(room) = self.member_of.get(&conn).and_then(|c| self.rooms.get(c)) else { return false };
        room.slot_of(conn).and_then(|i| room.slots[i].as_ref()).is_some_and(|m| m.watch)
    }

    /// Starts the game once two or more play and all of them are ready.
    fn maybe_start(&mut self, now: Instant, code: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        if !room.can_start() {
            return;
        }
        let players = room.playing();
        // Players whose games cannot play a newer one here (one readied before that player sat
        // down): not ready again, told why, and no game that would end at its barrier.
        let older: Vec<(usize, String)> =
            players.iter().filter_map(|&i| Some((i, room.newer_netcode_than(i)?.info.display_name.clone()))).collect();
        if !older.is_empty() {
            for (i, newer) in older {
                if let Some(m) = room.slots[i].as_mut() {
                    tracing::info!(%code, slot = i + 1, "room start held: netcode older than a player's");
                    m.ready = false;
                    room_error(out, m.conn, rooms::ROOM_READY, &msg::netcode_differs(&newer, true));
                }
            }
            self.broadcast(code, out);
            return;
        }
        let host = room.game_host(&players);
        let pickers = room.next_pickers(&players);
        self.match_counter += 1;
        let match_id = format!(
            "mode.room-{code}-{}-{:x}",
            Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            self.match_counter
        );
        tracing::info!(
            %code,
            %match_id,
            players = ?players.iter().map(|i| i + 1).collect::<Vec<_>>(),
            host = host + 1,
            ?pickers,
            "room starting"
        );
        // A tournament's game: each side's characters, for the tournament's record of it.
        let picked: Option<[Vec<u8>; 2]> = room.tournament.as_ref().map(|t| {
            [0, 1].map(|side| {
                let of = |uid: &Uuid| room.members().find(|(_, m)| m.info.uid == *uid).and_then(|(_, m)| m.character);
                t.sides[side].iter().map(of).collect::<Option<Vec<u8>>>().unwrap_or_default()
            })
        });
        if let (Some(t), Some(picked)) = (room.tournament.as_mut(), picked) {
            t.settled = false;
            t.chars = picked;
            t.late = None;
        }
        if room.set.as_ref().is_none_or(|s| s.finished) {
            room.set = match room.set_sides() {
                Some(sides) if room.ruleset.best_of > 0 => {
                    tracing::info!(%code, best_of = room.ruleset.best_of, "room set starts");
                    let mut set = SetProgress::new(room.ruleset.best_of, sides, rand::random());
                    if let Some(t) = &room.tournament {
                        set.set_wins(t.score, t.last_winner, t.won_on);
                    }
                    set.id = match_id.clone();
                    Some(set)
                }
                // Not a set here: single games (a finished set's score stays until then).
                _ if room.ruleset.best_of > 0 => None,
                _ => room.set.take(),
            };
        }
        room.phase = Phase::Starting {
            match_id: match_id.clone(),
            since: now,
            tickets: BTreeMap::new(),
            players: players.clone(),
            host,
        };
        let start = RoomStart {
            kind: rooms::ROOM_START.into(),
            code: code.into(),
            match_id,
            timeout_secs: self.cfg.start_timeout.as_secs(),
            players: players.iter().map(|&i| i as u8 + 1).collect(),
            host: Some(host as u8 + 1),
            pickers,
        };
        // Only the game's players send a ticket; the others see it start in `room-state`.
        for &i in &players {
            if let Some(m) = room.slots[i].as_ref() {
                send(out, m.conn, &start);
            }
        }
        self.broadcast(code, out);
    }

    /// A start that will not happen: its tickets fail, everyone has to ready up again.
    fn cancel_start(&mut self, code: &str, why: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get_mut(code) else { return };
        let Phase::Starting { tickets, players, .. } = std::mem::replace(&mut room.phase, Phase::Waiting) else {
            return;
        };
        tracing::info!(%code, "room start cancelled: {why}");
        for t in tickets.values() {
            self.ticket_of.remove(&t.conn);
            self.failed_tickets.push((t.conn, why.into()));
        }
        for (i, slot) in room.slots.iter_mut().enumerate() {
            if let Some(m) = slot.as_mut().filter(|_| players.contains(&i)) {
                m.ready = false;
                room_error(out, m.conn, rooms::ROOM_START, why);
            }
        }
    }

    /// A room game ticket from a verified account (`create-ticket`, mode 3, the room code).
    /// `Err` is the refusal.
    pub fn ticket(
        &mut self,
        conn: ConnId,
        addr: SocketAddrV4,
        addr6: Option<SocketAddrV6>,
        lan: String,
        uid: Uuid,
        code: &str,
    ) -> Result<TicketOutcome, &'static str> {
        let items = self.items_of(self.game_of(code).unwrap_or_default());
        let stages = self.rooms.get(code).map(|r| self.random_stages(r)).unwrap_or_default();
        let hazards = self.game_of(code).and_then(|g| self.cfg.games.get(g)).map_or(0, |g| g.hazards);
        let max_aura_off = self.game_of(code).and_then(|g| self.cfg.games.get(g)).is_some_and(|g| g.no_max_aura);
        let room = self.rooms.get_mut(code).ok_or(msg::ROOM_NOT_FOUND)?;
        let slot = room.members().find(|(_, m)| m.info.uid == uid).map(|(i, _)| i).ok_or(msg::NOT_A_MEMBER)?;
        let (match_id, tickets, old, member_slots, host) = {
            let Phase::Starting { match_id, tickets, players, host, .. } = &mut room.phase else {
                return Err(msg::ROOM_NOT_STARTING);
            };
            if !players.contains(&slot) {
                return Err(msg::NOT_IN_THIS_GAME);
            }
            let old = tickets.insert(slot, StartTicket { conn, addr, addr6, lan });
            (match_id.clone(), tickets.clone(), old, players.clone(), *host)
        };
        let mut outcome = TicketOutcome::default();
        if let Some(old) = old {
            if old.conn != conn {
                self.ticket_of.remove(&old.conn);
                outcome.replaced = Some(old.conn);
            }
        }
        self.ticket_of.insert(conn, code.to_string());
        if !member_slots.iter().all(|i| tickets.contains_key(i)) {
            return Ok(outcome);
        }
        // The set (or a struck game without one) the session plays.
        let set_ticket = if let Some(set) = room.set.as_ref().filter(|s| s.on()) {
            Some(set.ticket(&room.ruleset))
        } else if room_set::strikes_every_game(&room.ruleset) {
            room.sides_of(&member_slots).map(|sides| room_set::strike_ticket(&room.ruleset, sides, rand::random()))
        } else {
            None
        };
        let in_game: Vec<(usize, &Member)> =
            member_slots.iter().filter_map(|&i| room.slots[i].as_ref().map(|m| (i, m))).collect();
        let players: Vec<Player> = in_game
            .iter()
            .map(|&(i, m)| {
                let t = &tickets[&i];
                Player {
                    uid: m.info.uid.to_string(),
                    display_name: m.info.display_name.clone(),
                    connect_code: m.info.connect_code.clone(),
                    port: i as u8 + 1,
                    is_local_player: false,
                    ip_address: t.addr.to_string(),
                    ip_address_lan: t.lan.clone(),
                    ip_address6: t.addr6.map(common::probe6::endpoint_text),
                    chat_messages: common::DEFAULT_CHAT_MESSAGES.iter().map(|s| s.to_string()).collect(),
                    rank: None,
                    is_bot: false,
                }
            })
            .collect();
        // (without the rules a player's build is too old to know)
        let releases = || in_game.iter().map(|(_, m)| m.info.release);
        let rules = room.ruleset.rules.for_releases(releases());
        let mk_ics_strikes = rules.mk_ics_strikes(releases()).then_some(true);
        let no_max_aura = (max_aura_off && all_know(NO_MAX_AURA_RELEASE, releases())).then_some(true);
        for (i, t) in &tickets {
            let mut ps = players.clone();
            for p in &mut ps {
                p.is_local_player = p.port as usize == i + 1;
            }
            outcome.matched.push((
                t.conn,
                GetTicketResp {
                    kind: GET_TICKET_RESP.into(),
                    match_id: Some(match_id.clone()),
                    is_host: Some(*i == host),
                    players: Some(ps),
                    stages: Some(stages.clone()),
                    items: Some(items),
                    rules: Some(common::rooms::hazards_for(hazards, &rules)),
                    set: set_ticket.clone(),
                    pick_from_stages: room.ruleset.pick_from_stages().then_some(true),
                    alternate_stages: room.ruleset.alternate_stages.then_some(true),
                    mk_ics_strikes,
                    no_max_aura,
                    ..Default::default()
                },
            ));
            self.ticket_of.remove(&t.conn);
        }
        tracing::info!(
            %code,
            %match_id,
            players = ?players.iter().map(|p| format!("{}@{}", p.connect_code, p.ip_address)).collect::<Vec<_>>(),
            "room matched"
        );
        let mode = RoomMode::of(in_game.len(), room.teams);
        // A set's game carries the set, so Match history shows its games as one row, apart from the
        // single games before and after it (bug report #387).
        let set = room.set.as_mut().filter(|s| s.on()).map(|s| {
            if s.id.is_empty() {
                s.id = match_id.clone();
            }
            common::db::MatchRoomSet { id: s.id.clone(), best_of: i16::from(s.best_of) }
        });
        outcome.record = Some(RoomRecord {
            match_id: match_id.clone(),
            players: in_game.iter().map(|(_, m)| m.info.uid).collect(),
            host: room.slots[host].as_ref().map_or(Uuid::nil(), |m| m.info.uid),
            stages,
            game: room.game.clone(),
            room: common::db::MatchRoom {
                code: code.to_string(),
                tournament: room.tournament.as_ref().map(|t| t.key.clone()),
                mode: match mode {
                    RoomMode::OneVsOne => "1v1",
                    RoomMode::Ffa => "ffa",
                    RoomMode::Teams => "teams",
                }
                .into(),
                ports: in_game.iter().map(|(i, _)| *i as i16 + 1).collect(),
                teams: (mode == RoomMode::Teams).then(|| in_game.iter().map(|(_, m)| i16::from(m.team)).collect()),
                ruleset: room.ruleset_code.as_ref().map(|code| common::db::MatchRuleset {
                    code: code.clone(),
                    name: room.ruleset.name.clone(),
                    version: i32::try_from(room.ruleset.version).unwrap_or(i32::MAX),
                    hash: room.ruleset.hash(),
                }),
                set,
            },
        });
        room.phase = Phase::InGame {
            since: Instant::now(),
            match_id: match_id.clone(),
            unreachable: BTreeSet::new(),
            players: in_game.iter().map(|(i, m)| (*i, m.info.uid)).collect(),
            set: room.set.as_ref().is_some_and(|s| s.on()),
            wins: None,
        };
        for (i, slot) in room.slots.iter_mut().enumerate() {
            if let Some(m) = slot.as_mut().filter(|_| member_slots.contains(&i)) {
                m.in_game = true;
                m.cut = false;
                m.ready = false;
            }
        }
        Ok(outcome)
    }

    /// Sends every member the state again (after a ticket matched, the engine calls this).
    pub fn announce(&self, code: &str, out: &mut Vec<Output>) {
        self.broadcast(code, out);
    }

    /// An account's display name changed (`pp-admin user rename`): its room shows the new one.
    pub fn rename(&mut self, uid: Uuid, name: &str, out: &mut Vec<Output>) {
        let mut renamed = Vec::new();
        for room in self.rooms.values_mut() {
            for m in room.slots.iter_mut().flatten().filter(|m| m.info.uid == uid && m.info.display_name != name) {
                m.info.display_name = name.to_string();
                renamed.push(room.code.clone());
            }
        }
        for code in renamed {
            self.broadcast(&code, out);
        }
    }

    /// The account named its rooms (`PUT /v1/me/room-name`, seen in `users.room_name`): the room
    /// it hosts takes the name, for the launchers' lists (the games do not show it).
    pub fn set_name(&mut self, uid: Uuid, name: Option<&str>) {
        for room in self.rooms.values_mut() {
            let hosts = room.slots[room.host].as_ref().is_some_and(|h| h.info.uid == uid);
            if hosts && room.name.as_deref() != name {
                tracing::info!(code = %room.code, ?name, "room named");
                room.name = name.map(str::to_string);
            }
        }
    }

    /// The account on this online connection was banned: it leaves its room as a removed player
    /// does (its side forfeits a set that is on) rather than as a dropped connection (waited for).
    pub fn banned(&mut self, now: Instant, conn: ConnId, out: &mut Vec<Output>) {
        if let Some(code) = self.member_of.get(&conn).cloned() {
            self.leave(now, &code, conn, Some(msg::BANNED), false, out);
        }
    }

    /// A member's online connection dropped (a game that leaves the room, or closes, says so with
    /// `room-leave` first): their slot is kept for [`RoomsConfig::drop_grace`], since their game
    /// connects and joins the room again by itself. Until then a short outage took them out at
    /// once, and closed the room when they were alone in it (bug report #1102: a player whose
    /// route to mm lost half the packets, while their games against others ran fine). `false`: not
    /// kept, they leave (a 2v2 party; a set that is on, which waits for its players by itself).
    fn hold(&mut self, now: Instant, code: &str, conn: ConnId, out: &mut Vec<Output>) -> bool {
        let before = self.pickers_now(code);
        let Some(room) = self.rooms.get_mut(code).filter(|r| !r.twos && !r.set_on()) else { return false };
        let Some(slot) = room.slot_of(conn) else { return false };
        let Some(m) = room.slots[slot].as_mut() else { return false };
        let stand_in = self.next_away;
        self.next_away -= 1;
        m.conn = stand_in;
        m.ready = false;
        m.dropped = true;
        m.cut |= m.in_game;
        m.watching = None;
        m.results = None;
        if std::mem::take(&mut m.watch) {
            self.watch_stops.push(conn);
        }
        tracing::info!(%code, player = %m.info.connect_code, slot = slot + 1, "connection dropped: slot kept");
        let starting = matches!(&room.phase, Phase::Starting { players, .. } if players.contains(&slot));
        self.changed.push((code.to_string(), room.serial));
        self.member_of.remove(&conn);
        self.away.insert(stand_in, (code.to_string(), now + self.cfg.drop_grace));
        if starting {
            self.cancel_start(code, msg::PLAYER_LEFT, out);
        }
        self.maybe_game_over(now, code, out);
        self.settle_pickers(code, before);
        self.broadcast(code, out);
        self.maybe_start(now, code, out);
        true
    }

    /// A player whose connection dropped goes to another room: no slot is kept for them any more.
    fn give_up_holds(&mut self, now: Instant, uid: Uuid, out: &mut Vec<Output>) {
        let held: Vec<(ConnId, String)> = self
            .away
            .iter()
            .filter(|(c, (code, _))| {
                let room = self.rooms.get(code);
                room.is_some_and(|r| r.members().any(|(_, m)| m.conn == **c && m.dropped && m.info.uid == uid))
            })
            .map(|(c, (code, _))| (*c, code.clone()))
            .collect();
        for (conn, code) in held {
            self.leave(now, &code, conn, None, false, out);
        }
    }

    /// An online connection or a ticket connection went away.
    pub fn conn_gone(&mut self, now: Instant, conn: ConnId, out: &mut Vec<Output>) {
        self.early.retain(|(waits, ..)| *waits != conn);
        if let Some(code) = self.member_of.get(&conn).cloned() {
            if !self.hold(now, &code, conn, out) {
                self.leave(now, &code, conn, None, false, out);
            }
        }
        if let Some(code) = self.ticket_of.remove(&conn) {
            if let Some(Room { phase: Phase::Starting { tickets, .. }, .. }) = self.rooms.get_mut(&code) {
                tickets.retain(|_, t| t.conn != conn);
            }
        }
        self.party_ticket_gone(conn, out);
        self.pair_ticket_gone(conn);
    }

    /// Starts that waited too long fail; games that never reported their end are over; members
    /// who did not come back after a restart or a dropped connection leave.
    pub fn tick(&mut self, now: Instant, out: &mut Vec<Output>) {
        if !self.settling(now) {
            self.join_early(now, out);
        }
        let gone: Vec<(ConnId, String)> =
            self.away.iter().filter(|(_, (_, until))| now >= *until).map(|(c, (code, _))| (*c, code.clone())).collect();
        for (conn, code) in gone {
            self.away.remove(&conn);
            tracing::info!(%code, "a member did not come back in time");
            self.leave(now, &code, conn, None, false, out);
        }
        let mut late = Vec::new();
        let mut stale = Vec::new();
        for room in self.rooms.values() {
            match &room.phase {
                Phase::Starting { since, tickets, players, .. }
                    if now.saturating_duration_since(*since) >= self.cfg.start_timeout =>
                {
                    let missing = players
                        .iter()
                        .find(|i| !tickets.contains_key(i))
                        .and_then(|&i| room.slots[i].as_ref())
                        .map(|m| m.info.connect_code.clone())
                        .unwrap_or_default();
                    late.push((room.code.clone(), msg::did_not_connect(&missing)));
                }
                Phase::InGame { since, .. } if now.saturating_duration_since(*since) >= self.cfg.game_max => {
                    stale.push(room.code.clone())
                }
                _ => {}
            }
        }
        for (code, why) in late {
            self.cancel_start(&code, &why, out);
            self.broadcast(&code, out);
        }
        // A watcher runs a few seconds behind the players (up to the upload's 10 s hold at a
        // game's start, and its backoff): one still watching well after the room's game is over,
        // with no other game going on, lost its way back and is waited for again; so is one
        // watching for longer than any game.
        let mut unwatched = Vec::new();
        for room in self.rooms.values_mut() {
            let over = matches!(room.phase, Phase::Waiting)
                && room.game_over_at.is_some_and(|t| now.saturating_duration_since(t) >= WATCH_AFTER_GAME);
            let mut changed = false;
            for m in room.slots.iter_mut().flatten() {
                if m.watching.is_some_and(|t| over || now.saturating_duration_since(t) >= self.cfg.game_max) {
                    tracing::info!(code = %room.code, player = %m.info.connect_code, "room watch timed out");
                    m.watching = None;
                    changed = true;
                }
                // (their game leaves the screen by itself after 30 s at most: one whose game never
                // said so)
                if m.results.is_some_and(|t| now.saturating_duration_since(t) >= RESULTS_MAX) {
                    m.results = None;
                    changed = true;
                }
            }
            if changed {
                unwatched.push(room.code.clone());
            }
        }
        for code in unwatched {
            self.broadcast(&code, out);
        }
        for code in stale {
            if let Some(room) = self.rooms.get_mut(&code) {
                tracing::info!(%code, "room game ran too long; back to waiting");
                for m in room.slots.iter_mut().flatten() {
                    m.in_game = false;
                    m.cut = false;
                }
                room.phase = Phase::Waiting;
                room.deal_after_game();
            }
            self.broadcast(&code, out);
            self.maybe_start(now, &code, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::rules::MatchRules;
    use serde_json::Value;
    use std::collections::HashSet;

    fn info(n: u8) -> MemberInfo {
        MemberInfo {
            uid: Uuid::from_bytes([n; 16]),
            display_name: format!("player{n}"),
            connect_code: format!("P#{n}"),
            room_name: None,
            pair_room: true,
            netcode: common::client_engine::NETCODE,
            release: common::rules::VBRAWL_CLAUSES_RELEASE,
            game: String::new(),
            wii: n == 7,
        }
    }

    struct T {
        book: RoomBook,
        now: Instant,
    }

    impl T {
        fn new() -> T {
            T { book: RoomBook::new(RoomsConfig::default()), now: Instant::now() }
        }
        fn req(&mut self, conn: ConnId, req: RoomRequest) -> Vec<Output> {
            let mut out = vec![];
            self.book.request(self.now, conn, &info(conn as u8), req, &mut out);
            out
        }
    }

    fn msgs(out: &[Output], conn: ConnId) -> Vec<Value> {
        out.iter()
            .filter_map(|o| match o {
                Output::Send { conn: c, json } if *c == conn => Some(serde_json::from_str(json).unwrap()),
                _ => None,
            })
            .collect()
    }

    fn last_state(out: &[Output], conn: ConnId) -> Value {
        msgs(out, conn).into_iter().rev().find(|m| m["type"] == "room-state").expect("room-state")
    }

    fn create(t: &mut T, conn: ConnId) -> String {
        let out = t.req(conn, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false });
        last_state(&out, conn)["code"].as_str().unwrap().to_string()
    }

    fn join(t: &mut T, conn: ConnId, code: &str) -> Vec<Output> {
        t.req(conn, RoomRequest::Join { code: code.into() })
    }

    /// What the engine keeps chat groups in step with: the rooms whose players changed, and their
    /// players in joining order; a code used again is another room (another serial).
    #[test]
    fn player_changes_are_recorded() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        assert_eq!(t.book.take_changed(), vec![(code.clone(), 1)]);
        assert!(t.book.take_changed().is_empty());
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Ready { ready: true, character: None, costume: None, skin: None, stocks: None, hp: None });
        assert!(t.book.take_changed().is_empty(), "no player changed");
        join(&mut t, 3, &code);
        join(&mut t, 2, &code);
        assert_eq!(t.book.take_changed(), vec![(code.clone(), 1)]);
        assert_eq!(t.book.players(&code, 1), vec![(1, info(1).uid), (3, info(3).uid), (2, info(2).uid)]);
        assert!(t.book.players(&code, 2).is_empty());
        // A kick (3 is in slot 2), a dropped connection.
        t.req(1, RoomRequest::Slot { slot: 2, open: false });
        assert_eq!(t.book.take_changed(), vec![(code.clone(), 1)]);
        assert_eq!(t.book.players(&code, 1), vec![(1, info(1).uid), (2, info(2).uid)]);
        t.book.conn_gone(t.now, 2, &mut vec![]);
        assert_eq!(t.book.take_changed(), vec![(code.clone(), 1)]);
        // The last one leaves for a new room: the old one is gone, the new one has serial 2.
        let other = create(&mut t, 1);
        assert_eq!(t.book.take_changed(), vec![(code.clone(), 1), (other.clone(), 2)]);
        assert!(t.book.players(&code, 1).is_empty());
        assert_eq!(t.book.players(&other, 2), vec![(1, info(1).uid)]);
    }

    #[test]
    fn create_gives_a_fresh_room() {
        let mut t = T::new();
        let out = t.req(1, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false });
        let s = last_state(&out, 1);
        let code = s["code"].as_str().unwrap();
        assert!(rooms::parse_room_code(code).is_some());
        assert_eq!(s["you"], 1);
        assert_eq!(s["host"], 1);
        assert_eq!(s["mode"], "1v1");
        assert_eq!(s["status"], "waiting");
        assert_eq!(s["public"], true);
        let open: Vec<bool> = s["slots"].as_array().unwrap().iter().map(|x| x["open"].as_bool().unwrap()).collect();
        assert_eq!(open, [true, true, false, false]);
        assert_eq!(s["statusText"], msg::ROOM_WAITING);
        assert_eq!(t.book.room_count(), 1);
    }

    #[test]
    fn codes_are_unique_among_live_rooms() {
        let mut t = T::new();
        let mut codes = HashSet::new();
        for conn in 1..=200 {
            assert!(codes.insert(create(&mut t, conn)));
        }
        assert_eq!(t.book.room_count(), 200);
    }

    #[test]
    fn join_full_not_found_and_case() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        let out = join(&mut t, 2, &code.to_lowercase());
        let s2 = last_state(&out, 2);
        assert_eq!(s2["you"], 2);
        assert_eq!(s2["slots"][1]["player"]["displayName"], "player2");
        assert_eq!(s2["slots"][1]["player"]["connectCode"], "P#2");
        // The host sees the newcomer too.
        assert_eq!(last_state(&out, 1)["slots"][1]["player"]["displayName"], "player2");
        let out = join(&mut t, 3, &code);
        assert_eq!(msgs(&out, 3)[0]["error"], msg::ROOM_FULL);
        for bad in ["ZZZZ", "AEIO", "", "KFQBX"] {
            let code_out = join(&mut t, 4, bad);
            let m = &msgs(&code_out, 4)[0];
            assert_eq!(m["type"], "room-error");
            assert_eq!(m["op"], "room-join");
            assert_eq!(m["error"], msg::ROOM_NOT_FOUND, "{bad}");
        }
    }

    #[test]
    fn slots_kick_and_rules() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        // Not the host.
        assert_eq!(msgs(&t.req(2, RoomRequest::Slot { slot: 3, open: true }), 2)[0]["error"], msg::HOST_ONLY);
        // Own slot, and at least two open: an empty slot of two stays open.
        assert_eq!(msgs(&t.req(1, RoomRequest::Slot { slot: 1, open: false }), 1)[0]["error"], msg::OWN_SLOT);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        let out = t.req(1, RoomRequest::Slot { slot: 3, open: false });
        assert_eq!(last_state(&out, 1)["slots"][2]["open"], false);
        // A 1v1 room: closing the occupied slot removes its player, and the slot stays open.
        let out = t.req(1, RoomRequest::Slot { slot: 2, open: false });
        assert_eq!(msgs(&out, 2).last().unwrap()["reason"], msg::REMOVED);
        let s = last_state(&out, 1);
        assert!(s["slots"][1]["player"].is_null());
        assert_eq!(s["slots"][1]["open"], true);
        assert_eq!(msgs(&t.req(1, RoomRequest::Slot { slot: 2, open: false }), 1)[0]["error"], msg::MIN_OPEN_SLOTS);
        join(&mut t, 2, &code);
        // Open 3 and 4: two play a 1v1, the empty slots wait for nobody (the user's, 2026-10-18).
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        let out = t.req(1, RoomRequest::Slot { slot: 4, open: true });
        let s = last_state(&out, 2);
        assert_eq!(s["mode"], "1v1");
        assert_eq!(s["statusText"], msg::waiting_on(&["player1", "player2"]));
        join(&mut t, 3, &code);
        // Closing an occupied slot removes its player.
        let out = t.req(1, RoomRequest::Slot { slot: 2, open: false });
        let left = msgs(&out, 2);
        assert_eq!(left.last().unwrap()["type"], "room-left");
        assert_eq!(left.last().unwrap()["reason"], msg::REMOVED);
        let s = last_state(&out, 1);
        assert!(s["slots"][1]["player"].is_null());
        assert_eq!(s["slots"][1]["open"], false);
        assert_eq!(t.book.room_of(2), None);
        // Not banned: the slot opened again, the removed player joins again (a misclick undone).
        t.req(1, RoomRequest::Slot { slot: 2, open: true });
        assert_eq!(last_state(&join(&mut t, 2, &code), 2)["you"], 2);
        // Someone else takes the last open slot.
        assert_eq!(last_state(&join(&mut t, 5, &code), 5)["you"], 4);
    }

    #[test]
    fn host_leaves_and_room_closes_when_empty() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        let out = t.req(1, RoomRequest::Leave);
        assert_eq!(msgs(&out, 1)[0]["type"], "room-left");
        let s = last_state(&out, 3);
        assert_eq!(s["host"], 2, "the earliest-joined player is the new host");
        assert_eq!(s["slots"][1]["host"], true);
        // The new host can change slots; the code stays.
        let out = t.req(2, RoomRequest::Slot { slot: 1, open: false });
        assert_eq!(last_state(&out, 3)["code"], code.as_str());
        // A disconnect tells the one who dropped nothing; the host's slot is kept for a while.
        let mut out = vec![];
        t.book.conn_gone(t.now, 2, &mut out);
        assert!(msgs(&out, 2).is_empty());
        assert_eq!(last_state(&out, 3)["host"], 2);
        let mut out = vec![];
        t.book.tick(t.now + RoomsConfig::default().drop_grace, &mut out);
        assert_eq!(last_state(&out, 3)["host"], 3);
        t.req(3, RoomRequest::Leave);
        assert_eq!(t.book.room_count(), 0);
        assert_eq!(msgs(&join(&mut t, 4, &code), 4)[0]["error"], msg::ROOM_NOT_FOUND);
    }

    #[test]
    fn public_list() {
        let mut t = T::new();
        let a = create(&mut t, 1);
        let b = create(&mut t, 2);
        t.req(2, RoomRequest::Public { public: false, friends: false, invite: false });
        assert_eq!(
            msgs(&t.req(3, RoomRequest::Public { public: false, friends: false, invite: false }), 3)[0]["error"],
            msg::NOT_IN_ROOM
        );
        join(&mut t, 3, &a);
        let list = t.book.public_rooms(100);
        assert_eq!(list.len(), 1);
        let r = &list[0];
        assert_eq!(r.code, a);
        assert_eq!((r.players, r.open_slots, r.joinable), (2, 2, false));
        assert_eq!(r.host, "player1");
        assert_eq!(r.names, vec!["player1", "player3"]);
        assert_eq!(r.status, RoomStatus::Waiting);
        // Private rooms are joinable by code.
        assert_eq!(last_state(&join(&mut t, 4, &b), 4)["public"], false);
        // Joinable rooms come first.
        t.req(2, RoomRequest::Public { public: true, friends: false, invite: false });
        t.req(2, RoomRequest::Slot { slot: 3, open: true });
        let list = t.book.public_rooms(100);
        assert_eq!(list.iter().map(|r| r.code.clone()).collect::<Vec<_>>(), vec![b.clone(), a]);
        // Who plays on a real Wii, by slot; nothing in a room without one.
        join(&mut t, 7, &b);
        let list = t.book.public_rooms(100);
        let wii = |code: &str| list.iter().find(|r| r.code == code).unwrap().wii.clone();
        assert_eq!(wii(&b), vec![false, false, true]);
        assert!(list.iter().filter(|r| r.code != b).all(|r| r.wii.is_empty()));
    }

    #[test]
    fn friends_only_rooms_are_listed_apart() {
        let mut t = T::new();
        let a = create(&mut t, 1);
        let out = t.req(1, RoomRequest::Public { public: false, friends: true, invite: false });
        let s = last_state(&out, 1);
        assert_eq!((s["public"].as_bool(), s["friends"].as_bool()), (Some(false), Some(true)));
        assert!(t.book.public_rooms(100).is_empty(), "not in the public list");
        let list = t.book.friend_rooms(100);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].code.as_str(), list[0].friends), (a.as_str(), true));
        assert_eq!(list[0].uids.len(), 1);
        // Joinable by code, like a private room; the joiner is in its list of players.
        let s = last_state(&join(&mut t, 2, &a), 2);
        assert_eq!(s["friends"], true);
        assert_eq!(t.book.friend_rooms(100)[0].uids.len(), 2);
        // Only the host switches it.
        let refused = t.req(2, RoomRequest::Public { public: true, friends: false, invite: false });
        assert_eq!(msgs(&refused, 2)[0]["error"], msg::HOST_ONLY);
        // `friends` means nothing on a public room; private takes it away.
        t.req(1, RoomRequest::Public { public: true, friends: true, invite: false });
        assert_eq!(t.book.public_rooms(100).len(), 1);
        assert!(!t.book.public_rooms(100)[0].friends);
        assert!(t.book.friend_rooms(100).is_empty());
        t.req(1, RoomRequest::Public { public: false, friends: false, invite: false });
        assert!(t.book.public_rooms(100).is_empty() && t.book.friend_rooms(100).is_empty());
    }

    /// The launcher's Create room menu (rooms.md §1.6): the room is friends only or invite only from its first state,
    /// never listed to everyone in between.
    #[test]
    fn rooms_are_created_friends_only_or_invite_only() {
        let ask = |friends, invite| RoomRequest::Create { public: false, friends, invite, ruleset: None, remembered: false };
        let mut t = T::new();
        let s = last_state(&t.req(1, ask(true, false)), 1);
        assert_eq!((s["public"].as_bool(), s["friends"].as_bool()), (Some(false), Some(true)));
        assert!(t.book.public_rooms(100).is_empty());
        assert_eq!(t.book.friend_rooms(100).len(), 1);
        let s = last_state(&t.req(2, ask(false, true)), 2);
        assert_eq!((s["public"].as_bool(), s["invite"].as_bool()), (Some(false), Some(true)));
        let code = s["code"].as_str().unwrap().to_string();
        assert_eq!(t.book.friend_rooms(100).len(), 1, "only the first");
        assert_eq!(msgs(&join(&mut t, 3, &code), 3)[0]["error"], msg::ROOM_INVITE_ONLY);
        assert!(t.book.allow_invited(&code, info(3).uid));
        assert_eq!(last_state(&join(&mut t, 3, &code), 3)["invite"], true);
    }

    /// Invite only (rooms.md §1.5): never listed, and its code lets in only who was in it or
    /// accepted a launcher invite to it.
    #[test]
    fn invite_only_rooms_take_invited_players_only() {
        let mut t = T::new();
        let a = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        let out = t.req(1, RoomRequest::Public { public: false, friends: false, invite: true });
        let s = last_state(&out, 1);
        assert_eq!(
            (s["public"].as_bool(), s["friends"].as_bool(), s["invite"].as_bool()),
            (Some(false), Some(false), Some(true))
        );
        assert!(t.book.public_rooms(100).is_empty() && t.book.friend_rooms(100).is_empty(), "never listed");
        // The code alone is not enough.
        assert_eq!(msgs(&join(&mut t, 2, &a), 2)[0]["error"], msg::ROOM_INVITE_ONLY);
        // An accepted invite is (also typed in another case, as the launcher may hand it on).
        assert!(t.book.allow_invited(&a.to_lowercase(), info(2).uid));
        assert!(!t.book.allow_invited("ZZZZ", info(2).uid), "no such room");
        assert_eq!(last_state(&join(&mut t, 2, &a), 2)["invite"], true);
        // Who has been in it comes back by its code.
        t.req(2, RoomRequest::Leave);
        assert_eq!(last_state(&join(&mut t, 2, &a), 2)["you"], 2);
        // Only the host switches it.
        let refused = t.req(2, RoomRequest::Public { public: false, friends: false, invite: false });
        assert_eq!(msgs(&refused, 2)[0]["error"], msg::HOST_ONLY);
        // A player the host removed is not let back in.
        t.req(1, RoomRequest::Slot { slot: 2, open: false });
        t.req(1, RoomRequest::Slot { slot: 2, open: true });
        assert_eq!(msgs(&join(&mut t, 2, &a), 2)[0]["error"], msg::ROOM_INVITE_ONLY);
        // Invite wins over friends; public over both.
        t.req(1, RoomRequest::Public { public: false, friends: true, invite: true });
        assert!(t.book.friend_rooms(100).is_empty());
        t.req(1, RoomRequest::Public { public: true, friends: false, invite: true });
        assert_eq!(t.book.public_rooms(100).len(), 1);
        assert!(last_state(&join(&mut t, 3, &a), 3).get("invite").is_none(), "public: no invite field");
        // Private again: its code lets anyone in.
        t.req(1, RoomRequest::Public { public: false, friends: false, invite: false });
        assert_eq!(last_state(&join(&mut t, 2, &a), 2)["public"], false);
    }

    #[test]
    fn host_sets_the_rules_everyone_sees_them_and_the_game_plays_them() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        let out = join(&mut t, 2, &code);
        // A new room plays Direct's rules (RoomsConfig::default: P+'s set).
        assert_eq!(last_state(&out, 2)["rules"], serde_json::to_value(MatchRules::default()).unwrap());
        t.req(2, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        let rules = MatchRules { stocks: 3, auto_l_cancel: true, item_frequency: 1, ..Default::default() };
        // Only the host.
        let out = t.req(2, RoomRequest::Rules { rules: rules.clone() });
        assert_eq!(msgs(&out, 2)[0]["error"], msg::HOST_ONLY);
        // The host's change reaches everyone and takes back every ready (room-rules.md #5).
        let out = t.req(1, RoomRequest::Rules { rules: rules.clone() });
        for c in [1, 2] {
            let s = last_state(&out, c);
            assert_eq!(s["rules"], serde_json::to_value(&rules).unwrap());
            assert_eq!(s["slots"][1]["player"]["ready"], false);
        }
        // The same rules again change nothing (no ready is taken back).
        t.req(2, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        let out = t.req(1, RoomRequest::Rules { rules: rules.clone() });
        assert_eq!(last_state(&out, 2)["slots"][1]["player"]["ready"], true);
        // The game is played with them; no change while it starts.
        let out = ready_all(&mut t, &[1]);
        assert!(msgs(&out, 1).iter().any(|m| m["type"] == "room-start"));
        let out = t.req(1, RoomRequest::Rules { rules: MatchRules::default() });
        assert_eq!(msgs(&out, 1)[0]["error"], msg::BETWEEN_GAMES);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        t.book.ticket(101, addr(1), None, String::new(), info(1).uid, &code).unwrap();
        let done = t.book.ticket(102, addr(2), None, String::new(), info(2).uid, &code).unwrap();
        assert_eq!(done.matched.len(), 2);
        for (_, resp) in &done.matched {
            assert_eq!(resp.rules.as_ref(), Some(&rules));
        }
    }

    #[test]
    fn picked_stocks_show_with_the_ready_only_under_stock_control() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let ready = |n| RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: n, hp: None };
        // Without stock control a pick shows nothing (the key is left out).
        let out = t.req(2, ready(Some(2)));
        assert!(last_state(&out, 1)["slots"][1]["player"].get("stocks").is_none());
        // With it, the pick shows once the player is ready, as the character does.
        let rules = MatchRules { stock_control: true, ..Default::default() };
        let out = t.req(1, RoomRequest::Rules { rules: rules.clone() });
        assert_eq!(last_state(&out, 2)["rules"]["stockControl"], true);
        assert_eq!(last_state(&out, 1)["slots"][1]["player"]["ready"], false);
        let out = t.req(2, ready(Some(2)));
        assert_eq!(last_state(&out, 1)["slots"][1]["player"]["stocks"], 2);
        let out = t.req(2, RoomRequest::Ready { ready: false, character: None, costume: None, skin: None, stocks: None, hp: None });
        assert!(last_state(&out, 1)["slots"][1]["player"].get("stocks").is_none());
        // None picked: the rules' stocks, no key.
        let out = t.req(2, ready(None));
        assert!(last_state(&out, 1)["slots"][1]["player"].get("stocks").is_none());
        // The rules carry it into the game.
        t.req(2, ready(Some(5)));
        ready_all(&mut t, &[1]);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        t.book.ticket(101, addr(1), None, String::new(), info(1).uid, &code).unwrap();
        let done = t.book.ticket(102, addr(2), None, String::new(), info(2).uid, &code).unwrap();
        for (_, resp) in &done.matched {
            assert!(resp.rules.as_ref().unwrap().stock_control);
        }
    }

    #[test]
    fn a_bo3_set_is_kept_across_games_pauses_and_resumes() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let mut r = Ruleset {
            name: "Weekly".into(),
            version: 3,
            best_of: 3,
            strikes: vec![1, 2, 1],
            bans: 2,
            dsr: true,
            ..Default::default()
        };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r.clone(), Some("BCDFGH".into()), &mut out).unwrap();
        let s = last_state(&out, 2);
        assert_eq!((s["ruleset"]["code"].as_str(), s["ruleset"]["bestOf"].as_u64()), (Some("BCDFGH"), Some(3)));
        assert!(s.get("set").is_none());
        // Game 1 is a blind pick: the other's character stays hidden even when ready.
        let out = t.req(1, RoomRequest::Ready { ready: true, character: Some(7), costume: Some(0), skin: None, stocks: None, hp: None });
        assert_eq!(last_state(&out, 2)["slots"][0]["player"]["character"], Value::Null);
        assert_eq!(last_state(&out, 1)["slots"][0]["player"]["character"], 7);
        // The start makes the set; the tickets carry it.
        ready_all(&mut t, &[2]);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        t.book.ticket(101, addr(1), None, String::new(), info(1).uid, &code).unwrap();
        let done = t.book.ticket(102, addr(2), None, String::new(), info(2).uid, &code).unwrap();
        let set = done.matched[0].1.set.clone().expect("the set ticket");
        assert_eq!((set.best_of, set.game, set.sides, set.wins), (3, 1, [0, 1], [0, 0]));
        assert_eq!(set.counterpicks.len(), 9);
        // Rules, slots and Teams wait for the set.
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        // Results: game 1 counts once both report it the same.
        let out = t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        assert_eq!(last_state(&out, 1)["set"]["score"], serde_json::json!([0, 0]));
        let out = t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        let s = last_state(&out, 2);
        assert_eq!((s["set"]["score"].clone(), s["set"]["game"].as_u64()), (serde_json::json!([1, 0]), Some(2)));
        // Player 2's game reports game 2's first strikes, then they leave: the set waits for them,
        // the room turns private and keeps their slot; nobody else can take it.
        assert!(t
            .req(2, RoomRequest::Step { game: 2, actions: [vec![0x02, 0x03], vec![]], match_started: false })
            .is_empty());
        t.req(2, RoomRequest::Leave);
        let out = t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let s = last_state(&out, 1);
        assert_eq!((s["set"]["paused"].as_bool(), s["set"]["waitingFor"].as_str()), (Some(true), Some("player2")));
        assert_eq!((s["statusText"].as_str(), s["public"].as_bool()), (Some("Set paused: player2 left"), Some(false)));
        assert_eq!(s["set"]["canResume"], false);
        assert_eq!(msgs(&join(&mut t, 3, &code), 3)[0]["error"], msg::ROOM_FULL);
        assert_eq!(msgs(&t.req(1, RoomRequest::Teams { on: true, colors: false, random: false }), 1)[0]["error"], msg::SET_ON);
        assert_eq!(msgs(&t.req(1, RoomRequest::Set { resume: true }), 1)[0]["error"], msg::SET_NOT_RESUMABLE);
        // They come back into their slot: the set goes on by itself, the room is public again,
        // and the next start goes on at game 2 from the strikes made so far.
        let out = join(&mut t, 2, &code);
        let s = last_state(&out, 2);
        assert_eq!(
            (s["you"].as_u64(), s["set"]["paused"].as_bool(), s["public"].as_bool()),
            (Some(2), Some(false), Some(true))
        );
        let set = play(&mut t, &code, 103);
        assert_eq!((set.game, set.wins, set.last_winner, set.last_win_stage[0]), (2, [1, 0], 0, 0x21));
        assert_eq!(set.actions, vec![vec![0x02, 0x03], vec![]]);
        // Game 2's match starts and player 2 leaves in it: that game is theirs lost, and the set
        // (2-0) is over. Back in the room, the result shows until someone readies.
        t.req(1, RoomRequest::Step { game: 2, actions: [vec![0x02, 0x03], vec![0x21]], match_started: true });
        t.req(2, RoomRequest::Leave);
        let out = t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let s = last_state(&out, 1);
        assert_eq!((s["set"]["finished"].as_bool(), s["set"]["winner"].as_u64()), (Some(true), Some(0)));
        assert_eq!((s["set"]["score"].clone(), s["public"].as_bool()), (serde_json::json!([2, 0]), Some(true)));
        let out = join(&mut t, 2, &code);
        assert_eq!(last_state(&out, 2)["statusText"], "player1 wins the set 2-0");
        // The next all-ready starts a new set at game 1.
        let set = play(&mut t, &code, 105);
        assert_eq!((set.game, set.wins, set.last_winner), (1, [0, 0], room_set::SIDE_NONE));
        // Different results pause it until the host replays the game, or ends the set.
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x02 });
        let out = t.req(2, RoomRequest::Result { game: 1, winner_side: 1, stage: 0x02 });
        assert_eq!(last_state(&out, 1)["set"]["paused"], true);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::SET_HOST_DECIDES);
        assert_eq!(last_state(&out, 1)["set"]["canResume"], true);
        assert_eq!(msgs(&t.req(2, RoomRequest::Set { resume: true }), 2)[0]["error"], msg::HOST_ONLY);
        let out = t.req(1, RoomRequest::Set { resume: true });
        let s = last_state(&out, 1);
        assert_eq!((s["set"]["paused"].as_bool(), s["set"]["game"].as_u64()), (Some(false), Some(1)));
        // A new ruleset waits for a set that is on; so do the rules.
        let mut out = vec![];
        assert_eq!(t.book.apply_ruleset(&code, Ruleset::default(), None, &mut out), Err(msg::SET_ON));
        assert_eq!(msgs(&t.req(1, RoomRequest::Rules { rules: Default::default() }), 1)[0]["error"], msg::SET_ON);
        // A player who left and whose held slot the host closes forfeits the set (the slot of a
        // 1v1 stays open).
        t.req(2, RoomRequest::Leave);
        let out = t.req(1, RoomRequest::Slot { slot: 2, open: false });
        let s = last_state(&out, 1);
        assert_eq!((s["set"]["finished"].as_bool(), s["set"]["winner"].as_u64()), (Some(true), Some(0)));
        assert_eq!((s["slots"][1]["open"].as_bool(), s["public"].as_bool()), (Some(true), Some(true)));
        join(&mut t, 2, &code);
        // The host ends a set; a ruleset change between sets clears the score.
        let out = t.req(1, RoomRequest::Set { resume: false });
        assert!(last_state(&out, 1).get("set").is_none());
        // The host's rule change makes the ruleset custom, based on the published one.
        let mut out = vec![];
        t.book.apply_ruleset(&code, r.clone(), Some("BCDFGH".into()), &mut out).unwrap();
        let rules = common::rules::MatchRules { stocks: 2, ..Default::default() };
        let out = t.req(1, RoomRequest::Rules { rules });
        let s = last_state(&out, 1)["ruleset"].clone();
        assert_eq!(
            (s["code"].clone(), s["name"].as_str(), s["basedOn"].as_str()),
            (Value::Null, Some("Custom"), Some("Weekly v3"))
        );
    }

    #[test]
    fn the_host_sets_the_set_length() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        assert_eq!(msgs(&t.req(2, RoomRequest::BestOf { best_of: 3 }), 2)[0]["error"], msg::HOST_ONLY);
        // P+'s default with sets of 3: custom, Ranked's strikes, bans and DSR; everyone unready.
        t.req(2, RoomRequest::Ready { ready: true, character: Some(1), costume: Some(0), skin: None, stocks: None, hp: None });
        let out = t.req(1, RoomRequest::BestOf { best_of: 3 });
        let s = last_state(&out, 2);
        assert_eq!((s["ruleset"]["bestOf"].as_u64(), s["ruleset"]["name"].as_str()), (Some(3), Some("Custom")));
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks");
        assert_eq!(s["slots"][1]["player"]["ready"], false);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        ready_all(&mut t, &[1, 2]);
        t.book.ticket(101, addr(1), None, String::new(), info(1).uid, &code).unwrap();
        let done = t.book.ticket(102, addr(2), None, String::new(), info(2).uid, &code).unwrap();
        let set = done.matched[0].1.set.clone().expect("a set");
        assert_eq!((set.best_of, set.strikes.clone(), set.bans, set.dsr), (3, vec![1, 2, 1], 2, true));
        // While it is on, the length waits.
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(msgs(&t.req(1, RoomRequest::BestOf { best_of: 5 }), 1)[0]["error"], msg::SET_ON);
        // The host ends the set that is on (End set): no result, the room is free again. (In its
        // session, between games, too: see the_host_ends_a_running_set_between_games.)
        assert_eq!(msgs(&t.req(2, RoomRequest::Set { resume: false }), 2)[0]["error"], msg::HOST_ONLY);
        let out = t.req(1, RoomRequest::Set { resume: false });
        assert!(last_state(&out, 1).get("set").is_none());
        // Back to no set: no bans, no strikes; a published ruleset becomes custom based on it.
        let out = t.req(1, RoomRequest::BestOf { best_of: 0 });
        assert_eq!(last_state(&out, 1)["ruleset"]["bestOf"], 0);
        let mut r =
            Ruleset { name: "Weekly".into(), version: 2, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut out).unwrap();
        let out = t.req(1, RoomRequest::BestOf { best_of: 5 });
        let s = last_state(&out, 1)["ruleset"].clone();
        assert_eq!(
            (s["bestOf"].as_u64(), s["basedOn"].as_str(), s["code"].clone()),
            (Some(5), Some("Weekly v2"), Value::Null)
        );
        // Any room takes a set length (a room of three plays single games until it makes two sides).
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        let out = t.req(1, RoomRequest::BestOf { best_of: 3 });
        assert_eq!(last_state(&out, 1)["ruleset"]["bestOf"], 3);
    }

    #[test]
    fn the_host_ends_a_running_set_between_games() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        t.req(1, RoomRequest::BestOf { best_of: 3 });
        let set = play(&mut t, &code, 101);
        assert_eq!(set.game, 1);
        // Game 1's match is on: End set waits for it.
        t.req(1, RoomRequest::Step { game: 1, actions: [vec![0x01, 0x2E], vec![0x02, 0x21]], match_started: true });
        assert_eq!(msgs(&t.req(1, RoomRequest::Set { resume: false }), 1)[0]["error"], msg::BETWEEN_GAMES);
        // Game 1 counted; the players are back on the CSS in the set's session: End set ends it.
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        assert_eq!(msgs(&t.req(2, RoomRequest::Set { resume: false }), 2)[0]["error"], msg::HOST_ONLY);
        let out = t.req(1, RoomRequest::Set { resume: false });
        let s = last_state(&out, 2);
        assert!(s.get("set").is_none(), "{s}");
        // Replay (resume) still only between games.
        assert_eq!(msgs(&t.req(1, RoomRequest::Set { resume: true }), 1)[0]["error"], msg::BETWEEN_GAMES);
        // Their games end the session; the room waits again, and the next all-ready starts a new set.
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["status"], "waiting");
        let set = play(&mut t, &code, 103);
        assert_eq!((set.game, set.wins), (1, [0, 0]));
    }

    /// A ruleset's stage ids are of one build of the game (`Ruleset::game`): a room plays its own
    /// build's rulesets only, a mod's room as a P+ room.
    #[test]
    fn a_room_plays_rulesets_of_its_own_build() {
        let mut t = T::new();
        let cobalt = MemberInfo { game: "cobalt-1.34".into(), ..info(1) };
        let fetch = |out: &[Output]| {
            out.iter().find_map(|o| match o {
                Output::FetchRuleset(f) => Some(f.clone()),
                _ => None,
            })
        };
        // The game's own Create Room asks for the remembered ruleset: looked up for the room's build.
        let mut out = vec![];
        let create = RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: true };
        t.book.request(t.now, 1, &cobalt, create, &mut out);
        let f = fetch(&out).expect("the remembered ruleset's lookup");
        assert_eq!((f.code.as_deref(), f.game.as_str(), f.remember), (None, "cobalt-1.34", false));
        let room = last_state(&out, 1)["code"].as_str().unwrap().to_string();
        assert_eq!(t.book.game_of(&room), Some("cobalt-1.34"));
        // A published P+ ruleset is refused; the room keeps its own.
        let mut out = vec![];
        t.book.request(t.now, 1, &cobalt, RoomRequest::Ruleset { code: Some("BCDFGH".into()) }, &mut out);
        let f = fetch(&out).expect("the ruleset's lookup");
        assert_eq!((f.game.as_str(), f.remember), ("cobalt-1.34", true));
        let pplus = Ruleset { name: "Weekly".into(), version: 1, ..Default::default() };
        let mut out = vec![];
        t.book.ruleset_fetched(f.clone(), Ok(Some(("BCDFGH".into(), pplus.clone()))), &mut out);
        assert_eq!(msgs(&out, 1)[0]["error"], msg::RULESET_OTHER_GAME);
        // One made for Cobalt is played.
        let own = Ruleset { name: "Cobalt Weekly".into(), version: 1, game: "cobalt-1.34".into(), ..Default::default() };
        let mut out = vec![];
        t.book.ruleset_fetched(f, Ok(Some(("CDFGHJ".into(), own.clone()))), &mut out);
        let s = last_state(&out, 1);
        assert_eq!((s["ruleset"]["code"].as_str(), s["ruleset"]["name"].as_str()), (Some("CDFGHJ"), Some("Cobalt Weekly")));
        // Back to the build's default.
        let mut out = vec![];
        t.book.request(t.now, 1, &cobalt, RoomRequest::Ruleset { code: None }, &mut out);
        let s = last_state(&out, 1);
        assert_eq!((s["ruleset"]["name"].as_str(), s["ruleset"]["code"].as_str()), (Some("P+ default"), None));
        // And a P+ room does not play Cobalt's ruleset.
        let code = create_room_of(&mut t, 2);
        let f = fetch(&t.req(2, RoomRequest::Ruleset { code: Some("CDFGHJ".into()) })).unwrap();
        assert_eq!(f.game, "");
        let mut out = vec![];
        t.book.ruleset_fetched(f, Ok(Some(("CDFGHJ".into(), own))), &mut out);
        assert_eq!(msgs(&out, 2)[0]["error"], msg::RULESET_OTHER_GAME);
        assert!(t.book.game_of(&code).is_some_and(str::is_empty));
    }

    /// A mod's room starts with its own default under its own name, and takes only rulesets whose
    /// stages its stage select has (card 1297: a ruleset marked vBrawl's that holds P+'s numbers).
    /// A room on its game's default lists (2026-12-08): its single games draw their random stage from
    /// the game's casual list; a set on it, or other lists, play its own lists (the Ranked ones for
    /// the default, as P+'s always did).
    #[test]
    fn a_default_rooms_random_stages_are_the_casual_list_but_a_set_keeps_its_lists() {
        let p_casual = vec![1, 2, 4, 5, 6, 9, 12, 13, 28, 31, 33, 35, 45, 46];
        let vb_casual = vec![1, 2, 33, 13, 46, 19, 25, 3, 14, 12, 20];
        let mut cfg = RoomsConfig { casual: p_casual.clone(), ..RoomsConfig::default() };
        cfg.games.insert(
            "vbrawl-v4".into(),
            GameDefaults {
                name: "vBrawl V4".into(),
                starters: vec![1, 2, 33, 13, 46],
                counterpicks: vec![19, 25, 3, 14, 12],
                casual: vb_casual.clone(),
                mk_stage_clause: true,
                ics_fd_clause: true,
                ledge_grab_limit: 30,
                ..Default::default()
            },
        );
        let mut t = T { book: RoomBook::new(cfg), now: Instant::now() };
        let create = RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false };
        let mut out = vec![];
        t.book.request(t.now, 1, &info(1), create.clone(), &mut out);
        let p = last_state(&out, 1)["code"].as_str().unwrap().to_string();
        let vb = MemberInfo { game: "vbrawl-v4".into(), ..info(2) };
        t.book.request(t.now, 2, &vb, create, &mut out);
        let v = last_state(&out, 2)["code"].as_str().unwrap().to_string();
        let random = |t: &T, code: &str| t.book.random_stages(&t.book.rooms[code]);
        // vBrawl's default plays its Ranked's MK stage clause (board card, 2026-12-13); P+'s has none.
        assert!(t.book.rooms[&v].ruleset.rules.mk_stage_clause);
        assert!(!t.book.rooms[&p].ruleset.rules.mk_stage_clause);
        assert_eq!(last_state(&out, 2)["rules"]["mkStageClause"], true);
        // So are its Ice Climbers clause and ledge grab limit (2026-12-22), which the game's rules
        // menu has no line for: an edit there keeps them.
        assert_eq!((t.book.rooms[&v].ruleset.rules.ics_fd_clause, t.book.rooms[&v].ruleset.rules.ledge_grab_limit), (true, 30));
        assert_eq!((t.book.rooms[&p].ruleset.rules.ics_fd_clause, t.book.rooms[&p].ruleset.rules.ledge_grab_limit), (false, 0));
        let edit = MatchRules { stocks: 2, ..t.book.rooms[&v].ruleset.rules.clone() };
        t.req(2, RoomRequest::Rules { rules: MatchRules { ics_fd_clause: false, ledge_grab_limit: 0, ..edit.clone() } });
        assert_eq!(t.book.rooms[&v].ruleset.rules, edit);
        assert_eq!(random(&t, &p), p_casual);
        assert_eq!(random(&t, &v), vb_casual);
        // The default's lists are Ranked's nine.
        let nine: Vec<u16> = t.book.rooms[&p].ruleset.stages.all().collect();
        assert_eq!(nine.len(), 9);
        // A set on the default: its lists.
        t.book.rooms.get_mut(&p).unwrap().ruleset.best_of = 3;
        assert_eq!(random(&t, &p), nine);
        t.book.rooms.get_mut(&p).unwrap().ruleset.best_of = 0;
        // Loser picks from the list: the list.
        t.book.rooms.get_mut(&p).unwrap().ruleset.stage_choice = StageChoice::LoserPicksList;
        assert_eq!(random(&t, &p), nine);
        t.book.rooms.get_mut(&p).unwrap().ruleset.stage_choice = StageChoice::LoserPicks;
        // Other lists (the host's STAGE SWITCH): those.
        t.book.rooms.get_mut(&p).unwrap().ruleset.stages.counterpicks.pop();
        assert_eq!(random(&t, &p).len(), 8);
    }

    #[test]
    fn a_mods_room_takes_only_stages_of_its_stage_select() {
        let mut cfg = RoomsConfig::default();
        cfg.games.insert(
            "vbrawl-v4".into(),
            GameDefaults {
                name: "vBrawl V4".into(),
                rules: ModeRules::default(),
                starters: vec![1, 2, 33, 13, 46],
                counterpicks: vec![19, 25, 3, 14, 12],
                casual: vec![1, 2, 33, 13, 46, 19, 25, 3, 14, 12, 20],
                hazards: 0,
                stage_select: vec![1, 2, 3, 12, 13, 14, 19, 20, 25, 33, 46],
                mk_stage_clause: false,
                ics_fd_clause: false,
                ledge_grab_limit: 0,
                no_max_aura: false,
            },
        );
        let mut t = T { book: RoomBook::new(cfg), now: Instant::now() };
        let vb = MemberInfo { game: "vbrawl-v4".into(), ..info(1) };
        let mut out = vec![];
        t.book.request(t.now, 1, &vb, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false }, &mut out);
        let s = last_state(&out, 1);
        assert_eq!((s["ruleset"]["name"].as_str(), s["ruleset"]["code"].as_str()), (Some("vBrawl V4 default"), None));
        let code = s["code"].as_str().unwrap().to_string();
        let ruleset = |starters: Vec<u16>, counterpicks: Vec<u16>, hazards: Vec<u16>| Ruleset {
            name: "Weekly".into(),
            version: 1,
            game: "vbrawl-v4".into(),
            stages: StageLists { starters, counterpicks },
            rules: MatchRules { hazard_stages: hazards, ..MatchRules::default() },
            ..Default::default()
        };
        // A starter, a counterpick or a hazard stage that is not on the stage select.
        for bad in [
            ruleset(vec![1, 2, 33, 13, 0x40], vec![19], vec![]),
            ruleset(vec![1, 2, 33, 13, 46], vec![0x40], vec![]),
            ruleset(vec![1, 2, 33, 13, 46], vec![19], vec![0x1F]),
        ] {
            let mut out = vec![];
            assert_eq!(t.book.apply_ruleset(&code, bad, Some("BCDFGH".into()), &mut out), Err(msg::RULESET_OTHER_GAME));
        }
        let mut out = vec![];
        t.book.apply_ruleset(&code, ruleset(vec![1, 2, 33, 13, 46], vec![19, 20], vec![3]), Some("BCDFGH".into()), &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["ruleset"]["name"], "Weekly");
        // A name too long for a ruleset's is not cut mid-word.
        assert_eq!(default_name("vBrawl V4"), "vBrawl V4 default");
        assert_eq!(default_name("A Very Long Mod Name 1.2.3 BETA"), "Default");
    }

    fn create_room_of(t: &mut T, conn: ConnId) -> String {
        create(t, conn)
    }

    #[test]
    fn a_sets_games_record_the_set_and_single_games_none() {
        // Bug report #387: Match history shows a room set as one row, apart from single games.
        // A game's match id and the set it records.
        fn game(t: &mut T, code: &str, ticket: ConnId) -> (String, Option<common::db::MatchRoomSet>) {
            ready_all(t, &[1, 2]);
            t.book.ticket(ticket, addr(1), None, String::new(), info(1).uid, code).unwrap();
            let done = t.book.ticket(ticket + 1, addr(2), None, String::new(), info(2).uid, code).unwrap();
            let rec = done.record.expect("record");
            let mut out = vec![];
            t.book.announce(code, &mut out);
            (rec.match_id, rec.room.set)
        }
        fn back(t: &mut T) {
            t.req(1, RoomRequest::Back { pickers: None, wins: None });
            t.req(2, RoomRequest::Back { pickers: None, wins: None });
        }
        fn won_by_player1(t: &mut T, game: u32) {
            t.req(1, RoomRequest::Result { game, winner_side: 0, stage: 0x21 });
            t.req(2, RoomRequest::Result { game, winner_side: 0, stage: 0x21 });
            back(t);
        }
        let set = |id: &str| Some(common::db::MatchRoomSet { id: id.into(), best_of: 3 });
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        assert_eq!(game(&mut t, &code, 101).1, None);
        back(&mut t);
        // A Bo3: both games carry the set's id, its first game's match id.
        t.req(1, RoomRequest::BestOf { best_of: 3 });
        let (g1, s1) = game(&mut t, &code, 103);
        assert_eq!(s1, set(&g1));
        won_by_player1(&mut t, 1);
        let (g2, s2) = game(&mut t, &code, 105);
        assert_ne!(g2, g1);
        assert_eq!(s2, set(&g1));
        won_by_player1(&mut t, 2);
        // The next set is another.
        let (g3, s3) = game(&mut t, &code, 107);
        assert_eq!(s3, set(&g3));
        // Single games again: none.
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(1, RoomRequest::Set { resume: false });
        back(&mut t);
        t.req(1, RoomRequest::BestOf { best_of: 0 });
        assert_eq!(game(&mut t, &code, 109).1, None);
    }

    #[test]
    fn the_host_switches_to_a_published_ruleset_by_its_code() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let fetch = |out: &[Output]| {
            out.iter()
                .find_map(|o| match o {
                    Output::FetchRuleset(f) => Some(f.clone()),
                    _ => None,
                })
                .expect("a ruleset lookup")
        };
        // Not the host: refused before any lookup.
        let out = t.req(2, RoomRequest::Ruleset { code: Some("BCDFGH".into()) });
        assert_eq!(msgs(&out, 2)[0]["error"], msg::HOST_ONLY);
        let f = fetch(&t.req(1, RoomRequest::Ruleset { code: Some("BCDFGH".into()) }));
        assert_eq!((f.code.as_deref(), f.remember, f.op), (Some("BCDFGH"), true, rooms::ROOM_RULESET));
        let r = Ruleset { name: "Weekly".into(), version: 2, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        let mut out = vec![];
        t.book.ruleset_fetched(f.clone(), Ok(Some(("BCDFGH".into(), r))), &mut out);
        let s = last_state(&out, 2);
        assert_eq!((s["ruleset"]["code"].as_str(), s["ruleset"]["name"].as_str()), (Some("BCDFGH"), Some("Weekly")));
        // Unknown and failed lookups answer the host with an error; the room keeps its ruleset.
        let mut out = vec![];
        t.book.ruleset_fetched(f.clone(), Ok(None), &mut out);
        assert_eq!(msgs(&out, 1)[0]["error"], msg::RULESET_NOT_FOUND);
        let mut out = vec![];
        t.book.ruleset_fetched(f, Err("db down".into()), &mut out);
        assert_eq!(msgs(&out, 1)[0]["error"], msg::RULESETS_UNAVAILABLE);
        // P+'s default at once (and remembered as the host's choice).
        let out = t.req(1, RoomRequest::Ruleset { code: None });
        assert_eq!(last_state(&out, 1)["ruleset"]["name"], "P+ default");
        assert_eq!(last_state(&out, 1)["ruleset"]["alternateStages"], true);
        assert!(fetch(&out).remember);
        // A create with the launcher's code looks it up for the new room; the game's own create
        // asks for the remembered one.
        let out = t.req(5, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: Some("BCDFGH".into()), remembered: false });
        let f = fetch(&out);
        assert_eq!((f.code.as_deref(), f.remember, f.op), (Some("BCDFGH"), false, rooms::ROOM_CREATE));
        let out = t.req(6, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: true });
        assert_eq!(fetch(&out).code, None);
        assert!(!t
            .req(7, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false })
            .iter()
            .any(|o| matches!(o, Output::FetchRuleset(_))));
    }

    /// Decision G: a ruleset works in any room. One with a set, in a room that does not make two
    /// sides (three players), says so while nobody is ready and plays single games: no set, no
    /// strikes in the ticket; with a third player gone, the next start is a set.
    #[test]
    fn a_set_ruleset_in_a_room_of_three_plays_single_games() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        let out = join(&mut t, 3, &code);
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2", "player3"]));
        let mut r =
            Ruleset { name: "Weekly".into(), version: 1, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r.clone(), Some("BCDFGH".into()), &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["statusText"], msg::SETS_SIT_OUT);
        // Once someone readies, the line is the usual one; the start is not held.
        let out = t.req(1, RoomRequest::Ready { ready: true, character: Some(1), costume: Some(0), skin: None, stocks: None, hp: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player2", "player3"]));
        let out = ready_all(&mut t, &[2, 3]);
        assert!(msgs(&out, 1).iter().any(|m| m["type"] == "room-start"));
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        let mut done = TicketOutcome::default();
        for n in 1..=3u8 {
            done = t.book.ticket(100 + n as ConnId, addr(n), None, String::new(), info(n).uid, &code).unwrap();
        }
        assert!(done.matched[0].1.set.is_none());
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        assert!(last_state(&out, 1).get("set").is_none());
        // Striking every game: the same, with its own note.
        for n in 1..=3 {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }
        let strike = Ruleset { best_of: 0, stage_choice: common::rules::StageChoice::Strike, ..r };
        let mut out = vec![];
        t.book.apply_ruleset(&code, strike, Some("CDFGHJ".into()), &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["statusText"], msg::STRIKES_SIT_OUT);
    }

    /// The room's stages go to its members with the ruleset, and a ruleset whose loser picks from
    /// the list says so in the ticket; P+ default (any stage) does not. P+ default plays alternate
    /// stages (2026-10-27); a published ruleset only with its switch on.
    #[test]
    fn a_loser_picks_from_the_list_room_holds_its_tickets_to_the_stages() {
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        let start = |t: &mut T, code: &str, conn: ConnId| {
            ready_all(t, &[1, 2]);
            t.book.ticket(conn, addr(1), None, String::new(), info(1).uid, code).unwrap();
            t.book.ticket(conn + 1, addr(2), None, String::new(), info(2).uid, code).unwrap().matched[0].1.clone()
        };
        let mut t = T::new();
        let code = create(&mut t, 1);
        let out = join(&mut t, 2, &code);
        let s = last_state(&out, 1);
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks");
        assert_eq!(s["ruleset"]["stages"]["starters"], serde_json::json!([1, 4, 9, 0x21, 0x2E]));
        assert_eq!(s["ruleset"]["alternateStages"], true);
        let resp = start(&mut t, &code, 100);
        assert_eq!((resp.pick_from_stages, resp.alternate_stages), (None, Some(true)));
        for n in 1..=2 {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }

        let mut r = Ruleset {
            name: "Casual".into(),
            version: 1,
            stage_choice: common::rules::StageChoice::LoserPicksList,
            stages: common::rules::StageLists { starters: vec![1, 2], counterpicks: vec![0x2A] },
            ..Default::default()
        };
        r.normalize();
        r.validate().unwrap();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut out).unwrap();
        let s = last_state(&out, 2);
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks-list");
        assert_eq!(s["ruleset"]["stages"], serde_json::json!({"starters": [1, 2], "counterpicks": [0x2A]}));
        let resp = start(&mut t, &code, 200);
        assert!(serde_json::to_string(&resp).unwrap().contains(r#""pickFromStages":true"#));
        assert_eq!((resp.pick_from_stages, resp.stages), (Some(true), Some(vec![1, 2, 0x2A])));
        assert_eq!(resp.alternate_stages, None);

        // A ruleset with alternate stages on: the picks play the held L/R/Z layouts.
        for n in 1..=2 {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }
        let r = Ruleset { name: "Alts".into(), version: 1, alternate_stages: true, ..Default::default() };
        r.validate().unwrap();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGJ".into()), &mut out).unwrap();
        assert_eq!(last_state(&out, 2)["ruleset"]["alternateStages"], true);
        let resp = start(&mut t, &code, 300);
        assert!(serde_json::to_string(&resp).unwrap().contains(r#""alternateStages":true"#));
        assert_eq!(resp.alternate_stages, Some(true));
    }

    /// The room list's ruleset (bug report: a room's "Custom" rules could not be looked at): custom
    /// rules carry their match rules, P+ default and a published ruleset (shown by its code) none.
    #[test]
    fn the_room_list_carries_custom_rules() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        let listed = |t: &T| t.book.public_rooms(10)[0].ruleset.clone();
        // P+ default: nothing to show.
        assert_eq!(listed(&t).rules, None);
        // P+ default edited: Custom, with its rules.
        let rules = MatchRules { stocks: 2, ..t.book.rooms[&code].ruleset.rules.clone() };
        let out = t.req(1, RoomRequest::Rules { rules: rules.clone() });
        assert_eq!(listed(&t).name, "Custom");
        assert_eq!(listed(&t).rules, Some(rules));
        // room-state has them as `rules`, not in its ruleset.
        assert!(last_state(&out, 1)["ruleset"].get("rules").is_none());
        // A published ruleset is looked up by its code.
        let mut r = Ruleset { name: "Weekly".into(), version: 3, ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut out).unwrap();
        assert_eq!((listed(&t).code.as_deref(), listed(&t).rules), (Some("BCDFGH"), None));
        // Edited, it is Custom based on it, its rules (and the rest of the ruleset) in the list.
        let rules = MatchRules { stocks: 3, ..t.book.rooms[&code].ruleset.rules.clone() };
        t.req(1, RoomRequest::Rules { rules: rules.clone() });
        let l = listed(&t);
        assert_eq!((l.code, l.based_on.as_deref(), l.rules), (None, Some("Weekly v3"), Some(rules)));
    }

    /// The host's STAGE SWITCH (`room-stages`): the room's stages and the loser's choice between any
    /// stage and the list; the rules become custom and every ready is taken back. Strike and random
    /// stay as they are, and a strike pattern that no longer fits becomes the default one.
    #[test]
    fn the_host_edits_the_rooms_stages() {
        use common::rules::StageChoice;
        let stages = |starters: Vec<u16>, counterpicks: Vec<u16>| StageLists { starters, counterpicks };
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        t.req(2, RoomRequest::Ready { ready: true, character: Some(2), costume: Some(0), skin: None, stocks: None, hp: None });
        let req = |s: StageLists, c: Option<StageChoice>| RoomRequest::Stages { stages: s, stage_choice: c };
        let out = t.req(2, req(stages(vec![1], vec![]), None));
        assert_eq!(msgs(&out, 2)[0]["error"], msg::HOST_ONLY);
        let out = t.req(1, req(stages(vec![], vec![1]), None));
        assert_eq!(msgs(&out, 1)[0]["error"], msg::NO_STARTER_STAGE);

        let out = t.req(1, req(stages(vec![1, 2], vec![0x2A]), Some(StageChoice::LoserPicksList)));
        let s = last_state(&out, 2);
        assert_eq!(s["ruleset"]["name"], "Custom");
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks-list");
        assert_eq!(s["ruleset"]["stages"], serde_json::json!({"starters": [1, 2], "counterpicks": [0x2A]}));
        assert!(s["slots"][1]["player"]["ready"] == false, "B's ready not taken back: {s}");
        // Back to any stage.
        let out = t.req(1, req(stages(vec![1, 2], vec![0x2A]), Some(StageChoice::LoserPicks)));
        assert_eq!(last_state(&out, 1)["ruleset"]["stageChoice"], "loser-picks");

        // Striking every game: the choice stays, the pattern follows the starters.
        let strike = Ruleset { stage_choice: StageChoice::Strike, strikes: vec![1, 2, 1], ..Default::default() };
        let mut out = vec![];
        t.book.apply_ruleset(&code, strike, Some("BCDFGH".into()), &mut out).unwrap();
        let out = t.req(1, req(stages(vec![1, 2, 0x21], vec![]), Some(StageChoice::LoserPicksList)));
        let s = last_state(&out, 1);
        assert_eq!(
            (s["ruleset"]["stageChoice"].clone(), s["ruleset"]["name"].clone()),
            ("strike".into(), "Custom".into())
        );
        assert_eq!(s["ruleset"]["basedOn"], "P+ default v0");
        assert_eq!(t.book.rooms[&code].ruleset.strikes, vec![1, 1]);
    }

    /// The host's MATCH SETUP page (`room-format`, docs/design/special-rules.md §4): the stage
    /// choice, strike pattern, bans, DSR and alternate stages; Custom, every ready taken back;
    /// what does not fit the stages is refused, and nothing during a set.
    #[test]
    fn the_host_edits_the_rooms_format() {
        use common::rooms::RoomFormat;
        use common::rules::StageChoice;
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        t.req(2, RoomRequest::Ready { ready: true, character: Some(2), costume: Some(0), skin: None, stocks: None, hp: None });
        let f = |stage_choice, strikes: Vec<u8>, bans, dsr, alternate_stages| {
            RoomRequest::Format(RoomFormat { kind: None, stage_choice, strikes, bans, dsr, alternate_stages })
        };
        let out = t.req(2, f(StageChoice::Random, vec![], 0, false, false));
        assert_eq!(msgs(&out, 2)[0]["error"], msg::HOST_ONLY);
        // Strike every game with a 2-2 pattern over the default's five starters.
        let out = t.req(1, f(StageChoice::Strike, vec![2, 2], 0, false, false));
        let s = last_state(&out, 2);
        assert_eq!(s["ruleset"]["name"], "Custom");
        assert_eq!(s["ruleset"]["stageChoice"], "strike");
        assert_eq!(s["ruleset"]["strikes"], serde_json::json!([2, 2]));
        assert!(s["slots"][1]["player"]["ready"] == false, "B's ready not taken back: {s}");
        // A pattern that does not leave one starter is refused; striking without one gets the default.
        let out = t.req(1, f(StageChoice::Strike, vec![1, 1], 0, false, false));
        assert_eq!(msgs(&out, 1)[0]["error"], msg::FORMAT_NOT_POSSIBLE);
        let out = t.req(1, f(StageChoice::Strike, vec![], 0, false, false));
        assert_eq!(last_state(&out, 1)["ruleset"]["strikes"], serde_json::json!([1, 2, 1]));
        // Loser picks from the list with alternate stages; no set: bans and DSR are normalized away.
        let out = t.req(1, f(StageChoice::LoserPicksList, vec![1, 2, 1], 2, true, true));
        let s = last_state(&out, 1);
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks-list");
        assert_eq!(s["ruleset"]["alternateStages"], true);
        assert!(s["ruleset"].get("strikes").is_none() && s["ruleset"].get("bans").is_none(), "{s}");
        // With a set: its bans and DSR; the stage choice stays loser picks.
        t.req(1, RoomRequest::BestOf { best_of: 3 });
        let out = t.req(1, f(StageChoice::Random, vec![1, 2, 1], 1, false, false));
        let s = last_state(&out, 1);
        assert_eq!((s["ruleset"]["bans"].clone(), s["ruleset"]["dsr"].clone()), (1.into(), serde_json::Value::Null));
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks");
        let out = t.req(1, f(StageChoice::LoserPicks, vec![1, 2, 1], 3, true, false));
        let s = last_state(&out, 1);
        assert_eq!((s["ruleset"]["bans"].clone(), s["ruleset"]["dsr"].clone()), (3.into(), true.into()));
        // More bans than the stages leave a pick for: refused (5 starters + 4 counterpicks hold 3).
        let r = t.book.rooms[&code].ruleset.clone();
        assert_eq!(r.bans, 3);
        // A set that is on: refused.
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        ready_all(&mut t, &[1, 2]);
        t.book.ticket(400, addr(1), None, String::new(), info(1).uid, &code).unwrap();
        t.book.ticket(401, addr(2), None, String::new(), info(2).uid, &code).unwrap();
        for n in 1..=2 {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }
        let out = t.req(1, f(StageChoice::LoserPicks, vec![1, 2, 1], 0, false, false));
        assert_eq!(msgs(&out, 1)[0]["error"], msg::SET_ON);
    }

    fn played(out: &[Output]) -> Vec<String> {
        out.iter()
            .filter_map(|o| match o {
                Output::RulesetPlayed { code } => Some(code.clone()),
                _ => None,
            })
            .collect()
    }

    /// Games count for the room's published ruleset (`ruleset_plays`): a game without a set once
    /// it lasted 30 s, each agreed game of a set (not a quit), never once the rules were edited.
    #[test]
    fn games_count_for_the_published_ruleset() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let mut r = Ruleset { name: "Weekly".into(), version: 1, ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut out).unwrap();
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        let start = |t: &mut T, ticket: ConnId| {
            ready_all(t, &[1, 2]);
            t.book.ticket(ticket, addr(1), None, String::new(), info(1).uid, &code).unwrap();
            let done = t.book.ticket(ticket + 1, addr(2), None, String::new(), info(2).uid, &code).unwrap();
            assert!(done.matched[0].1.set.is_none());
        };
        // A quick quit counts nothing; a game of 30 s and more counts once, when it is over.
        start(&mut t, 101);
        t.now += Duration::from_secs(10);
        assert!(played(&t.req(1, RoomRequest::Back { pickers: None, wins: None })).is_empty());
        assert!(played(&t.req(2, RoomRequest::Back { pickers: None, wins: None })).is_empty());
        start(&mut t, 103);
        t.now += Duration::from_secs(31);
        assert!(played(&t.req(1, RoomRequest::Back { pickers: None, wins: None })).is_empty());
        assert_eq!(played(&t.req(2, RoomRequest::Back { pickers: None, wins: None })), vec!["BCDFGH".to_string()]);
        // Edited rules are Custom: nothing counts.
        let rules = MatchRules { stocks: 2, ..t.book.rooms[&code].ruleset.rules.clone() };
        t.req(1, RoomRequest::Rules { rules });
        start(&mut t, 105);
        t.now += Duration::from_secs(60);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        assert!(played(&t.req(2, RoomRequest::Back { pickers: None, wins: None })).is_empty());

        // A set: each game both report counts at once, however short; a quit (void) does not, nor
        // does the set's end.
        let mut r =
            Ruleset { name: "Bo3".into(), version: 1, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("CDFGHJ".into()), &mut out).unwrap();
        play(&mut t, &code, 107);
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        assert_eq!(
            played(&t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 })),
            vec!["CDFGHJ".to_string()]
        );
        t.req(1, RoomRequest::Result { game: 2, winner_side: common::rooms::SIDE_VOID, stage: 0x21 });
        assert!(played(&t.req(2, RoomRequest::Result { game: 2, winner_side: common::rooms::SIDE_VOID, stage: 0x21 }))
            .is_empty());
        t.req(1, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 });
        assert_eq!(
            played(&t.req(2, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 })),
            vec!["CDFGHJ".to_string()]
        );
        t.now += Duration::from_secs(600);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        assert!(played(&t.req(2, RoomRequest::Back { pickers: None, wins: None })).is_empty());
    }

    /// Players 1 and 2 ready up and their tickets come in (as `ticket..ticket+1`): the set ticket.
    fn play(t: &mut T, code: &str, ticket: ConnId) -> common::proto::SetTicket {
        ready_all(t, &[1, 2]);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        t.book.ticket(ticket, addr(1), None, String::new(), info(1).uid, code).unwrap();
        let done = t.book.ticket(ticket + 1, addr(2), None, String::new(), info(2).uid, code).unwrap();
        let mut out = vec![];
        t.book.announce(code, &mut out);
        done.matched[0].1.set.clone().expect("the set ticket")
    }

    /// What the next mm puts back from `t`'s rooms (through the text the database keeps).
    fn restart(t: &T) -> RoomBook {
        let saved: Value = serde_json::from_str(&t.book.save().to_string()).unwrap();
        let mut book = RoomBook::new(RoomsConfig::default());
        book.restore(t.now, saved);
        book
    }

    fn rejoin(book: &mut RoomBook, now: Instant, conn: ConnId, n: u8, code: &str) -> Vec<Output> {
        let mut out = vec![];
        book.request(now, conn, &info(n), RoomRequest::Join { code: code.into() }, &mut out);
        out
    }

    /// mm restarts (every deploy) during a room's game (bug report #178: after it, "Room not
    /// found." and a room CSS nobody could play from): the room is put back as it was, each member
    /// gets their own slot back when their game joins again, the game ends as usual, and a member
    /// who does not come back leaves once the grace is over.
    #[test]
    fn a_room_is_put_back_after_mm_restarts() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        ready_all(&mut t, &[1, 2, 3]);
        for n in 1..=3u8 {
            t.book.ticket(100 + n as ConnId, addr(n), None, String::new(), info(n).uid, &code).unwrap();
        }
        let serial = t.book.rooms[&code].serial;
        let mut b = restart(&t);
        assert_eq!(b.public_rooms(10)[0].status, RoomStatus::InGame);
        assert_eq!(b.public_rooms(10)[0].players, 3);
        // The slots are kept for their players: a stranger finds the room full.
        assert_eq!(msgs(&rejoin(&mut b, t.now, 9, 9, &code), 9)[0]["error"], msg::ROOM_FULL);
        let out = rejoin(&mut b, t.now, 12, 2, &code);
        let s = last_state(&out, 12);
        assert_eq!((s["you"].as_u64(), s["host"].as_u64(), s["status"].as_str()), (Some(2), Some(1), Some("in-game")));
        assert_eq!(s["slots"][1]["player"]["inGame"], true);
        let out = rejoin(&mut b, t.now, 11, 1, &code);
        assert_eq!(last_state(&out, 11)["you"], 1);
        assert_eq!(b.take_changed(), vec![(code.clone(), serial)]);
        assert_eq!(b.players(&code, serial), vec![(11, info(1).uid), (12, info(2).uid)]);
        // Their game ends; player 3's game never came back: the game is over when the grace is.
        let mut out = vec![];
        b.request(t.now, 11, &info(1), RoomRequest::Back { pickers: None, wins: None }, &mut out);
        b.request(t.now, 12, &info(2), RoomRequest::Back { pickers: None, wins: None }, &mut out);
        assert_eq!(last_state(&out, 11)["status"], "in-game");
        let mut out = vec![];
        b.tick(t.now + Duration::from_secs(59), &mut out);
        assert!(out.is_empty());
        b.tick(t.now + Duration::from_secs(60), &mut out);
        let s = last_state(&out, 11);
        assert_eq!((s["status"].as_str(), s["slots"][2]["player"].is_null()), (Some("waiting"), true), "{s}");
        // A room nobody comes back to closes, and its code is free again.
        let mut b = restart(&t);
        b.tick(t.now + Duration::from_secs(60), &mut vec![]);
        assert_eq!(b.room_count(), 0);
    }

    /// A player's connection to mm drops for a moment (bug report #1102: their route to mm lost
    /// half the packets, their games against others ran fine): the slot and its wins stay theirs,
    /// nobody else gets the slot, and a room they were alone in is still there.
    #[test]
    fn a_dropped_connection_keeps_the_slot_for_a_while() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        t.book.rooms.get_mut(&code).unwrap().slots[1].as_mut().unwrap().wins = 2;
        ready_all(&mut t, &[2]);
        let mut out = vec![];
        t.book.conn_gone(t.now, 2, &mut out);
        let s = last_state(&out, 1);
        assert_eq!(s["slots"][1]["player"]["ready"], false);
        assert_eq!(s["statusText"], msg::waiting_on(&["player2"]));
        // They are not in the chat, and a stranger does not get the slot.
        let serial = t.book.rooms[&code].serial;
        assert_eq!(t.book.players(&code, serial), vec![(1, info(1).uid)]);
        assert_eq!(msgs(&join(&mut t, 9, &code), 9)[0]["error"], msg::ROOM_FULL);
        let (now, grace) = (t.now, RoomsConfig::default().drop_grace);
        let s = last_state(&rejoin(&mut t.book, now, 12, 2, &code), 12);
        assert_eq!((s["you"].as_u64(), s["slots"][1]["player"]["wins"].as_u64()), (Some(2), Some(2)), "{s}");
        t.book.tick(now + grace, &mut vec![]);
        assert_eq!(t.book.rooms[&code].player_count(), 2, "back: the slot is theirs for good");
        // Both drop: the room is not listed, and is still there for whoever comes back.
        t.book.conn_gone(now, 1, &mut vec![]);
        assert_eq!(t.book.public_rooms(10).len(), 1);
        t.book.conn_gone(now, 12, &mut vec![]);
        assert!(t.book.public_rooms(10).is_empty());
        assert_eq!(last_state(&rejoin(&mut t.book, now, 21, 1, &code), 21)["host"], 1);
        // The other one goes to another room instead: their slot here is free at once.
        let mut out = vec![];
        let create = RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false };
        t.book.request(now, 22, &info(2), create, &mut out);
        assert!(last_state(&out, 21)["slots"][1]["player"].is_null());
        // Alone and gone for good: the room closes once the time is over.
        t.book.conn_gone(now, 21, &mut vec![]);
        t.book.tick(now + grace - Duration::from_secs(1), &mut vec![]);
        assert!(t.book.rooms.contains_key(&code));
        t.book.tick(now + grace, &mut vec![]);
        assert!(!t.book.rooms.contains_key(&code));
    }

    /// The others play on without a player whose connection dropped, and a dropped player's
    /// `room-back` that never arrived does not keep the room in the game.
    #[test]
    fn a_dropped_player_holds_up_nobody() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        ready_all(&mut t, &[1, 2]);
        let mut out = vec![];
        t.book.conn_gone(t.now, 3, &mut out);
        assert!(msgs(&out, 1).iter().any(|m| m["type"] == "room-start"), "1 and 2 were ready");
        // A player of the start itself drops: called off, as when they leave.
        let mut out = vec![];
        t.book.conn_gone(t.now, 2, &mut out);
        assert!(msgs(&out, 1).iter().any(|m| m["error"] == msg::PLAYER_LEFT));
        let now = t.now;
        rejoin(&mut t.book, now, 12, 2, &code);
        rejoin(&mut t.book, now, 13, 3, &code);
        let mut out = vec![];
        for (conn, n) in [(1, 1), (12, 2), (13, 3)] {
            let ready = RoomRequest::Ready { ready: true, character: Some(n), costume: Some(0), skin: None, stocks: None, hp: None };
            t.book.request(now, conn, &info(n), ready, &mut out);
        }
        for n in 1..=3u8 {
            t.book.ticket(100 + n as ConnId, addr(n), None, String::new(), info(n).uid, &code).unwrap();
        }
        // 2 drops during the game and is back in it; 3 drops as it ends.
        t.book.conn_gone(now, 12, &mut vec![]);
        let s = last_state(&rejoin(&mut t.book, now, 22, 2, &code), 22);
        assert_eq!((s["status"].as_str(), s["slots"][1]["player"]["inGame"].as_bool()), (Some("in-game"), Some(true)));
        t.book.conn_gone(now, 13, &mut vec![]);
        assert_eq!(t.book.public_rooms(10)[0].status, RoomStatus::InGame);
        let mut out = vec![];
        t.book.request(now, 1, &info(1), RoomRequest::Back { pickers: None, wins: None }, &mut out);
        let s = last_state(&out, 1);
        assert_eq!(s["status"], "waiting", "{s}");
        assert!((0..3).all(|i| s["slots"][i]["player"]["inGame"] == false), "{s}");
    }

    /// A set waits for its players by itself, and a 2v2 party ends with a player: no slot is kept.
    #[test]
    fn a_dropped_player_of_a_set_leaves() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let mut r =
            Ruleset { name: "Weekly".into(), version: 3, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut vec![]).unwrap();
        play(&mut t, &code, 101);
        let mut out = vec![];
        t.book.conn_gone(t.now, 2, &mut out);
        let s = last_state(&out, 1);
        assert!(s["slots"][1]["player"].is_null(), "{s}");
        assert_eq!(s["set"]["waitingFor"], "player2", "{s}");
    }

    /// A room's set and rules come back with it; a start under way does not (its tickets went with
    /// the old mm): everyone readies again.
    #[test]
    fn a_rooms_set_is_put_back_and_a_start_is_called_off() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let mut r =
            Ruleset { name: "Weekly".into(), version: 3, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut vec![]).unwrap();
        play(&mut t, &code, 101);
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        ready_all(&mut t, &[1, 2]);
        assert!(matches!(t.book.rooms[&code].phase, Phase::Starting { .. }));
        let mut b = restart(&t);
        rejoin(&mut b, t.now, 11, 1, &code);
        let s = last_state(&rejoin(&mut b, t.now, 12, 2, &code), 12);
        assert_eq!((s["status"].as_str(), s["slots"][0]["player"]["ready"].as_bool()), (Some("waiting"), Some(false)));
        assert_eq!((s["set"]["score"][0].as_u64(), s["set"]["game"].as_u64()), (Some(1), Some(2)), "{s}");
        assert_eq!(s["ruleset"]["code"], "BCDFGH");
        let mut out = vec![];
        for (conn, n) in [(11, 1), (12, 2)] {
            let ready = RoomRequest::Ready { ready: true, character: Some(n), costume: Some(0), skin: None, stocks: None, hp: None };
            b.request(t.now, conn, &info(n), ready, &mut out);
        }
        assert!(msgs(&out, 11).iter().any(|m| m["type"] == "room-start"));
    }

    /// A banned player (`pp-admin user ban`) leaves like a removed one: their side forfeits the set
    /// that is on, instead of the set pausing for them with their slot held.
    #[test]
    fn a_banned_player_forfeits_the_set() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let mut r =
            Ruleset { name: "Weekly".into(), version: 3, best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut vec![]).unwrap();
        play(&mut t, &code, 101);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let mut out = vec![];
        t.book.banned(t.now, 2, &mut out);
        assert!(msgs(&out, 2).is_empty(), "the ban's own error tells them");
        let s = last_state(&out, 1);
        assert_eq!((s["set"]["finished"].as_bool(), s["set"]["winner"].as_u64()), (Some(true), Some(0)), "{s}");
        assert!(s["slots"][1]["player"].is_null());
    }

    #[test]
    fn a_2v2_set_is_played_by_teams() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        t.req(1, RoomRequest::Teams { on: true, colors: false, random: false });
        for n in 2..=4 {
            join(&mut t, n, &code);
        }
        // Teams by colour: players 1 and 3 red, 2 and 4 blue.
        t.req(3, RoomRequest::Team { team: 0 });
        t.req(4, RoomRequest::Team { team: 1 });
        let mut r = Ruleset { best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut out).unwrap();
        ready_all(&mut t, &[1, 2, 3, 4]);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        let mut done = TicketOutcome::default();
        for n in 1..=4u8 {
            done = t.book.ticket(100 + n as ConnId, addr(n), None, String::new(), info(n).uid, &code).unwrap();
        }
        let set = done.matched[0].1.set.clone().expect("the set ticket");
        assert_eq!((set.sides, set.members.clone()), ([0, 1], vec![vec![0, 2], vec![1, 3]]));
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let s = last_state(&out, 1);
        assert_eq!(s["set"]["members"], serde_json::json!([[1, 3], [2, 4]]));
        // Every player reports; the game counts once all four agree.
        for n in 1..=3 {
            t.req(n, RoomRequest::Result { game: 1, winner_side: 1, stage: 0x21 });
        }
        let out = t.req(4, RoomRequest::Result { game: 1, winner_side: 1, stage: 0x21 });
        assert_eq!(last_state(&out, 1)["set"]["score"], serde_json::json!([0, 1]));
        // A teammate who leaves mid-match loses the game for the team.
        t.req(2, RoomRequest::Step { game: 2, actions: [vec![], vec![]], match_started: true });
        t.req(3, RoomRequest::Leave);
        let out = t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let s = last_state(&out, 1);
        assert_eq!(
            (s["set"]["score"].clone(), s["set"]["finished"].as_bool()),
            (serde_json::json!([0, 2]), Some(true))
        );
        assert_eq!(s["set"]["winner"], 1);
        for n in [2, 4] {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }
        join(&mut t, 3, &code);
        let out = t.req(3, RoomRequest::Team { team: 0 });
        assert_eq!(last_state(&out, 1)["statusText"], "player2 & player4 wins the set 2-0");
    }

    fn ready_all(t: &mut T, conns: &[ConnId]) -> Vec<Output> {
        let mut out = vec![];
        for &c in conns {
            out = t.req(c, RoomRequest::Ready { ready: true, character: Some(c as u8), costume: Some(0), skin: None, stocks: None, hp: None });
        }
        out
    }

    fn addr(n: u8) -> SocketAddrV4 {
        SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16)
    }

    fn sit(t: &mut T, by: ConnId, slot: u8, sit_out: bool) -> Vec<Output> {
        t.req(by, RoomRequest::SitOut { slot, sit_out })
    }

    fn start_of(out: &[Output], conn: ConnId) -> Option<Value> {
        msgs(out, conn).into_iter().find(|m| m["type"] == "room-start")
    }

    /// The tickets of `conns` (as `100 + conn`); the last one's outcome.
    fn tickets(t: &mut T, code: &str, conns: &[ConnId]) -> TicketOutcome {
        let mut done = TicketOutcome::default();
        for &c in conns {
            done = t.book.ticket(100 + c, addr(c as u8), None, String::new(), info(c as u8).uid, code).unwrap();
        }
        done
    }

    /// A room of four open slots with two players starts as soon as both are ready (the user's,
    /// 2026-10-18: open slots never hold a game back); a third who joins during the game plays
    /// the next one, which waits for them.
    #[test]
    fn two_players_start_with_open_slots_empty() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        join(&mut t, 2, &code);
        let out = ready_all(&mut t, &[1, 2]);
        let start = start_of(&out, 1).expect("room-start");
        assert_eq!(start["players"], serde_json::json!([1, 2]));
        assert_eq!(start["host"], 1);
        // Joined during the start: not in this game (no ticket), waits for it.
        let out = join(&mut t, 3, &code);
        assert_eq!(last_state(&out, 3)["statusText"], msg::STARTING_GAME);
        assert_eq!(
            t.book.ticket(103, addr(3), None, String::new(), info(3).uid, &code).unwrap_err(),
            msg::NOT_IN_THIS_GAME
        );
        let done = tickets(&mut t, &code, &[1, 2]);
        assert_eq!(done.matched.len(), 2);
        assert_eq!(done.record.as_ref().unwrap().room.mode, "1v1");
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        assert_eq!(last_state(&out, 3)["statusText"], msg::WAITING_FOR_GAME);
        assert_eq!(last_state(&out, 3)["slots"][2]["player"]["inGame"], false);
        // They can ready during the game; back, the next game waits only for the two.
        t.req(3, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        t.req(1, RoomRequest::Back { pickers: Some(2), wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: Some(2), wins: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2"]));
        assert_eq!(last_state(&out, 1)["mode"], "ffa");
        let out = ready_all(&mut t, &[1, 2]);
        let start = start_of(&out, 3).expect("room-start");
        assert_eq!(start["players"], serde_json::json!([1, 2, 3]));
        assert_eq!(start["pickers"], 2, "the last game's loser (P2) plays and picks");
    }

    /// Bug report #196: each member's room wins (their panel's stars) are the games they won, as the
    /// game's players report them with `room-back` (the lowest per slot), added when the game is
    /// over; a member who was not in it keeps theirs, one who leaves starts at 0 again.
    #[test]
    fn members_keep_the_games_they_won() {
        let wins_of = |out: &[Output], to: ConnId| -> Vec<Value> {
            let st = last_state(out, to);
            (0..3).map(|i| st["slots"][i]["player"]["wins"].clone()).collect()
        };
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        ready_all(&mut t, &[1, 2]);
        tickets(&mut t, &code, &[1, 2]);
        // Joined during the game: not in it, and nothing it reports counts.
        join(&mut t, 3, &code);
        let out = t.req(3, RoomRequest::Back { pickers: None, wins: Some([9, 9, 9, 0]) });
        assert_eq!(wins_of(&out, 3), [Value::Null, Value::Null, Value::Null]);
        // One player's game claims more for P1 than the other's: the lower count.
        t.req(1, RoomRequest::Back { pickers: Some(2), wins: Some([3, 1, 0, 0]) });
        let out = t.req(2, RoomRequest::Back { pickers: Some(2), wins: Some([2, 1, 0, 0]) });
        assert_eq!(wins_of(&out, 3), [serde_json::json!(2), serde_json::json!(1), Value::Null], "0 is not written");
        // The next game, all three: P3 wins it; a game that reports none (an older one) is fine.
        ready_all(&mut t, &[1, 2, 3]);
        tickets(&mut t, &code, &[1, 2, 3]);
        t.req(1, RoomRequest::Back { pickers: None, wins: Some([0, 0, 1, 0]) });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(3, RoomRequest::Back { pickers: None, wins: Some([0, 0, 1, 0]) });
        assert_eq!(wins_of(&out, 1), [serde_json::json!(2), serde_json::json!(1), serde_json::json!(1)]);
        // P2 leaves and joins again: their wins are gone.
        t.req(2, RoomRequest::Leave);
        let out = join(&mut t, 2, &code);
        assert_eq!(wins_of(&out, 1), [serde_json::json!(2), Value::Null, serde_json::json!(1)]);
    }

    /// SIT OUT (the user's, 2026-10-18): the game starts without who sits out, they get no
    /// `room-start` and their ticket is refused; a player sits only themselves out, the host
    /// anyone; sitting out takes the ready back, a ready plays again.
    #[test]
    fn a_player_who_sits_out_is_left_out_of_the_game() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        t.req(3, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        // Not the host: only themselves.
        assert_eq!(msgs(&sit(&mut t, 2, 3, true), 2)[0]["error"], msg::HOST_ONLY);
        let out = sit(&mut t, 3, 3, true);
        let s = last_state(&out, 1);
        assert_eq!(s["slots"][2]["player"]["sittingOut"], true);
        assert_eq!(s["slots"][2]["player"]["ready"], false, "sitting out takes the ready back");
        assert_eq!(s["statusText"], msg::waiting_on(&["player1", "player2"]));
        // The host sits P2 out too: one player left, nothing starts.
        let out = sit(&mut t, 1, 2, true);
        assert_eq!(last_state(&out, 2)["statusText"], msg::NEED_TWO_PLAYERS);
        assert!(start_of(&ready_all(&mut t, &[1]), 1).is_none());
        // and back in.
        sit(&mut t, 1, 2, false);
        let out = ready_all(&mut t, &[2]);
        let start = start_of(&out, 1).expect("room-start");
        assert_eq!(start["players"], serde_json::json!([1, 2]));
        assert!(start_of(&out, 3).is_none(), "who sits out sends no ticket");
        assert_eq!(last_state(&out, 3)["status"], "starting");
        // During the start a player can't sit out; the one sitting out leaving cancels nothing.
        assert_eq!(msgs(&sit(&mut t, 2, 2, true), 2)[0]["error"], msg::ROOM_STARTING);
        let out = t.req(3, RoomRequest::Leave);
        assert_eq!(last_state(&out, 1)["status"], "starting");
        join(&mut t, 3, &code);
        assert_eq!(
            t.book.ticket(103, addr(3), None, String::new(), info(3).uid, &code).unwrap_err(),
            msg::NOT_IN_THIS_GAME
        );
        let done = tickets(&mut t, &code, &[1, 2]);
        let rec = done.record.as_ref().unwrap();
        assert_eq!((rec.players.len(), rec.room.mode.as_str(), rec.room.ports.clone()), (2, "1v1", vec![1, 2]));
        // In the game: its players can't sit out; who sits out can play the next one.
        assert_eq!(msgs(&sit(&mut t, 1, 1, true), 1)[0]["error"], msg::BETWEEN_GAMES);
        sit(&mut t, 3, 3, true);
        let out = t.req(3, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        assert_eq!(last_state(&out, 1)["slots"][2]["player"]["sittingOut"], false, "a ready plays");
        assert_eq!(last_state(&out, 3)["statusText"], msg::WAITING_FOR_GAME);
    }

    /// A player on the last game's results screen (`room-results`, their own setting): the others see
    /// it, the room is between games at once (the host can change it), and the next game waits for
    /// them. Their ready, or the screen's end, takes the mark away, and so does time.
    #[test]
    fn a_player_on_the_results_screen_is_shown_and_waited_for() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let results = |out: &[Output], to: ConnId| last_state(out, to)["slots"][1]["player"].get("results").cloned();
        ready_all(&mut t, &[1, 2]);
        tickets(&mut t, &code, &[1, 2]);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Results { on: true });
        assert_eq!(results(&out, 1), Some(Value::Bool(true)));
        assert_eq!(last_state(&out, 1)["status"], "waiting", "the room is not held in the game");
        let out = t.req(1, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        let s = last_state(&out, 1);
        assert_eq!((s["status"].as_str(), s["statusText"].as_str()), (Some("waiting"), Some("Waiting on: player2 (results)")), "{s}");
        let out = t.req(2, RoomRequest::Results { on: false });
        assert_eq!(results(&out, 1), None);
        assert_eq!(last_state(&out, 1)["statusText"], "Waiting on: player2");
        // A ready is from the CSS, whatever came before it.
        t.req(2, RoomRequest::Results { on: true });
        let out = t.req(2, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        assert_eq!(results(&out, 1), None);
        assert_eq!(last_state(&out, 1)["status"], "starting");
    }

    /// A player whose game never said that its results screen ended is not shown there for good.
    #[test]
    fn a_results_screen_ends_by_itself() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        t.req(2, RoomRequest::Results { on: true });
        let shown = |t: &T| t.book.rooms[&code].slots[1].as_ref().is_some_and(|m| m.results.is_some());
        t.now += RESULTS_MAX - Duration::from_secs(1);
        t.book.tick(t.now, &mut vec![]);
        assert!(shown(&t));
        t.now += Duration::from_secs(2);
        t.book.tick(t.now, &mut vec![]);
        assert!(!shown(&t));
    }

    /// A member who is not in the room's game and wants it (`room-watch`) is a watch target with
    /// the game's match (the live book sends it); one watching it is not waited for: the next game
    /// starts without them (the user's, 2026-10-19: never block), and once they are back
    /// they are waited for again. Stopping or leaving ends the watch.
    #[test]
    fn a_member_watching_the_game_is_not_waited_for() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        for c in 1..=2 {
            t.req(c, RoomRequest::Watch { want: Some(true), watching: None });
        }
        ready_all(&mut t, &[1, 2]);
        tickets(&mut t, &code, &[1, 2]);
        assert!(t.book.watch_targets().is_empty(), "the players are in the game");
        // A joiner during the game watches it.
        join(&mut t, 3, &code);
        assert!(t.req(3, RoomRequest::Watch { want: Some(true), watching: None }).is_empty(), "nothing to show");
        let targets = t.book.watch_targets();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].0, 3);
        assert!(targets[0].1.starts_with(&format!("mode.room-{code}-")));
        let out = t.req(3, RoomRequest::Watch { want: None, watching: Some(true) });
        assert_eq!(last_state(&out, 1)["slots"][2]["player"]["watching"], true);
        // The players are back while it still watches: the next game starts without it. One back
        // before the other never watches the game they played.
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(t.book.watch_targets().len(), 1, "player 1 is back, player 2 still plays");
        let out = t.req(1, RoomRequest::Watch { want: None, watching: Some(true) });
        assert!(last_state(&out, 1)["slots"][0]["player"].get("watching").is_none());
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2"]));
        let out = ready_all(&mut t, &[1, 2]);
        assert_eq!(start_of(&out, 1).expect("room-start")["players"], serde_json::json!([1, 2]));
        tickets(&mut t, &code, &[1, 2]);
        assert_eq!(t.book.watch_targets().len(), 1, "and watches that one too");
        // Back on the CSS: the next game waits for it.
        let out = t.req(3, RoomRequest::Watch { want: None, watching: Some(false) });
        assert!(last_state(&out, 1)["slots"][2]["player"].get("watching").is_none());
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2", "player3"]));
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).is_none());
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player3"]));
        // Left early: no longer a target, and its watch stops.
        assert!(t.book.take_watch_stops().is_empty());
        t.req(3, RoomRequest::Watch { want: Some(false), watching: None });
        assert_eq!(t.book.take_watch_stops(), vec![3]);
        t.req(3, RoomRequest::Watch { want: Some(true), watching: None });
        t.req(3, RoomRequest::Leave);
        assert_eq!(t.book.take_watch_stops(), vec![3]);
    }

    /// The game sends `want` once per connection: one who goes straight from one room to another
    /// (a join or a create from inside a room) still watches the new room's games (Sarah's board,
    /// 2026-11-24: sitting out in a room joined from her own, she never watched its games).
    #[test]
    fn the_watch_want_moves_with_the_member() {
        let mut t = T::new();
        let first = create(&mut t, 3);
        t.req(3, RoomRequest::Watch { want: Some(true), watching: None });
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 3, &code);
        assert!(!t.book.rooms.contains_key(&first), "its own room is gone");
        sit(&mut t, 3, 3, true);
        ready_all(&mut t, &[1, 2]);
        tickets(&mut t, &code, &[1, 2]);
        let targets = t.book.watch_targets();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].0, 3);
        // A room made from inside one keeps it too.
        let second = create(&mut t, 3);
        assert!(t.book.rooms[&second].slots[0].as_ref().is_some_and(|m| m.watch));
        // One who never wanted it does not get it by moving.
        join(&mut t, 4, &code);
        let fourth = create(&mut t, 4);
        assert!(t.book.rooms[&fourth].slots[0].as_ref().is_some_and(|m| !m.watch));
    }

    /// A member still marked watching 30 s after the room's game is over (their game never said it
    /// is back) is waited for again; a ready brings them back too.
    #[test]
    fn a_watch_that_never_ends_times_out() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        ready_all(&mut t, &[1, 2]);
        tickets(&mut t, &code, &[1, 2]);
        join(&mut t, 3, &code);
        t.req(3, RoomRequest::Watch { want: Some(true), watching: Some(true) });
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        let mut out = vec![];
        t.book.tick(t.now + Duration::from_secs(5), &mut out);
        assert!(out.is_empty(), "still within the game's tail");
        t.book.tick(t.now + Duration::from_secs(31), &mut out);
        assert!(last_state(&out, 1)["slots"][2]["player"].get("watching").is_none());
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2", "player3"]));
        t.req(3, RoomRequest::Watch { want: None, watching: Some(true) });
        let out = t.req(3, RoomRequest::Ready { ready: true, character: Some(3), costume: Some(0), skin: None, stocks: None, hp: None });
        assert!(last_state(&out, 1)["slots"][2]["player"].get("watching").is_none(), "a ready is back");
    }

    /// Sitting out stays until the player plays again: the next games start without them.
    #[test]
    fn sitting_out_lasts_across_games() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        sit(&mut t, 3, 3, true);
        for _ in 0..2 {
            let out = ready_all(&mut t, &[1, 2]);
            assert_eq!(start_of(&out, 1).expect("room-start")["players"], serde_json::json!([1, 2]));
            tickets(&mut t, &code, &[1, 2]);
            t.req(1, RoomRequest::Back { pickers: Some(1), wins: None });
            let out = t.req(2, RoomRequest::Back { pickers: Some(1), wins: None });
            assert_eq!(last_state(&out, 1)["slots"][2]["player"]["sittingOut"], true);
        }
    }

    /// The host sits out: the game's host (the session's decider) is the earliest-joined player
    /// of the game; the room's host stays the host.
    #[test]
    fn the_host_sits_out_and_the_game_has_another_host() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        sit(&mut t, 1, 1, true);
        let out = ready_all(&mut t, &[3, 2]);
        let start = start_of(&out, 2).expect("room-start");
        assert_eq!((start["players"].clone(), start["host"].clone()), (serde_json::json!([2, 3]), 2.into()));
        let done = tickets(&mut t, &code, &[2, 3]);
        for (conn, resp) in &done.matched {
            assert_eq!(resp.is_host, Some(*conn == 102));
        }
        assert_eq!(done.record.as_ref().unwrap().host, info(2).uid);
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        assert_eq!(last_state(&out, 2)["host"], 1);
        // Still the host: sits P3 out between games.
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        t.req(3, RoomRequest::Back { pickers: None, wins: None });
        let out = sit(&mut t, 1, 3, true);
        assert_eq!(last_state(&out, 3)["slots"][2]["player"]["sittingOut"], true);
    }

    /// Anyone picks (Sarah's board, 2026-10-29): every player of the next game picks, game 1 too,
    /// whatever the last game's players reported; a player sitting out never does; a set keeps its
    /// own steps.
    #[test]
    fn anyone_picks_gives_every_player_the_pick() {
        use common::rooms::RoomFormat;
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        let out = t.req(
            1,
            RoomRequest::Format(RoomFormat {
                kind: None,
                stage_choice: StageChoice::AnyonePicks,
                strikes: vec![],
                bans: 0,
                dsr: false,
                alternate_stages: true,
            }),
        );
        let s = last_state(&out, 1);
        assert_eq!(s["ruleset"]["stageChoice"], "anyone-picks");
        assert_eq!(s["ruleset"]["alternateStages"], true, "alternate stages go with anyone's pick");
        assert_eq!(s["pickers"], 0b111, "everyone picks, before game 1");
        sit(&mut t, 3, 3, true);
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        assert_eq!(last_state(&out, 1)["pickers"], 0b11, "who sits out does not pick");
        let out = ready_all(&mut t, &[1, 2]);
        assert_eq!(start_of(&out, 1).unwrap()["pickers"], 0b11, "game 1: both pick");
        tickets(&mut t, &code, &[1, 2]);
        // The loser's report changes nothing: everyone picks again.
        t.req(1, RoomRequest::Back { pickers: Some(0b10), wins: None });
        t.req(2, RoomRequest::Back { pickers: Some(0b10), wins: None });
        sit(&mut t, 3, 3, false);
        let out = ready_all(&mut t, &[1, 2, 3]);
        assert_eq!(start_of(&out, 1).unwrap()["pickers"], 0b111);
        tickets(&mut t, &code, &[1, 2, 3]);
        for n in 1..=3 {
            t.req(n, RoomRequest::Back { pickers: Some(0b100), wins: None });
        }
        // A set: its steps pick (no pickers), and the stage choice is the set's.
        let out = t.req(1, RoomRequest::BestOf { best_of: 3 });
        let s = last_state(&out, 1);
        assert_eq!(s["ruleset"]["stageChoice"], "loser-picks");
        assert!(s.get("pickers").is_none_or(|p| p.is_null()), "{s}");
    }

    /// The loser picks: the last game's loser when they play the next game, else one of its
    /// players at random (the user's, 2026-10-18), also when the loser left; nothing from an older
    /// Dolphin (no `pickers` in `room-back`), so the players' games decide as before.
    #[test]
    fn the_stage_pick_goes_to_a_player_when_the_loser_sits_out() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        sit(&mut t, 3, 3, true);
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).unwrap().get("pickers").is_none(), "game 1: no report yet");
        tickets(&mut t, &code, &[1, 2]);
        t.req(1, RoomRequest::Back { pickers: Some(0b10), wins: None });
        t.req(2, RoomRequest::Back { pickers: Some(0b10), wins: None });
        // Who sits out reporting changes nothing (they were not in the game).
        t.req(3, RoomRequest::Back { pickers: Some(0b1), wins: None });
        // P2 lost and sits out; P1 and P3 play: one of them picks.
        sit(&mut t, 2, 2, true);
        sit(&mut t, 3, 3, false);
        let mut seen = HashSet::new();
        for draw in 0..40 {
            let mut room = t.book.rooms[&code].clone();
            room.pick_draw = draw;
            assert_eq!(room.next_pickers(&room.playing()), room.next_pickers(&room.playing()), "stable");
            let p = room.next_pickers(&room.playing()).unwrap();
            assert!(p == 0b1 || p == 0b100, "{p:#b}");
            seen.insert(p);
        }
        assert_eq!(seen.len(), 2, "drawn among the players");
        // The room's CSS shows who picks before anyone readies, and the start agrees.
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let shown = last_state(&out, 1)["pickers"].as_u64().unwrap();
        assert!(shown == 0b1 || shown == 0b100, "{shown:#b}");
        let out = ready_all(&mut t, &[1, 3]);
        assert_eq!(start_of(&out, 1).unwrap()["pickers"].as_u64(), Some(shown));
        tickets(&mut t, &code, &[1, 3]);
        // A draw left both picking; one of them sits out: the other picks.
        t.req(1, RoomRequest::Back { pickers: Some(0b101), wins: None });
        t.req(3, RoomRequest::Back { pickers: Some(0b101), wins: None });
        sit(&mut t, 3, 3, true);
        sit(&mut t, 2, 2, false);
        let out = ready_all(&mut t, &[1, 2]);
        assert_eq!(start_of(&out, 1).unwrap()["pickers"], 0b1);
        tickets(&mut t, &code, &[1, 2]);
        // The loser plays again after the others readied: they pick, and the one the pick was
        // drawn for readies again (their lock-in said they pick); the other keeps their ready.
        t.req(1, RoomRequest::Back { pickers: Some(0b10), wins: None });
        t.req(2, RoomRequest::Back { pickers: Some(0b10), wins: None });
        sit(&mut t, 2, 2, true);
        sit(&mut t, 3, 3, false);
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let drawn = last_state(&out, 1)["pickers"].as_u64().unwrap() as u8;
        let (drawn_conn, other) = if drawn == 0b1 { (1, 3) } else { (3, 1) };
        ready_all(&mut t, &[drawn_conn, other]);
        // (P2 sitting out, both ready: that game starts.) P3 loses it and sits out; P1 and P2
        // play, and one of them gets the pick.
        tickets(&mut t, &code, &[1, 3]);
        t.req(1, RoomRequest::Back { pickers: Some(0b100), wins: None });
        t.req(3, RoomRequest::Back { pickers: Some(0b100), wins: None });
        sit(&mut t, 3, 3, true);
        sit(&mut t, 2, 2, false);
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let drawn = last_state(&out, 1)["pickers"].as_u64().unwrap() as u8;
        assert!(drawn == 0b1 || drawn == 0b10, "{drawn:#b}");
        let (drawn_conn, other) = if drawn == 0b1 { (1usize, 2usize) } else { (2, 1) };
        // The one with the pick readies; then P3 plays again and takes the pick back: that
        // ready is taken back (their lock-in said they pick), the other's is kept.
        ready_all(&mut t, &[drawn_conn as ConnId]);
        let out = sit(&mut t, 3, 3, false);
        let s = last_state(&out, 1);
        assert_eq!(s["pickers"], 0b100);
        assert_eq!(s["slots"][drawn_conn - 1]["player"]["ready"], false, "the pick moved away: {s}");
        ready_all(&mut t, &[other as ConnId]);
        let s = last_state(&sit(&mut t, 3, 3, false), 1);
        assert_eq!(s["slots"][other - 1]["player"]["ready"], true, "no pick, no change: {s}");
        let out = ready_all(&mut t, &[3, drawn_conn as ConnId]);
        let start = start_of(&out, 1).unwrap();
        assert_eq!((start["pickers"].clone(), start["players"].clone()), (0b100.into(), serde_json::json!([1, 2, 3])));
        tickets(&mut t, &code, &[1, 2, 3]);
        // The loser left: the pick is still someone's.
        t.req(1, RoomRequest::Back { pickers: Some(0b10), wins: None });
        t.req(2, RoomRequest::Back { pickers: Some(0b10), wins: None });
        t.req(2, RoomRequest::Leave);
        t.req(3, RoomRequest::Back { pickers: Some(0b10), wins: None });
        let out = ready_all(&mut t, &[1, 3]);
        let p = start_of(&out, 1).unwrap()["pickers"].as_u64().unwrap();
        assert!(p == 0b1 || p == 0b100, "{p:#b}");
        tickets(&mut t, &code, &[1, 3]);
        // Game 1's random stage (no picker) stays random.
        t.req(1, RoomRequest::Back { pickers: Some(0), wins: None });
        t.req(3, RoomRequest::Back { pickers: Some(0), wins: None });
        let out = ready_all(&mut t, &[1, 3]);
        assert_eq!(start_of(&out, 1).unwrap()["pickers"], 0);
        tickets(&mut t, &code, &[1, 3]);
        // A ruleset that strikes leaves no stage to the loser: nothing sent.
        t.req(1, RoomRequest::Back { pickers: Some(0b1), wins: None });
        t.req(3, RoomRequest::Back { pickers: Some(0b1), wins: None });
        let strike = Ruleset { stage_choice: StageChoice::Random, ..Default::default() };
        t.book.apply_ruleset(&code, strike, None, &mut vec![]).unwrap();
        let out = ready_all(&mut t, &[1, 3]);
        assert!(start_of(&out, 1).unwrap().get("pickers").is_none());
    }

    /// The coin placed on the CSS shows to the others before the player readies (the user's,
    /// 2026-10-18), taken in the hand it is gone; game 1 of a set still hides it (a blind pick).
    #[test]
    fn the_placed_character_shows_before_the_ready() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let pick = |c: Option<u8>| RoomRequest::Ready { ready: false, character: c, costume: c.map(|_| 2), skin: None, stocks: None, hp: None };
        let out = t.req(2, pick(Some(7)));
        let p = &last_state(&out, 1)["slots"][1]["player"];
        assert_eq!((p["ready"].clone(), p["character"].clone(), p["costume"].clone()), (false.into(), 7.into(), 2.into()));
        let out = t.req(2, pick(None));
        assert!(last_state(&out, 1)["slots"][1]["player"]["character"].is_null());
        // Stocks show only with a ready.
        let out = t.req(2, RoomRequest::Ready { ready: false, character: Some(7), costume: Some(0), skin: None, stocks: Some(3), hp: None });
        assert!(last_state(&out, 1)["slots"][1]["player"].get("stocks").is_none());
        // Game 1 of a set: the others see nothing, the player their own pick.
        t.req(1, RoomRequest::BestOf { best_of: 3 });
        let out = t.req(2, pick(Some(7)));
        assert!(last_state(&out, 1)["slots"][1]["player"]["character"].is_null());
        assert_eq!(last_state(&out, 2)["slots"][1]["player"]["character"], 7);
    }

    /// A pick's skin goes to the other members with the costume it stands for (docs/design/skins-library.md
    /// §8.1), hidden with the character in a set's blind game 1; anything that is no skin's ids is left out.
    #[test]
    fn a_picks_skin_shows_to_the_others() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        let ids = "0a1b2c3d4e5f00112233aabb";
        let pick = |skin: Option<&str>| RoomRequest::Ready {
            ready: false,
            character: Some(7),
            costume: Some(1),
            skin: skin.map(str::to_owned),
            stocks: None,
            hp: None,
        };
        let out = t.req(2, pick(Some(ids)));
        assert_eq!(last_state(&out, 1)["slots"][1]["player"]["skin"], ids);
        let out = t.req(2, pick(None));
        assert!(last_state(&out, 1)["slots"][1]["player"].get("skin").is_none());
        t.req(1, RoomRequest::BestOf { best_of: 3 });
        let out = t.req(2, pick(Some(ids)));
        assert!(last_state(&out, 1)["slots"][1]["player"].get("skin").is_none());
        assert_eq!(last_state(&out, 2)["slots"][1]["player"]["skin"], ids);

        let read = |skin: Value| match RoomRequest::parse("room-ready", &serde_json::json!({ "ready": true, "skin": skin })) {
            Ok(RoomRequest::Ready { skin, .. }) => skin,
            other => panic!("{other:?}"),
        };
        assert_eq!(read(ids.into()).as_deref(), Some(ids));
        for bad in [Value::Null, 7.into(), "".into(), "0a1b".into(), "0A1B2C3D4E5F".into(), "../../../etc".into(), "0".repeat(60).into()] {
            assert_eq!(read(bad.clone()), None, "{bad}");
        }
    }

    /// A 1v1 set in a room of three (the user's, 2026-10-18): the third sits out and the set is
    /// played by the other two to the end; meanwhile the third (and anyone who joins) sits out and
    /// can't play, and the set's players can't sit out. After the set the third is as they chose.
    #[test]
    fn a_set_in_a_room_of_three_is_played_by_two() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        t.req(1, RoomRequest::BestOf { best_of: 3 });
        let out = sit(&mut t, 3, 3, true);
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2"]));
        let set = play(&mut t, &code, 200);
        assert_eq!(set.best_of, 3);
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let s = last_state(&out, 3);
        assert_eq!(s["set"]["members"], serde_json::json!([[1], [2]]));
        assert_eq!(s["slots"][2]["player"]["sittingOut"], true);
        // Locked until the set is over: the third, a joiner, the set's players.
        assert_eq!(msgs(&sit(&mut t, 3, 3, false), 3)[0]["error"], msg::SET_SIT_OUT);
        assert_eq!(msgs(&sit(&mut t, 1, 3, false), 1)[0]["error"], msg::SET_SIT_OUT);
        let out = join(&mut t, 4, &code);
        assert_eq!(last_state(&out, 4)["slots"][3]["player"]["sittingOut"], true);
        let ready4 = RoomRequest::Ready { ready: true, character: Some(4), costume: Some(0), skin: None, stocks: None, hp: None };
        assert_eq!(msgs(&t.req(4, ready4.clone()), 4)[0]["error"], msg::SET_SIT_OUT);
        // A pick still shows (not in the set's blind game 1 to the others, but to themselves).
        let out = t.req(4, RoomRequest::Ready { ready: false, character: Some(4), costume: Some(0), skin: None, stocks: None, hp: None });
        assert_eq!(last_state(&out, 4)["slots"][3]["player"]["character"], 4);
        // The set's games end: its players back, then win it 2-0.
        for g in 1..=2u32 {
            for c in [1, 2] {
                t.req(c, RoomRequest::Result { game: g, winner_side: 0, stage: 1 });
            }
        }
        for c in [1, 2] {
            t.req(c, RoomRequest::Back { pickers: None, wins: None });
        }
        assert_eq!(msgs(&sit(&mut t, 2, 2, true), 2).iter().find(|m| m["type"] == "room-error"), None);
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let s = last_state(&out, 1);
        assert_eq!(s["set"]["finished"], true);
        // P3 chose to sit out, P4 joined playing: P4 plays now.
        assert_eq!(s["slots"][2]["player"]["sittingOut"], true);
        assert_eq!(s["slots"][3]["player"]["sittingOut"], false);
        assert_eq!(s["slots"][1]["player"]["sittingOut"], true);
    }

    #[test]
    fn start_tickets_and_game_over() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        let out = t.req(1, RoomRequest::Ready { ready: true, character: Some(9), costume: Some(2), skin: None, stocks: None, hp: None });
        let s = last_state(&out, 2);
        assert_eq!(s["slots"][0]["player"]["character"], 9);
        assert_eq!(s["statusText"], "Waiting on: player2, player3");
        let out = ready_all(&mut t, &[2, 3]);
        for c in 1..=3 {
            let m = msgs(&out, c);
            let start = m.iter().find(|x| x["type"] == "room-start").expect("room-start");
            assert!(start["matchId"].as_str().unwrap().starts_with(&format!("mode.room-{code}-")));
        }
        assert_eq!(last_state(&out, 1)["status"], "starting");
        // Changes wait; nobody else fits.
        assert_eq!(msgs(&t.req(1, RoomRequest::Teams { on: true, colors: false, random: false }), 1)[0]["error"], msg::BETWEEN_GAMES);
        assert_eq!(msgs(&join(&mut t, 9, &code), 9)[0]["error"], msg::ROOM_FULL);
        // Tickets: a stranger is refused, members are matched once all are in.
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        assert_eq!(t.book.ticket(100, addr(9), None, String::new(), info(9).uid, &code).unwrap_err(), msg::NOT_A_MEMBER);
        assert_eq!(t.book.ticket(100, addr(9), None, String::new(), info(1).uid, "ZZZZ").unwrap_err(), msg::ROOM_NOT_FOUND);
        assert!(t
            .book
            .ticket(101, addr(1), None, "192.168.0.2:41001".into(), info(1).uid, &code)
            .unwrap()
            .matched
            .is_empty());
        let six: SocketAddrV6 = "[2600:1700::2]:41002".parse().unwrap();
        let waiting = t.book.ticket(102, addr(2), Some(six), String::new(), info(2).uid, &code).unwrap();
        assert!(waiting.matched.is_empty() && waiting.record.is_none());
        let done = t.book.ticket(103, addr(3), None, String::new(), info(3).uid, &code).unwrap();
        assert_eq!(done.matched.len(), 3);
        // The member whose game probed over IPv6 has its IPv6 address too; the others none.
        for (_, resp) in &done.matched {
            for p in resp.players.as_ref().unwrap() {
                let want = (p.port == 2).then(|| "[2600:1700::2]:41002".to_string());
                assert_eq!(p.ip_address6, want, "P{}", p.port);
            }
        }
        // Recorded for the match history: a free-for-all, players in slot order.
        let rec = done.record.as_ref().expect("record");
        assert_eq!(Some(&rec.match_id), done.matched[0].1.match_id.as_ref());
        assert_eq!(rec.players, vec![info(1).uid, info(2).uid, info(3).uid]);
        assert_eq!(rec.host, info(1).uid);
        assert_eq!(
            rec.room,
            common::db::MatchRoom {
                code: code.clone(),
                tournament: None,
                mode: "ffa".into(),
                ports: vec![1, 2, 3],
                teams: None,
                ruleset: None,
                set: None,
            }
        );
        for (conn, resp) in &done.matched {
            let ps = resp.players.as_ref().unwrap();
            assert_eq!(ps.len(), 3);
            assert_eq!(ps.iter().map(|p| p.port).collect::<Vec<_>>(), vec![1, 2, 3]);
            let local = ps.iter().find(|p| p.is_local_player).unwrap();
            assert_eq!(local.port as u64, conn - 100);
            assert_eq!(resp.is_host, Some(*conn == 101));
            assert_eq!(ps[0].ip_address, "203.0.113.1:41001");
            assert_eq!(ps[0].ip_address_lan, "192.168.0.2:41001");
        }
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let s = last_state(&out, 1);
        assert_eq!(s["status"], "in-game");
        assert_eq!(s["slots"][0]["player"]["ready"], false);
        assert_eq!(s["slots"][0]["player"]["inGame"], true);
        assert_eq!(t.book.public_rooms(10)[0].status, RoomStatus::InGame);
        // Player 3 leaves during the game: the slot is open and empty, a newcomer waits.
        t.req(3, RoomRequest::Leave);
        let out = join(&mut t, 4, &code);
        assert_eq!(last_state(&out, 4)["statusText"], msg::WAITING_FOR_GAME);
        assert!(t.book.public_rooms(10)[0].joinable || t.book.public_rooms(10)[0].players == 3);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["status"], "waiting");
        assert_eq!(last_state(&out, 1)["statusText"], msg::waiting_on(&["player1", "player2", "player4"]));
        assert_eq!(msg::waiting_on(&["player1", "player2", "player4"]), "Waiting on: player1, player2 +1");
    }

    /// A pair that could not connect (prod 2026-10-14: a VPN's player and the host): the first
    /// report names it to every member, once; the other side's report of the same pair and reports
    /// of another game change nothing.
    #[test]
    fn a_pair_that_could_not_connect_is_told_to_the_room_once() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        for c in 2..=4 {
            join(&mut t, c, &code);
        }
        let out = ready_all(&mut t, &[1, 2, 3, 4]);
        let start = msgs(&out, 1).into_iter().find(|m| m["type"] == "room-start").expect("room-start");
        let match_id = start["matchId"].as_str().unwrap().to_string();
        let unreachable = |slots: Vec<u8>| RoomRequest::Unreachable { match_id: match_id.clone(), slots };
        // Before the game: nothing to tell.
        assert!(t.req(1, unreachable(vec![4])).is_empty());
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        for n in 1..=4u8 {
            t.book.ticket(100 + n as ConnId, addr(n), None, String::new(), info(n).uid, &code).unwrap();
        }
        let told = |out: &[Output], c: ConnId| -> Vec<Value> {
            msgs(out, c).into_iter().filter(|m| m["type"] == rooms::ROOM_UNREACHABLE).collect()
        };
        // The host could not reach slot 4: every member hears the pair (and no room-state).
        let out = t.req(1, unreachable(vec![4]));
        for c in 1..=4 {
            let m = told(&out, c);
            assert_eq!(m.len(), 1);
            assert_eq!(m[0]["matchId"], match_id.as_str());
            assert_eq!(m[0]["code"], code.as_str());
            assert_eq!(m[0]["pairs"], serde_json::json!([[1, 4]]));
            assert!(msgs(&out, c).iter().all(|x| x["type"] != "room-state"));
        }
        // Slot 4 reports the same pair (and itself, which is left out): nothing new.
        assert!(t.req(4, unreachable(vec![1, 4])).is_empty());
        // Another pair is new: the message lists both.
        let out = t.req(3, unreachable(vec![4]));
        assert_eq!(told(&out, 2)[0]["pairs"], serde_json::json!([[1, 4], [3, 4]]));
        // Another game's report changes nothing.
        assert!(t.req(2, RoomRequest::Unreachable { match_id: "mode.room-old".into(), slots: vec![4] }).is_empty());
        // Once the game is over, a late report changes nothing either.
        for c in 1..=4 {
            t.req(c, RoomRequest::Back { pickers: None, wins: None });
        }
        assert!(t.req(2, unreachable(vec![1])).is_empty());
    }

    #[test]
    fn start_times_out_and_leaving_cancels() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        join(&mut t, 2, &code);
        ready_all(&mut t, &[1, 2]);
        let addr = SocketAddrV4::new([203, 0, 113, 1].into(), 41001);
        t.book.ticket(101, addr, None, String::new(), info(1).uid, &code).unwrap();
        t.now += Duration::from_secs(16);
        let mut out = vec![];
        t.book.tick(t.now, &mut out);
        let failed = t.book.take_failed_tickets();
        assert_eq!(failed, vec![(101, msg::did_not_connect("P#2"))]);
        assert_eq!(msgs(&out, 1).iter().find(|m| m["type"] == "room-error").unwrap()["op"], "room-start");
        let s = last_state(&out, 2);
        assert_eq!(s["status"], "waiting");
        assert_eq!(s["slots"][0]["player"]["ready"], false);
        // Again, and this time player 2 leaves during the start.
        ready_all(&mut t, &[1, 2]);
        t.book.ticket(102, addr, None, String::new(), info(1).uid, &code).unwrap();
        t.req(2, RoomRequest::Leave);
        assert_eq!(t.book.take_failed_tickets(), vec![(102, msg::PLAYER_LEFT.to_string())]);
    }

    #[test]
    fn team_colours_are_a_teams_setting() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        join(&mut t, 2, &code);
        // Colours without Teams are nothing.
        let s = last_state(&t.req(1, RoomRequest::Teams { on: false, colors: true, random: false }), 1);
        assert_eq!((s["teams"].clone(), s["teamColors"].clone()), (serde_json::json!(false), serde_json::json!(false)));
        // The rainbow team battle first, as the host's button goes.
        let s = last_state(&t.req(1, RoomRequest::Teams { on: true, colors: false, random: false }), 2);
        assert_eq!((s["teams"].clone(), s["teamColors"].clone()), (serde_json::json!(true), serde_json::json!(false)));
        // A lock-in made in the rainbow one is taken back for the teams' costumes.
        t.req(2, RoomRequest::Ready { ready: true, character: Some(12), costume: Some(3), skin: None, stocks: None, hp: None });
        let s = last_state(&t.req(1, RoomRequest::Teams { on: true, colors: true, random: false }), 2);
        assert_eq!((s["teams"].clone(), s["teamColors"].clone()), (serde_json::json!(true), serde_json::json!(true)));
        assert_eq!(s["slots"][1]["player"]["ready"], serde_json::json!(false));
        // Only the host.
        assert_eq!(msgs(&t.req(2, RoomRequest::Teams { on: true, colors: false, random: false }), 2)[0]["error"], msg::HOST_ONLY);
        // Teams off clears it.
        let s = last_state(&t.req(1, RoomRequest::Teams { on: false, colors: false, random: false }), 2);
        assert_eq!(s["teamColors"], serde_json::json!(false));
    }

    const RANDOM: RoomRequest = RoomRequest::Teams { on: true, colors: false, random: true };
    const RANDOM_COLOURS: RoomRequest = RoomRequest::Teams { on: true, colors: true, random: true };

    /// RANDOM in the teams' costumes (Sarah's board, 2026-12-01): the host's button goes TEAMS,
    /// rainbow TEAMS, RANDOM, rainbow RANDOM. Picking it deals as the rainbow one; going on to
    /// rainbow RANDOM keeps the teams (only the costumes change), and both deal after each game.
    #[test]
    fn random_teams_in_the_teams_costumes() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        for n in 2..=4 {
            join(&mut t, n, &code);
        }
        t.req(1, RoomRequest::Teams { on: true, colors: true, random: false });
        t.req(1, RoomRequest::Teams { on: true, colors: false, random: false });
        // Everyone on red: a deal makes two teams of two.
        for c in 1..=4 {
            t.req(c, RoomRequest::Team { team: 0 });
        }
        t.now += Duration::from_secs(60);
        t.req(2, RoomRequest::Ready { ready: true, character: Some(12), costume: Some(3), skin: None, stocks: None, hp: None });
        let s = last_state(&t.req(1, RANDOM_COLOURS), 2);
        assert_eq!(
            (s["teams"].clone(), s["teamColors"].clone(), s["randomTeams"].clone()),
            (serde_json::json!(true), serde_json::json!(true), serde_json::json!(true))
        );
        assert_eq!(s["slots"][1]["player"]["ready"], serde_json::json!(false));
        let dealt = teams_of(&t, &code);
        let split = split_of(&dealt);
        assert!(split.len() == 2 && split.iter().all(|team| team.len() == 2), "{split:?}");
        // On to rainbow RANDOM: the same teams.
        t.now += Duration::from_secs(60);
        let s = last_state(&t.req(1, RANDOM), 2);
        assert_eq!((s["teamColors"].clone(), s["randomTeams"].clone()), (serde_json::json!(false), serde_json::json!(true)));
        assert_eq!(teams_of(&t, &code), dealt);
        // And back: the same teams again.
        t.now += Duration::from_secs(60);
        t.req(1, RANDOM_COLOURS);
        assert_eq!(teams_of(&t, &code), dealt);
        // A game deals again, other teammates.
        play_game(&mut t, &code, &[1, 2, 3, 4]);
        let after = split_of(&teams_of(&t, &code));
        assert!(after.len() == 2 && after.iter().all(|team| team.len() == 2), "{after:?}");
        assert_ne!(pairs_of(&after), pairs_of(&split));
        let s = last_state(&t.req(1, RANDOM_COLOURS), 2);
        assert_eq!((s["teamColors"].clone(), s["randomTeams"].clone()), (serde_json::json!(true), serde_json::json!(true)));
    }

    /// The members' teams by slot (`None`: an empty slot).
    fn teams_of(t: &T, code: &str) -> Vec<Option<u8>> {
        t.book.rooms[code].slots.iter().map(|m| m.as_ref().map(|m| m.team)).collect()
    }

    /// The teams' slots, each team in slot order, the teams by their first slot.
    fn split_of(teams: &[Option<u8>]) -> Vec<Vec<usize>> {
        let mut split: Vec<(u8, Vec<usize>)> = Vec::new();
        for (i, t) in teams.iter().enumerate() {
            let Some(t) = t else { continue };
            match split.iter_mut().find(|(c, _)| c == t) {
                Some((_, v)) => v.push(i),
                None => split.push((*t, vec![i])),
            }
        }
        split.into_iter().map(|(_, v)| v).collect()
    }

    /// The teammates (pairs of slots) of a split.
    fn pairs_of(split: &[Vec<usize>]) -> Vec<Vec<usize>> {
        split.iter().filter(|t| t.len() == 2).cloned().collect()
    }

    /// A game of `conns` from the ready to everyone back (a minute later: no request limit).
    fn play_game(t: &mut T, code: &str, conns: &[ConnId]) -> Vec<Output> {
        t.now += Duration::from_secs(60);
        ready_all(t, conns);
        assert!(!tickets(t, code, conns).matched.is_empty(), "the game starts");
        let mut out = vec![];
        for &c in conns {
            out = t.req(c, RoomRequest::Back { pickers: None, wins: None });
        }
        out
    }

    /// RANDOM (Sarah's board, 2026-11-30): the host picking it deals two against two, in the
    /// rainbow team battle, and takes back the lock-ins; going round to it again deals again,
    /// and so does every game; a deal never puts the last deal's teammates together.
    #[test]
    fn random_teams_deal_two_against_two_and_never_the_same_teammates() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        for n in 2..=4 {
            join(&mut t, n, &code);
        }
        t.req(2, RoomRequest::Ready { ready: true, character: Some(12), costume: Some(3), skin: None, stocks: None, hp: None });
        let s = last_state(&t.req(1, RANDOM), 2);
        assert_eq!(
            (s["teams"].clone(), s["teamColors"].clone(), s["randomTeams"].clone()),
            (serde_json::json!(true), serde_json::json!(false), serde_json::json!(true))
        );
        assert_eq!(s["slots"][1]["player"]["ready"], serde_json::json!(false));
        let mut last = split_of(&teams_of(&t, &code));
        let mut seen = HashSet::new();
        for round in 0..40 {
            if round % 2 == 0 {
                // The host goes round: FFA, then RANDOM again.
                t.now += Duration::from_secs(60);
                t.req(1, RoomRequest::Teams { on: false, colors: false, random: false });
                t.req(1, RANDOM);
            } else {
                play_game(&mut t, &code, &[1, 2, 3, 4]);
            }
            let split = split_of(&teams_of(&t, &code));
            assert_eq!(split.len(), 2, "{split:?}");
            assert!(split.iter().all(|team| team.len() == 2), "{split:?}");
            assert_ne!(pairs_of(&split), pairs_of(&last), "round {round}: the same teammates again");
            seen.insert(split.clone());
            last = split;
        }
        // Every pairing comes up.
        assert_eq!(seen.len(), 3, "{seen:?}");
        // The players change the dealt teams (A on their panels): the next deal goes by the teams
        // they played, players 1 and 2 against 3 and 4.
        for _ in 0..10 {
            t.now += Duration::from_secs(60);
            for (c, team) in [(1, 0), (2, 0), (3, 1), (4, 1)] {
                t.req(c, RoomRequest::Team { team });
            }
            play_game(&mut t, &code, &[1, 2, 3, 4]);
            let split = split_of(&teams_of(&t, &code));
            assert_ne!(pairs_of(&split), vec![vec![0, 1], vec![2, 3]]);
        }
        // Asking for RANDOM again while it is on deals nothing.
        let before = teams_of(&t, &code);
        t.req(1, RANDOM);
        assert_eq!(teams_of(&t, &code), before);
        // Another kind of Teams ends it.
        let s = last_state(&t.req(1, RoomRequest::Teams { on: true, colors: true, random: false }), 2);
        assert_eq!((s["teamColors"].clone(), s["randomTeams"].clone()), (serde_json::json!(true), serde_json::json!(false)));
        let before = teams_of(&t, &code);
        play_game(&mut t, &code, &[1, 2, 3, 4]);
        assert_eq!(teams_of(&t, &code), before);
    }

    /// RANDOM with three players: a random two against one (P+ gives each their own team), never
    /// the same two twice in a row; each player can change their team, until the next deal.
    #[test]
    fn random_teams_deal_three_players_two_against_one() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        for n in 2..=3 {
            join(&mut t, n, &code);
        }
        t.req(1, RANDOM);
        let mut last = split_of(&teams_of(&t, &code));
        let mut alone = HashSet::new();
        for round in 0..30 {
            let split = split_of(&teams_of(&t, &code));
            let mut sizes: Vec<usize> = split.iter().map(Vec::len).collect();
            sizes.sort();
            assert_eq!(sizes, vec![1, 2], "{split:?}");
            if round > 0 {
                assert_ne!(pairs_of(&split), pairs_of(&last), "round {round}: the same two again");
            }
            alone.insert(split.iter().find(|t| t.len() == 1).unwrap()[0]);
            last = split;
            play_game(&mut t, &code, &[1, 2, 3]);
        }
        assert_eq!(alone.len(), 3, "{alone:?}");
        // A dealt team can be changed.
        let mine = teams_of(&t, &code)[0].unwrap();
        let other = (mine + 1) % TEAM_COUNT;
        t.req(1, RoomRequest::Team { team: other });
        assert_eq!(teams_of(&t, &code)[0], Some(other));
    }

    /// RANDOM: two players get a colour each; a player who joins, or plays again after sitting
    /// out, goes on the smaller team; a player who leaves leaves two against one.
    #[test]
    fn random_teams_put_a_new_player_on_the_smaller_team() {
        for _ in 0..20 {
            let mut t = T::new();
            let code = create(&mut t, 1);
            t.req(1, RoomRequest::Slot { slot: 3, open: true });
            t.req(1, RoomRequest::Slot { slot: 4, open: true });
            join(&mut t, 2, &code);
            t.req(1, RANDOM);
            let teams = teams_of(&t, &code);
            assert_ne!(teams[0], teams[1]);
            // The third makes it two against one.
            join(&mut t, 3, &code);
            let split = split_of(&teams_of(&t, &code));
            assert_eq!(split.len(), 2, "{split:?}");
            // The fourth goes on the one.
            join(&mut t, 4, &code);
            let split = split_of(&teams_of(&t, &code));
            assert!(split.len() == 2 && split.iter().all(|t| t.len() == 2), "{split:?}");
            // One sits out (no deal: two against one), plays again: back on the smaller team.
            sit(&mut t, 4, 4, true);
            let before = teams_of(&t, &code);
            t.req(4, RoomRequest::Team { team: before[0].unwrap() });
            sit(&mut t, 4, 4, false);
            let split = split_of(&teams_of(&t, &code));
            assert!(split.len() == 2 && split.iter().all(|t| t.len() == 2), "{split:?}");
            // One leaves: two against one, as they are.
            let before = teams_of(&t, &code);
            t.req(2, RoomRequest::Leave);
            let after = teams_of(&t, &code);
            assert_eq!((after[0], after[2], after[3]), (before[0], before[2], before[3]));
        }
    }

    /// RANDOM with a set (Sarah's board, 2026-11-30): the deal before game 1 plays the whole set;
    /// the game that ends it deals again.
    #[test]
    fn random_teams_keep_a_sets_teams_until_it_is_over() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 4, open: true });
        for n in 2..=4 {
            join(&mut t, n, &code);
        }
        let mut r = Ruleset { best_of: 3, strikes: vec![1, 2, 1], ..Default::default() };
        r.normalize();
        let mut out = vec![];
        t.book.apply_ruleset(&code, r, Some("BCDFGH".into()), &mut out).unwrap();
        t.req(1, RANDOM);
        let dealt = teams_of(&t, &code);
        let pairs = pairs_of(&split_of(&dealt));
        // Game 1, then everyone back: the set goes on with its teams.
        ready_all(&mut t, &[1, 2, 3, 4]);
        let done = tickets(&mut t, &code, &[1, 2, 3, 4]);
        let set = done.matched[0].1.set.clone().expect("the set ticket");
        let side0: Vec<usize> = set.members[0].iter().map(|&p| p as usize).collect();
        assert!(pairs.contains(&side0), "{pairs:?} {side0:?}");
        for n in 1..=4 {
            t.req(n, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        }
        for n in 1..=4 {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }
        assert!(t.book.rooms[&code].set_on());
        assert_eq!(teams_of(&t, &code), dealt);
        // Nor can the host deal one.
        t.req(1, RoomRequest::Teams { on: false, colors: false, random: false });
        assert_eq!(teams_of(&t, &code), dealt);
        // Game 2 wins it: a new deal, other teammates.
        ready_all(&mut t, &[1, 2, 3, 4]);
        tickets(&mut t, &code, &[1, 2, 3, 4]);
        for n in 1..=4 {
            t.req(n, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 });
        }
        for n in 1..=4 {
            t.req(n, RoomRequest::Back { pickers: None, wins: None });
        }
        assert!(!t.book.rooms[&code].set_on());
        let split = split_of(&teams_of(&t, &code));
        assert!(split.len() == 2 && split.iter().all(|t| t.len() == 2), "{split:?}");
        assert_ne!(pairs_of(&split), pairs);
    }

    #[test]
    fn teams_split_rules() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Teams { on: true, colors: false, random: false });
        join(&mut t, 2, &code);
        join(&mut t, 3, &code);
        for c in 1..=3 {
            t.req(c, RoomRequest::Team { team: 1 });
        }
        let out = ready_all(&mut t, &[1, 2, 3]);
        let s = last_state(&out, 1);
        assert_eq!(s["mode"], "teams");
        assert_eq!(s["status"], "waiting");
        assert_eq!(s["statusText"], msg::PICK_TEAMS);
        // 2v1 is fine.
        let out = t.req(3, RoomRequest::Team { team: 0 });
        assert!(msgs(&out, 1).iter().any(|m| m["type"] == "room-start"));
        // The teams are recorded with the game.
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        for c in 1..=2u8 {
            t.book.ticket(100 + u64::from(c), addr(c), None, String::new(), info(c).uid, &code).unwrap();
        }
        let done = t.book.ticket(103, addr(3), None, String::new(), info(3).uid, &code).unwrap();
        let room = done.record.expect("record").room;
        assert_eq!((room.mode.as_str(), room.ports, room.teams), ("teams", vec![1, 2, 3], Some(vec![1, 1, 0])));
    }

    #[test]
    fn two_player_rooms_record_a_1v1_on_their_slots() {
        let mut t = T::new();
        let code = create(&mut t, 1);
        // Slots 1 and 3, Teams on: still a 1v1.
        t.req(1, RoomRequest::Slot { slot: 3, open: true });
        t.req(1, RoomRequest::Slot { slot: 2, open: false });
        t.req(1, RoomRequest::Teams { on: true, colors: false, random: false });
        join(&mut t, 2, &code);
        ready_all(&mut t, &[1, 2]);
        let addr = |n: u8| SocketAddrV4::new([203, 0, 113, n].into(), 41000 + n as u16);
        t.book.ticket(102, addr(2), None, String::new(), info(2).uid, &code).unwrap();
        let done = t.book.ticket(101, addr(1), None, String::new(), info(1).uid, &code).unwrap();
        let rec = done.record.expect("record");
        assert_eq!(rec.players, vec![info(1).uid, info(2).uid]);
        assert_eq!((rec.room.mode.as_str(), rec.room.ports, rec.room.teams), ("1v1", vec![1, 3], None));
    }

    #[test]
    fn rate_limits() {
        let mut t = T::new();
        for _ in 0..5 {
            create(&mut t, 1);
        }
        assert_eq!(
            msgs(&t.req(1, RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false }), 1)[0]["error"],
            msg::ROOMS_TOO_OFTEN
        );
        for _ in 0..10 {
            join(&mut t, 2, "ZZZZ");
        }
        assert_eq!(msgs(&join(&mut t, 2, "ZZZZ"), 2)[0]["error"], msg::JOINS_TOO_OFTEN);
        let mut refused = false;
        for _ in 0..60 {
            let out = t.req(3, RoomRequest::Leave);
            refused |= msgs(&out, 3)[0]["error"] == msg::TOO_MANY_REQUESTS;
        }
        assert!(refused);
    }

    // ---- 2v2 parties (docs/design/2v2.md)

    fn party(t: &mut T, conn: ConnId) -> String {
        let out = t.req(conn, RoomRequest::CreateTwos);
        let s = last_state(&out, conn);
        assert_eq!(s["kind"], "twos");
        s["code"].as_str().unwrap().to_string()
    }

    fn ready(t: &mut T, conn: ConnId) -> Vec<Output> {
        t.req(conn, RoomRequest::Ready { ready: true, character: Some(9), costume: Some(0), skin: None, stocks: None, hp: None })
    }

    fn uid(n: u8) -> Uuid {
        info(n).uid
    }

    #[test]
    fn a_party_is_two_private_slots_that_search_once_all_are_ready() {
        let mut t = T::new();
        let code = party(&mut t, 1);
        assert!(t.book.public_rooms(10).is_empty(), "never listed");
        let s = last_state(&ready(&mut t, 1), 1);
        assert_eq!((s["status"].as_str(), s["public"].as_bool()), (Some("searching"), Some(false)));
        // Alone the ready is the search; a partner joining takes it back for both.
        let out = join(&mut t, 2, &code);
        let s = last_state(&out, 2);
        assert_eq!(s["status"], "waiting");
        assert_eq!(s["slots"][0]["player"]["ready"], false);
        assert_eq!(s["statusText"], "Waiting on: player1, player2");
        assert_eq!(s["slots"][2]["open"], false);
        ready(&mut t, 2);
        let s = last_state(&ready(&mut t, 1), 1);
        assert_eq!((s["status"].as_str(), s["statusText"].as_str()), (Some("searching"), Some(msg::PARTY_SEARCHING)));
        assert_eq!(t.book.party_size(&code), Some(2));
        // Full; and a room has no party size.
        assert_eq!(msgs(&join(&mut t, 3, &code), 3)[0]["error"], msg::PARTY_FULL);
        let room = create(&mut t, 4);
        assert_eq!(t.book.party_size(&room), None);
        // The partner panel takes party codes only; a room's player may join a party.
        let other = party(&mut t, 5);
        assert_eq!(msgs(&join(&mut t, 5, &room), 5)[0]["error"], msg::NOT_A_PARTY);
        assert_eq!(last_state(&join(&mut t, 4, &other), 4)["kind"], "twos");
        // A party has no settings.
        for req in [
            RoomRequest::Teams { on: true, colors: false, random: false },
            RoomRequest::Slot { slot: 3, open: true },
            RoomRequest::Public { public: true, friends: false, invite: false },
            RoomRequest::SitOut { slot: 1, sit_out: true },
            RoomRequest::Team { team: 1 },
            RoomRequest::Ruleset { code: None },
        ] {
            assert_eq!(msgs(&t.req(1, req), 1)[0]["error"], msg::NOT_IN_A_PARTY);
        }
    }

    #[test]
    fn two_players_entering_each_others_codes_at_once_end_up_together() {
        let mut t = T::new();
        let a = party(&mut t, 1);
        let b = party(&mut t, 2);
        // 1's join is taken first: 1 moves into 2's party, whose code stays; 1's own is gone.
        let s = last_state(&join(&mut t, 1, &b), 1);
        assert_eq!(s["code"].as_str(), Some(b.as_str()));
        assert_eq!(t.book.party_size(&a), None);
        // 2's join of 1's old code: nothing to do, the answer is their own party with 1 in it.
        let out = join(&mut t, 2, &a);
        assert!(msgs(&out, 2).iter().all(|m| m["type"] != "room-error"), "{:?}", msgs(&out, 2));
        let s = last_state(&out, 2);
        assert_eq!(s["code"].as_str(), Some(b.as_str()));
        assert_eq!(t.book.party_size(&b), Some(2));
        // Someone else who tries the old code: no such party.
        assert_eq!(msgs(&join(&mut t, 3, &a), 3)[0]["error"], msg::ROOM_NOT_FOUND);
    }

    fn pair_addr(n: u8) -> SocketAddrV4 {
        SocketAddrV4::new(std::net::Ipv4Addr::new(10, 0, 0, n), 41000 + u16::from(n))
    }

    #[test]
    fn a_searching_partys_two_party_tickets_are_matched_with_each_other() {
        let mut t = T::new();
        let code = party(&mut t, 1);
        join(&mut t, 2, &code);
        // Not before both search.
        assert_eq!(
            t.book.pair_ticket(201, pair_addr(1), None, String::new(), uid(1), &code).err(),
            Some(msg::PARTY_NOT_SEARCHING)
        );
        let mut out = vec![];
        t.book.party_ticket(101, uid(1), &code, &mut out).unwrap();
        assert!(last_state(&out, 1).get("pairRoom").is_none(), "only one of them searches");
        t.book.party_ticket(102, uid(2), &code, &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["pairRoom"], true);
        assert_eq!(last_state(&out, 2)["pairRoom"], true);
        assert_eq!(last_state(&out, 1)["slots"][1]["player"]["pairRoom"], true, "the partner's game plays it");
        let o = t.book.pair_ticket(201, pair_addr(1), None, "192.168.0.2:41001".into(), uid(1), &code).unwrap();
        assert!(o.matched.is_empty() && o.record.is_none());
        assert_eq!(t.book.pair_ticket(203, pair_addr(3), None, String::new(), uid(3), &code).err(), Some(msg::NOT_IN_PARTY));
        let o = t.book.pair_ticket(202, pair_addr(2), None, String::new(), uid(2), &code).unwrap();
        assert!(o.record.is_none(), "the pair room is no match: nothing recorded");
        assert_eq!(o.matched.iter().map(|(c, _)| *c).collect::<HashSet<_>>(), HashSet::from([201, 202]));
        let ids: HashSet<String> = o.matched.iter().filter_map(|(_, r)| r.match_id.clone()).collect();
        assert_eq!(ids.len(), 1, "one match id for both");
        for (conn, resp) in &o.matched {
            let v = serde_json::to_value(resp).unwrap();
            assert!(v["matchId"].as_str().unwrap().starts_with("mode.pair-"), "{v}");
            // The party's host (slot 1, who made it) decides.
            assert_eq!(v["isHost"], *conn == 201);
            assert_eq!(v["stages"], serde_json::json!([PAIR_ROOM_STAGE]));
            assert_eq!(v["items"], 0);
            assert_eq!((v["rules"]["style"].as_str(), v["rules"]["timeMinutes"].as_u64()), (Some("time"), Some(0)));
            let players = v["players"].as_array().unwrap();
            let ports: Vec<u64> = players.iter().filter_map(|p| p["port"].as_u64()).collect();
            assert_eq!(ports, vec![1, 2]);
            let me = players.iter().find(|p| p["isLocalPlayer"] == true).unwrap();
            assert_eq!(me["port"].as_u64(), Some(if *conn == 201 { 1 } else { 2 }));
            assert_eq!(players[0]["ipAddress"], "10.0.0.1:41001");
            assert_eq!(players[0]["ipAddressLan"], "192.168.0.2:41001");
        }
        // Both 2v2 tickets still search: the party tickets took nothing from them.
        assert_eq!(last_state(&t.req(1, RoomRequest::Back { pickers: None, wins: None }), 1)["status"], "searching");
    }

    #[test]
    fn a_waiting_party_ticket_fails_when_the_partys_search_ends() {
        let mut t = T::new();
        let code = party(&mut t, 1);
        join(&mut t, 2, &code);
        let mut out = vec![];
        t.book.party_ticket(101, uid(1), &code, &mut out).unwrap();
        t.book.party_ticket(102, uid(2), &code, &mut out).unwrap();
        t.book.pair_ticket(201, pair_addr(1), None, String::new(), uid(1), &code).unwrap();
        // 2 cancels its search: 1's 2v2 ticket and its party ticket fail.
        t.book.conn_gone(t.now, 102, &mut out);
        let failed = t.book.take_failed_tickets();
        let why = msg::partner("player2", "cancelled");
        assert!(failed.contains(&(101, why.clone())) && failed.contains(&(201, why)), "{failed:?}");
        // A party ticket's own connection going leaves nothing behind: a new one waits again.
        t.book.party_ticket(111, uid(1), &code, &mut out).unwrap();
        t.book.party_ticket(112, uid(2), &code, &mut out).unwrap();
        t.book.pair_ticket(211, pair_addr(1), None, String::new(), uid(1), &code).unwrap();
        t.book.conn_gone(t.now, 211, &mut out);
        assert!(t.book.take_failed_tickets().is_empty());
        let o = t.book.pair_ticket(222, pair_addr(2), None, String::new(), uid(2), &code).unwrap();
        assert!(o.matched.is_empty(), "1's party ticket is gone");
        // The party matched into a 2v2 game: the waiting party ticket is over too.
        t.book.party_matched(&code, &[uid(1), uid(2), uid(3), uid(4)], &mut out);
        assert_eq!(t.book.take_failed_tickets(), vec![(222, msg::PARTY_IN_GAME.to_string())]);
    }

    #[test]
    fn a_party_with_an_older_game_has_no_pair_room() {
        let mut t = T::new();
        let code = party(&mut t, 1);
        let mut out = vec![];
        let old = MemberInfo { pair_room: false, ..info(2) };
        t.book.request(t.now, 2, &old, RoomRequest::Join { code: code.clone() }, &mut out);
        t.book.party_ticket(101, uid(1), &code, &mut out).unwrap();
        t.book.party_ticket(102, uid(2), &code, &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["status"], "searching");
        assert!(last_state(&out, 1).get("pairRoom").is_none());
        assert!(last_state(&out, 1)["slots"][1]["player"].get("pairRoom").is_none(), "the partner's game doesn't");
        assert_eq!(
            t.book.pair_ticket(201, pair_addr(1), None, String::new(), uid(1), &code).err(),
            Some(msg::PARTY_NOT_SEARCHING)
        );
    }

    #[test]
    fn a_partys_search_ends_for_both() {
        let mut t = T::new();
        let code = party(&mut t, 1);
        join(&mut t, 2, &code);
        let mut out = vec![];
        t.book.party_ticket(101, uid(1), &code, &mut out).unwrap();
        t.book.party_ticket(102, uid(2), &code, &mut out).unwrap();
        assert_eq!(last_state(&out, 2)["status"], "searching");
        assert_eq!(t.book.party_ticket(103, uid(3), &code, &mut out), Err(msg::NOT_IN_PARTY));
        assert_eq!(t.book.party_ticket(103, uid(3), "ZZZZ", &mut out), Err(msg::ROOM_NOT_FOUND));
        // 1 cancels (its ticket's connection goes): 2's ticket fails, both ready up again.
        let mut out = vec![];
        t.book.conn_gone(t.now, 101, &mut out);
        assert_eq!(t.book.take_failed_tickets(), vec![(102, msg::partner("player1", "cancelled"))]);
        assert_eq!(last_state(&out, 1)["status"], "waiting");
        // Searching alone, someone joins: the search stops ("player2 joined").
        let mut t = T::new();
        let code = party(&mut t, 1);
        let mut out = vec![];
        t.book.party_ticket(101, uid(1), &code, &mut out).unwrap();
        join(&mut t, 2, &code);
        assert_eq!(t.book.take_failed_tickets(), vec![(101, msg::partner("player2", "joined"))]);
        // Both searching, one leaves the party: the other's ticket fails ("player2 left").
        let mut out = vec![];
        t.book.party_ticket(111, uid(1), &code, &mut out).unwrap();
        t.book.party_ticket(112, uid(2), &code, &mut out).unwrap();
        t.req(2, RoomRequest::Leave);
        let mut failed = t.book.take_failed_tickets();
        failed.sort();
        assert_eq!(failed, vec![(111, msg::partner("player2", "left")), (112, msg::NOT_IN_PARTY.to_string())]);
    }

    #[test]
    fn a_party_in_a_match_is_back_with_room_back_or_a_new_search() {
        let mut t = T::new();
        let code = party(&mut t, 1);
        join(&mut t, 2, &code);
        let mut out = vec![];
        t.book.party_ticket(101, uid(1), &code, &mut out).unwrap();
        t.book.party_ticket(102, uid(2), &code, &mut out).unwrap();
        let mut out = vec![];
        t.book.party_matched(&code, &[uid(1), uid(2), uid(3), uid(4)], &mut out);
        // Their tickets end with the match, not as a cancel.
        t.book.conn_gone(t.now, 101, &mut out);
        t.book.conn_gone(t.now, 102, &mut out);
        assert!(t.book.take_failed_tickets().is_empty());
        let s = last_state(&out, 1);
        assert_eq!((s["status"].as_str(), s["statusText"].as_str()), (Some("in-game"), Some(msg::IN_GAME)));
        assert_eq!(msgs(&join(&mut t, 3, &code), 3)[0]["error"], msg::PARTY_IN_GAME);
        // A ready waits until they are back.
        assert_eq!(msgs(&ready(&mut t, 1), 1)[0]["error"], msg::BETWEEN_GAMES);
        // 1 searches again by itself (its group broke up); 2 is back on the party's CSS.
        let mut out = vec![];
        t.book.party_ticket(201, uid(1), &code, &mut out).unwrap();
        let s = last_state(&t.req(2, RoomRequest::Back { pickers: None, wins: None }), 2);
        assert_eq!(s["status"], "waiting");
        assert_eq!(s["statusText"], "Waiting on: player2");
        assert_eq!(s["slots"][0]["player"]["ready"], true, "1 searches");
        // 2 readies: the party searches (2's game then sends its ticket).
        assert_eq!(last_state(&ready(&mut t, 2), 2)["status"], "searching");
    }

    // ---- a tournament set's room (docs/design/tournaments.md §10.1)

    fn spec(key: &str, sides: [&[u8]; 2], held: bool, score: [u8; 2]) -> rooms::TournamentRoomSpec {
        let mut ruleset = Ruleset { name: "Weekly".into(), version: 3, ..Default::default() };
        ruleset.normalize();
        rooms::TournamentRoomSpec {
            key: key.into(),
            sides: sides.map(|side| side.iter().map(|&n| info(n).uid).collect()),
            game: String::new(),
            ruleset: Some(ruleset),
            best_of: 3,
            held,
            disputed: false,
            score,
            last_winner: None,
            won_on: [None, None],
            counted: None,
            code: None,
        }
    }

    fn keep(t: &mut T, specs: Vec<rooms::TournamentRoomSpec>) -> Vec<Output> {
        let mut out = vec![];
        t.book.reconcile_tournaments(t.now, specs, &mut out);
        out
    }

    fn kept(t: &T, key: &str) -> rooms::TournamentRoomStatus {
        t.book.tournament_status(t.now).into_iter().find(|r| r.key == key).expect("the set's room")
    }

    /// A player whose connection drops before the set's first game keeps their slot, but is not
    /// there for the tournament, and a doubles set does not start as 1 against 2 without them.
    #[test]
    fn a_dropped_player_of_a_tournament_set_is_not_there() {
        let mut t = T::new();
        let key = "ABCDEF/1/0";
        keep(&mut t, vec![spec(key, [&[1, 2], &[3, 4]], false, [0, 0])]);
        let code = kept(&t, key).code;
        for n in 1..=4 {
            join(&mut t, n, &code);
        }
        assert_eq!(kept(&t, key).here.len(), 4);
        t.book.conn_gone(t.now, 4, &mut vec![]);
        assert!(!kept(&t, key).here.contains(&info(4).uid));
        assert_eq!(kept(&t, key).here.len(), 3);
        ready_all(&mut t, &[1, 2, 3]);
        assert!(kept(&t, key).waiting, "no game without the fourth player");
        // Back: their own slot and side, and the set starts once they are ready.
        let now = t.now;
        let s = last_state(&rejoin(&mut t.book, now, 14, 4, &code), 14);
        assert_eq!((s["you"].as_u64(), s["kind"].as_str()), (Some(4), Some("tournament")));
        assert_eq!(kept(&t, key).here.len(), 4);
        let ready = RoomRequest::Ready { ready: true, character: Some(4), costume: Some(0), skin: None, stocks: None, hp: None };
        t.book.request(now, 14, &info(4), ready, &mut vec![]);
        assert!(kept(&t, key).starting);
    }

    #[test]
    fn a_tournament_sets_room_is_kept_for_its_players() {
        let mut t = T::new();
        keep(&mut t, vec![spec("ABCDEF/1/0", [&[1], &[2]], false, [0, 0])]);
        let room = kept(&t, "ABCDEF/1/0");
        let code = room.code.clone();
        assert!(room.here.is_empty() && !room.playing && !room.altered);
        // The same list again makes no second room.
        keep(&mut t, vec![spec("ABCDEF/1/0", [&[1], &[2]], false, [0, 0])]);
        assert_eq!(t.book.room_count(), 1);
        // Nobody else gets in; it is in no list.
        assert_eq!(msgs(&join(&mut t, 3, &code), 3)[0]["error"], msg::ROOM_NOT_FOUND);
        assert!(t.book.public_rooms(10).is_empty() && t.book.friend_rooms(10).is_empty());
        // Side 2's player is first in: their own slot, and the host while alone.
        let s = last_state(&join(&mut t, 2, &code), 2);
        assert_eq!((s["you"].as_u64(), s["host"].as_u64(), s["kind"].as_str()), (Some(2), Some(2), Some("tournament")));
        assert_eq!(
            (s["ruleset"]["name"].as_str(), s["ruleset"]["bestOf"].as_u64()),
            (Some(rooms::TOURNAMENT_RULESET), Some(3))
        );
        let s = last_state(&join(&mut t, 1, &code), 1);
        assert_eq!((s["you"].as_u64(), s["host"].as_u64()), (Some(1), Some(2)));
        assert!(t.book.member_rooms(10).iter().all(|m| !m.joinable));
        // Its slots, teams and set are the tournament's.
        for req in [
            RoomRequest::Slot { slot: 3, open: true },
            RoomRequest::Teams { on: true, colors: false, random: false },
            RoomRequest::Public { public: true, friends: false, invite: false },
            RoomRequest::SitOut { slot: 2, sit_out: true },
            RoomRequest::Set { resume: false },
            RoomRequest::BestOf { best_of: 5 },
        ] {
            assert_eq!(msgs(&t.req(2, req), 2)[0]["error"], msg::TOURNAMENT_SET);
        }
        // The rules are its host's to change, and the room says they were.
        let rules = MatchRules { stock_control: true, ..Default::default() };
        assert_eq!(msgs(&t.req(1, RoomRequest::Rules { rules: rules.clone() }), 1)[0]["error"], msg::HOST_ONLY);
        let s = last_state(&t.req(2, RoomRequest::Rules { rules }), 1);
        assert_eq!(
            (s["ruleset"]["name"].as_str(), s["ruleset"]["bestOf"].as_u64()),
            (Some(rooms::ALTERED_RULESET), Some(3))
        );
        assert!(kept(&t, "ABCDEF/1/0").altered);
        // Another ruleset keeps the set's length, and the tournament's own is the tournament's again.
        let mut out = vec![];
        let other = Ruleset { name: "Other".into(), best_of: 5, strikes: vec![1, 2, 1], ..Default::default() };
        t.book.apply_ruleset(&code, other, Some("BCDFGH".into()), &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["ruleset"]["bestOf"], 3);
        t.book.apply_ruleset(&code, spec("x", [&[1], &[2]], false, [0, 0]).ruleset.unwrap(), None, &mut out).unwrap();
        assert_eq!(last_state(&out, 1)["ruleset"]["name"], rooms::TOURNAMENT_RULESET);
        assert!(!kept(&t, "ABCDEF/1/0").altered);
        // Empty, it stays; whoever comes back first hosts it.
        t.req(1, RoomRequest::Leave);
        t.req(2, RoomRequest::Leave);
        assert!(kept(&t, "ABCDEF/1/0").here.is_empty());
        let s = last_state(&join(&mut t, 1, &code), 1);
        assert_eq!((s["you"].as_u64(), s["host"].as_u64()), (Some(1), Some(1)));
        // Staff put player 3 in player 2's place: the room is made again for the set as it is
        // now, and whoever was in the old one is told.
        let out = keep(&mut t, vec![spec("ABCDEF/1/0", [&[1], &[3]], false, [0, 0])]);
        assert_eq!(msgs(&out, 1)[0]["type"], "room-left");
        let again = kept(&t, "ABCDEF/1/0").code;
        assert_eq!(msgs(&join(&mut t, 2, &again), 2)[0]["error"], msg::ROOM_NOT_FOUND);
        assert_eq!(last_state(&join(&mut t, 3, &again), 3)["you"], 2);
        assert_eq!(last_state(&join(&mut t, 1, &again), 1)["you"], 1);
        // The tournament no longer asks for it (the set is over): its players may stay in it, but
        // nothing starts in it and nobody else gets in, and it closes when they have left.
        let other = spec("ABCDEF/1/1", [&[5], &[6]], false, [0, 0]);
        keep(&mut t, vec![other.clone(), spec("ABCDEF/1/0", [&[1], &[3]], false, [0, 0])]);
        let out = keep(&mut t, vec![other]);
        let s = last_state(&out, 1);
        assert_eq!((s["kind"].as_str(), s["statusText"].as_str()), (Some("tournament"), Some(msg::SET_OVER)));
        assert_eq!(t.book.tournament_status(t.now).len(), 1);
        assert!(start_of(&ready_all(&mut t, &[1, 3]), 1).is_none());
        assert_eq!(msgs(&t.req(3, RoomRequest::Slot { slot: 3, open: true }), 3)[0]["error"], msg::TOURNAMENT_SET);
        assert_eq!(msgs(&join(&mut t, 2, &again), 2)[0]["error"], msg::ROOM_NOT_FOUND);
        t.req(1, RoomRequest::Leave);
        assert_eq!(t.book.room_count(), 2);
        t.req(3, RoomRequest::Leave);
        assert_eq!(t.book.room_count(), 1);
        // An empty one closes.
        keep(&mut t, vec![]);
        assert_eq!(t.book.room_count(), 0);
    }

    #[test]
    fn a_held_room_starts_nothing_and_its_set_follows_the_tournaments_count() {
        let mut t = T::new();
        let key = "ABCDEF/1/4";
        keep(&mut t, vec![spec(key, [&[1], &[2]], true, [0, 0])]);
        let code = kept(&t, key).code;
        join(&mut t, 1, &code);
        // One player is no game, and in a hold two are none either.
        ready_all(&mut t, &[1]);
        join(&mut t, 2, &code);
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).is_none());
        assert_eq!(last_state(&out, 1)["statusText"], msg::WAIT_FOR_STREAM);
        // Held because the players disagree about a game, the line says that instead.
        let disputed = rooms::TournamentRoomSpec { disputed: true, ..spec(key, [&[1], &[2]], true, [0, 0]) };
        assert_eq!(last_state(&keep(&mut t, vec![disputed]), 1)["statusText"], msg::SET_TO_DECIDES);
        keep(&mut t, vec![spec(key, [&[1], &[2]], true, [0, 0])]);
        let room = kept(&t, key);
        assert_eq!((room.here.len(), room.ready.len(), room.playing), (2, 2, false));
        assert_eq!(room.idle.len(), 2);
        // The release starts it: both were ready.
        let out = keep(&mut t, vec![spec(key, [&[1], &[2]], false, [0, 0])]);
        assert!(start_of(&out, 1).is_some() && start_of(&out, 2).is_some());
        let done = tickets(&mut t, &code, &[1, 2]);
        let set = done.matched[0].1.set.clone().expect("the set ticket");
        assert_eq!((set.best_of, set.game, set.wins), (3, 1, [0, 0]));
        // The game's record says whose set it is, for the match history.
        assert_eq!(done.record.as_ref().and_then(|r| r.room.tournament.as_deref()), Some(key));
        assert!(kept(&t, key).playing);
        // Game 1 is quit (both say so), and the players are back in the room.
        t.req(1, RoomRequest::Result { game: 1, winner_side: rooms::SIDE_VOID, stage: 0x2E });
        t.req(2, RoomRequest::Result { game: 1, winner_side: rooms::SIDE_VOID, stage: 0x2E });
        let room = kept(&t, key);
        assert!(!room.playing && !room.waiting, "quit: on their way back, or setting it up again where they are");
        assert_eq!(room.quit_stage, Some(0x2E));
        // They replay it in the same session, and quit it again.
        t.req(1, RoomRequest::Step { game: 1, actions: [vec![0x02], vec![0x21]], match_started: true });
        assert!(kept(&t, key).playing, "a session's later matches are being played too");
        t.req(1, RoomRequest::Result { game: 1, winner_side: rooms::SIDE_VOID, stage: 0x2E });
        t.req(2, RoomRequest::Result { game: 1, winner_side: rooms::SIDE_VOID, stage: 0x2E });
        assert!(!kept(&t, key).playing);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        let room = kept(&t, key);
        assert_eq!((room.waiting, room.playing, room.wins, room.games.len()), (true, false, [0, 0], 0));
        assert_eq!(room.quit_stage, Some(0x2E));
        // The tournament counts it for side 2 (they reported it): the room's set goes on from
        // there, on the stage that was quit, and everyone readies again.
        let reported = rooms::TournamentRoomSpec {
            last_winner: Some(1),
            won_on: [None, Some(0x2E)],
            ..spec(key, [&[1], &[2]], false, [0, 1])
        };
        let out = keep(&mut t, vec![reported]);
        let s = last_state(&out, 1);
        assert_eq!((s["set"]["score"].clone(), s["set"]["game"].as_u64()), (serde_json::json!([0, 1]), Some(2)));
        assert!(kept(&t, key).games.is_empty());
        let set = play(&mut t, &code, 111);
        assert_eq!((set.game, set.wins, set.last_winner, set.last_win_stage[1]), (2, [0, 1], 1, 0x2E));
        // A game the room counts is one it played.
        t.req(1, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 });
        let room = kept(&t, key);
        let game = rooms::TournamentGame { winner: 0, stage: Some(0x21), characters: [vec![1], vec![2]] };
        assert_eq!((room.wins, room.games, room.quit_stage), ([1, 1], vec![game], None));
        // Leaving during game 3's match loses it, the set with it: the result stays in the room
        // whoever leaves, and nothing more starts in it.
        t.req(1, RoomRequest::Step { game: 3, actions: [vec![0x02], vec![0x21]], match_started: true });
        t.req(2, RoomRequest::Leave);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let room = kept(&t, key);
        assert_eq!((room.wins, room.games.len(), room.playing), ([2, 1], 2, false));
        assert_eq!((room.games[1].winner, room.games[1].stage), (0, None));
        // A score from before that game (the tournament had seen one game counted, not two)
        // does not undo it.
        let stale = rooms::TournamentRoomSpec { counted: Some(1), ..spec(key, [&[1], &[2]], false, [1, 1]) };
        keep(&mut t, vec![stale]);
        assert_eq!(kept(&t, key).wins, [2, 1]);
        let seen = rooms::TournamentRoomSpec { counted: Some(2), ..spec(key, [&[1], &[2]], false, [2, 1]) };
        keep(&mut t, vec![seen]);
        join(&mut t, 2, &code);
        t.req(1, RoomRequest::Leave);
        join(&mut t, 1, &code);
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).is_none());
        assert_eq!(last_state(&out, 1)["set"]["finished"], true);
        // Staff take the last game back: the set is played on from 1-1.
        let out = keep(&mut t, vec![spec(key, [&[1], &[2]], false, [1, 1])]);
        assert!(last_state(&out, 1).get("set").is_none());
        // Nobody is known to have won game 2 by that score: game 3 is struck from the start.
        let set = play(&mut t, &code, 121);
        assert_eq!((set.game, set.wins, set.last_winner), (3, [1, 1], rooms::SIDE_DRAW));
    }

    #[test]
    fn a_finished_sets_room_starts_nothing_until_its_set_is_opened_again() {
        let mut t = T::new();
        let key = "ABCDEF/1/0";
        keep(&mut t, vec![spec(key, [&[1], &[2]], false, [1, 0])]);
        let code = kept(&t, key).code;
        join(&mut t, 1, &code);
        join(&mut t, 2, &code);
        // At 1-0, player 2's game crashes in game 2's match: the room counts it, the set is over.
        play(&mut t, &code, 111);
        t.req(1, RoomRequest::Step { game: 2, actions: [vec![0x02], vec![0x21]], match_started: true });
        t.req(2, RoomRequest::Leave);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(kept(&t, key).wins, [2, 0]);
        // The tournament has seen it and asks for the room no more. Player 2 is back in it: it
        // shows the result, and both of them ready start nothing.
        let out = keep(&mut t, vec![]);
        assert_eq!(last_state(&out, 1)["statusText"], msg::set_won("player1", 2, 0));
        assert_eq!(last_state(&join(&mut t, 2, &code), 2)["you"], 2);
        assert!(start_of(&ready_all(&mut t, &[1, 2]), 1).is_none());
        // Staff open the set again at 1-0 (they agreed to play the game again): the same room is
        // the set's again, and its set goes on from 1-0 with player 1 the last winner.
        let again = rooms::TournamentRoomSpec {
            last_winner: Some(0),
            won_on: [Some(0x21), None],
            ..spec(key, [&[1], &[2]], false, [1, 0])
        };
        let out = keep(&mut t, vec![again.clone()]);
        assert_eq!(kept(&t, key).code, code);
        let s = last_state(&out, 2);
        assert_eq!((s["kind"].as_str(), s["ruleset"]["name"].as_str()), (Some("tournament"), Some(rooms::TOURNAMENT_RULESET)));
        // The games each has won are the tournament's, not only what this room played.
        assert_eq!((s["slots"][0]["player"]["wins"].as_u64(), s["slots"][1]["player"]["wins"].as_u64()), (Some(1), None));
        assert_eq!(kept(&t, key).games.len(), 1, "what it counted before stays counted");
        let set = play(&mut t, &code, 121);
        assert_eq!((set.game, set.wins, set.last_winner, set.last_win_stage[0]), (2, [1, 0], 0, 0x21));
        // A set the tournament ends by staff's word while its game is played: that game goes on,
        // the set's next one does not follow it, and the room starts nothing after it.
        t.req(1, RoomRequest::Step { game: 2, actions: [vec![0x02], vec![0x21]], match_started: true });
        let out = keep(&mut t, vec![]);
        assert_eq!(last_state(&out, 1)["set"]["game"], 2);
        t.req(1, RoomRequest::Result { game: 2, winner_side: 1, stage: 0x02 });
        let out = t.req(2, RoomRequest::Result { game: 2, winner_side: 1, stage: 0x02 });
        assert!(last_state(&out, 1).get("set").is_none());
        // Opened again while its players are still on their way back: in a moment, and no second
        // room meanwhile.
        keep(&mut t, vec![again.clone()]);
        assert!(t.book.tournament_status(t.now).is_empty() && t.book.room_count() == 1);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::SET_OVER);
        keep(&mut t, vec![again]);
        assert_eq!((kept(&t, key).code, t.book.room_count()), (code, 1));
        // A set ended between two of its games: its players' session ends.
        let code = kept(&t, key).code;
        play(&mut t, &code, 131);
        assert!(last_state(&keep(&mut t, vec![]), 1).get("set").is_none());
    }

    /// Found walking the whole experience (docs/design/tournaments-ux-review.md): two players
    /// still in the room of their last set played the next one there, and nothing counted.
    #[test]
    fn players_who_meet_again_play_on_in_the_room_of_their_last_set() {
        let mut t = T::new();
        let (final_, reset) = ("ABCDEF/1/7", "ABCDEF/1/8");
        keep(&mut t, vec![spec(final_, [&[1], &[2]], false, [1, 0])]);
        let code = kept(&t, final_).code;
        join(&mut t, 1, &code);
        join(&mut t, 2, &code);
        t.req(1, RoomRequest::Rules { rules: MatchRules { stock_control: true, ..Default::default() } });
        play(&mut t, &code, 111);
        t.req(1, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 2, winner_side: 0, stage: 0x21 });
        // The reset is called while they are still on the results: it waits for them, then it is
        // theirs, from 0-0, with the tournament's rules and length, each on their new side.
        let next = rooms::TournamentRoomSpec { best_of: 5, counted: Some(0), ..spec(reset, [&[2], &[1]], false, [0, 0]) };
        keep(&mut t, vec![next.clone()]);
        assert!(t.book.tournament_status(t.now).is_empty() && t.book.room_count() == 1);
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        let out = keep(&mut t, vec![next.clone()]);
        let room = kept(&t, reset);
        assert_eq!((room.code.as_str(), room.wins, room.games.len(), room.altered), (code.as_str(), [0, 0], 0, false));
        assert_eq!((room.here.len(), room.ready.len()), (2, 0));
        let s = last_state(&out, 1);
        assert_eq!((s["you"].as_u64(), s["host"].as_u64(), s["ruleset"]["bestOf"].as_u64()), (Some(2), Some(2), Some(5)));
        assert!(s.get("set").is_none() && s["slots"][1]["player"]["wins"].is_null(), "{s}");
        let set = play(&mut t, &code, 121);
        assert_eq!((set.best_of, set.game, set.wins), (5, 1, [0, 0]));
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        assert_eq!(kept(&t, reset).games.len(), 1);
        // Another opponent next: a room of its own, whoever is still in this one.
        let third = "ABCDEF/1/9";
        keep(&mut t, vec![spec(third, [&[1], &[3]], false, [0, 0])]);
        assert_ne!(kept(&t, third).code, code);
        let there = kept(&t, third).code;
        assert_eq!(last_state(&join(&mut t, 1, &there), 1)["you"], 1);
    }

    #[test]
    fn a_doubles_sets_room_seats_each_team_and_waits_for_all_four() {
        let mut t = T::new();
        let key = "ABCDEF/2/0";
        // Sides that are not two of one or two players make no room.
        keep(&mut t, vec![spec("bad/1", [&[1, 2], &[3]], false, [0, 0]), spec("bad/2", [&[1], &[1]], false, [0, 0])]);
        assert_eq!(t.book.room_count(), 0);
        keep(&mut t, vec![spec(key, [&[1, 2], &[3, 4]], false, [0, 0])]);
        let code = kept(&t, key).code;
        let s = last_state(&join(&mut t, 4, &code), 4);
        assert_eq!((s["you"].as_u64(), s["teams"].as_bool()), (Some(4), Some(true)));
        // Alone in it, the room is already the set's two teams (found on staging,
        // 2026-11-19: one player in a doubles set's room saw every other panel red and open):
        // its mode is teams, and each empty slot says the team it is kept for.
        assert_eq!(s["mode"], "teams");
        let kept_for = |s: &Value, slot: usize| s["slots"][slot]["team"].as_u64();
        assert_eq!([0, 1, 2, 3].map(|slot| kept_for(&s, slot)), [Some(0), Some(0), Some(1), None]);
        assert_eq!(s["slots"][3]["player"]["team"], 1);
        // Two in it (one a side) is still the doubles set, not a 1v1.
        let s = last_state(&join(&mut t, 1, &code), 1);
        assert_eq!(s["mode"], "teams");
        assert_eq!([0, 1, 2, 3].map(|slot| kept_for(&s, slot)), [None, Some(0), Some(1), None]);
        t.req(1, RoomRequest::Leave);
        join(&mut t, 1, &code);
        let s = last_state(&join(&mut t, 3, &code), 3);
        let team = |slot: usize| s["slots"][slot]["player"]["team"].as_u64();
        assert_eq!((team(0), team(2), team(3)), (Some(0), Some(1), Some(1)));
        assert_eq!(msgs(&t.req(3, RoomRequest::Team { team: 0 }), 3)[0]["error"], msg::TOURNAMENT_SET);
        // Three of four ready: it waits for the fourth.
        let out = ready_all(&mut t, &[1, 3, 4]);
        assert!(start_of(&out, 1).is_none());
        join(&mut t, 2, &code);
        let out = ready_all(&mut t, &[2]);
        assert_eq!(start_of(&out, 2).expect("room-start")["players"], serde_json::json!([1, 2, 3, 4]));
        let done = tickets(&mut t, &code, &[1, 2, 3, 4]);
        let set = done.matched[0].1.set.clone().expect("the set ticket");
        assert_eq!((set.best_of, set.sides, set.members), (3, [0, 2], vec![vec![0, 1], vec![2, 3]]));
        // Full, no slot is kept for anyone; a singles set's room and an ordinary one say nothing.
        let mut out = vec![];
        t.book.announce(&code, &mut out);
        let s = last_state(&out, 1);
        assert!((0..4).all(|slot| s["slots"][slot].get("team").is_none()), "{s}");
        keep(
            &mut t,
            vec![spec(key, [&[1, 2], &[3, 4]], false, [0, 0]), spec("ABCDEF/1/0", [&[5], &[6]], false, [0, 0])],
        );
        let single = kept(&t, "ABCDEF/1/0").code;
        let s = last_state(&join(&mut t, 5, &single), 5);
        assert_eq!(s["mode"], "1v1");
        assert!((0..4).all(|slot| s["slots"][slot].get("team").is_none()), "{s}");
    }

    #[test]
    fn a_sets_room_follows_the_tournament_between_the_games_of_its_session() {
        // Found on staging (2026-11-19): a score the players reported or staff set
        // reached the room only on its character select, and players who stay in the set's
        // session between games never go back there.
        let mut t = T::new();
        let key = "ABCDEF/1/5";
        keep(&mut t, vec![spec(key, [&[1], &[2]], false, [0, 0])]);
        let code = kept(&t, key).code;
        join(&mut t, 1, &code);
        join(&mut t, 2, &code);
        play(&mut t, &code, 111);
        // Game 1 counted in the session; game 2 is struck, then quit.
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(1, RoomRequest::Step { game: 2, actions: [vec![0x02], vec![0x2E]], match_started: true });
        t.req(1, RoomRequest::Result { game: 2, winner_side: rooms::SIDE_VOID, stage: 0x2E });
        t.req(2, RoomRequest::Result { game: 2, winner_side: rooms::SIDE_VOID, stage: 0x2E });
        // The tournament's count is the room's: nothing changes.
        let same = rooms::TournamentRoomSpec {
            counted: Some(1),
            last_winner: Some(0),
            won_on: [Some(0x21), None],
            ..spec(key, [&[1], &[2]], false, [1, 0])
        };
        let out = keep(&mut t, vec![same]);
        assert!(msgs(&out, 1).is_empty());
        // A score from before game 1 was seen does not end anything either.
        let stale = rooms::TournamentRoomSpec { counted: Some(0), ..spec(key, [&[1], &[2]], false, [0, 0]) };
        assert!(msgs(&keep(&mut t, vec![stale]), 1).is_empty());
        // The players report the quit game for side 2: the session ends between its games (the
        // set is gone from the room's state, as End set does), and nobody is ready.
        let reported = rooms::TournamentRoomSpec {
            counted: Some(1),
            last_winner: Some(1),
            won_on: [Some(0x21), Some(0x2E)],
            ..spec(key, [&[1], &[2]], false, [1, 1])
        };
        let s = last_state(&keep(&mut t, vec![reported.clone()]), 1);
        assert!(s.get("set").is_none() && s["status"] == "in-game", "{s}");
        assert!(!kept(&t, key).playing, "on their way back");
        // Back on the room's CSS, the next session plays game 3 from 1-1: side 2 won the last
        // game (it bans, side 1 picks) and the stage each side won on is known.
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        keep(&mut t, vec![reported.clone()]);
        let set = play(&mut t, &code, 121);
        assert_eq!((set.game, set.wins, set.last_winner, set.last_win_stage), (3, [1, 1], 1, [0x21, 0x2E]));
        // Mid-match, nothing is touched: not by a hold, not by a score.
        t.req(1, RoomRequest::Step { game: 3, actions: [vec![0x02], vec![0x21]], match_started: true });
        let held = rooms::TournamentRoomSpec { held: true, ..reported.clone() };
        let s = last_state(&keep(&mut t, vec![held.clone()]), 1);
        assert_eq!(s["set"]["game"], 3);
        let other = rooms::TournamentRoomSpec { counted: Some(1), ..spec(key, [&[1], &[2]], true, [0, 1]) };
        keep(&mut t, vec![other]);
        assert_eq!(kept(&t, key).wins, [1, 1]);
    }

    #[test]
    fn a_character_changed_between_the_games_of_a_session_is_the_next_games() {
        let mut t = T::new();
        let key = "ABCDEF/1/5";
        keep(&mut t, vec![spec(key, [&[1], &[2]], false, [0, 0])]);
        let code = kept(&t, key).code;
        join(&mut t, 1, &code);
        join(&mut t, 2, &code);
        assert!(t.book.tournament_games().is_empty());
        play(&mut t, &code, 111);
        let playing = t.book.tournament_games();
        assert_eq!(playing.iter().map(|(c, _)| c).collect::<Vec<_>>(), [&code]);
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        // Game 2 is streamed with another character of player 2's; player 1's is not known.
        t.book.game_characters(&code, &HashMap::from([(uid(2), 0x2C)]));
        t.req(1, RoomRequest::Result { game: 2, winner_side: 1, stage: 0x2E });
        t.req(2, RoomRequest::Result { game: 2, winner_side: 1, stage: 0x2E });
        let games = kept(&t, key).games;
        let characters: Vec<_> = games.into_iter().map(|g| g.characters).collect();
        assert_eq!(characters, [[vec![1], vec![2]], [vec![1], vec![0x2C]]]);
    }

    #[test]
    fn a_hold_between_the_games_of_a_session_or_at_a_start_stops_the_next_game() {
        let mut t = T::new();
        let key = "ABCDEF/1/6";
        keep(&mut t, vec![spec(key, [&[1], &[2]], false, [0, 0])]);
        let code = kept(&t, key).code;
        join(&mut t, 1, &code);
        join(&mut t, 2, &code);
        // A hold while the start connects calls the start off.
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).is_some());
        let out = keep(&mut t, vec![spec(key, [&[1], &[2]], true, [0, 0])]);
        assert!(msgs(&out, 1).iter().any(|m| m["op"] == rooms::ROOM_START && m["error"] == msg::WAIT_FOR_STREAM));
        assert_eq!(last_state(&out, 1)["status"], "waiting");
        assert_eq!(last_state(&out, 1)["statusText"], msg::WAIT_FOR_STREAM);
        // Released, game 1 is played in the session and counted.
        keep(&mut t, vec![spec(key, [&[1], &[2]], false, [0, 0])]);
        play(&mut t, &code, 111);
        t.req(1, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        t.req(2, RoomRequest::Result { game: 1, winner_side: 0, stage: 0x21 });
        let one = |held: bool| rooms::TournamentRoomSpec {
            counted: Some(1),
            last_winner: Some(0),
            won_on: [Some(0x21), None],
            ..spec(key, [&[1], &[2]], held, [1, 0])
        };
        // Held for the stream before game 2: the session would start it by itself, so it ends.
        let s = last_state(&keep(&mut t, vec![one(true)]), 1);
        assert!(s.get("set").is_none(), "{s}");
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        let out = t.req(2, RoomRequest::Back { pickers: None, wins: None });
        assert_eq!(last_state(&out, 1)["statusText"], msg::WAIT_FOR_STREAM);
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).is_none());
        // Released: game 2 from 1-0, side 1 the last winner.
        let out = keep(&mut t, vec![one(false)]);
        assert!(start_of(&out, 1).is_some());
        let done = tickets(&mut t, &code, &[1, 2]);
        let set = done.matched[0].1.set.clone().expect("the set ticket");
        assert_eq!((set.game, set.wins, set.last_winner, set.last_win_stage[0]), (2, [1, 0], 0, 0x21));
        // A dispute held at the start says so.
        t.req(1, RoomRequest::Result { game: 2, winner_side: rooms::SIDE_VOID, stage: 0x02 });
        t.req(2, RoomRequest::Result { game: 2, winner_side: rooms::SIDE_VOID, stage: 0x02 });
        t.req(1, RoomRequest::Back { pickers: None, wins: None });
        t.req(2, RoomRequest::Back { pickers: None, wins: None });
        let out = ready_all(&mut t, &[1, 2]);
        assert!(start_of(&out, 1).is_some());
        let disputed = rooms::TournamentRoomSpec { disputed: true, ..one(true) };
        let out = keep(&mut t, vec![disputed]);
        assert!(msgs(&out, 2).iter().any(|m| m["op"] == rooms::ROOM_START && m["error"] == msg::SET_TO_DECIDES));
    }

    #[test]
    fn a_tournament_sets_room_with_players_is_put_back_after_a_restart() {
        let mut t = T::new();
        let key = "ABCDEF/1/0";
        keep(&mut t, vec![spec(key, [&[1], &[2]], false, [0, 0]), spec("ABCDEF/1/1", [&[3], &[4]], false, [0, 0])]);
        let code = kept(&t, key).code;
        join(&mut t, 1, &code);
        // The room with a player is put back as the set's; the empty one is made again when the
        // tournament asks.
        let mut book = restart(&t);
        assert_eq!(book.room_count(), 1);
        let back = book.tournament_status(t.now);
        assert_eq!((back.len(), back[0].key.as_str(), back[0].code.as_str()), (1, key, code.as_str()));
        let mut out = vec![];
        book.reconcile_tournaments(
            t.now,
            vec![spec(key, [&[1], &[2]], false, [0, 0]), spec("ABCDEF/1/1", [&[3], &[4]], false, [0, 0])],
            &mut out,
        );
        assert_eq!(book.room_count(), 2);
        assert_eq!(msgs(&rejoin(&mut book, t.now, 9, 3, &code), 9)[0]["error"], msg::ROOM_NOT_FOUND);
        assert_eq!(last_state(&rejoin(&mut book, t.now, 7, 1, &code), 7)["kind"], "tournament");

        // The tournament's list reaches the next mm before its saved rooms do: the set has a new,
        // empty room for a moment, and then the one its player is in again, alone.
        let saved: Value = serde_json::from_str(&t.book.save().to_string()).unwrap();
        let mut book = RoomBook::new(RoomsConfig::default());
        let mut out = vec![];
        book.reconcile_tournaments(t.now, vec![spec(key, [&[1], &[2]], false, [0, 0])], &mut out);
        assert_ne!(book.tournament_status(t.now)[0].code, code);
        book.restore(t.now, saved.clone());
        let rooms = book.tournament_status(t.now);
        assert_eq!((rooms.len(), rooms[0].code.as_str(), book.room_count()), (1, code.as_str(), 1));
        // The same when the new one has the code of the old one: the set's room is the one with
        // its player.
        let mut book = RoomBook::new(RoomsConfig::default());
        let known = rooms::TournamentRoomSpec { code: Some(code.clone()), ..spec(key, [&[1], &[2]], false, [0, 0]) };
        book.reconcile_tournaments(t.now, vec![known.clone()], &mut out);
        assert_eq!(book.tournament_status(t.now)[0].code, code);
        book.restore(t.now, saved.clone());
        assert_eq!((book.tournament_status(t.now).len(), book.room_count()), (1, 1));
        assert_eq!(last_state(&rejoin(&mut book, t.now, 7, 1, &code), 7)["you"], 1);
        // A game that was back before the tournament's list waits for it, and one whose code no
        // room has is told so soon after.
        let mut book = RoomBook::new(RoomsConfig { settle: Duration::from_secs(3), ..Default::default() });
        assert!(msgs(&rejoin(&mut book, t.now, 7, 1, &code), 7).is_empty());
        assert!(msgs(&rejoin(&mut book, t.now, 9, 3, "ZZZZ"), 9).is_empty());
        let mut out = vec![];
        book.reconcile_tournaments(t.now + Duration::from_secs(1), vec![known.clone()], &mut out);
        assert_eq!(last_state(&out, 7)["you"], 1);
        assert!(msgs(&out, 9).is_empty());
        let mut out = vec![];
        book.tick(t.now + Duration::from_secs(4), &mut out);
        assert_eq!(msgs(&out, 9)[0]["error"], msg::ROOM_NOT_FOUND);
        // mm crashed, and nothing was saved: the room is made again with its code and the
        // tournament's score, and the games that join it again are in it.
        let mut book = RoomBook::new(RoomsConfig::default());
        let known = rooms::TournamentRoomSpec { score: [1, 0], counted: Some(1), ..known };
        book.reconcile_tournaments(t.now, vec![known], &mut out);
        let s = last_state(&rejoin(&mut book, t.now, 7, 1, &code), 7);
        assert_eq!((s["you"].as_u64(), s["slots"][0]["player"]["wins"].as_u64()), (Some(1), Some(1)));
        // Their games played on meanwhile: that game counts once both have reported it.
        rejoin(&mut book, t.now, 8, 2, &code);
        let result = |book: &mut RoomBook, conn: ConnId, n: u8, game: u32, winner_side: u8| {
            let mut out = vec![];
            let req = RoomRequest::Result { game, winner_side, stage: 0x2E };
            book.request(t.now, conn, &info(n), req, &mut out);
            out
        };
        assert_eq!(msgs(&result(&mut book, 7, 1, 3, 1), 7)[0]["error"], msg::NO_SET_GAME, "game 2 is being played");
        assert!(msgs(&result(&mut book, 7, 1, 2, 1), 7).iter().all(|m| m["error"].is_null()));
        assert_eq!(book.tournament_status(t.now)[0].games.len(), 0, "one report");
        let s = last_state(&result(&mut book, 8, 2, 2, 1), 7);
        assert_eq!((s["set"]["score"].clone(), s["set"]["game"].as_u64()), (serde_json::json!([1, 1]), Some(3)));
        let room = book.tournament_status(t.now).remove(0);
        assert_eq!((room.wins, room.games.len(), room.games[0].winner), ([1, 1], 1, 1));
        // Unless someone is in the new one already: that one stays the set's, and nothing starts
        // in the room put back.
        let mut book = RoomBook::new(RoomsConfig::default());
        book.reconcile_tournaments(t.now, vec![spec(key, [&[1], &[2]], false, [0, 0])], &mut out);
        let new = book.tournament_status(t.now)[0].code.clone();
        rejoin(&mut book, t.now, 8, 2, &new);
        book.restore(t.now, saved);
        let rooms = book.tournament_status(t.now);
        assert_eq!((rooms.len(), rooms[0].code.as_str(), book.room_count()), (1, new.as_str(), 2));
        assert_eq!(last_state(&rejoin(&mut book, t.now, 7, 1, &code), 7)["statusText"], msg::SET_OVER);
    }
}
