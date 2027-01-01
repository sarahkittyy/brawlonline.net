//! Tournament brackets (`docs/design/tournaments.md` §5).
//!
//! A [`Bracket`] is the structure of one single or double elimination bracket for a number of
//! entrants, plus what happened in it so far: each set's result and who was disqualified. It is
//! pure logic: no clock, no database, no network. The tournament service stores a bracket as its
//! format, its entrant count, its results and its disqualified seeds, and builds it again with
//! [`Bracket::restore`].
//!
//! A [`LiveSet`] is one set of the bracket while it is played: who is waited for and since when,
//! and what happens when a player is not there. It ends with the [`SetResult`] the bracket takes
//! ([`Bracket::record`]). It follows its room by looking at it ([`LiveSet::observe`], a
//! [`RoomView`]).
//!
//! A [`Run`] is a tournament being played: the bracket and its called sets together, so that a
//! whole tournament runs on a made-up clock.
//!
//! A bracket a platform owns (start.gg's) is not generated here: [`mirror`] turns the platform's
//! sets into this crate's, and [`Run::mirror`] runs them.
//!
//! Entrants are **seeds** here, 1 (the best) to the entrant count: the tournament maps a seed to
//! its entrant. Seeding the bracket again is a new bracket.

mod bracket;
mod generate;
mod live;
mod mirror;
mod run;

pub use bracket::{Bracket, BracketError, How, Placement, SetResult, Status};
pub use generate::{seed_order, Format, Seed, Set, SetId, Side, Source, BRACKET_VERSION, MAX_ENTRANTS, MIN_ENTRANTS};
pub use live::{Absence, Game, GameBy, LiveError, LiveSet, Owed, Phase, RoomView, Step, Time, Verdict, Waiting, Watch};
pub use mirror::{mirror, Feed, Mirror, MirrorError, PlatformSet, PlatformSlot};
pub use run::{Happened, Objection, Rules, Run, RunError};
