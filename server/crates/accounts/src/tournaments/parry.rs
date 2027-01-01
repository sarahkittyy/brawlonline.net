//! parry.gg (`docs/design/tournaments.md` §20): every call of its public API that a linked
//! tournament needs, and its brackets as [`tournament::PlatformSet`]s for [`tournament::mirror`].
//!
//! The API is gRPC; this speaks its JSON form, one POST a call to
//! `https://grpcweb.parry.gg/parrygg.services.<Service>/<Method>` with the request message as
//! JSON (proto field names in lowerCamelCase, enums by name, defaults left out of answers).
//!
//! - **Reading needs no key.** Every public tournament's event, bracket, matches, entrants (with
//!   each user's linked start.gg and Discord accounts), admins, streams and placements answer
//!   without one (tried 2026-11-19), and a key parry.gg does not know is ignored on those calls.
//! - **Writing needs a key**, sent as `X-API-KEY`: a personal key of a parry.gg user, made on their
//!   profile page, which acts as that user. A match call wants the user to be a reporter of the
//!   tournament (403 `User lacks required permission is_reporter on tournament` without). parry.gg
//!   documents no OAuth, no scopes, no request limit and no webhooks.
//!
//! The writing half is written from parry.gg's protos (github.com/parry-gg/protos, 2026-10-22) and
//! what its own site stores in a reported match: it is tried here against a stand-in only, never
//! against parry.gg, for want of a key.

use std::collections::HashMap;
use std::time::Duration;

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::Deserialize;
use serde_json::{json, Value};
use tournament::{Feed, PlatformSet, PlatformSlot, Seed};

/// Where the JSON form of the API is served.
pub const URL: &str = "https://grpcweb.parry.gg";
/// Project+ as parry.gg names it (`GameService/GetGame`): 45 characters and, so far, no stages.
pub const PROJECT_PLUS: &str = "project-plus";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("parry.gg did not answer: {0}")]
    Http(String),
    #[error("parry.gg refused the key")]
    Key,
    /// The key's user may not do this in the tournament, or there is no key (gRPC 7).
    #[error("parry.gg: {0}")]
    Permission(String),
    #[error("parry.gg is asked too often")]
    TooOften,
    #[error("parry.gg has no such thing")]
    Missing,
    /// It understood and said no: a bad id, a match in the wrong state.
    #[error("parry.gg: {0}")]
    Refused(String),
    #[error("parry.gg sent a {0} this cannot read")]
    Shape(&'static str),
}

pub struct Client {
    http: reqwest::Client,
    url: String,
    key: Option<String>,
}

impl Client {
    /// `url`: [`URL`], or a stand-in's. `key`: whose calls these are; none reads only.
    pub fn new(url: &str, key: Option<&str>) -> Client {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap_or_default();
        Client { http, url: url.trim_end_matches('/').to_string(), key: key.map(str::to_string) }
    }

    /// One call. An answer that is not a 200 carries `{"code": <gRPC status>, "message"}`.
    async fn call<T: DeserializeOwned>(
        &self,
        service: &'static str,
        method: &'static str,
        body: Value,
    ) -> Result<T, Error> {
        let mut sent = self.http.post(format!("{}/parrygg.services.{service}/{method}", self.url)).json(&body);
        if let Some(key) = &self.key {
            sent = sent.header("X-API-KEY", key);
        }
        let answer = sent.send().await.map_err(|e| Error::Http(e.without_url().to_string()))?;
        let status = answer.status().as_u16();
        if status == 200 {
            return answer.json().await.map_err(|_| Error::Shape(method));
        }
        let said: Value = answer.json().await.unwrap_or_default();
        let message: String = said["message"].as_str().unwrap_or("no reason given").chars().take(200).collect();
        // gRPC's status first (5 not found, 7 permission denied, 8 resource exhausted, 14
        // unavailable, 16 unauthenticated), then HTTP's.
        Err(match (said["code"].as_i64(), status) {
            (Some(16), _) | (_, 401) => Error::Key,
            (Some(7), _) | (_, 403) => Error::Permission(message),
            (Some(5), _) | (_, 404) => Error::Missing,
            (Some(8), _) | (_, 429) => Error::TooOften,
            (Some(14), _) | (_, 500..) => Error::Http(format!("HTTP {status}")),
            _ => Error::Refused(message),
        })
    }

    // Reading.

    /// A tournament by the name in its address (`parry.gg/<slug>`), with its events.
    pub async fn tournament(&self, slug: &str) -> Result<Tournament, Error> {
        let got: Wrapped<Tournament> =
            self.call("TournamentService", "GetTournament", json!({ "tournamentSlug": slug })).await?;
        got.tournament.ok_or(Error::Missing)
    }

    /// A tournament's admins and what each may do. Public.
    pub async fn admins(&self, tournament: &str) -> Result<Vec<Admin>, Error> {
        let got: Wrapped<IgnoredAny> = self
            .call("TournamentService", "GetTournamentAdmins", json!({"tournamentIdentifier": {"id": tournament}}))
            .await?;
        Ok(got.admins)
    }

    /// The tournaments a parry.gg user administers, at `least` that level. Needs a key (400 "No
    /// user identity provided." without one). Not tried with one.
    pub async fn administered(&self, user: &str, least: Permission) -> Result<Vec<Tournament>, Error> {
        let permission = match least {
            Permission::Admin => "ADMIN_FILTER_PERMISSION_ADMIN",
            Permission::Manager => "ADMIN_FILTER_PERMISSION_MANAGER",
            _ => "ADMIN_FILTER_PERMISSION_REPORTER",
        };
        let body = json!({
            "filter": {"adminFilter": {"userId": user, "permission": permission}},
            "paginationRequest": {"pageSize": 100},
        });
        let got: Wrapped<IgnoredAny> = self.call("TournamentService", "GetTournaments", body).await?;
        Ok(got.tournaments)
    }

    /// An event by its address (`parry.gg/<tournament>/<event>`), with its phases, their brackets
    /// (ids and states) and the seeds.
    pub async fn event(&self, tournament_slug: &str, event_slug: &str) -> Result<Event, Error> {
        let path = json!({"eventSlugPath": {"tournamentSlug": tournament_slug, "eventSlug": event_slug}});
        self.event_by(path).await
    }

    pub async fn event_by_id(&self, id: &str) -> Result<Event, Error> {
        self.event_by(json!({ "id": id })).await
    }

    async fn event_by(&self, identifier: Value) -> Result<Event, Error> {
        let body = json!({"identifier": identifier, "options": {"eventView": "EVENT_VIEW_BRACKET_SUMMARY"}});
        let got: Wrapped<Event> = self.call("EventService", "GetEvent", body).await?;
        got.event.ok_or(Error::Missing)
    }

    /// An event's entrants: each one's users (with the accounts they linked on parry.gg) and seed.
    pub async fn entrants(&self, event: &str) -> Result<Vec<EventEntrant>, Error> {
        let got: Wrapped<IgnoredAny> =
            self.call("EventService", "GetEventEntrants", json!({"eventIdentifier": {"id": event}})).await?;
        Ok(got.event_entrants)
    }

    /// A bracket whole: every match and every seed with its entrant.
    pub async fn bracket(&self, id: &str) -> Result<Bracket, Error> {
        let got: Wrapped<Bracket> = self.call("BracketService", "GetBracket", json!({ "id": id })).await?;
        got.bracket.ok_or(Error::Missing)
    }

    /// When anything in a bracket last changed (RFC 3339): the cheap question to ask often, the
    /// whole bracket only when this moved. parry.gg has no webhooks.
    pub async fn changed(&self, bracket: &str) -> Result<String, Error> {
        let got: Wrapped<IgnoredAny> =
            self.call("BracketService", "GetBracketTimestamp", json!({ "id": bracket })).await?;
        Ok(got.updated_at)
    }

    /// A bracket's standings: seed and place, final once the bracket is.
    pub async fn placements(&self, bracket: &str) -> Result<Vec<Placement>, Error> {
        let got: Wrapped<IgnoredAny> =
            self.call("BracketService", "GetBracketPlacements", json!({ "id": bracket })).await?;
        Ok(got.placements)
    }

    pub async fn match_(&self, id: &str) -> Result<Match, Error> {
        let got: Wrapped<MatchContext> = self.call("MatchService", "GetMatch", json!({ "id": id })).await?;
        got.r#match.map(|context| context.r#match).ok_or(Error::Missing)
    }

    /// A game with its characters and stages, by parry.gg's name for it ([`PROJECT_PLUS`]).
    pub async fn game(&self, slug: &str) -> Result<Game, Error> {
        let got: Wrapped<Game> = self.call("GameService", "GetGame", json!({"gameIdentifier": {"slug": slug}})).await?;
        got.game.ok_or(Error::Missing)
    }

    pub async fn user(&self, id: &str) -> Result<User, Error> {
        let got: Wrapped<User> = self.call("UserService", "GetUser", json!({ "id": id })).await?;
        got.user.ok_or(Error::Missing)
    }

