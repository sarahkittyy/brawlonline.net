//! Ranked: the Elo rating and how a ranked set is decided from the two clients' reports.
//!
//! **Rating.** Standard Elo on Slippi's scale: the expected score is
//! `1 / (1 + 10^((opponent - own) / 400))` and the new rating is `own + K * (score - expected)`,
//! with `score` 1 for a set win and 0 for a loss, moved at least [`MIN_CHANGE`] either way so
//! every set counts. One update per set, as Slippi updates once per
//! set (`ratingUpdateCount` counts sets). Each player uses their own K, as in FIDE's Elo, so a
//! new player's big swings do not move their established opponent by the same amount.
//!
//! K starts high and falls linearly to [`K_MIN`] over the first [`PROVISIONAL_SETS`] sets' worth of
//! evidence: a new player leaves [`DEFAULT_RATING`] within a handful of sets (a player who wins their
//! first ten even sets against settled players climbs about 620 points, one who loses them all drops
//! as much), and after that a set moves an even pairing by ±16, as in classic Elo.
//!
//! Since 2026-12-11 the rating takes Glicko-1's two uses of uncertainty, with a player's evidence
//! (`settled`, in sets' worth) standing for Glicko's RD ([`rd_of`]):
//! - A set counts toward settling by how much it can tell ([`set_weight`]): an even one against a
//!   settled opponent counts 1, a lopsided one or one against a new player less (down to
//!   [`SET_WEIGHT_MIN`]), so a strong new player who meets weak opponents first keeps the high K
//!   until they meet their level.
//! - A result counts by how settled the opponent is ([`opponent_weight`], Glicko's `g(RD)`): a loss
//!   to a player still placing costs a settled player about 40 % less, since that player may be far
//!   better than their rating yet. Two new players' first set moves each by ±68 (±100 against a
//!   settled opponent).
//! - Time away gives uncertainty back ([`idle`], Glicko-1's `RD^2 + c^2 t`): a month away changes
//!   nothing, [`IDLE_DAYS_TO_PLACEMENT`] (90 days) brings a settled player back to K 116, as after
//!   placement, and two years to a new player's K.
//!
//! Glicko-2's third part, volatility, is left out: with one update per set it barely moves (an
//! upset 400 points up, or ten straight wins, leave it at 0.0600 of 0.0600).
//! Sets rated before 2026-12-11 keep plain Elo with every set counting 1
//! ([`StoredChange::settled_before`]).
//!
//! The numbers sit on Slippi's ranked range (design 4.2): Slippi's ratings run from a few hundred
//! to about 2,500-2,800 at the top, with the middle around 1,400 (Silver 3 / Gold 1). A rating
//! gap of 400 means 10:1 odds, so a top player 1,200 above the middle wins about 999 sets in
//! 1,000 against it, which spreads the field over the same range. New players start at the
//! middle.
//!
//! **Ranks** (docs/design/ranked-tiers.md) are shown on top of the rating: seven tiers, Bronze to
//! Legendary, each but Legendary in three divisions (3 lowest, 1 highest). A player's rank follows
//! from their sets in order ([`TierState::after_set`]): none while placing, then the division the
//! rating reaches, held until the rating falls [`DEMOTION_BUFFER`] below its floor. Placing ends
//! after [`PLACEMENT_SETS`] rated sets, so "N more" counts down by one every set.
//!
//! **Sets.** Ranked is best of three ([`WINS_NEEDED`] game wins), as on Slippi. Both clients
//! report every game; [`resolve`] turns the reports into the set's outcome. See its docs for the
//! rules (agreement, one-sided reports, abandonment, void).

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

/// The rating of a player who has not played a ranked set.
pub const DEFAULT_RATING: f64 = 1400.0;
/// K of a player's first set.
pub const K_START: f64 = 200.0;
/// K once a player has played [`PROVISIONAL_SETS`] sets.
pub const K_MIN: f64 = 32.0;
/// Sets over which K falls from [`K_START`] to [`K_MIN`].
pub const PROVISIONAL_SETS: u32 = 10;

/// Ranked sets are best of three.
pub const BEST_OF: u32 = 3;
pub const WINS_NEEDED: u32 = BEST_OF / 2 + 1;
/// Highest game index a report may name: a best of three plus room for drawn games, which are
/// replayed (a draw counts for nobody).
pub const MAX_GAME_INDEX: u32 = 9;
/// Highest game index a report of an Unranked or Direct game may name. Those matches are not
/// sets: the two players play game after game until one leaves.
pub const MAX_SESSION_GAME_INDEX: u32 = 999;

/// K for a player whose rated sets so far add up to `settled` sets' worth of evidence (each counts
/// its [`set_weight`]; see [`idle`] for time away).
pub fn k_for(settled: f64) -> f64 {
    let full = f64::from(PROVISIONAL_SETS);
    if settled >= full {
        return K_MIN;
    }
    let left = (full - settled.max(0.0)) / full;
    K_MIN + (K_START - K_MIN) * left
}

/// K under the rule before 2026-12-11, when every set counted 1: for a player who has played
/// `sets_played` rated sets before this one.
pub fn k_factor(sets_played: u32) -> f64 {
    k_for(f64::from(sets_played))
}

/// The least a set counts toward settling a player's K ([`set_weight`]), so K still reaches
/// [`K_MIN`] within `PROVISIONAL_SETS / SET_WEIGHT_MIN` sets however lopsided they are.
pub const SET_WEIGHT_MIN: f64 = 0.25;

/// Glicko's `q`, `ln 10 / 400`.
const Q: f64 = std::f64::consts::LN_10 / 400.0;
/// What one even set against a fully settled opponent adds to `1/RD^2` (Glicko-1's `1/d^2` at
/// `E = 1/2`, `g = 1`): one set's worth of evidence.
const SET_INFORMATION: f64 = Q * Q / 4.0;
/// The RD of a player with no evidence (Glicko's starting RD).
pub const RD_NEW: f64 = 350.0;
/// The lowest RD a player's evidence counts down to (Glickman's typical RD of a settled player;
/// Glicko-2's volatility and Lichess's floor of 45 keep active players about there): evidence
/// beyond it ([`SETTLED_MAX`], about 47 sets' worth) is not kept, so time away starts to tell after
/// the same weeks for a veteran as for anyone settled.
pub const RD_SETTLED: f64 = 50.0;
/// Days away after which a fully settled player is back where a new player is after placement
/// ([`PLACEMENT_SETS`] even sets: K about 116): Glicko-1's growth of RD with time,
/// `RD^2 + c^2 * days`, with `c` from this. 2026-12-11, the board card's 3 months.
pub const IDLE_DAYS_TO_PLACEMENT: f64 = 90.0;

/// The rating deviation (Glicko-1, in rating points) that `settled` sets' worth of evidence leaves
/// a new player with: `1/RD^2 = 1/350^2 + settled * SET_INFORMATION`. 0 sets 350, 1 set 247,
/// 5 sets 142, 10 sets 105, 47 sets 50.
pub fn rd_of(settled: f64) -> f64 {
    (1.0 / (1.0 / (RD_NEW * RD_NEW) + settled.max(0.0) * SET_INFORMATION)).sqrt()
}

/// The evidence an RD stands for, [`rd_of`]'s inverse (0 for an RD of 350 or more).
pub fn settled_of(rd: f64) -> f64 {
    ((1.0 / (rd * rd) - 1.0 / (RD_NEW * RD_NEW)) / SET_INFORMATION).max(0.0)
}

/// The most evidence a player keeps ([`RD_SETTLED`]).
pub fn settled_max() -> f64 {
    settled_of(RD_SETTLED)
}

/// How much `RD^2` grows per day away (Glicko-1's `c^2`), from [`IDLE_DAYS_TO_PLACEMENT`].
pub fn rd_growth_per_day() -> f64 {
    let placed = rd_of(f64::from(PLACEMENT_SETS));
    (placed * placed - RD_SETTLED * RD_SETTLED) / IDLE_DAYS_TO_PLACEMENT
}

/// A player's evidence at a set `seconds_away` after their last rated set (`None`: no set before,
/// or none whose time is known): first capped at [`settled_max`], then, after time away, lowered
/// as Glicko-1 raises RD: `RD^2 + c^2 * days`, at most [`RD_NEW`]. Away 30 days a fully settled
/// player keeps K 32, 45 days K about 38, 60 days about 75, 90 days 116 (as after placement),
/// 180 days about 163, a year about 189, two years 200 (new).
pub fn idle(settled: f64, seconds_away: Option<i64>) -> f64 {
    let kept = settled.min(settled_max());
    let Some(secs) = seconds_away.filter(|&s| s > 0) else { return kept };
    let rd = rd_of(kept);
    let grown = (rd * rd + rd_growth_per_day() * secs as f64 / 86_400.0).min(RD_NEW * RD_NEW);
    settled_of(grown.sqrt()).min(kept)
}

/// [`idle`]'s inverse: the evidence that `seconds_away` of time away lowered to `settled`. A void
/// that removes a player's latest set puts back the evidence from before that set's time away: the
/// next settle counts time away from the set before it again (at most [`settled_max`]; evidence
/// idled all the way to new does not come back exactly, but idles back to new the same).
pub fn unidle(settled: f64, seconds_away: Option<i64>) -> f64 {
    let Some(secs) = seconds_away.filter(|&s| s > 0) else { return settled };
    let rd = rd_of(settled);
    let shrunk = (rd * rd - rd_growth_per_day() * secs as f64 / 86_400.0).max(RD_SETTLED * RD_SETTLED);
    settled_of(shrunk.sqrt()).max(settled)
}

/// How much a result against an opponent with `opponent_settled` sets' worth of evidence counts:
/// Glicko's `g(RD)` of the opponent's [`rd_of`], scaled so a fully settled opponent counts 1.
/// A new opponent counts about 0.68, one after 1 set 0.80, 5 sets 0.92, 10 sets 0.96.
pub fn opponent_weight(opponent_settled: f64) -> f64 {
    let g = |rd: f64| 1.0 / (1.0 + 3.0 * Q * Q * rd * rd / (std::f64::consts::PI * std::f64::consts::PI)).sqrt();
    (g(rd_of(opponent_settled)) / g(RD_SETTLED)).min(1.0)
}

/// The expected score against an opponent of `opponent_settled` evidence: Glicko's
/// `1 / (1 + 10^(-g * (own - opponent) / 400))`, flatter the less is known of the opponent.
pub fn expected_vs(own: f64, opponent: f64, opponent_settled: f64) -> f64 {
    let g = opponent_weight(opponent_settled);
    1.0 / (1.0 + 10f64.powf(g * (opponent - own) / 400.0))
}

/// How much a set between players rated `own` and `opponent` (before it) counts toward settling
/// `own`'s K: `4 * g^2 * E * (1 - E)` ([`opponent_weight`], [`expected_vs`]), the share of an even
/// set's information (Fisher's, as Glicko's `1/d^2` measures it) that it carries, at least
/// [`SET_WEIGHT_MIN`]. Against settled opponents an even set counts 1, a 200-point gap about 0.73, a
/// 400-point gap about 0.33; an even set against a new player about 0.46.
pub fn set_weight(own: f64, opponent: f64, opponent_settled: f64) -> f64 {
    let (g, e) = (opponent_weight(opponent_settled), expected_vs(own, opponent, opponent_settled));
    (4.0 * g * g * e * (1.0 - e)).clamp(SET_WEIGHT_MIN, 1.0)
}

/// The expected score of a player rated `own` against one rated `opponent` (0..1), plain Elo.
pub fn expected(own: f64, opponent: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((opponent - own) / 400.0))
}

/// The smallest rating change a set makes: a win is worth at least this much and a loss costs at
/// least this much, even against a far weaker or far stronger opponent.
pub const MIN_CHANGE: f64 = 1.0;

/// The rating after one set: `score` 1.0 for a win, 0.0 for a loss; `settled` and
/// `opponent_settled` are both players' evidence at the set ([`idle`]). The change is
/// `K * g * (score - E)` ([`k_for`], [`opponent_weight`], [`expected_vs`]), Glicko-1's form, at
/// least [`MIN_CHANGE`] either way.
pub fn updated(own: f64, settled: f64, opponent: f64, opponent_settled: f64, score: f64) -> f64 {
    let g = opponent_weight(opponent_settled);
    let change = k_for(settled) * g * (score - expected_vs(own, opponent, opponent_settled));
    own + if score > 0.5 { change.max(MIN_CHANGE) } else { change.min(-MIN_CHANGE) }
}

/// When production started rating with [`MIN_CHANGE`] (57e90fed, accounts restarted 2026-10-16
/// 06:15:39 UTC). Sets settled before it moved by `K * (score - expected)` alone, sometimes less
/// than a point; [`rerate`] replays them that way.
pub const MIN_CHANGE_SINCE_UNIX: i64 = 1_792_131_339;

/// The rating after a set rated before 2026-12-11: plain Elo, `k_factor(sets_played) * (score -
/// expected)`, at least [`MIN_CHANGE`] either way from [`MIN_CHANGE_SINCE_UNIX`].
pub fn updated_at(own: f64, sets_played: u32, opponent: f64, score: f64, at: DateTime<Utc>) -> f64 {
    let change = k_factor(sets_played) * (score - expected(own, opponent));
    if at.timestamp() < MIN_CHANGE_SINCE_UNIX {
        return own + change;
    }
    own + if score > 0.5 { change.max(MIN_CHANGE) } else { change.min(-MIN_CHANGE) }
}

/// One stored rating change (a `rating_events` row) as [`rerate`] reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredChange {
    pub id: i64,
    pub uid: Uuid,
    pub match_id: String,
    pub opponent: Option<Uuid>,
    pub score: f64,
    pub rating_before: f64,
    pub rating_after: f64,
    pub opponent_rating: f64,
    pub k: f64,
    pub sets_before: u32,
    pub at: DateTime<Utc>,
    /// The player's [`Standing::settled`] before the set (`rating_events.settled_before`), or `None`
    /// for a set rated before 2026-12-11, when every set counted 1 and K followed `sets_before`.
    pub settled_before: Option<f64>,
}

/// What [`rerate`] computes for one rating change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecomputedChange {
    pub id: i64,
    pub rating_before: f64,
    pub rating_after: f64,
    pub opponent_rating: f64,
    pub k: f64,
    pub sets_before: u32,
    /// `None` for a set under the rule before 2026-12-11, as stored.
    pub settled_before: Option<f64>,
}

