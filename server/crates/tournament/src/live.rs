//! A set being played: who we are waiting for, since when, and what happens when they are not
//! there (`docs/design/tournaments.md` §4).
//!
//! The rule is one clock per thing we need from a player. A player **owes** an [`Owed::Answer`]
//! from the moment the set is called (they press Play), then an [`Owed::Ready`] for each game (they
//! lock in on the room's CSS). The clock for what they owe starts when we ask, and **anything the
//! player does proves they are there** and starts a new clock: for the next thing, or for the same
//! one when they are in the room and busy without locking in ([`LiveSet::seen`]). While a set is held
//! (for the stream, or by staff) no clock runs, and the release asks everyone again: being there
//! before a hold says nothing about being there after it. During a game nobody owes anything.
//!
//! A player whose clock ran out is **absent**. What that does is the tournament's choice
//! ([`Absence::forfeits`]): staff are told and decide, or the absent player forfeits the set by
//! itself.
//!
//! A game one player reported has a second, short clock (§4.2, [`LiveSet::with_confirm`]): it
//! counts by itself when the other player does not answer in that time.
//!
//! No clock of its own: every call takes the time (seconds), so tests run on a made-up one.

use serde::{Deserialize, Serialize};

use crate::bracket::{How, SetResult};

/// Seconds, from any fixed point.
pub type Time = u64;

/// The tournament's setting for players who are not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Absence {
    /// How long a player has for each thing they owe.
    pub seconds: u32,
    /// false: an absent player is shown to staff, who decide. true: they forfeit the set, and two
    /// players both absent both forfeit it.
    pub forfeits: bool,
}

impl Default for Absence {
    fn default() -> Absence {
        Absence { seconds: 300, forfeits: false }
    }
}

/// What we wait for from a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Owed {
    /// To say they are here: Play, which brings them to the set's room. Owed after the call, and
    /// again after leaving the room or dropping.
    Answer,
    /// To lock in for the next game.
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// Before a game: waiting for both players to be ready.
    Setup,
    Playing,
    Over,
}

/// What an event made happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Both players are ready: the room starts this game (1, 2, ...).
    Start(u8),
    /// The set has its result.
    Over(SetResult),
}

/// What the clocks say should happen by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// The slot that forfeits the set (only with [`Absence::forfeits`]).
    Forfeit(usize),
    /// Neither player came: both forfeit the set (only with [`Absence::forfeits`]). A set needs a
    /// winner for the bracket to go on, so one of them goes on by a coin's toss
    /// ([`LiveSet::forfeit_both`]).
    BothForfeit,
    /// A player reported a game and their opponent did not answer in the confirm time: it counts
    /// ([`LiveSet::accept`]).
    Accept,
}

/// One player's side of [`LiveSet::watch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub owed: Option<Owed>,
    /// When their clock runs out. None: they owe nothing, or the set is held.
    pub deadline: Option<Time>,
    /// Their clock ran out.
    pub absent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub players: [Waiting; 2],
    pub verdict: Option<Verdict>,
    /// The game failed to start twice or more: the players cannot connect to each other. Nobody
    /// is absent; staff decide.
    pub cannot_connect: bool,
    /// Per player, the slot they say won the game the room did not count ([`LiveSet::claim`]).
    pub claims: [Option<u8>; 2],
    /// The two say different things: the set waits for staff.
    pub disputed: bool,
    /// When the reported game counts by itself. None: nothing was reported, the tournament has no
    /// confirm time, or the set is held or disputed.
    pub confirm_by: Option<Time>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    #[error("a set is best of 1, 3, 5, 7 or 9")]
    BestOf,
    #[error("the slot is 0 or 1")]
    BadSlot,
    #[error("the set is over")]
    Over,
    #[error("the set is held")]
    Held,
    #[error("a game is being played")]
    Playing,
    #[error("no game is being played")]
    NotPlaying,
    #[error("a set of that length has no such score")]
    BadScore,
    #[error("the players disagree about a game: staff decide it first")]
    Disputed,
    #[error("nothing was reported")]
    NoClaim,
    #[error("the set's room counts its games")]
    Counted,
    #[error("the game was not played yet")]
    NotPlayed,
}

/// Who says a game was won.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameBy {
    /// The set's room: it was played there to its end, or a player left it.
    Room,
    /// The players: a game that was quit, which they reported ([`LiveSet::claim`]).
    Players,
    Staff,
}

/// One game of a set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    /// The slot that won it.
    pub winner: u8,
    /// Its stage, when the room played it (or it was quit there and then reported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<u16>,
    /// Each slot's characters, when the room played it (a doubles side: both of its players').
    #[serde(default, skip_serializing_if = "no_characters")]
    pub characters: [Vec<u8>; 2],
    pub by: GameBy,
}