    /// Every account linked to, unlinked from or merged into a parry.gg user since `since` (RFC
    /// 3339; none: from the first parry.gg has, 2025-12-31). Public: how a table of whose start.gg
    /// or Discord account is whose parry.gg user is kept up without asking for every user.
    pub async fn identity_actions(&self, since: Option<&str>) -> Result<Vec<IdentityAction>, Error> {
        let body = since.map_or(json!({}), |since| json!({ "timestampSince": since }));
        let got: Wrapped<IgnoredAny> = self.call("UserService", "GetIdentityActions", body).await?;
        Ok(got.actions)
    }

    /// A tournament's streams (a Twitch or YouTube channel each, `capacity` matches at once).
    pub async fn streams(&self, tournament: &str) -> Result<Vec<Stream>, Error> {
        let got: Wrapped<IgnoredAny> = self
            .call("StreamService", "GetTournamentStreams", json!({"tournamentIdentifier": {"id": tournament}}))
            .await?;
        Ok(got.streams)
    }

    /// A stream's queue in order: the first `capacity` are on stream, the rest wait.
    pub async fn stream_queue(&self, stream: &str) -> Result<Vec<QueueEntry>, Error> {
        let got: Wrapped<IgnoredAny> =
            self.call("StreamService", "GetStreamQueue", json!({ "streamId": stream })).await?;
        Ok(got.entries)
    }

    // Writing: each needs a key whose user is at least a reporter of the tournament.

    /// Starts a bracket that is seeded: its first matches become ready. (start.gg has no such
    /// call.)
    pub async fn start_bracket(&self, id: &str) -> Result<Bracket, Error> {
        let got: Wrapped<Bracket> = self.call("BracketService", "StartBracket", json!({ "id": id })).await?;
        got.bracket.ok_or(Error::Shape("StartBracket"))
    }

    /// Calls a ready match: its players are asked to check in on parry.gg. Calling it again
    /// clears the check-ins.
    pub async fn call_match(&self, id: &str) -> Result<(), Error> {
        self.call::<Value>("MatchService", "CallMatch", json!({ "id": id })).await.map(drop)
    }

    /// A called match's slot (0 or 1) is here, or is not after all.
    pub async fn check_in(&self, id: &str, slot: usize, here: bool) -> Result<(), Error> {
        let state = if here { "SLOT_CHECKIN_STATE_CHECKED_IN" } else { "SLOT_CHECKIN_STATE_NOT_CHECKED_IN" };
        let body = json!({"id": id, "slot": slot, "state": state});
        self.call::<Value>("MatchService", "SetMatchCheckIn", body).await.map(drop)
    }

    /// The match is being played.
    pub async fn start_match(&self, id: &str) -> Result<(), Error> {
        self.call::<Value>("MatchService", "StartMatch", json!({ "id": id })).await.map(drop)
    }

    /// The match's games so far, replacing the ones parry.gg has; `finalize` ends the match with
    /// the score they add up to, and its players move on.
    pub async fn report_games(&self, id: &str, games: &[GameReport], finalize: bool) -> Result<(), Error> {
        let body = json!({"matchId": id, "matchGames": games_json(games), "finalize": finalize});
        self.call::<Value>("MatchGameService", "BatchReportMatchGames", body).await.map(drop)
    }

    /// The match's score with no games behind it: games won by slot 0 and by slot 1.
    pub async fn report_score(&self, id: &str, score: [u8; 2], finalize: bool) -> Result<(), Error> {
        let slot = |slot: usize| json!({"slot": slot, "score": score[slot], "state": "SLOT_STATE_NUMERIC"});
        let body = json!({"id": id, "result": {"slots": [slot(0), slot(1)]}, "finalize": finalize});
        self.call::<Value>("MatchService", "SetMatchResult", body).await.map(drop)
    }

    /// The match was not played out: `loser` (0 or 1) is disqualified from it, the other slot
    /// goes on.
    pub async fn report_forfeit(&self, id: &str, loser: usize) -> Result<(), Error> {
        let slot = |slot: usize| {
            if slot == loser {
                json!({"slot": slot, "state": "SLOT_STATE_DQ"})
            } else {
                json!({"slot": slot, "score": 0, "state": "SLOT_STATE_NUMERIC"})
            }
        };
        let body = json!({"id": id, "result": {"slots": [slot(0), slot(1)]}, "finalize": true});
        self.call::<Value>("MatchService", "SetMatchResult", body).await.map(drop)
    }

    /// Ends a match with the score its games already add up to.
    pub async fn finalize_match(&self, id: &str) -> Result<(), Error> {
        self.call::<Value>("MatchService", "FinalizeMatch", json!({ "id": id })).await.map(drop)
    }

    /// Takes a match's result back.
    pub async fn reset_match(&self, id: &str) -> Result<(), Error> {
        self.call::<Value>("MatchService", "ResetMatch", json!({ "id": id })).await.map(drop)
    }

    /// Puts a match on a stream's queue (pending, ready or being played; one queue at most).
    pub async fn queue_for_stream(&self, stream: &str, id: &str) -> Result<QueueEntry, Error> {
        let body = json!({"streamId": stream, "matchId": id});
        let got: Wrapped<QueueEntry> = self.call("StreamService", "AddMatchToStreamQueue", body).await?;
        got.entry.ok_or(Error::Shape("AddMatchToStreamQueue"))
    }

    pub async fn unqueue(&self, entry: &str) -> Result<(), Error> {
        let body = json!({ "entryId": entry });
        self.call::<Value>("StreamService", "RemoveMatchFromStreamQueue", body).await.map(drop)
    }

    /// Enters an entrant parry.gg already has (a user's own, from another event) in an event.
    /// Nothing in the public API makes an entrant from a name or from a user who never entered
    /// anything.
    pub async fn enter(&self, event: &str, entrant: &str) -> Result<EventEntrant, Error> {
        let body = json!({"eventId": event, "entrantId": entrant});
        let got: Wrapped<EventEntrant> = self.call("EntrantService", "CreateEventEntrant", body).await?;
        got.event_entrant.ok_or(Error::Shape("CreateEventEntrant"))
    }

    pub async fn withdraw(&self, event: &str, entrant: &str) -> Result<(), Error> {
        let body = json!({"eventId": event, "entrantId": entrant});
        self.call::<Value>("EntrantService", "DeleteEventEntrant", body).await.map(drop)
    }

    /// A team of parry.gg users in a teams event.
    pub async fn create_team(&self, event: &str, users: &[&str], name: Option<&str>) -> Result<EventEntrant, Error> {
        let mut team = json!({ "userIds": users });
        if let Some(name) = name {
            team["name"] = json!(name);
        }
        let body = json!({"eventId": event, "teamMutation": team});
        let got: Wrapped<EventEntrant> = self.call("EntrantService", "CreateTeam", body).await?;
        got.team.ok_or(Error::Shape("CreateTeam"))
    }
}

/// One game of a match, to report. A slot is the match's (0 or 1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameReport {
    pub winner: usize,
    /// parry.gg's name of the stage. (Project+ has none there yet.)
    pub stage: Option<String>,
    /// Each slot's players: a parry.gg user (one of the slot's entrant) and the characters they
    /// played, by parry.gg's names ([`character_slug`]).
    pub players: [Vec<(String, Vec<String>)>; 2],
}

/// The games as parry.gg takes them: the winner's slot has score 1 and placement 0, the loser's
/// score 0 and placement 1, both numeric. (Its own site stored the loser's placement as -1 and
/// left the winner's out; a report like that is refused, "All match games must set non-tied
/// placements for both participants": tried 2026-11-19 on a test tournament.)
fn games_json(games: &[GameReport]) -> Value {
    let game = |(index, game): (usize, &GameReport)| {
        let slot = |slot: usize| {
            let participants: Vec<Value> = game.players[slot]
                .iter()
                .map(|(user, characters)| {
                    let characters: Vec<Value> =
                        characters.iter().map(|slug| json!({ "characterSlug": slug })).collect();
                    json!({"userId": user, "characters": characters})
                })
                .collect();
            let won = slot == game.winner;
            let mut row = json!({"slot": slot, "score": u8::from(won), "state": "SLOT_STATE_NUMERIC",
                                 "placement": u8::from(!won)});
            if !participants.is_empty() {
                row["participants"] = json!(participants);
            }
            row
        };
        let mut row = json!({"index": index, "state": "MATCH_GAME_STATE_COMPLETED", "slots": [slot(0), slot(1)]});
        if let Some(stage) = &game.stage {
            row["stages"] = json!([{ "stageSlug": stage }]);
        }
        row
    };
    Value::Array(games.iter().enumerate().map(game).collect())
}

/// parry.gg's name of one of our characters (`common::profile::CHARACTERS`' keys) in Project+.
/// Its list (45, read 2026-11-19) has all of ours, and Giga Bowser and Wario-Man besides.
pub fn character_slug(key: &str) -> Option<String> {
    common::profile::character_name(key)?;
    Some(match key {
        "rob" => "r-o-b".to_string(),
        "mr_game_and_watch" => "mr-game-watch".to_string(),
        key => key.replace('_', "-"),
    })
}