impl RecomputedChange {
    /// Whether the stored row holds these values, to [`same_value`]'s last bits.
    pub fn matches(&self, s: &StoredChange) -> bool {
        same_value(self.rating_before, s.rating_before)
            && same_value(self.rating_after, s.rating_after)
            && same_value(self.opponent_rating, s.opponent_rating)
            && same_value(self.k, s.k)
            && self.sets_before == s.sets_before
            && match (self.settled_before, s.settled_before) {
                (Some(a), Some(b)) => same_value(a, b),
                (a, b) => a == b,
            }
    }
}

/// Whether a replayed value is the stored one but for its last bits (within a billionth of it). A settle and a
/// replay of it can differ by an ulp or two: bug report #717's void (2026-12-15) was refused because one stored
/// `settled_before` was 45.23747320528387 and its replay 45.23747320528386, which changes no rating.
pub fn same_value(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

/// Re-rates the rating changes `window` (every change settled from some point on, in settle order:
/// `created_at`, then `id`) as if the changes in `removed` (those of one voided set, which must be
/// in `window`) had never been made. Elo depends on the order of sets, so every later set of the
/// voided set's players changes, and through them their opponents' later sets, and so on.
///
/// Each player starts from their first change in the window (a voided set's players from before
/// it). A player who has no change of their own in a set (the other player of an abandon before any
/// game, settled before 2026-10-23 when such a set rated only the leaver) stands at the stored opponent rating until a change of theirs is replayed. Both changes of
/// a set use the ratings from before the set, as `settle` does.
///
/// Each set is replayed under the rule it was rated by: one with a stored `settled_before` by
/// [`updated`] and [`set_weight`] with both players' evidence at the set ([`Standing::settled_at`]:
/// time away since their previous set in the window), one without by [`updated_at`] (it counts 1
/// toward settling).
///
/// Returns every change of `window` not in `removed`, in order, and each player's rating, rated-set
/// count and settled sets after the window. With `removed` empty it reproduces the stored rows
/// exactly when the history follows those rules, which callers check first.
pub fn rerate(window: &[StoredChange], removed: &[i64]) -> (Vec<RecomputedChange>, HashMap<Uuid, Standing>) {
    // A player's first set in the window starts from its stored values; its stored settled_before
    // already counts the time away before it, so the replay counts none.
    let start = |s: &StoredChange| Standing {
        rating: s.rating_before,
        sets_played: s.sets_before,
        settled: s.settled_before.unwrap_or(f64::from(s.sets_before)),
        last_set: Some(s.at),
    };
    let mut state: HashMap<Uuid, Standing> = HashMap::new();
    for s in window.iter().filter(|s| removed.contains(&s.id)) {
        state.insert(s.uid, start(s));
    }
    let mut out = Vec::with_capacity(window.len());
    let mut i = 0;
    while i < window.len() {
        let mut j = i + 1;
        while j < window.len() && window[j].match_id == window[i].match_id {
            j += 1;
        }
        let group: Vec<&StoredChange> = window[i..j].iter().filter(|s| !removed.contains(&s.id)).collect();
        for s in &group {
            state.entry(s.uid).or_insert(start(s));
        }
        let before: HashMap<Uuid, Standing> = group
            .iter()
            .flat_map(|s| [Some(s.uid), s.opponent])
            .flatten()
            .filter_map(|u| state.get(&u).map(|st| (u, *st)))
            .collect();
        for s in group {
            let me = before[&s.uid];
            let opp = s.opponent.and_then(|o| before.get(&o));
            let opponent = opp.map(|o| o.rating).unwrap_or(s.opponent_rating);
            let (after, k, settled_before, settled) = match s.settled_before {
                Some(_) => {
                    let (mine, theirs) =
                        (me.settled_at(s.at), opp.map(|o| o.settled_at(s.at)).unwrap_or(settled_max()));
                    (
                        updated(me.rating, mine, opponent, theirs, s.score),
                        k_for(mine),
                        Some(mine),
                        mine + set_weight(me.rating, opponent, theirs),
                    )
                }
                None => (
                    updated_at(me.rating, me.sets_played, opponent, s.score, s.at),
                    k_factor(me.sets_played),
                    None,
                    me.settled + 1.0,
                ),
            };
            out.push(RecomputedChange {
                id: s.id,
                rating_before: me.rating,
                rating_after: after,
                opponent_rating: opponent,
                k,
                sets_before: me.sets_played,
                settled_before,
            });
            state.insert(
                s.uid,
                Standing { rating: after, sets_played: me.sets_played + 1, settled, last_set: Some(s.at) },
            );
        }
        i = j;
    }
    (out, state)
}

/// One client's report of one game.
#[derive(Debug, Clone, PartialEq)]
pub struct GameReport {
    /// 1-based, counting drawn games.
    pub game_index: u32,
    pub reporter: Uuid,
    /// The winner's uid, or `None` for a draw.
    pub winner: Option<Uuid>,
    pub at: DateTime<Utc>,
}

/// The end reason of a set left before the stage select with no game played (not rated, and not
/// in the match history).
pub const LEFT_BEFORE_STAGE_SELECT: &str = "left before the stage select";

/// The end reason of a set whose game was aborted for its match quality ([`Leave::MatchQuality`]).
pub const MATCH_QUALITY_LOW: &str = "match quality low";

/// The end reason of a set that ended in its ping check, before any game ([`Leave::PingDeclined`]).
pub const HIGH_PING_NOT_PLAYED: &str = "not played: high ping";

/// The end reason of a set whose connection broke with nobody to blame.
pub const CONNECTION_BROKE: &str = "the connection between the players broke";

/// The end reason of a set cancelled at its [`DESYNC_LIMIT`]th desync ([`Leave::Desync`]).
pub const DESYNCED: &str = "cancelled: desynced";

/// A Ranked set is cancelled at its third desync, nobody rated (card 1012, 2026-11-29). The games
/// count them (Gprb::Session::SetDesyncLimit); a desync before that
/// plays the game again from the state both machines agreed on.
pub const DESYNC_LIMIT: u32 = 3;
/// A player whose Ranked sets were cancelled so against [`DESYNC_OPPONENTS`] different opponents
/// in [`DESYNC_WINDOW`] gets a [`DESYNC_COOLDOWN`] Ranked cooldown (`cooldowns`, reason
/// [`crate::cooldown::REASON_DESYNC`]), and their launcher asks them for a bug report ("the second
/// unique player it happens with, within maybe a 24 hour timespan, then you're given a 12 hour
/// ranked cooldown").
pub const DESYNC_OPPONENTS: i64 = 2;
pub const DESYNC_WINDOW: Duration = Duration::hours(24);
pub const DESYNC_COOLDOWN: Duration = Duration::hours(12);

/// What a game says made its match quality too low ([`LeaveReport::cause`]): where most of the
/// debt of its bad intervals came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// This PC missed its own frame schedule (it could not run the game at full speed). The only
    /// cause that blames anyone on a game's word: its own player.
    OwnPc,
    /// The other player's PC said it missed its own schedule.
    PeerPc,
    /// The link: waits for the other player's inputs, or a high round trip.
    Link,
}

impl Cause {
    pub fn parse(s: &str) -> Option<Cause> {
        match s {
            "self" => Some(Cause::OwnPc),
            "peer" => Some(Cause::PeerPc),
            "link" => Some(Cause::Link),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Cause::OwnPc => "self",
            Cause::PeerPc => "peer",
            Cause::Link => "link",
        }
    }
}

/// How a set that one player's own end ended counts against them ([`Outcome::Abandoned`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Their PC or connection made the match quality so low that the game was aborted.
    MatchQuality,
    /// Their connection went (mm saw it go silent), and the players' link with it.
    Connection,
}

impl Fault {
    /// The end reason's tail: `abandoned by <uid>: <this>`.
    pub fn as_str(self) -> &'static str {
        match self {
            Fault::MatchQuality => MATCH_QUALITY_LOW,
            Fault::Connection => CONNECTION_LOST,
        }
    }
}

/// [`Fault::Connection`]'s end reason tail.
pub const CONNECTION_LOST: &str = "connection lost";

/// A trouble or an abort counts against the player whose own end caused it as a set loss only
/// after the first [`EARLY_SECONDS`] of the set's first game (2026-10-29: a game slow from the
/// start of game 1 is not on purpose; only after 10-15 s can it be). Before that, or
/// when a game says the set's first game was already poor in that time, the set is void, but it
/// still counts toward their cooldown ([`COOLDOWN_FAULTS`]). Dolphin decides it (the reports'
/// `early`).
pub const EARLY_SECONDS: u32 = 15;

/// Faults ([`Outcome::fault`]) in [`COOLDOWN_WINDOW`] that keep a player out of Ranked for
/// [`COOLDOWN`] after the last of them (2026-10-29: only faults known for a fact to be theirs).
pub const COOLDOWN_FAULTS: i64 = 3;
pub const COOLDOWN_WINDOW: Duration = Duration::hours(24);
pub const COOLDOWN: Duration = Duration::hours(1);

/// How far before and after a set's first abort mm's record of a player's connection trouble
/// ([`NetTrouble`]) counts. An abort comes once its debt has built up (20 s at a steady 52 frames
/// a second, longer with healthy intervals between); the reports reach the server a moment later.
pub const TROUBLE_BEFORE: Duration = Duration::seconds(90);
pub const TROUBLE_AFTER: Duration = Duration::seconds(10);
/// The least trouble on a player's connection in that window that blames them (a short blip on a
/// Wi-Fi is nobody's doing); the other player's must be at most a quarter of it.
pub const TROUBLE_MIN: Duration = Duration::seconds(2);
/// How far before a set's first "opponent left" a silence of a player's game counts as the link
/// going: the games say so about 7 s after it went. Only a silence does, no jump of the round
/// trip, and none that was long over (board card 3039, 2027-01-02: one game stood still on the
/// results screen until its session gave up, and the other player lost the set for a ping jump of
/// 3 s, 40 s earlier).
pub const LINK_LOST_BEFORE: Duration = Duration::seconds(20);

/// A client's report that the set ended early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// The reporter left (held Z, closed the menu): they abandoned the set.
    Left,
    /// The reporter's opponent disconnected or went silent.
    OpponentLeft,
    /// The game was aborted for its match quality, by either player's game (too slow, or too high
    /// a round trip, for too long: Slippi's poor-performance termination, the user's, 2026-10-29).
    /// Both games report it, each with its [`Cause`].
    MatchQuality,
    /// The set ended in its ping check, before game 1 (bug report #226, the user's, 2026-11-05):
    /// the players' round trip was one the match quality aborts a game for, and either player
    /// chose not to play it (or left before answering). Both games report it.
    PingDeclined,
    /// The set was cancelled at its [`DESYNC_LIMIT`]th desync. Both games report it.
    Desync,
}