fn no_characters(characters: &[Vec<u8>; 2]) -> bool {
    characters.iter().all(Vec::is_empty)
}

impl Game {
    /// A game known only by who won it.
    pub fn won(winner: u8, by: GameBy) -> Game {
        Game { winner, stage: None, characters: Default::default(), by }
    }
}

/// A set's room as matchmaking has it at one moment, by the set's slots ([`LiveSet::observe`]).
/// At most one of `waiting`, `starting` and `playing` is true; none while its players are on
/// their way back from a game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomView {
    /// The slot's players are all in the room.
    pub here: [bool; 2],
    /// They are all locked in.
    pub ready: [bool; 2],
    /// When one of them who is not locked in last did something in the room.
    pub active: [Option<Time>; 2],
    /// The room is on its character select.
    pub waiting: bool,
    /// A game is starting: the players' games are connecting.
    pub starting: bool,
    /// A game is being played.
    pub playing: bool,
    /// The games the room has counted since it was made, in order.
    pub games: Vec<Game>,
    /// The stage of the game that was last quit in the room, while no game was counted since.
    pub quit_stage: Option<u16>,
    /// The room's code.
    pub code: Option<String>,
}

/// A sign of life restarts a player's clock when it is at least this much newer than the clock,
/// so a set whose room is looked at every second does not change every second.
const SEEN_STEP: Time = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Seat {
    owed: Option<Owed>,
    /// When the clock for `owed` started. None while the set is held.
    since: Option<Time>,
}

const NOBODY: Seat = Seat { owed: None, since: None };

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSet {
    best_of: u8,
    score: [u8; 2],
    phase: Phase,
    held: bool,
    seats: [Seat; 2],
    /// Starts that failed since the last game that did start.
    failed_starts: u8,
    result: Option<SetResult>,
    /// Per player, the slot they say won the game being set up, which the room did not count.
    #[serde(default)]
    claims: [Option<u8>; 2],
    /// When the report that stands was made.
    #[serde(default)]
    claimed_at: Option<Time>,
    /// The players disagree about a game: the set is held until staff decide.
    #[serde(default)]
    disputed: bool,
    /// The dispute is what holds the set (it was not held before): staff's decision releases it.
    #[serde(default)]
    dispute_hold: bool,
    /// The confirm time, seconds; 0: none (a reported game waits for its answer).
    #[serde(default)]
    confirm: u32,
    /// The set's room as it was last looked at ([`LiveSet::observe`]): who was in it, the games
    /// it had counted, and whether the game being played was seen in the match (not only starting).
    #[serde(default)]
    in_room: [bool; 2],
    /// Staff stopped the set's absence clocks: its players take as long as they need.
    #[serde(default)]
    untimed: bool,
    /// Nothing counts this set's games (an Other Games event: its room is a whole machine that
    /// the server sees nothing of). Being in the room is all that is asked of a player, and a
    /// player reports the set's score ([`LiveSet::report_by`]).
    #[serde(default)]
    manual: bool,
    /// How many games its room had counted at the last look. None until the first look: what
    /// it counted before then is not this call's.
    #[serde(default)]
    room_games: Option<u32>,
    /// The code of its room at the last look: a room made again takes it ([`LiveSet::room_code`]).
    #[serde(default)]
    room_code: Option<String>,
    /// The games in order, as far back as their order is known: all of them while the room
    /// counted them or they came one at a time; only the ones since, after staff entered a score
    /// that does not say in what order it came about.
    #[serde(default)]
    games: Vec<Game>,
    /// The stage of the game last quit in the room: the stage of that game if it is reported.
    #[serde(default)]
    quit_stage: Option<u16>,
    #[serde(default)]
    in_game: bool,
    /// Its players' games are still connected between two games ([`LiveSet::observe`]).
    #[serde(default)]
    between: bool,
    /// The game being set up was played before, in a match that did not count (it was quit, or
    /// its players' games disagree about it): its players can say who won it
    /// ([`LiveSet::reportable`]). Of a set nothing counts: both players were in its room.
    #[serde(default)]
    played: bool,
    /// When its players were last asked to play it ([`LiveSet::called_at`]).
    #[serde(default)]
    called_at: Time,
}