/// An answer's outer message: each call's has one or two of these fields.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", bound(deserialize = "T: DeserializeOwned"))]
struct Wrapped<T> {
    #[serde(default = "none")]
    tournament: Option<T>,
    #[serde(default = "none")]
    event: Option<T>,
    #[serde(default = "none")]
    bracket: Option<T>,
    #[serde(default = "none")]
    r#match: Option<T>,
    #[serde(default = "none")]
    game: Option<T>,
    #[serde(default = "none")]
    user: Option<T>,
    #[serde(default = "none")]
    entry: Option<T>,
    #[serde(default = "none")]
    event_entrant: Option<T>,
    #[serde(default = "none")]
    team: Option<T>,
    #[serde(default)]
    tournaments: Vec<Tournament>,
    #[serde(default)]
    admins: Vec<Admin>,
    #[serde(default)]
    event_entrants: Vec<EventEntrant>,
    #[serde(default)]
    placements: Vec<Placement>,
    #[serde(default)]
    actions: Vec<IdentityAction>,
    #[serde(default)]
    streams: Vec<Stream>,
    #[serde(default)]
    entries: Vec<QueueEntry>,
    #[serde(default)]
    updated_at: String,
}

fn none<T>() -> Option<T> {
    None
}

/// Declares one of parry.gg's enums: its names on the wire, and `Unspecified` for one this does
/// not know (the API grows: `MATCH_STATE_CALLED` came in 2026-10).
macro_rules! wire_enum {
    ($name:ident { $($variant:ident = $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $wire)] $variant,)+
            #[default]
            #[serde(other)]
            Unspecified,
        }
    };
}

wire_enum!(State {
    Pending = "PENDING", Ready = "READY", InProgress = "IN_PROGRESS", Completed = "COMPLETED",
});
wire_enum!(MatchState {
    Pending = "MATCH_STATE_PENDING",
    Ready = "MATCH_STATE_READY",
    Called = "MATCH_STATE_CALLED",
    InProgress = "MATCH_STATE_IN_PROGRESS",
    Completed = "MATCH_STATE_COMPLETED",
});
wire_enum!(SlotState {
    Pending = "SLOT_STATE_PENDING",
    Numeric = "SLOT_STATE_NUMERIC",
    Dq = "SLOT_STATE_DQ",
    Bye = "SLOT_STATE_BYE",
});
wire_enum!(BracketType {
    SingleElimination = "BRACKET_TYPE_SINGLE_ELIMINATION",
    DoubleElimination = "BRACKET_TYPE_DOUBLE_ELIMINATION",
    RoundRobin = "BRACKET_TYPE_ROUND_ROBIN",
});
wire_enum!(Permission {
    Admin = "PERMISSION_LEVEL_ADMIN",
    Manager = "PERMISSION_LEVEL_MANAGER",
    Reporter = "PERMISSION_LEVEL_REPORTER",
});
wire_enum!(Provider {
    Discord = "LINKED_ACCOUNT_PROVIDER_DISCORD",
    StartGg = "LINKED_ACCOUNT_PROVIDER_STARTGG",
});
wire_enum!(QueueStatus {
    Queued = "STREAM_QUEUE_ENTRY_STATUS_QUEUED",
    OnStream = "STREAM_QUEUE_ENTRY_STATUS_ONSTREAM",
});