impl Leave {
    pub fn parse(s: &str) -> Option<Leave> {
        match s {
            "left" => Some(Leave::Left),
            "opponent_left" => Some(Leave::OpponentLeft),
            "match_quality" => Some(Leave::MatchQuality),
            "ping_declined" => Some(Leave::PingDeclined),
            "desync" => Some(Leave::Desync),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Leave::Left => "left",
            Leave::OpponentLeft => "opponent_left",
            Leave::MatchQuality => "match_quality",
            Leave::PingDeclined => "ping_declined",
            Leave::Desync => "desync",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaveReport {
    pub reporter: Uuid,
    pub kind: Leave,
    pub at: DateTime<Utc>,
    /// A `Left` made before the reporter's game was sent to the set's stage select.
    pub before_stage_select: bool,
    /// An `OpponentLeft` or `MatchQuality` in the first [`EARLY_SECONDS`] of the set's first game
    /// or before it, or after a first game whose start was already poor: nobody loses the set for
    /// it. `None`: a game from before 2026-10-29 that does not say, taken as early.
    pub early: Option<bool>,
    /// A `MatchQuality`'s cause as the reporter's game saw it (`None`: an older game).
    pub cause: Option<Cause>,
}

/// mm's record of trouble on one player's own connection while in a Ranked set
/// (`ranked_net_events`): their game went silent on its connection to mm (the network went, or the
/// game stopped running), or their round trip to mm jumped. mm is a third party: trouble only one
/// player's connection had is that player's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetTrouble {
    pub player: Uuid,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    /// Nothing came from their game at all; else only their round trip jumped.
    pub silence: bool,
}

/// What mm saw of a set's games (`ranked_presence`, `ranked_game_results`): Ranked games are
/// always streamed, the other player's game a witness, and each player's game tells mm how each
/// game ended. A lone report is checked against it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// Whether each player's game is connected to mm. A player missing here is unknown (mm
    /// recorded nothing: a set from before this, or from a test without mm).
    pub online: Vec<(Uuid, bool)>,
    /// A player's game that stopped running while it stayed connected to mm (bug report #105,
    /// 2026-10-22: frozen, its emulation stopped), and since when: its last `game-alive`. mm marks
    /// a game so once it sent no `game-alive` for its `game_stall` (30 s); a game that runs again
    /// is no longer here. Builds without `game-alive` are never here.
    pub stalled: Vec<(Uuid, DateTime<Utc>)>,
    /// How games ended as each player's own game told mm (`spectate-end`): only Ranked games that
    /// ended by a game set or a quit.
    pub games: Vec<SeenGame>,
    /// Trouble on each player's connection to mm.
    pub trouble: Vec<NetTrouble>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeenGame {
    /// As [`GameReport::game_index`].
    pub game_index: u32,
    /// Whose game said it.
    pub player: Uuid,
    /// `None` for a draw.
    pub winner: Option<Uuid>,
}

impl Seen {
    /// The player's game is known to be connected to mm.
    fn online(&self, player: Uuid) -> bool {
        self.online.iter().any(|(p, on)| *p == player && *on)
    }

    /// The player's game had already stopped running at `at` (and still has): frozen when a
    /// report about it was made.
    fn stalled_by(&self, player: Uuid, at: DateTime<Utc>) -> bool {
        self.stalled.iter().any(|(p, since)| *p == player && *since <= at)
    }

    /// The one player of `players` whose connection mm saw in trouble around an abort at `at`
    /// ([`TROUBLE_BEFORE`], [`TROUBLE_AFTER`]).
    fn troubled_alone(&self, players: [Uuid; 2], at: DateTime<Utc>) -> Option<usize> {
        self.alone(players, at - TROUBLE_BEFORE, at + TROUBLE_AFTER, |_| true)
    }

    /// The one player of `players` whose game went silent as the link between the two was lost,
    /// the first "opponent left" coming at `at` ([`LINK_LOST_BEFORE`], [`TROUBLE_AFTER`]).
    fn silent_alone(&self, players: [Uuid; 2], at: DateTime<Utc>) -> Option<usize> {
        self.alone(players, at - LINK_LOST_BEFORE, at + TROUBLE_AFTER, |t| t.silence)
    }

    /// The one player of `players` with trouble that `counts` from `lo` to `hi`: [`TROUBLE_MIN`]
    /// of it or more, and the other player's at most a quarter of theirs. None otherwise: both
    /// had trouble, or neither much.
    fn alone(
        &self,
        players: [Uuid; 2],
        lo: DateTime<Utc>,
        hi: DateTime<Utc>,
        counts: impl Fn(&NetTrouble) -> bool,
    ) -> Option<usize> {
        let length = |p: Uuid| -> Duration {
            self.trouble
                .iter()
                .filter(|t| t.player == p && t.from < hi && t.to > lo && counts(t))
                .map(|t| t.to.min(hi) - t.from.max(lo))
                .fold(Duration::zero(), |sum, d| sum + d)
        };
        let len = [length(players[0]), length(players[1])];
        (0..2).find(|&p| len[p] >= TROUBLE_MIN && len[1 - p] * 4 <= len[p])
    }

    /// The winner of `game` as `player`'s game told mm.
    fn result(&self, game: u32, player: Uuid) -> Option<Option<Uuid>> {
        self.games.iter().find(|g| g.game_index == game && g.player == player).map(|g| g.winner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// How long a game report waits for the other client's before it counts on its own, and
    /// how long an "opponent left" waits for the opponent's own report before the opponent is
    /// taken to have abandoned.
    pub report_grace: Duration,
    /// A set with no report for this long (counted from the match, or from its last report) is
    /// void.
    pub stale_after: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { report_grace: Duration::minutes(2), stale_after: Duration::minutes(30) }
    }
}

/// What the reports say about a set.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Not decided yet.
    InProgress { wins: [u32; 2] },
    /// A player won [`WINS_NEEDED`] games. Both ratings change.
    Complete { winner: Uuid, loser: Uuid, wins: [u32; 2] },
    /// A player abandoned the set before it was decided. The leaver takes a set loss and the other
    /// player the win, also before any game was played (the user's, 2026-10-23: quitting game 1
    /// gave the one who stayed nothing). `fault`: the leaver did not leave, their own PC or
    /// connection ended the set after its first [`EARLY_SECONDS`]; it also counts toward their
    /// cooldown.
    Abandoned { leaver: Uuid, other: Uuid, wins: [u32; 2], fault: Option<Fault> },
    /// No rating change. `status` is the `mm_matches.status` (Slippi's set states):
    /// `TERMINATED` (the connection broke, or the match quality was too low), `ERROR` (the reports
    /// disagree; held for review), `ORPHANED` (nothing more was reported). `fault`: the player
    /// whose own PC or connection did it, early in the set: nobody is rated, but it counts toward
    /// their cooldown.
    Void { status: &'static str, reason: String, wins: [u32; 2], fault: Option<Uuid> },
}

impl Outcome {
    /// The `mm_matches.status` a decided set gets (Slippi's ASSIGNED .. ERROR).
    pub fn status(&self) -> &'static str {
        match self {
            Outcome::InProgress { .. } => "ASSIGNED",
            Outcome::Complete { .. } => "COMPLETE",
            Outcome::Abandoned { .. } => "ABANDONED",
            Outcome::Void { status, .. } => status,
        }
    }

    /// The player whose own PC or connection ended the set, as far as is known for a fact
    /// (`mm_matches.fault`): counted toward their Ranked cooldown.
    pub fn fault(&self) -> Option<Uuid> {
        match self {
            Outcome::Abandoned { leaver, fault: Some(_), .. } => Some(*leaver),
            Outcome::Void { fault, .. } => *fault,
            _ => None,
        }
    }

    pub fn wins(&self) -> [u32; 2] {
        match self {
            Outcome::InProgress { wins }
            | Outcome::Complete { wins, .. }
            | Outcome::Abandoned { wins, .. }
            | Outcome::Void { wins, .. } => *wins,
        }
    }
}

/// Decides a set of `players` (exactly two) from the reports so far.
///
/// - A game counts once both clients reported it with the same winner. Different winners void
///   the set as `ERROR` (held for review, like Slippi's dual-report check, design 4.4). A game
///   only one client reported counts on that report when the other player's game told mm the
///   same result (`seen`; another result: `ERROR`), or once `report_grace` has passed while the
///   other player's game is not connected to mm (it crashed or was closed after the game; also
///   when mm recorded nothing), or at once when the other player's game had stopped running
///   (`seen.stalled`) before the report: connected to mm, but frozen, or has reported
///   [`Leave::Left`] (it left the set and reports no more games). While the other's game is
///   connected, running and said nothing, the lone report waits: it may be for a game still being
///   played. Waiting `stale_after` voids the set as `ORPHANED`. Games count in order: a game
///   still waiting for its second report holds back the ones after it. A draw counts for nobody
///   and is replayed.
/// - The first player to [`WINS_NEEDED`] counted games wins the set.
/// - Otherwise a leave decides it, the other player winning the set even with no game played: a
///   player who reports [`Leave::Left`] abandoned it (unless it was before the stage select with
///   no game played: void, nobody rated). A player
///   whose opponent reports [`Leave::OpponentLeft`] and who does not report the same within
///   `report_grace` abandoned it (their game crashed or was closed). Both reporting
///   `OpponentLeft` is a broken connection: void as `TERMINATED`, unless mm saw only one
///   player's own connection go then (a silence, [`LINK_LOST_BEFORE`]; a jump of the round trip
///   ends no connection): the set ended on that player's end. An
///   `OpponentLeft` about a player whose game is still connected to mm and running blames nobody
///   (it may be untrue) unless mm saw that player's connection go; the set is orphaned if
///   nothing more comes. One about a player whose game had stopped running before it was made
///   abandons the set for that player at once: a frozen game can't report anything, and one that
///   runs again is no longer stalled.
/// - A [`Leave::MatchQuality`] from either player (their game aborted the set's game for its
///   match quality, and the other's ended with it) ends the set, whatever the games before it
///   were. It ended on a player's own end when their own game says its PC could not keep up
///   ([`Cause::OwnPc`]) or mm saw only their connection in trouble; without either it waits a
///   little for the other game's report (its cause), then is void as `TERMINATED` with nobody
///   rated (2026-10-29: no loss to either player). Not when a player had left before
///   it: that player abandoned the set.
/// - A [`Leave::PingDeclined`] from either player with no game played (the set ended in its ping
///   check: a round trip the match quality would abort a game for, and a player chose not to play
///   it) is void as `TERMINATED`, nobody rated or at fault, whatever else was reported.
/// - A [`Leave::Desync`] from either player (the set was cancelled at its [`DESYNC_LIMIT`]th
///   desync) is void as `TERMINATED` ([`DESYNCED`]), nobody rated or at fault, whatever the games
///   before it were. Not when a player had left before it: that player abandoned the set. Who gets
///   a cooldown for it is decided apart (`cooldowns`, [`DESYNC_OPPONENTS`]).
/// - A set that ended on one player's own end (their PC or connection, known for a fact) is their
///   loss, [`Outcome::Abandoned`] with a `fault`, unless it was early in the set
///   ([`EARLY_SECONDS`]): then void with that `fault`. Either counts toward their cooldown (the
///   user's, 2026-10-29: a player losing a set must not get it voided by slowing their game down
///   or pulling the cable).
/// - A set with no report for `stale_after` is void as `ORPHANED`.
///
/// Reports from anyone but the two players, and winners who are not one of them, are ignored
/// (the report endpoint refuses them anyway).
pub fn resolve(
    players: [Uuid; 2],
    created: DateTime<Utc>,
    games: &[GameReport],
    leaves: &[LeaveReport],
    seen: &Seen,
    now: DateTime<Utc>,
    timing: Timing,
) -> Outcome {
    let idx = |u: Uuid| players.iter().position(|p| *p == u);
    let games: Vec<&GameReport> =
        games.iter().filter(|g| idx(g.reporter).is_some() && g.winner.is_none_or(|w| idx(w).is_some())).collect();
    let leaves: Vec<&LeaveReport> = leaves.iter().filter(|l| idx(l.reporter).is_some()).collect();
    let left_by = |p: Uuid| leaves.iter().any(|l| l.reporter == p && l.kind == Leave::Left);

    let mut wins = [0u32; 2];
    let mut waiting = false;
    for game in 1..=MAX_GAME_INDEX {
        let mut by = [None, None];
        for g in games.iter().filter(|g| g.game_index == game) {
            by[idx(g.reporter).unwrap()] = Some(*g);
        }
        let winner = match by {
            [Some(a), Some(b)] if a.winner != b.winner => {
                return Outcome::Void {
                    status: "ERROR",
                    reason: format!("the players reported different winners for game {game}"),
                    wins,
                    fault: None,
                };
            }
            [Some(a), Some(_)] => a.winner,
            [Some(r), None] | [None, Some(r)] => {
                let other = players[1 - idx(r.reporter).unwrap()];
                match seen.result(game, other) {
                    Some(w) if w == r.winner => r.winner,
                    Some(_) => {
                        return Outcome::Void {
                            status: "ERROR",
                            reason: format!("the other player's game saw another winner for game {game}"),
                            wins,
                            fault: None,
                        };
                    }
                    None if seen.stalled_by(other, r.at) => r.winner,
                    // The other player's own game said it left the set: it reports no more games
                    // (bug report #519: closed on its last stock, 0.4 s after the winner's report
                    // of the deciding game, which then waited the grace period for nothing).
                    None if left_by(other) => r.winner,
                    None if !seen.online(other) && now - r.at >= timing.report_grace => r.winner,
                    None if now - r.at >= timing.stale_after => {
                        return Outcome::Void {
                            status: "ORPHANED",
                            reason: format!("only one player reported game {game}"),
                            wins,
                            fault: None,
                        };
                    }
                    None => {
                        waiting = true;
                        break;
                    }
                }
            }
            [None, None] => break,
        };
        if let Some(w) = winner {
            let i = idx(w).unwrap();
            wins[i] += 1;
            if wins[i] >= WINS_NEEDED {
                return Outcome::Complete { winner: players[i], loser: players[1 - i], wins };
            }
        }
    }
    if waiting {
        return Outcome::InProgress { wins };
    }
    let played = wins.iter().sum::<u32>() > 0 || games.iter().any(|g| g.winner.is_none());
    if !played && leaves.iter().any(|l| l.kind == Leave::PingDeclined) {
        return Outcome::Void { status: "TERMINATED", reason: HIGH_PING_NOT_PLAYED.into(), wins, fault: None };
    }

    let reported = |p: usize, kind: Leave| leaves.iter().find(|l| l.reporter == players[p] && l.kind == kind);
    let left = [reported(0, Leave::Left), reported(1, Leave::Left)];
    let first_left = left.iter().flatten().map(|l| l.at).min();
    let abandon = |leaver: usize, fault: Option<Fault>| Outcome::Abandoned {
        leaver: players[leaver],
        other: players[1 - leaver],
        wins,
        fault,
    };
    // The set's first abort or "opponent left": about when the trouble came. Whether that was
    // early in the set: any report says so, or does not say (an older game).
    let ended = leaves.iter().filter(|l| l.kind != Leave::Left);
    let trouble_at = ended.clone().map(|l| l.at).min();
    let early = ended.clone().any(|l| l.early != Some(false));
    // The set ended on player `p`'s own end: their loss, or early in the set a void; it counts
    // toward their cooldown either way.
    let on_end = |p: usize, fault: Fault, reason: &str| {
        if early {
            Outcome::Void { status: "TERMINATED", reason: reason.into(), wins, fault: Some(players[p]) }
        } else {
            abandon(p, Some(fault))
        }
    };

    // Cancelled at its last desync: void, also after a game won before it.
    let desynced = leaves.iter().filter(|l| l.kind == Leave::Desync).map(|l| l.at).min();
    if desynced.is_some_and(|at| first_left.is_none_or(|l| at <= l)) {
        return Outcome::Void { status: "TERMINATED", reason: DESYNCED.into(), wins, fault: None };
    }

    let quality: Vec<&LeaveReport> = leaves.iter().copied().filter(|l| l.kind == Leave::MatchQuality).collect();
    if let Some(at) = quality.iter().map(|l| l.at).min().filter(|at| first_left.is_none_or(|l| *at <= l)) {
        // A game that says its own PC could not keep up blames its own player, and mm's record of
        // one player's connection trouble that player. Nothing else blames anyone.
        let own_pc = |p: usize| quality.iter().any(|l| l.reporter == players[p] && l.cause == Some(Cause::OwnPc));
        let at_fault = match (own_pc(0), own_pc(1)) {
            (true, false) => Some(0),
            (false, true) => Some(1),
            (true, true) => None,
            (false, false) => trouble_at.and_then(|at| seen.troubled_alone(players, at)),
        };
        if let Some(p) = at_fault {
            return on_end(p, Fault::MatchQuality, MATCH_QUALITY_LOW);
        }
        // The other game's own report, normally a moment behind, may yet say its PC was the slow
        // one: it waits for that.
        if let Some(p) = (0..2).find(|&p| !leaves.iter().any(|l| l.reporter == players[p])) {
            if now - at < timing.report_grace {
                return Outcome::InProgress { wins };
            }
            // It never came, and that game is gone from mm, whose PC the other game saw fall behind.
            let peer_pc = quality.iter().any(|l| l.reporter == players[1 - p] && l.cause == Some(Cause::PeerPc));
            if peer_pc && !seen.online(players[p]) {
                return on_end(p, Fault::MatchQuality, MATCH_QUALITY_LOW);
            }
        }
        return Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins, fault: None };
    }
    let opp_left = [reported(0, Leave::OpponentLeft), reported(1, Leave::OpponentLeft)];
    // A player who left before their game was sent to the stage select, with no game played,
    // abandoned nothing: the search was cancelled as the match was made, or the connection never
    // came up (bug report #37, 2026-10-16). Nobody is rated.
    let left_early = |l: &LeaveReport| {
        (!played && l.before_stage_select).then(|| Outcome::Void {
            status: "TERMINATED",
            reason: LEFT_BEFORE_STAGE_SELECT.into(),
            wins,
            fault: None,
        })
    };
    match left {
        [Some(_), Some(_)] => {
            return Outcome::Void { status: "TERMINATED", reason: "both players left".into(), wins, fault: None };
        }
        [Some(l), None] => return left_early(l).unwrap_or_else(|| abandon(0, None)),
        [None, Some(l)] => return left_early(l).unwrap_or_else(|| abandon(1, None)),
        [None, None] => {}
    }
    // A player whose connection mm saw go (and the other's not) lost the link on their own end.
    let silent = trouble_at.and_then(|at| seen.silent_alone(players, at));
    let lost_link = |p: usize| (silent == Some(p)).then_some(Fault::Connection);
    match opp_left {
        [Some(_), Some(_)] => {
            return match silent {
                Some(p) => on_end(p, Fault::Connection, CONNECTION_BROKE),
                None => Outcome::Void { status: "TERMINATED", reason: CONNECTION_BROKE.into(), wins, fault: None },
            };
        }
        // Player 0 says player 1 left; player 1 has had `report_grace` to say the same, and their
        // game is not connected to mm. A player whose game is still connected did not leave (or
        // the report is untrue): nobody is blamed, and the set is orphaned if nothing more comes,
        // unless mm saw that player's connection go (it came back). Unless that game had already
        // stopped running when the report was made (bug report #105: frozen 19 minutes with its
        // mm connection up): abandoned at once.
        [Some(r), None] if seen.stalled_by(players[1], r.at) => return abandon(1, None),
        [None, Some(r)] if seen.stalled_by(players[0], r.at) => return abandon(0, None),
        [Some(_), None] if seen.online(players[1]) && silent == Some(1) => {
            return on_end(1, Fault::Connection, CONNECTION_BROKE);
        }
        [None, Some(_)] if seen.online(players[0]) && silent == Some(0) => {
            return on_end(0, Fault::Connection, CONNECTION_BROKE);
        }
        [Some(_), None] if seen.online(players[1]) => {}
        [None, Some(_)] if seen.online(players[0]) => {}
        [Some(r), None] if now - r.at >= timing.report_grace => return abandon(1, lost_link(1)),
        [None, Some(r)] if now - r.at >= timing.report_grace => return abandon(0, lost_link(0)),
        [Some(_), None] | [None, Some(_)] => return Outcome::InProgress { wins },
        [None, None] => {}
    }

    let last = games.iter().map(|g| g.at).chain(leaves.iter().map(|l| l.at)).max().unwrap_or(created).max(created);
    if now - last >= timing.stale_after {
        return Outcome::Void { status: "ORPHANED", reason: "no result was reported".into(), wins, fault: None };
    }
    Outcome::InProgress { wins }
}

/// Games won per player (in the order of `players`) in a match that is not rated (Unranked,
/// Direct): the simple form of [`resolve`]'s counting. A game counts when its reports agree or
/// only one player reported it, at once (nothing waits on these). Reports that disagree, draws,
/// reports from anyone but the players and winners who are not players count for nobody.
pub fn count_wins(players: &[Uuid], games: &[GameReport]) -> Vec<u32> {
    let idx = |u: Uuid| players.iter().position(|p| *p == u);
    let mut by_game: std::collections::BTreeMap<u32, Vec<Option<Uuid>>> = std::collections::BTreeMap::new();
    for g in games.iter().filter(|g| idx(g.reporter).is_some()) {
        by_game.entry(g.game_index).or_default().push(g.winner);
    }
    let mut wins = vec![0u32; players.len()];
    for winners in by_game.values() {
        let first = winners[0];
        if winners.iter().any(|w| *w != first) {
            continue;
        }
        if let Some(i) = first.and_then(idx) {
            wins[i] += 1;
        }
    }
    wins
}

/// A player's rating row: the rating, the rated sets so far, how many sets' worth of evidence they
/// add up to ([`set_weight`] each; `ratings.settled`, NULL there for a player whose every set was
/// rated before 2026-12-11, when each counted 1: then it is `sets_played`), and when their last
/// rated set was (`None`: none, or not known). K follows `settled`, lowered by time away
/// ([`Standing::settled_at`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standing {
    pub rating: f64,
    pub sets_played: u32,
    pub settled: f64,
    pub last_set: Option<DateTime<Utc>>,
}