impl LiveSet {
    /// The set is called: both players owe an answer from `now`. `held`: called into a hold (a set
    /// marked for the stream before its players were known), so no clock runs until the release.
    pub fn call(best_of: u8, now: Time, held: bool) -> Result<LiveSet, LiveError> {
        if best_of % 2 == 0 || best_of > 9 {
            return Err(LiveError::BestOf);
        }
        let seat = Seat { owed: Some(Owed::Answer), since: (!held).then_some(now) };
        Ok(LiveSet {
            best_of,
            score: [0, 0],
            phase: Phase::Setup,
            held,
            seats: [seat; 2],
            failed_starts: 0,
            result: None,
            claims: [None, None],
            claimed_at: None,
            disputed: false,
            dispute_hold: false,
            confirm: 0,
            in_room: [false; 2],
            untimed: false,
            manual: false,
            room_games: None,
            room_code: None,
            games: Vec::new(),
            quit_stage: None,
            in_game: false,
            between: false,
            played: false,
            called_at: now,
        })
    }

    /// When its players were last asked to play it: the call, staff calling it again, the end of a
    /// hold or a dispute. Every one of these is later than the one before, so a launcher that has
    /// told its player of one knows a new one from it.
    pub fn called_at(&self) -> Time {
        self.called_at
    }

    fn asked_again(&mut self, now: Time) {
        self.called_at = now.max(self.called_at + 1);
    }

    /// A set nothing counts the games of ([`LiveSet::manual`]).
    pub fn with_manual(mut self, manual: bool) -> LiveSet {
        self.manual = manual;
        self
    }

    /// Whether nothing counts this set's games: its players report it.
    pub fn manual(&self) -> bool {
        self.manual
    }

    /// The code its room had when it was last looked at: when that room is gone (matchmaking
    /// crashed), the one made in its place takes it, so its players' games find it by themselves.
    pub fn room_code(&self) -> Option<&str> {
        self.room_code.as_deref()
    }

    /// Whether its players can report now ([`LiveSet::claim`], [`LiveSet::report_by`]): only what
    /// was played. What was played elsewhere is for staff, who set the score. A report that stands
    /// can be answered whatever became of the room since.
    pub fn reportable(&self) -> bool {
        (self.played || self.claims != [None, None])
            && (self.phase == Phase::Setup || (self.manual && self.phase == Phase::Playing))
    }

    /// A player of a set nothing counts says how it ended: `score` is the games each slot won, a
    /// whole set. It is the result at once, as on start.gg; the other player objects to a wrong
    /// one ([`crate::Run::object`]), and staff correct it.
    pub fn report_by(&mut self, slot: usize, score: [u8; 2]) -> Result<SetResult, LiveError> {
        self.open(slot)?;
        if !self.manual {
            return Err(LiveError::Counted);
        }
        if !self.played {
            return Err(LiveError::NotPlayed);
        }
        let wins = self.best_of / 2 + 1;
        let winner = match score {
            [a, b] if a == wins && b < wins => 0,
            [a, b] if b == wins && a < wins => 1,
            _ => return Err(LiveError::BadScore),
        };
        self.score = score;
        self.games.clear();
        Ok(self.end(SetResult { winner, score, how: How::Played }))
    }

    /// With the tournament's confirm time (seconds; 0 for none).
    pub fn with_confirm(mut self, seconds: u32) -> LiveSet {
        self.confirm = seconds;
        self
    }

    pub fn best_of(&self) -> u8 {
        self.best_of
    }