/// A tournament's, an event's, a phase's or a bracket's state: parry.gg has one enum for each,
/// the same four states behind a prefix (`EVENT_STATE_READY`, `BRACKET_STATE_READY`).
fn state<'de, D: serde::Deserializer<'de>>(d: D) -> Result<State, D::Error> {
    let name = String::deserialize(d)?;
    let bare = name.split_once("_STATE_").map_or(name.as_str(), |(_, bare)| bare);
    Ok(serde_json::from_value(Value::String(bare.to_string())).unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tournament {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "state")]
    pub state: State,
    pub owner_id: String,
    pub slugs: Vec<Slug>,
    pub start_date: String,
    pub events: Vec<Event>,
    /// `VISIBILITY_LEVEL_PUBLIC`, `_LINK_ONLY`, `_HIDDEN` (admins and competitors only).
    pub visibility_level: String,
    /// The questions of its sign-up.
    pub registration_form_fields: Vec<FormField>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Slug {
    pub slug: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub id: String,
    pub tournament_id: String,
    pub name: String,
    pub slug: String,
    #[serde(deserialize_with = "state")]
    pub state: State,
    /// Users a side: 1 singles, 2 doubles.
    pub entrant_size: u32,
    pub entrant_count: u32,
    pub game: Option<Game>,
    pub phases: Vec<Phase>,
    pub start_date: String,
    pub registration_end_date: String,
    /// Cents. An event that costs is entered on parry.gg.
    pub price: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Phase {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub bracket_type: BracketType,
    #[serde(deserialize_with = "state")]
    pub state: State,
    pub num_brackets: u32,
    pub brackets: Vec<Bracket>,
}

impl Event {
    /// The one bracket this can follow: an event of one phase with one bracket, single or double
    /// elimination. `Err` says what it is instead.
    pub fn bracket(&self) -> Result<(&Phase, &Bracket), &'static str> {
        let [phase] = &self.phases[..] else {
            return Err(if self.phases.is_empty() { "no bracket yet" } else { "several phases" });
        };
        if !matches!(phase.bracket_type, BracketType::SingleElimination | BracketType::DoubleElimination) {
            return Err("not an elimination bracket");
        }
        match &phase.brackets[..] {
            [bracket] if phase.num_brackets <= 1 => Ok((phase, bracket)),
            _ => Err("several pools"),
        }
    }

    /// Players a side.
    pub fn players(&self) -> u32 {
        self.entrant_size.max(1)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Bracket {
    pub id: String,
    #[serde(deserialize_with = "state")]
    pub state: State,
    #[serde(rename = "type")]
    pub kind: BracketType,
    pub updated_at: String,
    pub matches: Vec<Match>,
    pub seeds: Vec<SeedRow>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SeedRow {
    pub id: String,
    /// 1 the best.
    pub seed: Seed,
    pub event_entrant: Option<EventEntrant>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EventEntrant {
    /// This entry in this event.
    pub id: String,
    pub event_id: String,
    pub name: String,
    pub seed: Seed,
    pub entrant: Entrant,
}

/// A player or a team as parry.gg keeps them from event to event.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Entrant {
    pub id: String,
    pub users: Vec<User>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct User {
    pub id: String,
    pub gamer_tag: String,
    /// Added by a TO by name: nobody's account.
    pub is_anonymous: bool,
    pub linked_accounts: Vec<Linked>,
}

/// An account a parry.gg user linked there (by that platform's own login).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Linked {
    pub provider: Provider,
    /// The user's id on that platform: start.gg's number (`platform_links.platform_user_id`
    /// of a start.gg link here), Discord's snowflake.
    pub user_id: String,
    pub username: String,
    pub slug: String,
}

impl User {
    /// The id of the account they linked from `provider`.
    pub fn linked(&self, provider: Provider) -> Option<&str> {
        self.linked_accounts.iter().find(|linked| linked.provider == provider).map(|linked| linked.user_id.as_str())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Admin {
    /// None for a group of users given the role.
    pub user: Option<User>,
    pub permission: Permission,
}

/// What `user` may do in a tournament with these admins: the most they were given.
pub fn permission_of(admins: &[Admin], user: &str) -> Option<Permission> {
    let rank = |permission: Permission| match permission {
        Permission::Admin => 3,
        Permission::Manager => 2,
        Permission::Reporter => 1,
        Permission::Unspecified => 0,
    };
    admins
        .iter()
        .filter(|admin| admin.user.as_ref().is_some_and(|theirs| theirs.id == user))
        .map(|admin| admin.permission)
        .filter(|&permission| permission != Permission::Unspecified)
        .max_by_key(|&permission| rank(permission))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Match {
    pub id: String,
    /// The letters parry.gg shows for it ("A", "BK").
    pub identifier: String,
    /// From 1, on its own side.
    pub round: i32,
    pub winners_side: bool,
    pub grand_finals: bool,
    /// The matches slot 0 and slot 1 get their players from; none for a slot a seed starts in.
    pub prev_match_id_1: Option<String>,
    pub prev_match_id_2: Option<String>,
    pub winners_match_id: Option<String>,
    pub losers_match_id: Option<String>,
    pub state: MatchState,
    pub slots: Vec<Slot>,
    /// The worst place its winner and its loser can still finish at.
    pub winners_placement: u32,
    pub losers_placement: u32,
    pub match_games: Vec<MatchGame>,
    pub stream_queue_entry: Option<QueueEntry>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Slot {
    pub slot: usize,
    /// The seed in the slot, once it is known: [`SeedRow::id`].
    pub seed_id: Option<String>,
    /// In a finished match: 0 its winner, 1 its loser.
    pub placement: i32,
    pub score: f64,
    pub state: SlotState,
    /// `SLOT_CHECKIN_STATE_CHECKED_IN` once the slot answered a call.
    pub checkin_state: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MatchGame {
    pub id: String,
    pub index: u32,
    pub stages: Vec<Named>,
    pub slots: Vec<GameSlot>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct GameSlot {
    pub slot: usize,
    pub score: f64,
    pub participants: Vec<Participant>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Participant {
    pub user_id: String,
    pub characters: Vec<Named>,
}

/// A character or a stage by parry.gg's name for it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Named {
    pub slug: String,
    pub name: String,
}

impl MatchGame {
    /// The slot that won it, when one did.
    pub fn winner(&self) -> Option<usize> {
        let score = |slot: usize| self.slots.iter().find(|s| s.slot == slot).map_or(0.0, |s| s.score);
        match score(0).partial_cmp(&score(1))? {
            std::cmp::Ordering::Greater => Some(0),
            std::cmp::Ordering::Less => Some(1),
            std::cmp::Ordering::Equal => None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct MatchContext {
    #[serde(default)]
    r#match: Match,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub characters: Vec<Named>,
    pub stages: Vec<Named>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Placement {
    pub seed: Seed,
    pub placement: u32,
    pub wins: u32,
    pub losses: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stream {
    pub id: String,
    /// `STREAM_PLATFORM_TWITCH`, `STREAM_PLATFORM_YOUTUBE`.
    pub platform: String,
    pub channel: String,
    pub display_name: String,
    /// Matches on it at once.
    pub capacity: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QueueEntry {
    pub id: String,
    pub stream_id: String,
    pub match_id: String,
    pub position: u32,
    pub status: QueueStatus,
}

/// Something that happened to a parry.gg user's identity.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IdentityAction {
    pub id: String,
    pub user_id: String,
    pub created_at: String,
    pub link_account_action: Option<LinkAction>,
    pub unlink_account_action: Option<UnlinkAction>,
    /// `fromUserId` no longer exists: it is `user_id` now.
    pub merge_user_action: Option<MergeAction>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkAction {
    pub linked_account: Linked,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UnlinkAction {
    pub provider: Provider,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeAction {
    pub from_user_id: String,
}

/// A bracket's matches as the bracket engine takes them. parry.gg lists only the matches that are
/// played (a bracket of 11 has 21, none of them a bye), each slot fed by the match before it
/// (`prevMatchId1` slot 0, `prevMatchId2` slot 1: its winner when that match's `winnersMatchId`
/// is this one, its loser when its `losersMatchId` is) or holding its seed from the start. The
/// second grand final is always listed, and stays pending when it is not needed.
///
/// An entrant here is its seed's number: parry.gg's ids are UUIDs, the engine's are numbers, and
/// a seed is one entrant for the whole bracket ([`Bracket::seeds`] says which).
pub fn platform_sets(bracket: &Bracket) -> Result<Vec<PlatformSet>, Error> {
    let number: HashMap<&str, Seed> = bracket.seeds.iter().map(|seed| (seed.id.as_str(), seed.seed)).collect();
    let by_id: HashMap<&str, &Match> = bracket.matches.iter().map(|m| (m.id.as_str(), m)).collect();
    bracket
        .matches
        .iter()
        .map(|m| {
            let find = |slot: usize| m.slots.iter().find(|s| s.slot == slot);
            let (Some(a), Some(b), 2) = (find(0), find(1), m.slots.len()) else {
                return Err(Error::Shape("match without two slots"));
            };
            let prev = [&m.prev_match_id_1, &m.prev_match_id_2];
            let seed_of = |slot: &Slot| -> Result<Option<Seed>, Error> {
                match &slot.seed_id {
                    None => Ok(None),
                    Some(id) => {
                        number.get(id.as_str()).copied().map(Some).ok_or(Error::Shape("slot of an unknown seed"))
                    }
                }
            };
            let done = m.state == MatchState::Completed;
            let forfeit = done && (a.state == SlotState::Dq || b.state == SlotState::Dq);
            let slot = |slot: &Slot| -> Result<PlatformSlot, Error> {
                let seed = seed_of(slot)?;
                let feed = match prev[slot.slot] {
                    Some(from) => {
                        let before = by_id.get(from.as_str()).ok_or(Error::Shape("match after an unknown match"))?;
                        let (wins, loses) = (
                            before.winners_match_id.as_deref() == Some(m.id.as_str()),
                            before.losers_match_id.as_deref() == Some(m.id.as_str()),
                        );
                        let place = match (wins, loses) {
                            // The second grand final: the first one's winner, then its loser.
                            (true, true) => 1 + slot.slot as u8,
                            (true, false) => 1,
                            (false, true) => 2,
                            (false, false) => return Err(Error::Shape("match its feeder does not lead to")),
                        };
                        Feed::Set { set: from.clone(), place }
                    }
                    None => Feed::Seed(seed.ok_or(Error::Shape("first slot without a seed"))?),
                };
                // A disqualified slot is below zero for the engine, whatever parry.gg has (0 or -1).
                let score = match slot.state {
                    _ if !done => None,
                    SlotState::Dq => Some(-1),
                    _ => Some(slot.score as i32),
                };
                Ok(PlatformSlot { feed, score, entrant: seed.map(u64::from) })
            };
            // A finished match's winner is the slot placed 0; the score only when both are (an
            // answer from before parry.gg placed slots).
            let winner = if !done {
                None
            } else if a.placement != b.placement {
                Some(if a.placement < b.placement { a } else { b })
            } else if a.score != b.score {
                Some(if a.score > b.score { a } else { b })
            } else {
                return Err(Error::Shape("finished match without a winner"));
            };
            Ok(PlatformSet {
                id: m.id.clone(),
                round: if m.winners_side { m.round } else { -m.round },
                slots: [slot(a)?, slot(b)?],
                winner: match winner {
                    Some(slot) => seed_of(slot)?.map(u64::from),
                    None => None,
                },
                forfeit,
                winner_place: Some(m.winners_placement).filter(|&place| place > 0),
                loser_place: Some(m.losers_placement).filter(|&place| place > 0),
            })
        })
        .collect()
}

// The calls parry.gg's own site makes (`docs/design/tournaments.md` §20.8): not in its published
// API, and not in the JSON form. They are binary gRPC-web (the request as protobuf behind a
// 5-byte frame) on the same address, and they take the key. Field numbers are read from the
// site's own scripts (2026-11-19) and from the published models.

/// Just enough protobuf to write three requests and read their answers.
mod wire {
    pub enum Value<'a> {
        Varint(u64),
        Fixed64(u64),
        Bytes(&'a [u8]),
        Fixed32,
    }

    fn varint(mut n: u64, out: &mut Vec<u8>) {
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            out.push(byte | if n > 0 { 0x80 } else { 0 });
            if n == 0 {
                return;
            }
        }
    }

    /// A string, bytes or message field.
    pub fn bytes(field: u32, value: &[u8], out: &mut Vec<u8>) {
        varint(u64::from(field) << 3 | 2, out);
        varint(value.len() as u64, out);
        out.extend_from_slice(value);
    }

    pub fn number(field: u32, value: u64, out: &mut Vec<u8>) {
        varint(u64::from(field) << 3, out);
        varint(value, out);
    }

    fn read_varint(from: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = from.split_first()?;
            *from = rest;
            n |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    /// A message's fields in order. None for bytes that are no message.
    pub fn fields(mut from: &[u8]) -> Option<Vec<(u32, Value<'_>)>> {
        let mut found = Vec::new();
        while !from.is_empty() {
            let key = read_varint(&mut from)?;
            let field = u32::try_from(key >> 3).ok().filter(|&field| field > 0)?;
            let value = match key & 7 {
                0 => Value::Varint(read_varint(&mut from)?),
                1 => {
                    let (raw, rest) = from.split_at_checked(8)?;
                    from = rest;
                    Value::Fixed64(u64::from_le_bytes(raw.try_into().ok()?))
                }
                2 => {
                    let length = usize::try_from(read_varint(&mut from)?).ok()?;
                    let (raw, rest) = from.split_at_checked(length)?;
                    from = rest;
                    Value::Bytes(raw)
                }
                5 => {
                    let (_, rest) = from.split_at_checked(4)?;
                    from = rest;
                    Value::Fixed32
                }
                _ => return None,
            };
            found.push((field, value));
        }
        Some(found)
    }

    pub fn text(value: &Value<'_>) -> Option<String> {
        match value {
            Value::Bytes(raw) => String::from_utf8(raw.to_vec()).ok(),
            _ => None,
        }
    }
}

/// A sign-up for a tournament, as its managers see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registration {
    pub user_id: String,
    pub gamer_tag: String,
    /// Added by a TO by name: nobody's account.
    pub anonymous: bool,
    /// The events they are registered for.
    pub events: Vec<String>,
    /// What they answered at sign-up: (the question's id, its label, the answer as text).
    pub answers: Vec<(String, String, String)>,
}

/// A question of a tournament's sign-up.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct FormField {
    pub id: String,
    pub label: String,
    /// `FORM_FIELD_TYPE_TEXT`, `_NUMERIC`, `_SINGLE_SELECT`, `_MULTI_SELECT`, `_BOOLEAN`.
    pub field_type: String,
    pub required: bool,
    pub enabled: bool,
}

impl FormField {
    /// A question a connect code can be typed into: text, in use, and about a code.
    pub fn takes_a_code(&self) -> bool {
        self.enabled && self.field_type == "FORM_FIELD_TYPE_TEXT" && self.label.to_lowercase().contains("code")
    }
}

/// `google.protobuf.Value` as text: a string as it is, a number without a needless fraction.
fn answer_text(value: &[u8]) -> String {
    let Some(fields) = wire::fields(value) else { return String::new() };
    match fields.first() {
        Some((2, wire::Value::Fixed64(bits))) => {
            let number = f64::from_bits(*bits);
            if number.fract() == 0.0 && number.abs() < 1e15 {
                format!("{}", number as i64)
            } else {
                number.to_string()
            }
        }
        Some((3, value)) => wire::text(value).unwrap_or_default(),
        Some((4, wire::Value::Varint(flag))) => (*flag != 0).to_string(),
        _ => String::new(),
    }
}

fn registration(raw: &[u8]) -> Option<Registration> {
    let mut found = Registration::default();
    for (field, value) in wire::fields(raw)? {
        let wire::Value::Bytes(inner) = value else { continue };
        match field {
            // EventRegistration: event_id 1, registered 4.
            4 => {
                let fields = wire::fields(inner)?;
                let registered = fields.iter().any(|(f, v)| *f == 4 && matches!(v, wire::Value::Varint(1)));
                let event = fields.iter().find(|(f, _)| *f == 1).and_then(|(_, v)| wire::text(v));
                if let (true, Some(event)) = (registered, event) {
                    found.events.push(event);
                }
            }
            // User: id 1, gamer_tag 2, is_anonymous 13.
            5 => {
                for (f, v) in wire::fields(inner)? {
                    match (f, &v) {
                        (1, _) => found.user_id = wire::text(&v)?,
                        (2, _) => found.gamer_tag = wire::text(&v)?,
                        (13, wire::Value::Varint(flag)) => found.anonymous = *flag != 0,
                        _ => {}
                    }
                }
            }
            // FormFieldResponse: field_id 1, label 2, response 4.
            8 => {
                let (mut id, mut label, mut answer) = (String::new(), String::new(), String::new());
                for (f, v) in wire::fields(inner)? {
                    match (f, &v) {
                        (1, _) => id = wire::text(&v)?,
                        (2, _) => label = wire::text(&v)?,
                        (4, wire::Value::Bytes(value)) => answer = answer_text(value),
                        _ => {}
                    }
                }
                found.answers.push((id, label, answer));
            }
            _ => {}
        }
    }
    (!found.user_id.is_empty()).then_some(found)
}

impl Client {
    /// One binary gRPC-web call: the answer's message.
    async fn grpc(&self, service: &'static str, method: &'static str, message: &[u8]) -> Result<Vec<u8>, Error> {
        let mut body = vec![0u8];
        body.extend_from_slice(&(message.len() as u32).to_be_bytes());
        body.extend_from_slice(message);
        let mut sent = self
            .http
            .post(format!("{}/parrygg.services.{service}/{method}", self.url))
            .header("Content-Type", "application/grpc-web+proto")
            .header("X-Grpc-Web", "1")
            .body(body);
        if let Some(key) = &self.key {
            sent = sent.header("X-API-KEY", key);
        }
        let answer = sent.send().await.map_err(|e| Error::Http(e.without_url().to_string()))?;
        let http_status = answer.status().as_u16();
        let header = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        // A refusal comes in the headers alone; an answer's status in a frame after the message.
        let (mut status, mut message) = (header("grpc-status"), header("grpc-message").unwrap_or_default());
        let raw = answer.bytes().await.map_err(|e| Error::Http(e.without_url().to_string()))?;
        let mut rest = &raw[..];
        let mut found = None;
        while let Some((head, tail)) = rest.split_at_checked(5) {
            let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
            let Some((frame, tail)) = tail.split_at_checked(length) else { break };
            rest = tail;
            if head[0] & 0x80 == 0 {
                found.get_or_insert_with(|| frame.to_vec());
                continue;
            }
            for line in String::from_utf8_lossy(frame).lines() {
                if let Some(value) = line.strip_prefix("grpc-status:") {
                    status = Some(value.trim().to_string());
                } else if let Some(value) = line.strip_prefix("grpc-message:") {
                    message = value.trim().to_string();
                }
            }
        }
        let message: String = message.replace("%20", " ").chars().take(200).collect();
        match (status.as_deref().and_then(|status| status.parse::<i64>().ok()), http_status) {
            (Some(0), 200) => Ok(found.unwrap_or_default()),
            (Some(16), _) | (_, 401) => Err(Error::Key),
            (Some(7), _) | (_, 403) => Err(Error::Permission(message)),
            (Some(5), _) | (_, 404) => Err(Error::Missing),
            (Some(8), _) | (_, 429) => Err(Error::TooOften),
            (Some(14), _) | (_, 500..) => Err(Error::Http(format!("HTTP {http_status}"))),
            (None, 200) => Err(Error::Shape(method)),
            _ => Err(Error::Refused(message)),
        }
    }

    /// What the key's own user may do in a tournament; none for nothing. Needs a key.
    pub async fn permission(&self, tournament: &str) -> Result<Option<Permission>, Error> {
        let mut asked = Vec::new();
        wire::bytes(1, tournament.as_bytes(), &mut asked);
        let answer = self.grpc("TournamentService", "GetTournamentPermission", &asked).await?;
        let fields = wire::fields(&answer).ok_or(Error::Shape("GetTournamentPermission"))?;
        Ok(fields.iter().find_map(|(field, value)| match (field, value) {
            (1, wire::Value::Varint(1)) => Some(Permission::Admin),
            (1, wire::Value::Varint(2)) => Some(Permission::Manager),
            (1, wire::Value::Varint(3)) => Some(Permission::Reporter),
            _ => None,
        }))
    }

    /// Everyone signed up for a tournament, with what each answered at sign-up. The key's user
    /// has to be a manager of the tournament ("User lacks required permission is_manager on
    /// tournament" otherwise).
    pub async fn registrations(&self, tournament: &str) -> Result<Vec<Registration>, Error> {
        const PAGE: u64 = 200;
        let mut all = Vec::new();
        // More pages than a tournament here has people.
        for page in 1..=50 {
            let mut pagination = Vec::new();
            wire::number(1, PAGE, &mut pagination);
            wire::number(3, page, &mut pagination);
            let mut asked = Vec::new();
            wire::bytes(1, tournament.as_bytes(), &mut asked);
            wire::bytes(5, &pagination, &mut asked);
            let answer = self.grpc("RegistrationService", "GetTournamentRegistrations", &asked).await?;
            let fields = wire::fields(&answer).ok_or(Error::Shape("GetTournamentRegistrations"))?;
            let mut more = false;
            let before = all.len();
            for (field, value) in fields {
                match (field, value) {
                    (1, wire::Value::Bytes(raw)) => {
                        all.push(registration(raw).ok_or(Error::Shape("TournamentRegistration"))?)
                    }
                    // PaginationResponse: has_more 2.
                    (2, wire::Value::Bytes(raw)) => {
                        more = wire::fields(raw)
                            .is_some_and(|f| f.iter().any(|(f, v)| *f == 2 && matches!(v, wire::Value::Varint(1))));
                    }
                    _ => {}
                }
            }
            if !more || all.len() == before {
                break;
            }
        }
        Ok(all)
    }

    /// Adds a required text question to a tournament's sign-up. For a manager.
    pub async fn add_text_question(&self, tournament: &str, label: &str) -> Result<FormField, Error> {
        let mut identifier = Vec::new();
        wire::bytes(1, tournament.as_bytes(), &mut identifier);
        // FormFieldMutation: label 1, field_type 2 (1: text), required 4, enabled 6.
        let mut field = Vec::new();
        wire::bytes(1, label.as_bytes(), &mut field);
        wire::number(2, 1, &mut field);
        wire::number(4, 1, &mut field);
        wire::number(6, 1, &mut field);
        let mut asked = Vec::new();
        wire::bytes(1, &identifier, &mut asked);
        wire::bytes(2, &field, &mut asked);
        let answer = self.grpc("TournamentService", "CreateTournamentFormField", &asked).await?;
        // The answer: form_field 1 {id 1, label 2, ...}.
        let made = wire::fields(&answer)
            .and_then(|fields| {
                fields.into_iter().find_map(|(f, v)| match (f, v) {
                    (1, wire::Value::Bytes(raw)) => wire::fields(raw),
                    _ => None,
                })
            })
            .ok_or(Error::Shape("CreateTournamentFormField"))?;
        let id = made.iter().find(|(f, _)| *f == 1).and_then(|(_, v)| wire::text(v)).unwrap_or_default();
        Ok(FormField {
            id,
            label: label.to_string(),
            field_type: "FORM_FIELD_TYPE_TEXT".to_string(),
            required: true,
            enabled: true,
        })
    }

    /// A tournament's attendees as anyone sees them (a public tournament's): the users, no answers.
    pub async fn attendees(&self, tournament: &str) -> Result<Vec<User>, Error> {
        #[derive(Deserialize)]
        struct Attendee {
            #[serde(default)]
            user: User,
        }
        #[derive(Deserialize)]
        struct Answer {
            #[serde(default)]
            attendees: Vec<Attendee>,
        }
        let body = json!({"tournamentId": tournament, "paginationRequest": {"pageSize": 1000}});
        let got: Answer = self.call("TournamentService", "GetTournamentAttendees", body).await?;
        Ok(got.attendees.into_iter().map(|attendee| attendee.user).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use tournament::{Format, How, Rules, Run, Side};

    use super::*;

    #[derive(Deserialize)]
    struct Fixture {
        bracket: Bracket,
        /// (seed, place) as parry.gg ranks them.
        placements: Vec<(Seed, u32)>,
    }

    /// A real public bracket as parry.gg sent it on 2026-11-19, cut down to what is read here,
    /// with no names and every id replaced.
    fn fixture(name: &str) -> Fixture {
        let path = format!("{}/fixtures/parry/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// Mirrors a fixture and runs it with parry.gg's results. Every set has the seeds parry.gg
    /// has in it, slot for slot.
    fn run(f: &Fixture) -> (tournament::Mirror, Run) {
        let sets = platform_sets(&f.bracket).unwrap();
        let m = tournament::mirror(&sets).unwrap();
        let run = Run::mirror(&m, BTreeMap::new(), 100, Rules::default()).unwrap();
        for set in run.bracket().sets() {
            let theirs = sets.iter().find(|p| p.id == m.platform[set.id as usize]).unwrap();
            for slot in 0..2 {
                let platform_slot = if m.flipped[set.id as usize] { 1 - slot } else { slot };
                let ours = run.bracket().player(set.id, slot).map(u64::from);
                let theirs_in = theirs.slots[platform_slot].entrant;
                // The second grand final has its players here as soon as the first has a result;
                // parry.gg leaves it empty, and pending, when it is not needed.
                if set.side == Side::GrandFinalReset && theirs_in.is_none() {
                    continue;
                }
                assert_eq!(ours, theirs_in, "set {} ({}) slot {slot}", set.id, theirs.id);
            }
        }
        (m, run)
    }

    /// The places of everyone the engine has placed are parry.gg's.
    fn same_places(f: &Fixture, run: &Run) -> usize {
        let theirs: BTreeMap<Seed, u32> = f.placements.iter().copied().collect();
        let ours = run.bracket().placements();
        for placed in &ours {
            assert_eq!(theirs[&placed.seed], placed.place, "seed {}", placed.seed);
        }
        ours.len()
    }

    #[test]
    fn finished_double_eliminations_are_parrys() {
        // 20 entrants of Project+, the second grand final played; 14 of Project+ with two sets
        // not played out and the second grand final not needed (pending for good); 69 of Melee.
        for (name, entrants, reset_played, forfeits) in
            [("finished_20", 20, true, 0), ("finished_14", 14, false, 2), ("finished_69", 69, false, 0)]
        {
            let f = fixture(name);
            assert_eq!((f.bracket.state, f.bracket.kind), (State::Completed, BracketType::DoubleElimination));
            // No byes in the list: every match is played, two a entrant less one.
            assert_eq!(f.bracket.matches.len(), 2 * entrants - 1, "{name}");
            let (m, run) = run(&f);
            assert_eq!((m.entrants as usize, m.sets.len()), (entrants, 2 * entrants - 1), "{name}");
            assert_eq!(m.format, Format::DoubleElimination { grand_final_reset: true });
            let bracket = run.bracket();
            assert!(bracket.is_complete() && run.live().is_empty(), "{name}");
            assert_eq!(same_places(&f, &run), entrants, "{name}");
            let reset = m.sets.iter().find(|set| set.side == Side::GrandFinalReset).unwrap();
            assert_eq!(bracket.results()[reset.id as usize].is_some(), reset_played, "{name}");
            let forfeited = bracket.results().iter().flatten().filter(|r| r.how == How::Forfeit).count();
            assert_eq!(forfeited, forfeits, "{name}");
            let first = f.placements.iter().find(|(_, place)| *place == 1).map(|(seed, _)| *seed);
            assert_eq!(bracket.champion(), first, "{name}");
        }
    }

    #[test]
    fn a_doubles_bracket_has_two_users_a_seed() {
        let f = fixture("doubles_37");
        let (m, run) = run(&f);
        assert_eq!((m.entrants, run.bracket().is_complete()), (37, true));
        assert_eq!(same_places(&f, &run), 37);
        let users = |seed: &SeedRow| seed.event_entrant.as_ref().map_or(0, |entry| entry.entrant.users.len());
        assert!(f.bracket.seeds.iter().all(|seed| users(seed) == 2));
        // Some were added by name (nobody's account), and most linked start.gg on parry.gg.
        let all = || f.bracket.seeds.iter().flat_map(|seed| &seed.event_entrant.as_ref().unwrap().entrant.users);
        assert!(all().any(|user| user.is_anonymous));
        assert!(all().filter(|user| user.linked(Provider::StartGg).is_some()).count() > 30);
        assert!(all().any(|user| user.linked(Provider::Discord).is_some()));
    }

    #[test]
    fn single_eliminations_are_parrys() {
        // 16: every seed plays in round 1. 31: seed 1 starts a round later, and some sets were not
        // played out.
        for (name, entrants) in [("single_16", 16), ("single_31", 31)] {
            let f = fixture(name);
            let (m, run) = run(&f);
            assert_eq!((m.format, m.entrants), (Format::SingleElimination { third_place: false }, entrants));
            assert_eq!(m.sets.len() as u32, entrants - 1);
            assert!(run.bracket().is_complete());
            assert_eq!(same_places(&f, &run), entrants as usize, "{name}");
            let forfeited = run.bracket().results().iter().flatten().filter(|r| r.how == How::Forfeit).count();
            assert_eq!(forfeited > 0, name == "single_31", "{name}");
        }
        // A match's games as parry.gg has them: who won each, the stage, each user's characters.
        let f = fixture("single_16");
        let played: Vec<&Match> = f.bracket.matches.iter().filter(|m| !m.match_games.is_empty()).collect();
        assert!(played.len() > 10);
        for m in played {
            let won = |slot: usize| m.match_games.iter().filter(|game| game.winner() == Some(slot)).count() as f64;
            let score = |slot: usize| m.slots.iter().find(|s| s.slot == slot).unwrap().score;
            assert_eq!((won(0), won(1)), (score(0), score(1)), "match {}", m.identifier);
            let game = &m.match_games[0];
            assert!(game.slots.iter().all(|slot| slot.participants.iter().all(|p| !p.characters.is_empty())));
        }
        let stage = f.bracket.matches.iter().flat_map(|m| &m.match_games).find_map(|game| game.stages.first());
        assert!(stage.is_some_and(|stage| !stage.slug.is_empty()));
    }

    #[test]
    fn a_bracket_being_played_is_followed_from_where_it_is() {
        let f = fixture("live_17");
        assert_eq!(f.bracket.state, State::InProgress);
        let sets = platform_sets(&f.bracket).unwrap();
        let (m, run) = run(&f);
        // What is called here is what can be played there: ready, called or being played.
        let mut ours: Vec<&str> = run.live().keys().map(|&id| m.platform[id as usize].as_str()).collect();
        let mut theirs: Vec<&str> = f
            .bracket
            .matches
            .iter()
            .filter(|m| matches!(m.state, MatchState::Ready | MatchState::Called | MatchState::InProgress))
            .map(|m| m.id.as_str())
            .collect();
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs);
        assert!(!ours.is_empty() && !run.bracket().is_complete());
        // And exactly the sets with both players and no result.
        let open = sets.iter().filter(|s| s.winner.is_none() && s.slots.iter().all(|slot| slot.entrant.is_some()));
        assert_eq!(open.count(), ours.len());
        assert!(same_places(&f, &run) > 0);
        // A match on a stream's queue says so.
        assert!(f.bracket.matches.iter().any(|m| m.stream_queue_entry.is_some()));
    }

    #[test]
    fn a_bracket_not_started_has_its_seeds_and_its_first_sets() {
        let f = fixture("ready_7");
        assert_eq!(f.bracket.state, State::Ready);
        let (m, run) = run(&f);
        assert_eq!((m.entrants, m.sets.len()), (7, 13));
        // Seven entrants: seed 1 waits a round, three sets can be played.
        assert_eq!(run.live().len(), 3);
        assert!(run.bracket().results().iter().all(Option::is_none));
        let ready = f.bracket.matches.iter().filter(|m| m.state == MatchState::Ready).count();
        assert_eq!(ready, 3);
    }

    #[test]
    fn what_cannot_be_read_is_refused() {
        let mut f = fixture("ready_7");
        // A slot of a seed the bracket does not list.
        let was = f.bracket.seeds.pop().unwrap();
        assert!(matches!(platform_sets(&f.bracket), Err(Error::Shape("slot of an unknown seed"))));
        f.bracket.seeds.push(was);
        // A match fed by one that is not in the list.
        let fed = f.bracket.matches.iter().position(|m| m.prev_match_id_1.is_some()).unwrap();
        f.bracket.matches[fed].prev_match_id_1 = Some("nothing".into());
        assert!(matches!(platform_sets(&f.bracket), Err(Error::Shape("match after an unknown match"))));
        // A round robin reads, and is no elimination bracket to the engine.
        let pools: Bracket = serde_json::from_value(json!({
            "id": "b", "state": "BRACKET_STATE_READY", "type": "BRACKET_TYPE_ROUND_ROBIN",
            "seeds": [{"id": "s1", "seed": 1}, {"id": "s2", "seed": 2}, {"id": "s3", "seed": 3}],
            "matches": [
                {"id": "a", "round": 1, "winnersSide": true, "state": "MATCH_STATE_READY", "slots": [{"seedId": "s1"}, {"slot": 1, "seedId": "s2"}]},
                {"id": "b", "round": 2, "winnersSide": true, "state": "MATCH_STATE_READY", "slots": [{"seedId": "s1"}, {"slot": 1, "seedId": "s3"}]},
                {"id": "c", "round": 3, "winnersSide": true, "state": "MATCH_STATE_READY", "slots": [{"seedId": "s2"}, {"slot": 1, "seedId": "s3"}]},
            ],
        }))
        .unwrap();
        assert_eq!(pools.kind, BracketType::RoundRobin);
        assert!(tournament::mirror(&platform_sets(&pools).unwrap()).is_err());
    }

    #[test]
    fn the_one_bracket_of_an_event() {
        let event = |phases: Value| -> Event {
            serde_json::from_value(json!({
                "id": "e", "tournamentId": "t", "name": "P+ Singles", "slug": "p-singles", "entrantSize": 1,
                "state": "EVENT_STATE_READY", "game": {"id": "g", "name": "Project+", "slug": "project-plus"},
                "phases": phases,
            }))
            .unwrap()
        };
        let phase = |kind: &str, brackets: u32| {
            json!({"id": "p", "name": "main", "bracketType": kind, "state": "PHASE_STATE_READY", "numBrackets": brackets,
                   "brackets": (0..brackets).map(|b| json!({"id": format!("b{b}"), "state": "BRACKET_STATE_READY"})).collect::<Vec<_>>()})
        };
        let one = event(json!([phase("BRACKET_TYPE_DOUBLE_ELIMINATION", 1)]));
        assert_eq!(one.bracket().map(|(p, b)| (p.id.as_str(), b.id.as_str(), b.state)), Ok(("p", "b0", State::Ready)));
        assert_eq!((one.state, one.players()), (State::Ready, 1));
        assert_eq!(one.game.as_ref().map(|game| game.slug.as_str()), Some(PROJECT_PLUS));
        assert_eq!(event(json!([])).bracket().err(), Some("no bracket yet"));
        assert_eq!(event(json!([phase("BRACKET_TYPE_DOUBLE_ELIMINATION", 4)])).bracket().err(), Some("several pools"));
        assert_eq!(
            event(json!([phase("BRACKET_TYPE_ROUND_ROBIN", 1)])).bracket().err(),
            Some("not an elimination bracket")
        );
        let two = event(json!([phase("BRACKET_TYPE_ROUND_ROBIN", 1), phase("BRACKET_TYPE_SINGLE_ELIMINATION", 1)]));
        assert_eq!(two.bracket().err(), Some("several phases"));
        // A state or a type parry.gg adds later reads as unspecified, not as an error.
        let later: Phase =
            serde_json::from_value(json!({"bracketType": "BRACKET_TYPE_SWISS", "state": "PHASE_STATE_PAUSED"}))
                .unwrap();
        assert_eq!((later.bracket_type, later.state), (BracketType::Unspecified, State::Unspecified));
    }

    #[test]
    fn who_may_report_and_whose_account_is_whose() {
        let admins: Vec<Admin> = serde_json::from_value(json!([
            {"user": {"id": "owner"}, "permission": "PERMISSION_LEVEL_ADMIN"},
            {"user": {"id": "bot"}, "permission": "PERMISSION_LEVEL_REPORTER"},
            {"user": {"id": "bot"}, "permission": "PERMISSION_LEVEL_MANAGER"},
            {"group": {"id": "crew"}, "permission": "PERMISSION_LEVEL_ADMIN"},
        ]))
        .unwrap();
        assert_eq!(permission_of(&admins, "owner"), Some(Permission::Admin));
        assert_eq!(permission_of(&admins, "bot"), Some(Permission::Manager));
        assert_eq!(permission_of(&admins, "someone"), None);
        let user: User = serde_json::from_value(json!({
            "id": "u", "gamerTag": "tag",
            "linkedAccounts": [
                {"provider": "LINKED_ACCOUNT_PROVIDER_STARTGG", "userId": "1814037", "slug": "user/abc"},
                {"provider": "LINKED_ACCOUNT_PROVIDER_DISCORD", "userId": "380804123966046210"},
                {"provider": "LINKED_ACCOUNT_PROVIDER_TWITCH", "userId": "7"},
            ],
        }))
        .unwrap();
        assert_eq!(user.linked(Provider::StartGg), Some("1814037"));
        assert_eq!(user.linked(Provider::Discord), Some("380804123966046210"));
        assert!(!user.is_anonymous);
        let actions: Vec<IdentityAction> = serde_json::from_value(json!([
            {"id": "1", "userId": "u", "createdAt": "2026-11-18T01:43:50.063290Z",
             "linkAccountAction": {"linkedAccount": {"provider": "LINKED_ACCOUNT_PROVIDER_STARTGG", "userId": "5953"}}},
            {"id": "2", "userId": "u", "createdAt": "2026-11-18T02:00:00Z",
             "unlinkAccountAction": {"provider": "LINKED_ACCOUNT_PROVIDER_DISCORD"}},
            {"id": "3", "userId": "u", "createdAt": "2026-11-18T03:00:00Z", "mergeUserAction": {"fromUserId": "old"}},
        ]))
        .unwrap();
        assert_eq!(actions[0].link_account_action.as_ref().map(|a| a.linked_account.user_id.as_str()), Some("5953"));
        assert_eq!(actions[1].unlink_account_action.as_ref().map(|a| a.provider), Some(Provider::Discord));
        assert_eq!(actions[2].merge_user_action.as_ref().map(|a| a.from_user_id.as_str()), Some("old"));
    }

    #[test]
    fn our_characters_have_parrys_names() {
        // parry.gg's Project+ characters (GameService/GetGame, 2026-11-19).
        const THEIRS: &str = "bowser captain-falcon charizard diddy-kong donkey-kong falco fox ganondorf giga-bowser \
            ice-climbers ike ivysaur jigglypuff king-dedede kirby knuckles link lucario lucas luigi mario marth \
            meta-knight mewtwo mr-game-watch ness olimar peach pikachu pit random r-o-b roy samus sheik snake sonic \
            squirtle toon-link wario wario-man wolf yoshi zelda zero-suit-samus";
        let theirs: Vec<&str> = THEIRS.split_whitespace().collect();
        assert_eq!(theirs.len(), 45);
        for (key, _) in common::profile::CHARACTERS {
            let slug = character_slug(key).unwrap();
            assert!(theirs.contains(&slug.as_str()), "{key} -> {slug}");
        }
        assert_eq!(character_slug("mr_game_and_watch").as_deref(), Some("mr-game-watch"));
        assert_eq!(character_slug("nobody"), None);
    }

    type Seen = Arc<Mutex<Vec<(String, Option<String>, Value)>>>;

    /// A stand-in for grpcweb.parry.gg: records (path, key, body) and answers by the method.
    async fn stand_in() -> (String, Seen) {
        use axum::extract::{Path, State};
        use axum::http::{HeaderMap, StatusCode};
        use axum::routing::post;
        use axum::Json;
        async fn handler(
            State(seen): State<Seen>,
            Path(path): Path<String>,
            headers: HeaderMap,
            Json(body): Json<Value>,
        ) -> (StatusCode, Json<Value>) {
            let key = headers.get("x-api-key").map(|v| v.to_str().unwrap().to_string());
            seen.lock().unwrap().push((path.clone(), key.clone(), body.clone()));
            let method = path.rsplit('/').next().unwrap_or_default();
            let reads = method.starts_with("Get");
            match (method, key.as_deref()) {
                (_, None) if !reads => (
                    StatusCode::FORBIDDEN,
                    Json(json!({"code": 7, "message": "User lacks required permission is_reporter on tournament"})),
                ),
                (_, Some("stale")) if !reads => (StatusCode::UNAUTHORIZED, Json(json!({"code": 16}))),
                ("GetBracketTimestamp", _) if body["id"] == "gone" => (StatusCode::NOT_FOUND, Json(json!({"code": 5}))),
                ("GetBracketTimestamp", _) => {
                    (StatusCode::OK, Json(json!({"updatedAt": "2026-11-14T22:18:21.628583Z"})))
                }
                ("GetMatch", _) if body["id"] == "bad" => {
                    (StatusCode::BAD_REQUEST, Json(json!({"code": 3, "message": "An internal error occurred"})))
                }
                ("GetMatch", _) => (
                    StatusCode::OK,
                    Json(
                        json!({"match": {"match": {"id": body["id"], "identifier": "A", "state": "MATCH_STATE_CALLED"}}}),
                    ),
                ),
                ("StartBracket", _) => {
                    (StatusCode::OK, Json(json!({"bracket": {"id": body["id"], "state": "BRACKET_STATE_IN_PROGRESS"}})))
                }
                ("AddMatchToStreamQueue", _) => (
                    StatusCode::OK,
                    Json(
                        json!({"entry": {"id": "q", "streamId": body["streamId"], "matchId": body["matchId"], "position": 1,
                                         "status": "STREAM_QUEUE_ENTRY_STATUS_QUEUED"}}),
                    ),
                ),
                ("ResetMatch", _) => (StatusCode::TOO_MANY_REQUESTS, Json(json!({}))),
                _ => (StatusCode::OK, Json(json!({}))),
            }
        }
        let seen = Seen::default();
        let app = axum::Router::new().route("/{*path}", post(handler)).with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}/"), seen)
    }

    #[tokio::test]
    async fn calls_go_out_as_parry_takes_them() {
        let (url, seen) = stand_in().await;
        let reader = Client::new(&url, None);
        // Reading: no key, and each kind of refusal is its own error.
        assert_eq!(reader.changed("b1").await.unwrap(), "2026-11-14T22:18:21.628583Z");
        assert!(matches!(reader.changed("gone").await, Err(Error::Missing)));
        assert!(matches!(reader.match_("bad").await, Err(Error::Refused(why)) if why == "An internal error occurred"));
        assert_eq!(reader.match_("m1").await.unwrap().state, MatchState::Called);
        // Writing without a key is refused as parry.gg refuses it.
        assert!(matches!(reader.start_match("m1").await, Err(Error::Permission(why)) if why.contains("is_reporter")));
        assert!(matches!(Client::new(&url, Some("stale")).start_match("m1").await, Err(Error::Key)));
        seen.lock().unwrap().clear();

        let writer = Client::new(&url, Some("key-1"));
        assert_eq!(writer.start_bracket("b1").await.unwrap().state, State::InProgress);
        writer.call_match("m1").await.unwrap();
        writer.check_in("m1", 1, true).await.unwrap();
        writer.start_match("m1").await.unwrap();
        let games = [
            GameReport {
                winner: 0,
                stage: None,
                players: [vec![("u1".into(), vec!["fox".into()])], vec![("u2".into(), vec!["r-o-b".into()])]],
            },
            GameReport { winner: 1, stage: Some("smashville".into()), players: Default::default() },
        ];
        writer.report_games("m1", &games, true).await.unwrap();
        writer.report_score("m2", [3, 1], true).await.unwrap();
        writer.report_forfeit("m3", 0).await.unwrap();
        writer.finalize_match("m4").await.unwrap();
        assert_eq!(writer.queue_for_stream("st", "m5").await.unwrap().status, QueueStatus::Queued);
        assert!(matches!(writer.reset_match("m1").await, Err(Error::TooOften)));

        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|(_, key, _)| key.as_deref() == Some("key-1")));
        let sent = |method: &str| {
            seen.iter().find(|(path, _, _)| path.ends_with(method)).map(|(_, _, body)| body.clone()).unwrap()
        };
        let paths: Vec<&str> = seen.iter().map(|(path, _, _)| path.as_str()).collect();
        assert_eq!(
            paths[..4],
            [
                "parrygg.services.BracketService/StartBracket",
                "parrygg.services.MatchService/CallMatch",
                "parrygg.services.MatchService/SetMatchCheckIn",
                "parrygg.services.MatchService/StartMatch",
            ]
        );
        assert_eq!(sent("SetMatchCheckIn"), json!({"id": "m1", "slot": 1, "state": "SLOT_CHECKIN_STATE_CHECKED_IN"}));
        assert_eq!(
            sent("BatchReportMatchGames"),
            json!({
                "matchId": "m1", "finalize": true,
                "matchGames": [
                    {"index": 0, "state": "MATCH_GAME_STATE_COMPLETED", "slots": [
                        {"slot": 0, "score": 1, "state": "SLOT_STATE_NUMERIC", "placement": 0,
                         "participants": [{"userId": "u1", "characters": [{"characterSlug": "fox"}]}]},
                        {"slot": 1, "score": 0, "state": "SLOT_STATE_NUMERIC", "placement": 1,
                         "participants": [{"userId": "u2", "characters": [{"characterSlug": "r-o-b"}]}]}]},
                    {"index": 1, "state": "MATCH_GAME_STATE_COMPLETED", "stages": [{"stageSlug": "smashville"}], "slots": [
                        {"slot": 0, "score": 0, "state": "SLOT_STATE_NUMERIC", "placement": 1},
                        {"slot": 1, "score": 1, "state": "SLOT_STATE_NUMERIC", "placement": 0}]},
                ],
            })
        );
        let score: Vec<Value> = seen
            .iter()
            .filter(|(path, _, _)| path.ends_with("SetMatchResult"))
            .map(|(_, _, body)| body.clone())
            .collect();
        assert_eq!(
            score[0],
            json!({"id": "m2", "finalize": true, "result": {"slots": [
            {"slot": 0, "score": 3, "state": "SLOT_STATE_NUMERIC"}, {"slot": 1, "score": 1, "state": "SLOT_STATE_NUMERIC"}]}})
        );
        assert_eq!(
            score[1],
            json!({"id": "m3", "finalize": true, "result": {"slots": [
            {"slot": 0, "state": "SLOT_STATE_DQ"}, {"slot": 1, "score": 0, "state": "SLOT_STATE_NUMERIC"}]}})
        );
        assert_eq!(sent("AddMatchToStreamQueue"), json!({"streamId": "st", "matchId": "m5"}));
    }

    /// Against parry.gg itself with the Brawl Online account's key, reading only:
    /// `PARRY_KEY_FILE=<file> PARRY_TEST_TOURNAMENT=<its name in its address> cargo test -p accounts
    /// --lib parry -- --ignored the_sign_ups`. A tournament the account manages, hidden or not.
    #[tokio::test]
    #[ignore = "reads parry.gg with the key"]
    async fn the_sign_ups_of_a_tournament_the_account_manages() {
        let key = std::fs::read_to_string(std::env::var("PARRY_KEY_FILE").unwrap()).unwrap();
        let slug = std::env::var("PARRY_TEST_TOURNAMENT").unwrap();
        let client = Client::new(URL, Some(key.trim()));
        let tournament = client.tournament(&slug).await.unwrap();
        // Hidden from anyone without the key.
        if tournament.visibility_level == "VISIBILITY_LEVEL_HIDDEN" {
            assert!(matches!(Client::new(URL, None).tournament(&slug).await, Err(Error::Missing)));
        }
        let level = client.permission(&tournament.id).await.unwrap();
        assert!(matches!(level, Some(Permission::Admin | Permission::Manager)), "{level:?}");
        assert!(matches!(Client::new(URL, None).permission(&tournament.id).await, Err(Error::Refused(_))));
        let sign_ups = client.registrations(&tournament.id).await.unwrap();
        assert!(!sign_ups.is_empty());
        for sign_up in &sign_ups {
            assert!(!sign_up.user_id.is_empty() && !sign_up.gamer_tag.is_empty());
            // Every answer is to one of the sign-up's questions.
            for (field, label, _) in &sign_up.answers {
                assert!(
                    tournament.registration_form_fields.iter().any(|f| f.id == *field && f.label == *label),
                    "{label}"
                );
            }
        }
        println!(
            "{} sign-ups, {} questions ({} take a code), {} answers",
            sign_ups.len(),
            tournament.registration_form_fields.len(),
            tournament.registration_form_fields.iter().filter(|f| f.takes_a_code()).count(),
            sign_ups.iter().map(|s| s.answers.len()).sum::<usize>()
        );
        assert!(matches!(
            Client::new(URL, None).registrations(&tournament.id).await,
            Err(Error::Permission(why)) if why.contains("is_manager")
        ));
    }

    /// Against parry.gg itself, reading only, no key: `cargo test -p accounts --lib parry --
    /// --ignored`. A finished public Project+ bracket of 20 (2026-11-14).
    #[tokio::test]
    #[ignore = "reads parry.gg"]
    async fn a_real_finished_event_is_read() {
        let client = Client::new(URL, None);
        let event = client.event("Chud", "p-singles-1-30pm-start-time").await.unwrap();
        assert_eq!((event.state, event.players(), event.entrant_count), (State::Completed, 1, 20));
        assert_eq!(event.game.as_ref().map(|game| game.slug.as_str()), Some(PROJECT_PLUS));
        let (phase, summary) = event.bracket().unwrap();
        assert_eq!(phase.bracket_type, BracketType::DoubleElimination);
        assert!(!client.changed(&summary.id).await.unwrap().is_empty());
        let bracket = client.bracket(&summary.id).await.unwrap();
        assert_eq!((bracket.seeds.len(), bracket.matches.len()), (20, 39));
        let m = tournament::mirror(&platform_sets(&bracket).unwrap()).unwrap();
        let run = Run::mirror(&m, BTreeMap::new(), 0, Rules::default()).unwrap();
        assert!(run.bracket().is_complete());
        let theirs: BTreeMap<Seed, u32> =
            client.placements(&summary.id).await.unwrap().iter().map(|p| (p.seed, p.placement)).collect();
        let ours: BTreeMap<Seed, u32> = run.bracket().placements().iter().map(|p| (p.seed, p.place)).collect();
        assert_eq!(ours, theirs);
        assert_eq!(client.entrants(&event.id).await.unwrap().len(), 20);
        let tournament = client.tournament("Chud").await.unwrap();
        assert_eq!(tournament.id, event.tournament_id);
        let admins = client.admins(&tournament.id).await.unwrap();
        assert_eq!(permission_of(&admins, &tournament.owner_id), Some(Permission::Admin));
        assert_eq!(client.game(PROJECT_PLUS).await.unwrap().characters.len(), 45);
        assert!(client.identity_actions(Some("2026-11-18T00:00:00Z")).await.unwrap().len() >= 20);
        assert!(matches!(client.event("Chud", "nothing").await, Err(Error::Missing)));
    }
}