impl Default for Standing {
    fn default() -> Self {
        Standing { rating: DEFAULT_RATING, sets_played: 0, settled: 0.0, last_set: None }
    }
}

impl Standing {
    /// The player's evidence at a set at `at` ([`idle`]), counting whole seconds since their last.
    pub fn settled_at(&self, at: DateTime<Utc>) -> f64 {
        idle(self.settled, self.last_set.map(|l| at.timestamp() - l.timestamp()))
    }
}

/// The rating changes an outcome causes, for players in the order of `players`:
/// `Some(score)` (1 win, 0 loss) for each player whose rating changes.
pub fn scores(players: [Uuid; 2], outcome: &Outcome) -> [Option<f64>; 2] {
    let score_of = |winner: Uuid, p: Uuid| if p == winner { 1.0 } else { 0.0 };
    match outcome {
        Outcome::Complete { winner, .. } => players.map(|p| Some(score_of(*winner, p))),
        Outcome::Abandoned { other, .. } => players.map(|p| Some(score_of(*other, p))),
        Outcome::InProgress { .. } | Outcome::Void { .. } => [None, None],
    }
}

// ---------------------------------------------------------------- ranks

/// A rank tier, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    Bronze,
    Silver,
    Gold,
    Emerald,
    Diamond,
    Master,
    Legendary,
}

impl Tier {
    pub const ALL: [Tier; 7] =
        [Tier::Bronze, Tier::Silver, Tier::Gold, Tier::Emerald, Tier::Diamond, Tier::Master, Tier::Legendary];

    /// The API's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Bronze => "bronze",
            Tier::Silver => "silver",
            Tier::Gold => "gold",
            Tier::Emerald => "emerald",
            Tier::Diamond => "diamond",
            Tier::Master => "master",
            Tier::Legendary => "legendary",
        }
    }
}

/// The lowest rating of each rank, lowest rank first: Bronze 3, 2, 1, Silver 3, 2, 1, ..., Master 1,
/// Legendary. Bronze 3 has no floor. Tiers: Silver 1150, Gold 1300, Emerald 1450, Diamond 1625,
/// Master 2000, Legendary 2250, chosen so that on a grown ladder Bronze to Diamond each hold about a
/// fifth of the players, Master a few percent and Legendary about one (docs/design/ranked-tiers.md
/// §2). A change here applies to the stored ranks when accounts next starts (`backfill_tiers`).
pub const RANK_FLOORS: [f64; 19] = [
    f64::NEG_INFINITY,
    1050.0,
    1100.0,
    1150.0,
    1200.0,
    1250.0,
    1300.0,
    1350.0,
    1400.0,
    1450.0,
    1510.0,
    1570.0,
    1625.0,
    1750.0,
    1875.0,
    2000.0,
    2085.0,
    2170.0,
    2250.0,
];

/// A rank: an index into [`RANK_FLOORS`] (0 is Bronze 3, 18 Legendary), stored as `ratings.rank`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rank(u8);

impl Rank {
    pub const LOWEST: Rank = Rank(0);
    pub const HIGHEST: Rank = Rank(RANK_FLOORS.len() as u8 - 1);

    /// The rank a rating reaches.
    pub fn for_rating(rating: f64) -> Rank {
        let reached = RANK_FLOORS.iter().filter(|&&floor| rating >= floor).count();
        Rank(reached.saturating_sub(1) as u8)
    }

    pub fn from_index(i: i16) -> Option<Rank> {
        u8::try_from(i).ok().filter(|&i| usize::from(i) < RANK_FLOORS.len()).map(Rank)
    }

    pub fn index(self) -> i16 {
        i16::from(self.0)
    }

    pub fn tier(self) -> Tier {
        Tier::ALL[usize::from(self.0 / 3).min(Tier::ALL.len() - 1)]
    }

    /// 3 (a tier's lowest) to 1 (its highest); `None` for Legendary.
    pub fn division(self) -> Option<u8> {
        (self.tier() != Tier::Legendary).then_some(3 - self.0 % 3)
    }

    pub fn floor(self) -> f64 {
        RANK_FLOORS[usize::from(self.0)]
    }
}

/// How far below its floor a rank is kept: a placed player drops a division only once their
/// rating is this far below the held division's floor, and then one division at a time.
pub const DEMOTION_BUFFER: f64 = 50.0;

/// The rank a placed player holds after a set: `held` before it, `rating` after it. A rating at a
/// higher division's floor promotes to the highest one reached (divisions can be skipped); a rating
/// more than [`DEMOTION_BUFFER`] below the held division's floor demotes to `rank(rating + buffer)`,
/// which is one division down for a set's usual change and never below the rating's own rank.
pub fn held_rank(held: Rank, rating: f64) -> Rank {
    let reached = Rank::for_rating(rating);
    if reached >= held {
        return reached;
    }
    held.min(Rank::for_rating(rating + DEMOTION_BUFFER)).max(reached)
}

/// The rating deviation (Glicko-1) of a player who has not played a ranked set. The RD is kept and
/// stored beside each rating but decides nothing today (placement until 2026-10-16; possibly
/// re-placing players back from a long break later).
pub const RD_START: f64 = 350.0;
/// The lowest RD kept, so a veteran's opponents still learn something from a set.
pub const RD_MIN: f64 = 30.0;
/// The rated sets a player plays before they get a rank.
pub const PLACEMENT_SETS: u32 = 5;

const GLICKO_Q: f64 = std::f64::consts::LN_10 / 400.0;

/// The RD after one set (Glicko-1's update; the outcome does not matter, only how much a set
/// against this opponent can tell): `1/RD'^2 = 1/RD^2 + 1/d^2`. An even set against an established
/// player tells the most; a lopsided one, or one against another new player, less.
pub fn rd_after(rd: f64, own: f64, opponent: f64, opponent_rd: f64) -> f64 {
    let pi2 = std::f64::consts::PI * std::f64::consts::PI;
    let g = 1.0 / (1.0 + 3.0 * GLICKO_Q * GLICKO_Q * opponent_rd * opponent_rd / pi2).sqrt();
    let e = 1.0 / (1.0 + 10f64.powf(-g * (own - opponent) / 400.0));
    let d2_inv = GLICKO_Q * GLICKO_Q * g * g * e * (1.0 - e);
    (1.0 / (1.0 / (rd * rd) + d2_inv)).sqrt().max(RD_MIN)
}

/// Whether a player is placed after `sets_played` rated sets.
pub fn placed(sets_played: u32) -> bool {
    sets_played >= PLACEMENT_SETS
}

/// Rated sets a player still needs to place (0 once placed): one fewer after every set.
pub fn sets_to_place(sets_played: u32) -> u32 {
    PLACEMENT_SETS.saturating_sub(sets_played)
}

/// A player's rank state: the RD, and the rank once placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierState {
    pub rd: f64,
    pub rank: Option<Rank>,
}

impl Default for TierState {
    fn default() -> Self {
        TierState { rd: RD_START, rank: None }
    }
}

impl TierState {
    /// The state after one rated set: `sets_before` rated sets before it, `rating_before` and
    /// `rating_after` this player's, `opponent` the opponent's rating and RD before the set.
    pub fn after_set(self, sets_before: u32, rating_before: f64, rating_after: f64, opponent: (f64, f64)) -> TierState {
        let rd = rd_after(self.rd, rating_before, opponent.0, opponent.1);
        let rank = if !placed(sets_before + 1) {
            None
        } else {
            Some(match self.rank {
                // Placed with this set: the rating's own rank.
                None => Rank::for_rating(rating_after),
                Some(held) => held_rank(held, rating_after),
            })
        };
        TierState { rd, rank }
    }
}

/// One stored rating change, as [`replay`] reads it (`rating_events`, in order).
#[derive(Debug, Clone, PartialEq)]
pub struct RatedSet {
    pub id: i64,
    pub uid: Uuid,
    pub match_id: String,
    pub opponent: Option<Uuid>,
    pub rating_before: f64,
    pub rating_after: f64,
    pub opponent_rating: f64,
    pub sets_before: u32,
}

/// What [`replay`] computes for one stored rating change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayedSet {
    pub id: i64,
    pub rank_before: Option<Rank>,
    pub rank_after: Option<Rank>,
    pub rd_after: f64,
}