    pub fn score(&self) -> [u8; 2] {
        self.score
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// The players disagree about a game: the set waits for staff.
    pub fn disputed(&self) -> bool {
        self.disputed
    }

    /// The game being set up or played: 1, 2, ...
    pub fn game(&self) -> u8 {
        self.score[0] + self.score[1] + 1
    }

    pub fn result(&self) -> Option<SetResult> {
        self.result
    }

    /// How many of its room's games this set has seen counted ([`RoomView::games`] at the last
    /// look); none before the first look.
    pub fn room_games(&self) -> Option<u32> {
        self.room_games
    }

    /// The games in order, as far back as the order is known ([`LiveSet::order_known`]: all of
    /// them).
    pub fn games(&self) -> &[Game] {
        &self.games
    }

    /// Every game of the score is known in order.
    pub fn order_known(&self) -> bool {
        self.games.len() == (self.score[0] + self.score[1]) as usize
    }

    /// The slot that won the last game, when that is known: the next game's bans and pick are the
    /// winner's and the loser's. None before game 1, and when staff entered a score without its
    /// order: the next game is then struck from the start, as game 1 is.
    pub fn last_winner(&self) -> Option<u8> {
        self.games.last().map(|game| game.winner)
    }

    /// The stage each slot last won on, where known (for "no stage you won on").
    pub fn won_on(&self) -> [Option<u16>; 2] {
        [0, 1].map(|slot| self.games.iter().rev().find(|game| game.winner == slot).and_then(|game| game.stage))
    }

    pub fn owed(&self, slot: usize) -> Option<Owed> {
        self.seats.get(slot).and_then(|seat| seat.owed)
    }

    fn open(&self, slot: usize) -> Result<(), LiveError> {
        if slot > 1 {
            Err(LiveError::BadSlot)
        } else if self.phase == Phase::Over {
            Err(LiveError::Over)
        } else {
            Ok(())
        }
    }

    /// A clock starting at `now`, or none while held.
    fn clock(&self, now: Time) -> Option<Time> {
        (!self.held).then_some(now)
    }

    /// Brings the set in line with its room. Looking is all it takes: nothing has to be told as
    /// it happens, so a look that was missed (or everything while the server was down) is made up
    /// by the next one.
    ///
    /// - A game the room counted since the last look counts, whether its start was seen or not.
    ///   What it had counted at the first look is not this call's (the set was called again).
    /// - A player who came into the room answered; one who went out left.
    /// - The room starting or playing a game is the game being played; back on its character
    ///   select without having counted it, the game did not happen (quit, or its start failed).
    ///   A set's games are one session of its players' games: between two of them the room is
    ///   neither playing nor waiting. It can't see then which of the two is waited for, so both
    ///   clocks run and nobody forfeits by theirs.
    /// - On the character select, a locked-in player owes nothing, one who took it back owes it
    ///   again, and anything they did there restarts their clock.
    pub fn observe(&mut self, view: &RoomView, now: Time) -> Result<Step, LiveError> {
        if self.phase == Phase::Over {
            return Ok(Step::Nothing);
        }
        if self.manual {
            // Only who is in the room: in it is the answer and all that is owed, out of it owes
            // the answer again. With both in, it is being played, for all anyone can tell.
            for slot in 0..2 {
                if view.here[slot] && self.seats[slot].owed.is_some() {
                    self.seats[slot] = NOBODY;
                } else if !view.here[slot] && self.in_room[slot] {
                    self.left(slot, now)?;
                }
            }
            self.in_room = view.here;
            let both = self.seats.iter().all(|seat| seat.owed.is_none());
            let step = if both && self.phase == Phase::Setup { Step::Start(self.game()) } else { Step::Nothing };
            self.phase = if both { Phase::Playing } else { Phase::Setup };
            self.played |= both;
            return Ok(step);
        }
        if view.code.is_some() {
            self.room_code.clone_from(&view.code);
        }
        let counted = view.games.len() as u32;
        // Fewer than at the last look: another room (matchmaking started again), whose count
        // starts over; nothing was played in between.
        let seen = self.room_games.unwrap_or(counted).min(counted);
        self.room_games = Some(counted);
        self.quit_stage = view.quit_stage;
        for game in &view.games[seen as usize..] {
            if self.phase == Phase::Setup {
                self.drop_claims();
                self.phase = Phase::Playing;
            }
            self.in_game = false;
            if let Step::Over(result) = self.count(game.clone(), now)? {
                return Ok(Step::Over(result));
            }
        }
        for slot in 0..2 {
            if view.here[slot] && self.seats[slot].owed == Some(Owed::Answer) {
                self.answer(slot, now)?;
            } else if !view.here[slot] && self.in_room[slot] {
                self.left(slot, now)?;
            }
        }
        self.in_room = view.here;
        let mut step = Step::Nothing;
        match (self.phase, view.starting || view.playing) {
            (Phase::Setup, true) => {
                self.drop_claims();
                self.seats = [NOBODY; 2];
                self.phase = Phase::Playing;
                self.in_game = view.playing;
                step = Step::Start(self.game());
            }
            (Phase::Playing, true) => self.in_game |= view.playing,
            // (Quit, and its players are still connected to each other: they set it up again there.)
            (Phase::Playing, false) if view.waiting || view.quit_stage.is_some() => {
                if std::mem::take(&mut self.in_game) || !view.waiting {
                    self.game_void(now)?;
                } else {
                    self.start_failed(now)?;
                }
            }
            _ => {}
        }
        if self.phase == Phase::Setup {
            // (Not a game that never came to its match: a start that failed, strikes given up.)
            self.played = view.quit_stage.is_some();
        }
        self.between = self.phase == Phase::Setup && !view.waiting && view.here == [true; 2];
        if self.phase == Phase::Setup && view.waiting {
            for slot in 0..2 {
                let seat = self.seats[slot];
                match (seat.owed, view.here[slot], view.ready[slot]) {
                    (Some(Owed::Ready), true, true) => self.seats[slot] = NOBODY,
                    (None, true, false) => self.unready(slot, now)?,
                    (Some(Owed::Ready), true, false) => {
                        let newer = view.active[slot].zip(seat.since).filter(|(at, since)| *at >= since + SEEN_STEP);
                        if let Some((at, _)) = newer {
                            self.seats[slot].since = Some(at.min(now));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(step)
    }

    /// The player pressed Play (or came back to the room): they owe being ready, on a new clock.
    pub fn answer(&mut self, slot: usize, now: Time) -> Result<(), LiveError> {
        self.open(slot)?;
        if self.seats[slot].owed == Some(Owed::Answer) {
            // Back during a game they dropped from: nothing is owed until it ends.
            let owed = (self.phase == Phase::Setup).then_some(Owed::Ready);
            self.seats[slot] = Seat { owed, since: owed.and(self.clock(now)) };
        }
        Ok(())
    }

    /// The player did something in the room without locking in (put their coin down, changed
    /// character): they are there, so the clock for their ready starts over. Nothing for a player
    /// who has not answered: one press of Play is all that asks of them.
    pub fn seen(&mut self, slot: usize, now: Time) -> Result<(), LiveError> {
        self.open(slot)?;
        if self.seats[slot].owed == Some(Owed::Ready) {
            self.seats[slot].since = self.clock(now);
        }
        Ok(())
    }

    /// The player locked in. Counts as an answer too. With both ready the game starts. In a hold
    /// nothing starts: it only counts as the answer, and is the error.
    pub fn ready(&mut self, slot: usize, now: Time) -> Result<Step, LiveError> {
        self.open(slot)?;
        if self.phase == Phase::Playing {
            return Err(LiveError::Playing);
        }
        if self.held {
            self.answer(slot, now)?;
            return Err(LiveError::Held);
        }
        self.seats[slot] = NOBODY;
        if self.seats.iter().all(|seat| seat.owed.is_none()) {
            // They play it instead: what one of them said about it is dropped.
            self.drop_claims();
            self.phase = Phase::Playing;
            return Ok(Step::Start(self.game()));
        }
        Ok(Step::Nothing)
    }

    /// The player took their ready back (to change character): they are there, on a new clock.
    pub fn unready(&mut self, slot: usize, now: Time) -> Result<(), LiveError> {
        self.open(slot)?;
        if self.phase == Phase::Playing {
            return Err(LiveError::Playing);
        }
        self.seats[slot] = Seat { owed: Some(Owed::Ready), since: self.clock(now) };
        Ok(())
    }

    /// The player left the room or their connection dropped: they owe an answer. Leaving is not
    /// being there, so a clock that was already running for them keeps running; otherwise theirs
    /// starts at `now`. During a game the room counts that game as their loss and says so with
    /// [`LiveSet::game_over`].
    pub fn left(&mut self, slot: usize, now: Time) -> Result<(), LiveError> {
        self.open(slot)?;
        let seat = self.seats[slot];
        let since = if seat.owed.is_some() { seat.since } else { self.clock(now) };
        self.seats[slot] = Seat { owed: Some(Owed::Answer), since };
        Ok(())
    }

    /// Both were ready and the game did not start (the players' connection to each other failed):
    /// both owe being ready again.
    pub fn start_failed(&mut self, now: Time) -> Result<(), LiveError> {
        self.back_to_setup(now)?;
        self.failed_starts = self.failed_starts.saturating_add(1);
        Ok(())
    }

    /// The game did not count (quit from the pause screen, or a desync): it is set up again.
    pub fn game_void(&mut self, now: Time) -> Result<(), LiveError> {
        self.back_to_setup(now)?;
        self.played = true;
        Ok(())
    }

    fn back_to_setup(&mut self, now: Time) -> Result<(), LiveError> {
        match self.phase {
            Phase::Over => return Err(LiveError::Over),
            Phase::Setup => return Err(LiveError::NotPlaying),
            Phase::Playing => {}
        }
        self.phase = Phase::Setup;
        self.drop_claims();
        self.ask_ready(now);
        Ok(())
    }

    /// Everyone still in the room owes being ready from `now`; a player who left keeps owing their
    /// answer on the clock that started when they left.
    fn ask_ready(&mut self, now: Time) {
        let clock = self.clock(now);
        for seat in &mut self.seats {
            match seat.owed {
                Some(Owed::Answer) if self.held => seat.since = None,
                Some(Owed::Answer) => seat.since = seat.since.or(clock),
                _ => *seat = Seat { owed: Some(Owed::Ready), since: clock },
            }
        }
    }

    /// A game ended with `winner` (the slot). The set is over once a player has most of its games,
    /// and its result stands at once: a player who disagrees objects to it afterwards
    /// ([`crate::Run::object`]), which tells staff and changes nothing by itself.
    pub fn game_over(&mut self, winner: usize, now: Time) -> Result<Step, LiveError> {
        self.open(winner)?;
        self.count(Game::won(winner as u8, GameBy::Room), now)
    }

    /// [`LiveSet::game_over`] with what is known of the game.
    fn count(&mut self, game: Game, now: Time) -> Result<Step, LiveError> {
        let winner = game.winner as usize;
        self.open(winner)?;
        if self.phase != Phase::Playing {
            return Err(LiveError::NotPlaying);
        }
        self.score[winner] += 1;
        self.games.push(game);
        self.quit_stage = None;
        self.played = false;
        self.failed_starts = 0;
        if self.score[winner] > self.best_of / 2 {
            return Ok(Step::Over(self.end(SetResult { winner: winner as u8, score: self.score, how: How::Played })));
        }
        self.phase = Phase::Setup;
        self.ask_ready(now);
        Ok(Step::Nothing)
    }

    fn end(&mut self, result: SetResult) -> SetResult {
        self.phase = Phase::Over;
        self.seats = [NOBODY; 2];
        self.drop_claims();
        self.disputed = false;
        self.result = Some(result);
        result
    }

    fn drop_claims(&mut self) {
        self.claims = [None, None];
        self.claimed_at = None;
    }

    /// Neither player came (a [`Verdict::BothForfeit`], or staff): both forfeit the set, and
    /// `winner` is the slot that goes on in the bracket, by a coin's toss.
    pub fn forfeit_both(&mut self, winner: usize) -> Result<SetResult, LiveError> {
        self.open(winner)?;
        Ok(self.end(SetResult { winner: winner as u8, score: self.score, how: How::BothForfeit }))
    }

    /// Ends a dispute and, when it is what held the set, lets the set go on from `now`.
    fn settle(&mut self, now: Time) {
        self.drop_claims();
        self.disputed = false;
        if std::mem::take(&mut self.dispute_hold) {
            let _ = self.release(now);
        }
    }

    /// Staff, of a dispute or a report nobody answered: the game counts for nobody and is played
    /// again.
    pub fn dismiss(&mut self, now: Time) -> Result<(), LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        self.settle(now);
        Ok(())
    }

    /// The set is lost by `loser` without being played out (staff, or a [`Verdict::Forfeit`]). The
    /// games played stay in the score.
    pub fn forfeit(&mut self, loser: usize) -> Result<SetResult, LiveError> {
        self.open(loser)?;
        Ok(self.end(SetResult { winner: 1 - loser as u8, score: self.score, how: How::Forfeit }))
    }

    /// Staff set the games each player has won, whatever the room counted (a game quit at the
    /// last stock, a result the players agree on). A score that is a whole set ends it. A game
    /// being played goes on and counts on top.
    ///
    /// The order of the games stays known when the score is one more game for a player, or takes
    /// the last games back; any other score loses it ([`LiveSet::last_winner`]), unless staff
    /// give the games in order ([`LiveSet::set_games`]).
    pub fn set_score(&mut self, score: [u8; 2], now: Time) -> Result<Step, LiveError> {
        self.rescore(score, None, GameBy::Staff, now)
    }

    /// Staff enter the set's games so far in order, each by the slot that won it (as start.gg's
    /// W / L per game).
    pub fn set_games(&mut self, winners: &[u8], now: Time) -> Result<Step, LiveError> {
        if winners.iter().any(|&winner| winner > 1) {
            return Err(LiveError::BadSlot);
        }
        let score = [0, 1].map(|slot| winners.iter().filter(|&&winner| winner == slot).count() as u8);
        // A set is over with the game that wins it: nothing is played after.
        let wins = (self.best_of / 2 + 1) as usize;
        let early = winners.iter().enumerate().any(|(at, _)| {
            at + 1 < winners.len()
                && [0, 1].iter().any(|&slot| winners[..=at].iter().filter(|&&w| w == slot).count() >= wins)
        });
        if early || winners.len() > self.best_of as usize {
            return Err(LiveError::BadScore);
        }
        self.rescore(score, Some(winners), GameBy::Staff, now)
    }

    /// Staff open the set again at `score` after it was `played` (the games of its result, in
    /// order): taking the last games back keeps what is known of the ones before.
    pub fn set_score_after(&mut self, played: Vec<Game>, score: [u8; 2], now: Time) -> Result<Step, LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        let before = (self.score, std::mem::take(&mut self.games));
        self.score = [0, 1].map(|slot| played.iter().filter(|game| game.winner == slot).count() as u8);
        self.games = played;
        let step = self.rescore(score, None, GameBy::Staff, now);
        if step.is_err() {
            (self.score, self.games) = before;
        }
        step
    }

    /// What becomes of the games' order when the score becomes `score`.
    fn retell(&mut self, score: [u8; 2], order: Option<&[u8]>, by: GameBy) {
        if let Some(order) = order {
            // What is known of the games that stay the same is kept.
            let same = if self.order_known() {
                self.games.iter().zip(order).take_while(|(game, &winner)| game.winner == winner).count()
            } else {
                0
            };
            self.games.truncate(same);
            self.games.extend(order[same..].iter().map(|&winner| Game::won(winner, by)));
            return;
        }
        let old = self.score;
        if score == old {
            return;
        }
        // One more game for a player: the game that was quit, when there is one.
        if let Some(slot) = (0..2).find(|&slot| score[slot] == old[slot] + 1 && score[1 - slot] == old[1 - slot]) {
            self.games.push(Game { stage: self.quit_stage.take(), ..Game::won(slot as u8, by) });
            return;
        }
        // The last games taken back.
        let mut left = old;
        for taken in 1..=self.games.len() {
            let winner = self.games[self.games.len() - taken].winner as usize;
            if left[winner] == 0 {
                break;
            }
            left[winner] -= 1;
            if left == score {
                self.games.truncate(self.games.len() - taken);
                return;
            }
        }
        // Anything else does not say in what order it came about.
        self.games.clear();
    }

    fn rescore(&mut self, score: [u8; 2], order: Option<&[u8]>, by: GameBy, now: Time) -> Result<Step, LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        let wins = self.best_of / 2 + 1;
        if score[0] > wins || score[1] > wins || score == [wins, wins] {
            return Err(LiveError::BadScore);
        }
        // The count is settled: whatever the players said about it is done with.
        self.settle(now);
        self.retell(score, order, by);
        self.score = score;
        self.played &= self.manual;
        if let Some(winner) = score.iter().position(|&games| games == wins) {
            return Ok(Step::Over(self.end(SetResult { winner: winner as u8, score, how: How::Played })));
        }
        if self.phase == Phase::Setup {
            // Another game is being set up than the one they were ready for.
            self.ask_ready(now);
        }
        Ok(Step::Nothing)
    }

    /// A player reports the game the room did not count (it was quit from the pause screen): `winner`
    /// is the slot they say won it. Only between games, and only a game that was played
    /// ([`LiveSet::reportable`]).
    ///
    /// - Saying the opponent won it needs nobody's agreement (a player can always give a game
    ///   away): the game counts at once. That is also how a player agrees with their opponent's
    ///   report.
    /// - Saying they won it themselves waits for the opponent: for the confirm time, after which
    ///   it counts ([`Verdict::Accept`]), or for as long as it takes without one. If the opponent
    ///   says the same of themselves, the two disagree: the set is held, no clock runs, and staff
    ///   decide ([`LiveSet::set_score`] or [`LiveSet::dismiss`]).
    pub fn claim(&mut self, slot: usize, winner: usize, now: Time) -> Result<Step, LiveError> {
        self.open(slot)?;
        if winner > 1 {
            return Err(LiveError::BadSlot);
        }
        if self.phase == Phase::Playing {
            return Err(LiveError::Playing);
        }
        if !self.reportable() {
            return Err(LiveError::NotPlayed);
        }
        if winner != slot {
            let mut score = self.score;
            score[winner] += 1;
            return self.rescore(score, None, GameBy::Players, now);
        }
        // Saying so is being there.
        self.answer(slot, now)?;
        self.seen(slot, now)?;
        self.claims[slot] = Some(winner as u8);
        if self.claims[1 - slot] == Some(1 - slot as u8) {
            if !self.disputed {
                let held = self.held;
                self.hold()?;
                self.disputed = true;
                self.dispute_hold = !held;
            }
        } else {
            self.claimed_at.get_or_insert(now);
        }
        Ok(Step::Nothing)
    }

    /// The player in `slot` gives their opponent a game ([`LiveSet::claim`] for the opponent).
    pub fn concede(&mut self, slot: usize, now: Time) -> Result<Step, LiveError> {
        self.open(slot)?;
        self.claim(slot, 1 - slot, now)
    }

    /// The reported game counts: its report went unanswered for the confirm time (a
    /// [`Verdict::Accept`]).
    pub fn accept(&mut self, now: Time) -> Result<Step, LiveError> {
        match self.phase {
            Phase::Setup => {}
            Phase::Playing => return Err(LiveError::Playing),
            Phase::Over => return Err(LiveError::Over),
        }
        let winner = match self.claims {
            [Some(0), None] => 0,
            [None, Some(1)] => 1,
            _ => return Err(LiveError::NoClaim),
        };
        let mut score = self.score;
        score[winner] += 1;
        self.rescore(score, None, GameBy::Players, now)
    }

    /// Staff hold the set: every clock stops and no game starts. A game being played goes on; the
    /// hold is there when it ends.
    pub fn hold(&mut self) -> Result<(), LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        self.held = true;
        // Staff's own hold outlasts a dispute's.
        self.dispute_hold = false;
        for seat in &mut self.seats {
            seat.since = None;
        }
        Ok(())
    }

    /// The hold ends: every player is asked again from `now`. A player who was ready owes it again.
    /// A report that waited for its answer waits from `now` too.
    pub fn release(&mut self, now: Time) -> Result<(), LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        if self.disputed {
            return Err(LiveError::Disputed);
        }
        self.held = false;
        if self.phase == Phase::Setup {
            for seat in &mut self.seats {
                *seat = Seat { owed: seat.owed.or(Some(Owed::Ready)), since: Some(now) };
            }
            self.claimed_at = self.claimed_at.map(|_| now);
            self.asked_again(now);
        }
        Ok(())
    }

    /// Staff stop the set's absence clocks: nobody in it is absent however long they take, in
    /// this game and the ones after, until staff start them again. Unlike a hold, games start as
    /// usual. A reported game still counts after its confirm time.
    pub fn stop_clock(&mut self) -> Result<(), LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        self.untimed = true;
        Ok(())
    }

    /// Staff start the clocks again: each thing owed is owed from `now`.
    pub fn start_clock(&mut self, now: Time) -> Result<(), LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        if std::mem::take(&mut self.untimed) {
            self.restart_clocks(now);
        }
        Ok(())
    }

    /// Staff stopped the absence clocks ([`LiveSet::stop_clock`]).
    pub fn clock_stopped(&self) -> bool {
        self.untimed
    }

    /// Staff call the set again: every running clock starts over. Nobody's ready is taken back.
    pub fn call_again(&mut self, now: Time) -> Result<(), LiveError> {
        if self.phase == Phase::Over {
            return Err(LiveError::Over);
        }
        if !self.held {
            self.restart_clocks(now);
            self.asked_again(now);
        }
        Ok(())
    }

    fn restart_clocks(&mut self, now: Time) {
        if !self.held {
            for seat in &mut self.seats {
                seat.since = seat.owed.map(|_| now);
            }
        }
    }

    /// When the reported game counts by itself.
    fn confirm_by(&self) -> Option<Time> {
        // A hold stops this clock as it stops the others; a dispute has none.
        let runs = self.confirm > 0 && self.phase == Phase::Setup && !self.held && !self.disputed;
        self.claimed_at.filter(|_| runs).map(|at| at + self.confirm as Time)
    }

    /// Who is waited for at `now`, who is absent, and what should happen by itself.
    pub fn watch(&self, now: Time, absence: Absence) -> Watch {
        let limit = absence.seconds as Time;
        // During a game only its end matters: a player who dropped is dealt with after it.
        let counted = self.phase == Phase::Setup && !self.held && !self.untimed;
        let players = self.seats.map(|seat| {
            let deadline = seat.since.filter(|_| counted && seat.owed.is_some()).map(|since| since + limit);
            Waiting { owed: seat.owed, deadline, absent: deadline.is_some_and(|deadline| now >= deadline) }
        });
        let confirm_by = self.confirm_by();
        let accepted = confirm_by.filter(|&at| now >= at).map(|_| Verdict::Accept);
        // What the players said comes before who is not there: a game that counts can end the set.
        let verdict = accepted.or(match (absence.forfeits && !self.between, players[0].absent, players[1].absent) {
            (false, _, _) | (true, false, false) => None,
            (true, true, false) => Some(Verdict::Forfeit(0)),
            (true, false, true) => Some(Verdict::Forfeit(1)),
            (true, true, true) => Some(Verdict::BothForfeit),
        });
        Watch {
            players,
            verdict,
            cannot_connect: self.phase != Phase::Over && self.failed_starts >= 2,
            claims: self.claims,
            disputed: self.disputed,
            confirm_by,
        }
    }

    /// The next moment [`LiveSet::watch`] changes by itself, for the caller's timer.
    pub fn next_change(&self, now: Time, absence: Absence) -> Option<Time> {
        let watch = self.watch(now, absence);
        let deadlines = watch.players.map(|p| p.deadline);
        deadlines.into_iter().chain([watch.confirm_by]).flatten().filter(|&at| at > now).min()
    }
}