/// Every player's rank state from their rating changes, in the order they were made (`created_at`,
/// then `id`). The two changes of one set use each other's RD from before the set. Returns each
/// change's ranks and RD, and each player's final state.
pub fn replay(sets: &[RatedSet]) -> (Vec<ReplayedSet>, HashMap<Uuid, TierState>) {
    let mut states: HashMap<Uuid, TierState> = HashMap::new();
    let mut out = Vec::with_capacity(sets.len());
    let mut i = 0;
    while i < sets.len() {
        // The rows of one set are next to each other (one transaction, same time).
        let mut j = i + 1;
        while j < sets.len() && sets[j].match_id == sets[i].match_id {
            j += 1;
        }
        let before: Vec<(f64, TierState)> = sets[i..j]
            .iter()
            .map(|s| {
                let opp = s.opponent.and_then(|o| states.get(&o).copied()).unwrap_or_default();
                (opp.rd, states.get(&s.uid).copied().unwrap_or_default())
            })
            .collect();
        for (s, (opp_rd, me)) in sets[i..j].iter().zip(before) {
            let next = me.after_set(s.sets_before, s.rating_before, s.rating_after, (s.opponent_rating, opp_rd));
            out.push(ReplayedSet { id: s.id, rank_before: me.rank, rank_after: next.rank, rd_after: next.rd });
            states.insert(s.uid, next);
        }
        i = j;
    }
    (out, states)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn k_falls_from_start_to_min_over_the_provisional_sets() {
        assert!(close(k_factor(0), K_START));
        assert!(close(k_factor(5), (K_START + K_MIN) / 2.0));
        assert!(close(k_factor(PROVISIONAL_SETS), K_MIN));
        assert!(close(k_factor(500), K_MIN));
        for n in 0..PROVISIONAL_SETS {
            assert!(k_factor(n) > k_factor(n + 1));
        }
        // k_factor is k_for of a whole number of sets, to the bit (old sets replay exactly).
        for n in 0..20 {
            assert_eq!(k_factor(n).to_bits(), k_for(f64::from(n)).to_bits());
        }
        assert!(close(k_for(2.5), K_START - (K_START - K_MIN) * 0.25));
    }

    #[test]
    fn a_set_counts_toward_settling_by_how_much_it_can_tell() {
        let sm = settled_max();
        assert!(close(set_weight(1400.0, 1400.0, sm), 1.0));
        assert!(close(set_weight(1400.0, 1600.0, sm), set_weight(1600.0, 1400.0, sm)));
        let w = |gap: f64| set_weight(1400.0, 1400.0 - gap, sm);
        assert!((0.72..0.74).contains(&w(200.0)), "{}", w(200.0));
        assert!((0.32..0.34).contains(&w(400.0)), "{}", w(400.0));
        assert!(close(w(1400.0), SET_WEIGHT_MIN));
        // Against a new player an even set tells less than half as much.
        assert!((0.45..0.47).contains(&set_weight(1400.0, 1400.0, 0.0)), "{}", set_weight(1400.0, 1400.0, 0.0));
    }

    /// Five wins over far weaker opponents leave a new player's K higher than five even ones do,
    /// so the next even sets still move them far.
    #[test]
    fn lopsided_first_sets_keep_k_high() {
        let sm = settled_max();
        let play = |opponent_of: &dyn Fn(f64) -> f64| {
            let mut me = Standing::default();
            for _ in 0..5 {
                let opponent = opponent_of(me.rating);
                let after = updated(me.rating, me.settled, opponent, sm, 1.0);
                me = Standing {
                    rating: after,
                    sets_played: me.sets_played + 1,
                    settled: me.settled + set_weight(me.rating, opponent, sm),
                    last_set: None,
                };
            }
            me
        };
        // Silvers every time, or opponents at the player's own rating.
        let (weak, even) = (play(&|_| 1200.0), play(&|own| own));
        assert!(weak.settled < 3.0 && close(even.settled, 5.0), "{weak:?} {even:?}");
        assert!(k_for(weak.settled) > k_for(even.settled) + 30.0);
        // Under the old rule both would be at k_factor(5).
        assert!(k_for(weak.settled) > k_factor(5) + 30.0);
    }

    #[test]
    fn classic_elo_numbers() {
        let sm = settled_max();
        assert!(close(expected(1400.0, 1400.0), 0.5));
        // 400 points is 10:1.
        assert!(close(expected(1800.0, 1400.0), 10.0 / 11.0));
        assert!(close(expected(1400.0, 1800.0) + expected(1800.0, 1400.0), 1.0));
        // Against a settled opponent it is plain Elo.
        assert!(close(expected_vs(1800.0, 1400.0, sm), expected(1800.0, 1400.0)));
        // Established, even pairing: ±16.
        assert!(close(updated(1500.0, sm, 1500.0, sm, 1.0), 1516.0));
        assert!(close(updated(1500.0, sm, 1500.0, sm, 0.0), 1484.0));
        // A first set moves 100 either way against an even settled opponent.
        assert!(close(updated(DEFAULT_RATING, 0.0, DEFAULT_RATING, sm, 1.0), DEFAULT_RATING + 100.0));
        // Beating a much weaker player is worth little; losing to them costs a lot.
        assert!(updated(2000.0, sm, 1400.0, sm, 1.0) - 2000.0 < 2.0);
        assert!(2000.0 - updated(2000.0, sm, 1400.0, sm, 0.0) > 31.0);
        // But never less than 1 either way.
        assert!(close(updated(2000.0, sm, 1400.0, sm, 1.0), 2000.0 + MIN_CHANGE));
        assert!(close(updated(1400.0, sm, 2000.0, sm, 0.0), 1400.0 - MIN_CHANGE));
        assert!(close(updated(3000.0, sm, 100.0, sm, 1.0), 3000.0 + MIN_CHANGE));
    }

    /// Glicko's g: a result against a player still placing counts less, mostly a loss to them.
    #[test]
    fn results_count_by_how_settled_the_opponent_is() {
        let sm = settled_max();
        assert!(close(opponent_weight(sm), 1.0) && close(opponent_weight(1000.0), 1.0));
        assert!((0.67..0.69).contains(&opponent_weight(0.0)), "{}", opponent_weight(0.0));
        for n in 0..47 {
            assert!(opponent_weight(f64::from(n)) < opponent_weight(f64::from(n + 1)));
        }
        // A settled 1600 loses to a 1400: about 24 points to a settled one, 15 to a new one.
        let loss = |opp: f64| 1600.0 - updated(1600.0, sm, 1400.0, opp, 0.0);
        assert!((24.0..24.6).contains(&loss(sm)) && (14.6..15.2).contains(&loss(0.0)), "{} {}", loss(sm), loss(0.0));
        // Two new players' first set: ±68 instead of ±100.
        let first = updated(DEFAULT_RATING, 0.0, DEFAULT_RATING, 0.0, 1.0) - DEFAULT_RATING;
        assert!((67.0..68.5).contains(&first), "{first}");
    }

    /// Glicko-1's RD growth with time away, on the evidence scale.
    #[test]
    fn time_away_gives_uncertainty_back() {
        let day = 86_400;
        assert!((47.0..47.6).contains(&settled_max()), "{}", settled_max());
        assert!((rd_of(f64::from(PLACEMENT_SETS)) - 142.0).abs() < 1.0);
        assert!(close(settled_of(rd_of(7.25)), 7.25));
        // A veteran's evidence is capped, whatever they played.
        assert!(close(idle(500.0, None), settled_max()) && close(idle(3.0, None), 3.0));
        assert!(close(idle(500.0, Some(0)), settled_max()) && close(idle(500.0, Some(-5)), settled_max()));
        let k_after = |days: i64| k_for(idle(500.0, Some(days * day)));
        assert!(close(k_after(30), K_MIN));
        assert!((36.0..40.0).contains(&k_after(45)), "{}", k_after(45));
        assert!((73.0..77.0).contains(&k_after(60)), "{}", k_after(60));
        assert!((115.0..117.0).contains(&k_after(90)), "{}", k_after(90));
        assert!((160.0..166.0).contains(&k_after(180)), "{}", k_after(180));
        assert!(close(k_after(1000), K_START));
        // Never more evidence after time away; a new player stays new.
        for days in [1, 10, 100] {
            assert!(idle(3.0, Some(days * day)) <= 3.0);
        }
        assert!(close(idle(0.0, Some(30 * day)), 0.0));
        // Time away adds up (RD^2 grows linearly), so a replay that skips a voided set between two
        // gaps lands where one long gap does.
        let split = idle(idle(20.0, Some(40 * day)), Some(25 * day));
        assert!((split - idle(20.0, Some(65 * day))).abs() < 1e-9, "{split}");
        // unidle undoes idle (a void of a player's latest set), never past the cap.
        for (settled, days) in [(3.0, 1), (4.8085, 0), (20.0, 40), (0.43, 2), (500.0, 10)] {
            let back = unidle(idle(settled, Some(days * day)), Some(days * day));
            assert!((back - f64::min(settled, settled_max())).abs() < 1e-9, "{settled} {days} {back}");
        }
        assert!(close(unidle(3.0, None), 3.0) && close(unidle(3.0, Some(-5)), 3.0));
    }

    /// A new player leaves the default fast: ten straight wins (or losses) against settled
    /// opponents at their own rating move them about 620 points; established players move ±16 a set.
    #[test]
    fn placement_sets_move_new_players_far() {
        let sm = settled_max();
        let (mut up, mut down) = (DEFAULT_RATING, DEFAULT_RATING);
        for n in 0..PROVISIONAL_SETS {
            up = updated(up, f64::from(n), up, sm, 1.0);
            down = updated(down, f64::from(n), down, sm, 0.0);
        }
        assert!((600.0..640.0).contains(&(up - DEFAULT_RATING)), "{up}");
        assert!((600.0..640.0).contains(&(DEFAULT_RATING - down)), "{down}");
    }

    fn uid(n: u8) -> Uuid {
        Uuid::from_bytes([n; 16])
    }

    struct Set {
        p: [Uuid; 2],
        t0: DateTime<Utc>,
        games: Vec<GameReport>,
        leaves: Vec<LeaveReport>,
        seen: Seen,
    }

    impl Set {
        fn new() -> Set {
            Set {
                p: [uid(1), uid(2)],
                t0: DateTime::parse_from_rfc3339("2026-10-08T12:00:00Z").unwrap().into(),
                games: vec![],
                leaves: vec![],
                seen: Seen::default(),
            }
        }
        /// Whether player `p`'s game is connected to mm.
        fn online(&mut self, p: usize, on: bool) -> &mut Self {
            let u = self.p[p];
            self.seen.online.retain(|(x, _)| *x != u);
            self.seen.online.push((u, on));
            self
        }
        /// Player `p`'s game stopped running (still connected to mm) at minute `min`.
        fn stalled(&mut self, p: usize, min: i64) -> &mut Self {
            let (u, since) = (self.p[p], self.at(min));
            self.seen.stalled.push((u, since));
            self
        }
        /// Player `by`'s game told mm game `g` was won by `w` (None: draw).
        fn told_mm(&mut self, by: usize, g: u32, w: Option<usize>) -> &mut Self {
            self.seen.games.push(SeenGame { game_index: g, player: self.p[by], winner: w.map(|i| self.p[i]) });
            self
        }
        fn at(&self, min: i64) -> DateTime<Utc> {
            self.t0 + Duration::minutes(min)
        }
        /// Player `by` reports game `g` won by player `w` (None: draw) at minute `min`.
        fn game(&mut self, by: usize, g: u32, w: Option<usize>, min: i64) -> &mut Self {
            let r = GameReport { game_index: g, reporter: self.p[by], winner: w.map(|i| self.p[i]), at: self.at(min) };
            self.games.push(r);
            self
        }
        /// Both report game `g` won by `w`.
        fn both(&mut self, g: u32, w: Option<usize>, min: i64) -> &mut Self {
            self.game(0, g, w, min).game(1, g, w, min)
        }
        fn leave(&mut self, by: usize, kind: Leave, min: i64) -> &mut Self {
            let r = LeaveReport {
                reporter: self.p[by],
                kind,
                at: self.at(min),
                before_stage_select: false,
                early: Some(false),
                cause: None,
            };
            self.leaves.push(r);
            self
        }
        /// Player `by` leaves before their game was sent to the stage select.
        fn leave_early(&mut self, by: usize, min: i64) -> &mut Self {
            let r = LeaveReport {
                reporter: self.p[by],
                kind: Leave::Left,
                at: self.at(min),
                before_stage_select: true,
                early: None,
                cause: None,
            };
            self.leaves.push(r);
            self
        }
        /// Player `by`'s game reports a leave `kind` (not `Left`) at second `sec`, saying its cause
        /// (`MatchQuality`) and whether it came early in the set.
        fn report(&mut self, by: usize, kind: Leave, cause: Option<Cause>, early: bool, sec: i64) -> &mut Self {
            let r = LeaveReport {
                reporter: self.p[by],
                kind,
                at: self.t0 + Duration::seconds(sec),
                before_stage_select: false,
                early: Some(early),
                cause,
            };
            self.leaves.push(r);
            self
        }
        /// mm heard nothing from player `p`'s game from second `from` to `to`.
        fn trouble(&mut self, p: usize, from: i64, to: i64) -> &mut Self {
            self.net(p, from, to, true)
        }
        /// Player `p`'s round trip to mm jumped from second `from` to `to`.
        fn lag(&mut self, p: usize, from: i64, to: i64) -> &mut Self {
            self.net(p, from, to, false)
        }
        fn net(&mut self, p: usize, from: i64, to: i64, silence: bool) -> &mut Self {
            let t = NetTrouble {
                player: self.p[p],
                from: self.t0 + Duration::seconds(from),
                to: self.t0 + Duration::seconds(to),
                silence,
            };
            self.seen.trouble.push(t);
            self
        }
        fn at_min(&self, min: i64) -> Outcome {
            resolve(self.p, self.t0, &self.games, &self.leaves, &self.seen, self.at(min), Timing::default())
        }
        fn at_sec(&self, sec: i64) -> Outcome {
            let now = self.t0 + Duration::seconds(sec);
            resolve(self.p, self.t0, &self.games, &self.leaves, &self.seen, now, Timing::default())
        }
    }

    /// Bug report #717's void: a stored value and its replay an ulp apart are the same; a real change is not.
    #[test]
    fn a_replay_matches_a_stored_value_to_its_last_bits() {
        assert!(same_value(45.23747320528387, 45.23747320528386));
        assert!(same_value(1646.82, 1646.82));
        assert!(!same_value(45.2374732, 45.2374733));
        assert!(!same_value(1253.1081897559534, 1253.1081997559534));
    }

    #[test]
    fn two_wins_take_the_set() {
        let mut s = Set::new();
        s.both(1, Some(0), 5);
        assert_eq!(s.at_min(5), Outcome::InProgress { wins: [1, 0] });
        s.both(2, Some(1), 10);
        assert_eq!(s.at_min(10), Outcome::InProgress { wins: [1, 1] });
        s.both(3, Some(1), 15);
        let o = s.at_min(15);
        assert_eq!(o, Outcome::Complete { winner: s.p[1], loser: s.p[0], wins: [1, 2] });
        assert_eq!(o.status(), "COMPLETE");
        assert_eq!(scores(s.p, &o), [Some(0.0), Some(1.0)]);
    }

    #[test]
    fn a_draw_is_replayed() {
        let mut s = Set::new();
        s.both(1, Some(0), 5).both(2, None, 10).both(3, Some(1), 15);
        assert_eq!(s.at_min(15), Outcome::InProgress { wins: [1, 1] });
        s.both(4, Some(0), 20);
        assert_eq!(s.at_min(20), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 1] });
    }

    #[test]
    fn disagreeing_reports_void_the_set_for_review() {
        let mut s = Set::new();
        s.both(1, Some(0), 5).game(0, 2, Some(0), 10).game(1, 2, Some(1), 10);
        let o = s.at_min(10);
        assert!(matches!(o, Outcome::Void { status: "ERROR", .. }), "{o:?}");
        assert_eq!(scores(s.p, &o), [None, None]);
    }

    #[test]
    fn a_lone_report_counts_after_the_grace_period() {
        let mut s = Set::new();
        s.both(1, Some(0), 5).game(0, 2, Some(0), 10);
        assert_eq!(s.at_min(11), Outcome::InProgress { wins: [1, 0] });
        assert_eq!(s.at_min(12), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
        // The other report arriving in time and agreeing is the same result, at once.
        let mut s = Set::new();
        s.both(1, Some(0), 5).game(0, 2, Some(0), 10).game(1, 2, Some(0), 11);
        assert_eq!(s.at_min(11), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
    }

    /// The cheat this closes: a player reports their own wins as the set starts. The other
    /// player's game is connected to mm and still playing, so the reports wait for it.
    #[test]
    fn a_lone_report_waits_while_the_other_players_game_is_connected() {
        let mut s = Set::new();
        s.online(0, true).online(1, true).game(0, 1, Some(0), 0).game(0, 2, Some(0), 0);
        assert_eq!(s.at_min(5), Outcome::InProgress { wins: [0, 0] });
        // The other player's game ends game 1 the other way: their game's word to mm is enough,
        // before their own report comes.
        s.told_mm(1, 1, Some(1));
        let o = s.at_min(6);
        assert!(matches!(o, Outcome::Void { status: "ERROR", .. }), "{o:?}");
        // With nothing more, the set is orphaned: nobody is rated.
        let mut s = Set::new();
        s.online(0, true).online(1, true).game(0, 1, Some(0), 0);
        assert_eq!(s.at_min(29), Outcome::InProgress { wins: [0, 0] });
        let o = s.at_min(30);
        assert!(matches!(o, Outcome::Void { status: "ORPHANED", .. }), "{o:?}");
        assert_eq!(scores(s.p, &o), [None, None]);
    }

    #[test]
    fn a_lone_report_counts_when_the_other_players_game_agrees_or_is_gone() {
        // The other player's game told mm the same result: counts at once.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 5).game(0, 2, Some(0), 10).told_mm(1, 2, Some(0));
        assert_eq!(s.at_min(10), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
        // A draw it agrees on is replayed as any draw.
        let mut s = Set::new();
        s.online(0, true).online(1, true).game(0, 1, None, 5).told_mm(1, 1, None);
        assert_eq!(s.at_min(5), Outcome::InProgress { wins: [0, 0] });
        // The other player's game left mm (closed, crashed): the grace period, as before.
        let mut s = Set::new();
        s.online(0, true).online(1, false).both(1, Some(0), 5).game(0, 2, Some(0), 10);
        assert_eq!(s.at_min(11), Outcome::InProgress { wins: [1, 0] });
        assert_eq!(s.at_min(12), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
        // What the reporter's own game told mm proves nothing.
        let mut s = Set::new();
        s.online(0, true).online(1, true).game(0, 1, Some(0), 0).told_mm(0, 1, Some(0));
        assert_eq!(s.at_min(5), Outcome::InProgress { wins: [0, 0] });
    }

    #[test]
    fn opponent_left_about_a_connected_player_blames_nobody() {
        let mut s = Set::new();
        s.online(0, true).online(1, true).leave(0, Leave::OpponentLeft, 0);
        assert_eq!(s.at_min(5), Outcome::InProgress { wins: [0, 0] });
        let o = s.at_min(30);
        assert!(matches!(o, Outcome::Void { status: "ORPHANED", .. }), "{o:?}");
        // Gone from mm: abandoned after the grace period, as before.
        let mut s = Set::new();
        s.online(0, true).online(1, false).both(1, Some(0), 1).leave(0, Leave::OpponentLeft, 2);
        assert_eq!(s.at_min(3), Outcome::InProgress { wins: [1, 0] });
        assert_eq!(s.at_min(4), Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [1, 0], fault: None });
    }

    /// Bug report #105 (2026-10-22): the opponent's game froze 18 s into game 2 and stayed
    /// connected to mm for 19 minutes; the set waited all that time (and was orphaned had the
    /// window stayed open 30). A game that had stopped running when the report was made is gone.
    #[test]
    fn opponent_left_about_a_frozen_game_abandons_at_once() {
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 1).stalled(1, 4).leave(0, Leave::OpponentLeft, 4);
        assert_eq!(s.at_min(4), Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [1, 0], fault: None });
        // Either player.
        let mut s = Set::new();
        s.online(0, true).online(1, true).stalled(0, 2).leave(1, Leave::OpponentLeft, 3);
        assert_eq!(s.at_min(3), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 0], fault: None });
        // A game that stopped running only after the report was running when it was made: the
        // report may be untrue, so nobody is blamed, as for any connected game.
        let mut s = Set::new();
        s.online(0, true).online(1, true).leave(0, Leave::OpponentLeft, 4).stalled(1, 5);
        assert_eq!(s.at_min(6), Outcome::InProgress { wins: [0, 0] });
        assert!(matches!(s.at_min(34), Outcome::Void { status: "ORPHANED", .. }));
        // Its own "opponent left" (it ran again, saw the link gone) is the broken connection.
        let mut s = Set::new();
        s.online(0, true).online(1, true).stalled(1, 4).leave(0, Leave::OpponentLeft, 4);
        s.leave(1, Leave::OpponentLeft, 5);
        assert!(matches!(s.at_min(5), Outcome::Void { status: "TERMINATED", .. }));
    }

    #[test]
    fn a_lone_report_counts_at_once_when_the_other_players_game_is_frozen() {
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 5).stalled(1, 9).game(0, 2, Some(0), 10);
        assert_eq!(s.at_min(10), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
        // Frozen only after the report: it waits, as for a running game.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 5).game(0, 2, Some(0), 10).stalled(1, 11);
        assert_eq!(s.at_min(12), Outcome::InProgress { wins: [1, 0] });
    }

    /// Bug report #519 (2026-12-08): the loser closed their game on their last stock, its "left"
    /// 0.4 s after the winner's report of game 3 and no game 3 report of its own. The set waited
    /// the grace period (the history showing 1-1 meanwhile); with the "left" first it was the
    /// leaver's abandon at once. Their own "left" says no report of theirs is coming.
    #[test]
    fn a_lone_report_counts_at_once_when_the_other_player_left() {
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(1), 3).both(2, Some(0), 7);
        s.game(0, 3, Some(0), 10).leave(1, Leave::Left, 10);
        assert_eq!(s.at_min(10), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 1] });
        // A lone report against its own reporter counts as well: the game the leaver won.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(1), 3).game(0, 2, Some(1), 7).leave(1, Leave::Left, 7);
        assert_eq!(s.at_min(7), Outcome::Complete { winner: s.p[1], loser: s.p[0], wins: [0, 2] });
        // What the leaver's game told mm still decides against the report.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(1), 3).game(0, 2, Some(0), 7).told_mm(1, 2, Some(1));
        s.leave(1, Leave::Left, 7);
        assert!(matches!(s.at_min(7), Outcome::Void { status: "ERROR", .. }));
        // The reporter's own "left" proves nothing about the other's game: it waits, as before.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 3).game(0, 2, Some(0), 7).leave(0, Leave::Left, 7);
        assert_eq!(s.at_min(7), Outcome::InProgress { wins: [1, 0] });
    }

    #[test]
    fn games_count_in_order() {
        // Game 2 waits for its second report; game 3's reports do not jump ahead of it.
        let mut s = Set::new();
        s.both(1, Some(0), 5).game(0, 2, Some(1), 10).both(3, Some(1), 11);
        assert_eq!(s.at_min(11), Outcome::InProgress { wins: [1, 0] });
        assert_eq!(s.at_min(12), Outcome::Complete { winner: s.p[1], loser: s.p[0], wins: [1, 2] });
    }

    #[test]
    fn leaving_abandons_the_set() {
        // After a game: the leaver loses, the other player wins.
        let mut s = Set::new();
        s.both(1, Some(0), 5).leave(0, Leave::Left, 6);
        let o = s.at_min(6);
        assert_eq!(o, Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [1, 0], fault: None });
        assert_eq!(o.status(), "ABANDONED");
        assert_eq!(scores(s.p, &o), [Some(0.0), Some(1.0)]);
        // Before any game (quitting game 1, or leaving once the opponent's name shows): the leaver
        // still loses, and the other player wins.
        let mut s = Set::new();
        s.leave(1, Leave::Left, 1);
        let o = s.at_min(1);
        assert_eq!(o, Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [0, 0], fault: None });
        assert_eq!(scores(s.p, &o), [Some(1.0), Some(0.0)]);
    }

    #[test]
    fn opponent_left_needs_the_grace_period_and_no_counter_report() {
        // Player 1 says player 0 left; player 0 says nothing: player 0 abandoned.
        let mut s = Set::new();
        s.both(1, Some(1), 5).leave(1, Leave::OpponentLeft, 7);
        assert_eq!(s.at_min(8), Outcome::InProgress { wins: [0, 1] });
        assert_eq!(s.at_min(9), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 1], fault: None });
        // Both say the other left: the connection broke, nobody is blamed.
        let mut s = Set::new();
        s.both(1, Some(1), 5).leave(1, Leave::OpponentLeft, 7).leave(0, Leave::OpponentLeft, 7);
        let o = s.at_min(7);
        assert!(matches!(o, Outcome::Void { status: "TERMINATED", .. }), "{o:?}");
        // Their own "left" settles it at once.
        let mut s = Set::new();
        s.leave(1, Leave::OpponentLeft, 7).leave(0, Leave::Left, 7);
        assert_eq!(s.at_min(7), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 0], fault: None });
    }

    #[test]
    fn leaving_before_the_stage_select_rates_nobody() {
        // Bug report #37: the search cancelled 0.2 s after the match was made; the opponent's
        // "opponent left" came 22 s later.
        let mut s = Set::new();
        s.leave_early(0, 0).leave(1, Leave::OpponentLeft, 1);
        let o = s.at_min(1);
        assert_eq!(
            o,
            Outcome::Void { status: "TERMINATED", reason: LEFT_BEFORE_STAGE_SELECT.into(), wins: [0, 0], fault: None }
        );
        assert_eq!(scores(s.p, &o), [None, None]);
        // Settled at once, before the opponent says anything.
        let mut s = Set::new();
        s.leave_early(1, 0);
        assert!(matches!(s.at_min(0), Outcome::Void { status: "TERMINATED", .. }));
        // After a game it is an abandon as any other leave (a later game's CSS is past the stage
        // select anyway).
        let mut s = Set::new();
        s.both(1, Some(0), 5).leave_early(1, 6);
        assert_eq!(s.at_min(6), Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [1, 0], fault: None });
        // A drawn game counts as played.
        let mut s = Set::new();
        s.both(1, None, 5).leave_early(1, 6);
        assert_eq!(s.at_min(6), Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [0, 0], fault: None });
        // Without the leaver's own report (an old client, a crash) the opponent's report decides,
        // as before.
        let mut s = Set::new();
        s.leave(1, Leave::OpponentLeft, 1);
        assert_eq!(s.at_min(3), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 0], fault: None });
    }

    #[test]
    fn an_abort_for_match_quality_voids_the_set() {
        // Bug report #182: game 1 won by player 1, game 2 aborted 20 s in; both games say so.
        let mut s = Set::new();
        s.both(1, Some(1), 5).leave(0, Leave::MatchQuality, 7).leave(1, Leave::MatchQuality, 7);
        let o = s.at_min(7);
        assert_eq!(
            o,
            Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins: [0, 1], fault: None }
        );
        assert_eq!(scores(s.p, &o), [None, None]);
        // One player's report waits a little for the other's (its cause may blame its own PC),
        // then is enough (the other's abort never came, its game saw the connection go).
        let mut s = Set::new();
        s.leave(1, Leave::MatchQuality, 2);
        assert_eq!(s.at_min(3), Outcome::InProgress { wins: [0, 0] });
        assert_eq!(
            s.at_min(4),
            Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins: [0, 0], fault: None }
        );
        let mut s = Set::new();
        s.leave(0, Leave::OpponentLeft, 2).leave(1, Leave::MatchQuality, 2);
        assert_eq!(
            s.at_min(2),
            Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins: [0, 0], fault: None }
        );
        // A player who left before it abandoned the set; a "left" after it changes nothing.
        let mut s = Set::new();
        s.leave(0, Leave::Left, 2).leave(1, Leave::MatchQuality, 3);
        assert_eq!(s.at_min(3), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 0], fault: None });
        let mut s = Set::new();
        s.leave(1, Leave::MatchQuality, 2).leave(0, Leave::Left, 3);
        assert!(matches!(s.at_min(3), Outcome::Void { status: "TERMINATED", .. }));
        // A set decided before it stays decided.
        let mut s = Set::new();
        s.both(1, Some(0), 5).both(2, Some(0), 10).leave(1, Leave::MatchQuality, 11);
        assert_eq!(s.at_min(11), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
        assert_eq!(Leave::parse("match_quality"), Some(Leave::MatchQuality));
        assert_eq!(Leave::MatchQuality.as_str(), "match_quality");
    }

    #[test]
    fn a_set_cancelled_at_its_last_desync_is_void() {
        // Card 1012: game 1 won by player 1, then game 2 desynced three times; both games say so.
        let void = |wins| Outcome::Void { status: "TERMINATED", reason: DESYNCED.into(), wins, fault: None };
        let mut s = Set::new();
        s.both(1, Some(1), 5).leave(0, Leave::Desync, 7).leave(1, Leave::Desync, 7);
        let o = s.at_min(7);
        assert_eq!(o, void([0, 1]));
        assert_eq!(scores(s.p, &o), [None, None]);
        // One game's word is enough, also beside the other's "opponent left" (it went on to play
        // the game again, alone) or a "left" after it.
        let mut s = Set::new();
        s.leave(1, Leave::Desync, 2);
        assert_eq!(s.at_min(2), void([0, 0]));
        let mut s = Set::new();
        s.leave(0, Leave::OpponentLeft, 2).leave(1, Leave::Desync, 2);
        assert_eq!(s.at_min(2), void([0, 0]));
        let mut s = Set::new();
        s.leave(1, Leave::Desync, 2).leave(0, Leave::Left, 3);
        assert_eq!(s.at_min(3), void([0, 0]));
        // A player who left before it abandoned the set.
        let mut s = Set::new();
        s.leave(0, Leave::Left, 2).leave(1, Leave::Desync, 3);
        assert_eq!(s.at_min(3), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 0], fault: None });
        // A set decided before it stays decided.
        let mut s = Set::new();
        s.both(1, Some(0), 5).both(2, Some(0), 10).leave(1, Leave::Desync, 11);
        assert_eq!(s.at_min(11), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
        assert_eq!(Leave::parse("desync"), Some(Leave::Desync));
        assert_eq!(Leave::Desync.as_str(), "desync");
    }

    #[test]
    fn a_set_declined_at_its_ping_check_is_void() {
        // Bug report #226: either player cancels at the set's ping check; both games report it.
        let void =
            |wins| Outcome::Void { status: "TERMINATED", reason: HIGH_PING_NOT_PLAYED.into(), wins, fault: None };
        let mut s = Set::new();
        s.leave(0, Leave::PingDeclined, 1).leave(1, Leave::PingDeclined, 1);
        let o = s.at_min(1);
        assert_eq!(o, void([0, 0]));
        assert_eq!(scores(s.p, &o), [None, None]);
        // One report is enough, at once: nobody waits for the other's.
        let mut s = Set::new();
        s.leave(1, Leave::PingDeclined, 1);
        assert_eq!(s.at_min(1), void([0, 0]));
        // Whatever else came: the other player left (or their game saw this one go) meanwhile.
        let mut s = Set::new();
        s.leave(0, Leave::PingDeclined, 1).leave(1, Leave::Left, 1);
        assert_eq!(s.at_min(1), void([0, 0]));
        let mut s = Set::new();
        s.leave(0, Leave::OpponentLeft, 1).leave(1, Leave::PingDeclined, 1);
        assert_eq!(s.at_min(1), void([0, 0]));
        // Not once a game was played (a modified game cannot void a set it is losing).
        let mut s = Set::new();
        s.both(1, Some(1), 5).leave(0, Leave::PingDeclined, 6).leave(0, Leave::Left, 6);
        assert_eq!(s.at_min(6), Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 1], fault: None });
        assert_eq!(Leave::parse("ping_declined"), Some(Leave::PingDeclined));
        assert_eq!(Leave::PingDeclined.as_str(), "ping_declined");
    }

    /// 2026-10-29: a game that starts fast and is slowed down on purpose is that player's loss; a
    /// game slow from the start of game 1 is not on purpose.
    #[test]
    fn an_abort_on_ones_own_pc_is_their_loss_after_the_first_seconds() {
        // Player 1 won game 1; player 0's PC falls behind in game 2 and its game says so.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(1), 5);
        s.report(0, Leave::MatchQuality, Some(Cause::OwnPc), false, 400);
        let o = s.at_sec(400);
        assert_eq!(
            o,
            Outcome::Abandoned { leaver: s.p[0], other: s.p[1], wins: [0, 1], fault: Some(Fault::MatchQuality) }
        );
        assert_eq!(scores(s.p, &o), [Some(0.0), Some(1.0)]);
        assert_eq!(o.fault(), Some(s.p[0]));
        // The other game's word that it was player 0's PC is not enough on its own: it waits for
        // player 0's own report, which says so.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(1), 5);
        s.report(1, Leave::MatchQuality, Some(Cause::PeerPc), false, 400);
        assert_eq!(s.at_sec(401), Outcome::InProgress { wins: [0, 1] });
        s.report(0, Leave::MatchQuality, Some(Cause::OwnPc), false, 401);
        assert!(matches!(s.at_sec(401), Outcome::Abandoned { fault: Some(Fault::MatchQuality), .. }));
        // Player 0's report never comes: a void if their game is still with mm, their loss if it
        // is gone.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(1), 5);
        s.report(1, Leave::MatchQuality, Some(Cause::PeerPc), false, 400);
        assert_eq!(
            s.at_sec(530),
            Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins: [0, 1], fault: None }
        );
        s.online(0, false);
        assert_eq!(s.at_sec(530).fault(), Some(s.p[0]));
        assert_eq!(s.at_sec(519), Outcome::InProgress { wins: [0, 1] });
        // Early in the set (game 1's first seconds, or a game 1 poor from its start): void, but
        // counted against player 0.
        let mut s = Set::new();
        s.report(0, Leave::MatchQuality, Some(Cause::OwnPc), true, 60);
        let o = s.at_sec(60);
        assert_eq!(
            o,
            Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins: [0, 0], fault: Some(s.p[0]) }
        );
        assert_eq!(scores(s.p, &o), [None, None]);
        // Either game saying early is enough; an older game that does not say is early.
        let mut s = Set::new();
        s.both(1, Some(1), 5);
        s.report(0, Leave::MatchQuality, Some(Cause::OwnPc), false, 400).report(
            1,
            Leave::MatchQuality,
            None,
            true,
            400,
        );
        assert!(matches!(s.at_sec(400), Outcome::Void { fault: Some(_), .. }));
        let mut s = Set::new();
        s.both(1, Some(1), 5).report(0, Leave::MatchQuality, Some(Cause::OwnPc), false, 420);
        let old = LeaveReport { early: None, ..s.leaves[0].clone() };
        s.leaves.push(LeaveReport { reporter: s.p[1], cause: None, ..old });
        assert!(matches!(s.at_min(7), Outcome::Void { fault: Some(_), .. }));
        // Both PCs fell behind: nobody is blamed.
        let mut s = Set::new();
        s.report(0, Leave::MatchQuality, Some(Cause::OwnPc), false, 400).report(
            1,
            Leave::MatchQuality,
            Some(Cause::OwnPc),
            false,
            400,
        );
        assert_eq!(
            s.at_sec(400),
            Outcome::Void { status: "TERMINATED", reason: MATCH_QUALITY_LOW.into(), wins: [0, 0], fault: None }
        );
    }

    #[test]
    fn an_abort_on_ones_own_connection_is_their_loss() {
        // The link stalled (both games say "link"); mm saw player 1's connection go silent for a
        // few seconds twice before the abort, player 0's never.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 5).trouble(1, 380, 383).trouble(1, 386, 389);
        s.report(0, Leave::MatchQuality, Some(Cause::Link), false, 392);
        let o = s.at_sec(392);
        assert_eq!(
            o,
            Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [1, 0], fault: Some(Fault::MatchQuality) }
        );
        // Both connections in trouble, or neither: nobody is blamed (after the wait for the other
        // game's report).
        let mut s = Set::new();
        s.trouble(1, 380, 383).trouble(0, 350, 351);
        s.report(0, Leave::MatchQuality, Some(Cause::Link), false, 392).report(
            1,
            Leave::MatchQuality,
            Some(Cause::Link),
            false,
            392,
        );
        assert_eq!(s.at_sec(392).fault(), None);
        let mut s = Set::new();
        s.trouble(1, 200, 230);
        s.report(0, Leave::MatchQuality, Some(Cause::Link), false, 392).report(
            1,
            Leave::MatchQuality,
            Some(Cause::Link),
            false,
            392,
        );
        assert!(
            matches!(s.at_sec(392), Outcome::Void { status: "TERMINATED", fault: None, .. }),
            "trouble long before"
        );
        // A blip of a second on one connection blames nobody.
        let mut s = Set::new();
        s.trouble(0, 385, 386);
        s.report(0, Leave::MatchQuality, Some(Cause::Link), false, 392).report(
            1,
            Leave::MatchQuality,
            Some(Cause::Link),
            false,
            392,
        );
        assert_eq!(s.at_sec(392).fault(), None);
        // A PC that says it fell behind decides it, whatever mm saw of the other's connection.
        let mut s = Set::new();
        s.trouble(1, 380, 383);
        s.report(0, Leave::MatchQuality, Some(Cause::OwnPc), false, 392);
        assert_eq!(s.at_sec(392).fault(), Some(s.p[0]));
    }

    /// 2026-10-29: a connection lost on a player's own end (a pulled cable) can be on purpose only
    /// after the first game's first 10-15 s.
    #[test]
    fn a_connection_lost_on_ones_own_end_is_their_loss() {
        // Player 1 pulls the cable in game 2: mm sees their connection go, and both games say the
        // other left (player 1's once it is back).
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 5).trouble(1, 400, 410);
        s.report(0, Leave::OpponentLeft, None, false, 407).report(1, Leave::OpponentLeft, None, false, 430);
        let o = s.at_sec(430);
        assert_eq!(
            o,
            Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [1, 0], fault: Some(Fault::Connection) }
        );
        // Back with mm but no report of its own: decided at once all the same.
        let mut s = Set::new();
        s.online(0, true).online(1, true).both(1, Some(0), 5).trouble(1, 400, 410);
        s.report(0, Leave::OpponentLeft, None, false, 407);
        assert_eq!(s.at_sec(420).fault(), Some(s.p[1]));
        // Gone from mm for good: abandoned after the grace period, as before, now counted as their
        // connection.
        let mut s = Set::new();
        s.online(0, true).online(1, false).trouble(1, 400, 410);
        s.report(0, Leave::OpponentLeft, None, false, 407);
        assert_eq!(s.at_sec(420), Outcome::InProgress { wins: [0, 0] });
        assert_eq!(
            s.at_sec(530),
            Outcome::Abandoned { leaver: s.p[1], other: s.p[0], wins: [0, 0], fault: Some(Fault::Connection) }
        );
        // In game 1's first seconds: void, counted against them.
        let mut s = Set::new();
        s.trouble(1, 100, 110);
        s.report(0, Leave::OpponentLeft, None, true, 107).report(1, Leave::OpponentLeft, None, true, 130);
        assert_eq!(
            s.at_sec(130),
            Outcome::Void { status: "TERMINATED", reason: CONNECTION_BROKE.into(), wins: [0, 0], fault: Some(s.p[1]) }
        );
        // Both connections went, or neither (the link between them broke): nobody is blamed.
        let mut s = Set::new();
        s.trouble(1, 400, 410).trouble(0, 401, 409);
        s.report(0, Leave::OpponentLeft, None, false, 407).report(1, Leave::OpponentLeft, None, false, 407);
        assert_eq!(
            s.at_sec(407),
            Outcome::Void { status: "TERMINATED", reason: CONNECTION_BROKE.into(), wins: [0, 0], fault: None }
        );
    }

    /// Board card 3039, 2027-01-02: player 1's game stood still on the results screen after game 1
    /// until its session gave up, while player 0's was already at game 2's stage select. Player 0
    /// lost the set: their round trip had jumped for 3 s, 40 s before the end.
    #[test]
    fn a_ping_jump_or_an_old_silence_does_not_lose_a_broken_connection() {
        let broke = |wins| Outcome::Void { status: "TERMINATED", reason: CONNECTION_BROKE.into(), wins, fault: None };
        let end = |s: &mut Set| {
            s.report(0, Leave::OpponentLeft, None, false, 440).report(1, Leave::OpponentLeft, None, false, 440);
            s.at_sec(440)
        };
        let set = || {
            let mut s = Set::new();
            s.online(0, true).online(1, true).both(1, Some(0), 5);
            s
        };
        // Without the jump it was nobody's doing, and so it is with it.
        assert_eq!(end(&mut set()), broke([1, 0]));
        assert_eq!(end(set().lag(0, 397, 400)), broke([1, 0]));
        // Nor does a jump right at the end, or a silence long over.
        assert_eq!(end(set().lag(0, 430, 440)), broke([1, 0]));
        assert_eq!(end(set().trouble(0, 380, 400)), broke([1, 0]));
        // A jump of one player's does not hide the other's silence.
        assert_eq!(end(set().lag(0, 430, 440).trouble(1, 433, 440)).fault(), Some(set().p[1]));
        // One report, the other game connected: still nobody.
        let mut s = set();
        s.lag(0, 397, 400).report(1, Leave::OpponentLeft, None, false, 440);
        assert_eq!(s.at_sec(600).fault(), None);
        // A game aborted for its match quality still counts the jump.
        let mut s = set();
        s.lag(0, 397, 400);
        for p in 0..2 {
            s.report(p, Leave::MatchQuality, Some(Cause::Link), false, 440);
        }
        assert_eq!(s.at_sec(440).fault(), Some(s.p[0]));
    }

    #[test]
    fn a_finished_set_ignores_later_leaves() {
        let mut s = Set::new();
        s.both(1, Some(0), 5).both(2, Some(0), 10).leave(1, Leave::OpponentLeft, 11);
        assert_eq!(s.at_min(20), Outcome::Complete { winner: s.p[0], loser: s.p[1], wins: [2, 0] });
    }

    #[test]
    fn a_silent_set_is_orphaned() {
        let s = Set::new();
        assert_eq!(s.at_min(29), Outcome::InProgress { wins: [0, 0] });
        assert!(matches!(s.at_min(30), Outcome::Void { status: "ORPHANED", .. }));
        let mut s = Set::new();
        s.both(1, Some(0), 20);
        assert_eq!(s.at_min(49), Outcome::InProgress { wins: [1, 0] });
        assert!(matches!(s.at_min(50), Outcome::Void { status: "ORPHANED", wins: [1, 0], .. }));
    }

    #[test]
    fn unrated_matches_count_agreeing_and_lone_reports() {
        let mut s = Set::new();
        // Game 1 agreed, game 2 only one report, game 3 a draw, game 4 disagreeing,
        // game 12 (past a best of three) agreed.
        s.both(1, Some(0), 1).game(1, 2, Some(1), 2).both(3, None, 3);
        s.game(0, 4, Some(0), 4).game(1, 4, Some(1), 4).both(12, Some(1), 12);
        assert_eq!(count_wins(&s.p, &s.games), vec![1, 2]);
        // Strangers' reports and winners who are not players count for nobody.
        s.games.push(GameReport { game_index: 20, reporter: uid(9), winner: Some(s.p[0]), at: s.at(20) });
        s.games.push(GameReport { game_index: 21, reporter: s.p[0], winner: Some(uid(9)), at: s.at(21) });
        assert_eq!(count_wins(&s.p, &s.games), vec![1, 2]);
        assert_eq!(count_wins(&s.p, &[]), vec![0, 0]);
    }

    #[test]
    fn strangers_and_bad_winners_are_ignored() {
        let mut s = Set::new();
        s.both(1, Some(0), 5);
        s.games.push(GameReport { game_index: 2, reporter: uid(9), winner: Some(s.p[1]), at: s.at(6) });
        s.games.push(GameReport { game_index: 2, reporter: s.p[0], winner: Some(uid(9)), at: s.at(6) });
        assert_eq!(s.at_min(20), Outcome::InProgress { wins: [1, 0] });
    }
    // ------------------------------------------------------------ ranks

    fn rank(tier: Tier, division: Option<u8>) -> Rank {
        (0..RANK_FLOORS.len() as i16)
            .filter_map(Rank::from_index)
            .find(|r| r.tier() == tier && r.division() == division)
            .unwrap()
    }

    #[test]
    fn ranks_by_rating() {
        assert_eq!(Rank::for_rating(-50.0), Rank::LOWEST);
        assert_eq!(Rank::for_rating(1049.9), rank(Tier::Bronze, Some(3)));
        assert_eq!(Rank::for_rating(1050.0), rank(Tier::Bronze, Some(2)));
        assert_eq!(Rank::for_rating(1149.0), rank(Tier::Bronze, Some(1)));
        assert_eq!(Rank::for_rating(1150.0), rank(Tier::Silver, Some(3)));
        // A new player's rating is Gold 1.
        assert_eq!(Rank::for_rating(DEFAULT_RATING), rank(Tier::Gold, Some(1)));
        assert_eq!(Rank::for_rating(1450.0), rank(Tier::Emerald, Some(3)));
        assert_eq!(Rank::for_rating(1625.0), rank(Tier::Diamond, Some(3)));
        assert_eq!(Rank::for_rating(1999.0), rank(Tier::Diamond, Some(1)));
        assert_eq!(Rank::for_rating(2000.0), rank(Tier::Master, Some(3)));
        assert_eq!(Rank::for_rating(2249.0), rank(Tier::Master, Some(1)));
        assert_eq!(Rank::for_rating(2250.0), Rank::HIGHEST);
        assert_eq!(Rank::HIGHEST.tier(), Tier::Legendary);
        assert_eq!(Rank::HIGHEST.division(), None);
        assert_eq!(Rank::for_rating(3000.0), Rank::HIGHEST);
        for w in RANK_FLOORS.windows(2) {
            assert!(w[0] < w[1]);
        }
        for i in 0..RANK_FLOORS.len() as i16 {
            assert_eq!(Rank::from_index(i).unwrap().index(), i);
        }
        assert_eq!(Rank::from_index(19), None);
        assert_eq!(Rank::from_index(-1), None);
    }

    #[test]
    fn promotion_skips_divisions_and_demotion_waits_for_the_buffer() {
        let g3 = rank(Tier::Gold, Some(3)); // 1300
                                            // Up: the highest division reached.
        assert_eq!(held_rank(g3, 1460.0), rank(Tier::Emerald, Some(3)));
        let e3 = rank(Tier::Emerald, Some(3)); // 1450
                                               // Down: kept until 50 below the floor...
        assert_eq!(held_rank(e3, 1440.0), e3);
        assert_eq!(held_rank(e3, 1400.0), e3);
        // ...then one division (Gold 1, though the rating is already Gold 2's).
        assert_eq!(held_rank(e3, 1399.0), rank(Tier::Gold, Some(1)));
        // From Gold 1 (1400) the next drop needs below 1350.
        let g1 = rank(Tier::Gold, Some(1));
        assert_eq!(held_rank(g1, 1350.0), g1);
        assert_eq!(held_rank(g1, 1349.0), rank(Tier::Gold, Some(2)));
        // A collapse never shows a rank above what rating + buffer reaches.
        assert_eq!(held_rank(rank(Tier::Master, Some(3)), 1500.0), rank(Tier::Emerald, Some(2)));
        // Legendary keeps its buffer too.
        assert_eq!(held_rank(Rank::HIGHEST, 2200.0), Rank::HIGHEST);
        assert_eq!(held_rank(Rank::HIGHEST, 2199.0), rank(Tier::Master, Some(1)));
    }

    #[test]
    fn placement_takes_five_sets_counting_down() {
        for n in 0..PLACEMENT_SETS {
            assert!(!placed(n));
            assert_eq!(sets_to_place(n), PLACEMENT_SETS - n);
        }
        assert_eq!(sets_to_place(0), 5);
        assert!(placed(PLACEMENT_SETS));
        assert_eq!(sets_to_place(PLACEMENT_SETS), 0);
        assert_eq!(sets_to_place(500), 0);
        // Lopsided sets against other new players place at five too, whatever the RD.
        let (mut st, mut rating) = (TierState::default(), DEFAULT_RATING);
        for n in 0..PLACEMENT_SETS {
            st = st.after_set(n, rating, rating - 5.0, (1900.0, RD_START));
            rating -= 5.0;
            assert_eq!(st.rank.is_some(), n + 1 == PLACEMENT_SETS, "after set {}", n + 1);
        }
        // The RD only falls, never below the floor.
        assert!(rd_after(100.0, 1400.0, 1400.0, 50.0) < 100.0);
        assert!(rd_after(RD_MIN, 1400.0, 1400.0, 50.0) >= RD_MIN);
    }

    #[test]
    fn a_player_places_then_holds_their_rank() {
        let mut st = TierState::default();
        let mut rating = DEFAULT_RATING;
        for n in 0..5 {
            let after = rating + 60.0;
            st = st.after_set(n, rating, after, (rating, 80.0));
            rating = after;
            assert_eq!(st.rank.is_some(), n + 1 >= 5, "after set {}", n + 1);
        }
        // Placed at 1700: Diamond 3.
        assert_eq!(st.rank, Some(rank(Tier::Diamond, Some(3))));
        // A loss to 1610 keeps Diamond 3 (buffer); a fall to 1520 drops to Emerald 1.
        st = st.after_set(5, 1700.0, 1610.0, (1700.0, 80.0));
        assert_eq!(st.rank, Some(rank(Tier::Diamond, Some(3))));
        st = st.after_set(6, 1610.0, 1520.0, (1610.0, 80.0));
        assert_eq!(st.rank, Some(rank(Tier::Emerald, Some(1))));
    }

    /// A set as [`settled`] plays it: match id, its rated players as (uid, opponent, score), settle
    /// time.
    type PlayedSet<'a> = (&'a str, Vec<(Uuid, Uuid, f64)>, DateTime<Utc>);

    /// Plays `sets` as `settle` stores them: under the rule before 2026-12-11 (every set counts 1,
    /// plain Elo) before `weighted_from`, from then on with both players' evidence at the set
    /// ([`Standing::settled_at`]). Also returns each player's final standing.
    fn settled(sets: &[PlayedSet], weighted_from: DateTime<Utc>) -> (Vec<StoredChange>, HashMap<Uuid, Standing>) {
        let mut st: HashMap<Uuid, Standing> = HashMap::new();
        let mut out = vec![];
        for (m, rated, at) in sets {
            let before = st.clone();
            for &(me, opp, score) in rated {
                let (s, o) =
                    (before.get(&me).copied().unwrap_or_default(), before.get(&opp).copied().unwrap_or_default());
                let weighted = *at >= weighted_from;
                let (mine, theirs) = (s.settled_at(*at), o.settled_at(*at));
                let (after, k, settled) = if weighted {
                    (
                        updated(s.rating, mine, o.rating, theirs, score),
                        k_for(mine),
                        mine + set_weight(s.rating, o.rating, theirs),
                    )
                } else {
                    (
                        updated_at(s.rating, s.sets_played, o.rating, score, *at),
                        k_factor(s.sets_played),
                        s.settled + 1.0,
                    )
                };
                out.push(StoredChange {
                    id: out.len() as i64 + 1,
                    uid: me,
                    match_id: m.to_string(),
                    opponent: Some(opp),
                    score,
                    rating_before: s.rating,
                    rating_after: after,
                    opponent_rating: o.rating,
                    k,
                    sets_before: s.sets_played,
                    at: *at,
                    settled_before: weighted.then_some(mine),
                });
                st.insert(me, Standing { rating: after, sets_played: s.sets_played + 1, settled, last_set: Some(*at) });
            }
        }
        (out, st)
    }

    #[test]
    fn rerate_reproduces_the_history_and_removes_a_set() {
        let (a, b, c) = (uid(1), uid(2), uid(3));
        let t = |s: i64| DateTime::from_timestamp(MIN_CHANGE_SINCE_UNIX + s, 0).unwrap();
        fn win(m: &str, w: Uuid, l: Uuid, at: DateTime<Utc>) -> PlayedSet<'_> {
            (m, vec![(w, l, 1.0), (l, w, 0.0)], at)
        }
        // Before MIN_CHANGE a far stronger player gains under a point; after it, at least one.
        let names: Vec<String> = (0..80).map(|n| format!("a{n}")).collect();
        let mut sets = vec![];
        for (n, m) in names.iter().enumerate() {
            sets.push(win(m, a, c, t(-200 + n as i64)));
        }
        sets.push(win("ab", a, b, t(-50)));
        // The set to void: b abandons before any game, only b is rated (as until 2026-10-23).
        sets.push(("void", vec![(b, a, 0.0)], t(-40)));
        sets.push(win("bc", b, c, t(-30)));
        // From t(0) on, sets count by set_weight (2026-12-11), so voiding the set before it
        // changes how far the later ones settled b; weeks between them count as time away.
        let day = 86_400;
        sets.push(win("ac", a, c, t(10)));
        sets.push(win("ba", b, a, t(20)));
        sets.push(win("cb", c, b, t(50 * day)));
        sets.push(win("bc2", b, c, t(120 * day)));
        let (history, _) = settled(&sets, t(0));
        assert!(
            history.iter().any(|s| s.settled_before.is_some()) && history.iter().any(|s| s.settled_before.is_none())
        );
        assert!(history.iter().any(|s| s.at < t(0) && (s.rating_after - s.rating_before).abs() < MIN_CHANGE));

        let (same, finals) = rerate(&history, &[]);
        assert_eq!(same.len(), history.len());
        assert!(same.iter().zip(&history).all(|(r, s)| r.matches(s)));
        assert_eq!(finals[&a].rating, history.iter().rev().find(|s| s.uid == a).unwrap().rating_after);

        // From the voided set on, as if it never happened.
        let start = history.iter().position(|s| s.match_id == "void").unwrap();
        let void_id = history[start].id;
        let (rerated, finals) = rerate(&history[start..], &[void_id]);
        let without: Vec<_> = sets.iter().filter(|s| s.0 != "void").cloned().collect();
        let (expected, standings) = settled(&without, t(0));
        let expected_later: Vec<&StoredChange> = expected.iter().skip(start).collect();
        assert_eq!(rerated.len(), expected_later.len());
        for (r, e) in rerated.iter().zip(expected_later) {
            assert_eq!(
                (r.rating_before, r.rating_after, r.opponent_rating, r.k, r.sets_before, r.settled_before),
                (e.rating_before, e.rating_after, e.opponent_rating, e.k, e.sets_before, e.settled_before)
            );
        }
        for u in [a, b, c] {
            assert_eq!(finals[&u], standings[&u]);
        }
        // b played one rated set fewer.
        assert_eq!(finals[&b].sets_played, 5);
        // b's 70 days away before bc2 count: their K there is above the settled minimum.
        let bc2 = history.iter().find(|s| s.match_id == "bc2" && s.uid == b).unwrap();
        assert!(bc2.k > K_MIN + 10.0 && bc2.settled_before.unwrap() < settled_max(), "{bc2:?}");
    }

    /// Voiding a set rated under the new rule between two gaps: the replay counts the time away
    /// from the set before it, as one gap (to float rounding).
    #[test]
    fn rerate_counts_time_away_across_a_voided_set() {
        let (a, b, c) = (uid(1), uid(2), uid(3));
        let day = 86_400;
        let t = |s: i64| DateTime::from_timestamp(MIN_CHANGE_SINCE_UNIX + s, 0).unwrap();
        let win =
            |m: &'static str, w: Uuid, l: Uuid, at| -> PlayedSet<'static> { (m, vec![(w, l, 1.0), (l, w, 0.0)], at) };
        let mut sets = vec![];
        for n in 0..12 {
            sets.push(win(
                ["x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "xa", "xb"][n],
                a,
                c,
                t(n as i64),
            ));
        }
        sets.push(win("void", a, b, t(40 * day)));
        sets.push(win("after", c, a, t(75 * day)));
        let (history, _) = settled(&sets, t(0));
        let start = history.iter().position(|s| s.match_id == "void").unwrap();
        let ids: Vec<i64> = history[start..].iter().filter(|s| s.match_id == "void").map(|s| s.id).collect();
        let (rerated, finals) = rerate(&history[start..], &ids);
        let without: Vec<_> = sets.iter().filter(|s| s.0 != "void").cloned().collect();
        let (expected, standings) = settled(&without, t(0));
        let e = expected.iter().find(|s| s.match_id == "after" && s.uid == a).unwrap();
        let r = rerated
            .iter()
            .find(|r| r.id == history.iter().find(|s| s.match_id == "after" && s.uid == a).unwrap().id)
            .unwrap();
        assert!((r.settled_before.unwrap() - e.settled_before.unwrap()).abs() < 1e-9, "{r:?} {e:?}");
        assert!((r.rating_after - e.rating_after).abs() < 1e-9 && (r.k - e.k).abs() < 1e-9);
        assert!((finals[&a].settled - standings[&a].settled).abs() < 1e-9);
        // 75 days away: well below the cap, K well above the minimum.
        assert!(r.k > 90.0, "{r:?}");
    }

    #[test]
    fn replay_uses_the_opponents_rd_from_before_the_set() {
        let (a, b) = (uid(1), uid(2));
        let set = |id: i64, m: &str, me: Uuid, opp: Uuid, before: f64, after: f64, opp_r: f64, n: u32| RatedSet {
            id,
            uid: me,
            match_id: m.to_string(),
            opponent: Some(opp),
            rating_before: before,
            rating_after: after,
            opponent_rating: opp_r,
            sets_before: n,
        };
        let sets = vec![
            set(1, "m1", a, b, 1400.0, 1500.0, 1400.0, 0),
            set(2, "m1", b, a, 1400.0, 1300.0, 1400.0, 0),
            set(3, "m2", a, b, 1500.0, 1580.0, 1300.0, 1),
        ];
        let (rows, states) = replay(&sets);
        assert_eq!(rows.len(), 3);
        // Both players' first set saw the other at RD_START.
        let first = rd_after(RD_START, 1400.0, 1400.0, RD_START);
        assert!(close(rows[0].rd_after, first) && close(rows[1].rd_after, first));
        assert!(close(rows[2].rd_after, rd_after(first, 1500.0, 1300.0, first)));
        assert_eq!(rows[2].rank_after, None);
        assert!(close(states[&a].rd, rows[2].rd_after));
        assert!(close(states[&b].rd, first));
    }
}
