//! Reading start.gg (`docs/design/tournaments.md` §7.1): an event's phases, seeds and entrants,
//! and a phase group's sets as [`tournament::PlatformSet`]s for [`tournament::mirror`].
//!
//! start.gg's API is GraphQL over one address, with a bearer token: a user's OAuth token
//! ([`crate::links::access_token`]) or a personal one. 80 requests a minute and 1000 objects a
//! request, so the sets are read 40 to a page.
//!
//! The writes a linked event makes (§7.2, each tried on a test tournament with a personal token):
//! a set called, in progress, reported (with its games), its games replaced, taken back, and a
//! player entered through a registration token (§6.6).

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tournament::{Feed, Mirror, PlatformSet, PlatformSlot, Seed, SetId};

/// start.gg's set state for a set that has its result.
const COMPLETED: i64 = 3;
const SETS_PER_PAGE: usize = 40;
const SEEDS_PER_PAGE: usize = 100;
/// More pages than any bracket here has (1024 entrants: 4094 sets with every bye).
const MAX_PAGES: usize = 120;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("start.gg did not answer: {0}")]
    Http(String),
    #[error("start.gg refused the token")]
    Token,
    #[error("start.gg is asked too often")]
    TooOften,
    #[error("start.gg: {0}")]
    Api(String),
    #[error("start.gg has no such {0}")]
    Missing(&'static str),
    #[error("start.gg sent a {0} this cannot read")]
    Shape(&'static str),
}

pub struct Client {
    http: reqwest::Client,
    url: String,
    token: String,
}

impl Client {
    pub fn new(url: &str, token: &str) -> Client {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap_or_default();
        Client { http, url: url.to_string(), token: token.to_string() }
    }

    async fn gql(&self, query: &str, variables: Value) -> Result<Value, ReadError> {
        let sent =
            self.http.post(&self.url).bearer_auth(&self.token).json(&json!({"query": query, "variables": variables}));
        let answer = sent.send().await.map_err(|e| ReadError::Http(e.without_url().to_string()))?;
        match answer.status().as_u16() {
            401 | 403 => return Err(ReadError::Token),
            429 => return Err(ReadError::TooOften),
            200..=299 => {}
            // A token it does not know is a 400 `{"success": false, "message": "Invalid
            // authentication token"}` (seen 2026-11-19).
            400 => {
                let said: Value = answer.json().await.unwrap_or_default();
                let message = said["message"].as_str().unwrap_or("HTTP 400");
                return Err(if message.to_ascii_lowercase().contains("token") {
                    ReadError::Token
                } else {
                    ReadError::Api(message.chars().take(200).collect())
                });
            }
            status => return Err(ReadError::Http(format!("HTTP {status}"))),
        }
        let mut body: Value = answer.json().await.map_err(|e| ReadError::Http(e.without_url().to_string()))?;
        if let Some(errors) = body.get("errors").and_then(Value::as_array).filter(|errors| !errors.is_empty()) {
            let said = errors[0]["message"].as_str().unwrap_or("an error").chars().take(200).collect();
            return Err(ReadError::Api(said));
        }
        Ok(body["data"].take())
    }

    /// An event by its slug (`tournament/<name>/event/<name>`, as in its address on start.gg).
    pub async fn event(&self, slug: &str) -> Result<Event, ReadError> {
        const QUERY: &str = "query E($slug: String!) { event(slug: $slug) {
            id name slug state type numEntrants
            teamRosterSize { maxPlayers }
            tournament { id name slug admins { id } }
            phases { id name bracketType state groupCount numSeeds
              phaseGroups(query: {perPage: 2}) { nodes { id state rounds { number bestOf } } } } } }";
        let data = self.gql(QUERY, json!({ "slug": slug })).await?;
        if data["event"].is_null() {
            return Err(ReadError::Missing("event"));
        }
        serde_json::from_value(data["event"].clone()).map_err(|_| ReadError::Shape("event"))
    }

    /// A phase's seeds: each one's number and its entrant, with the entrant's players' start.gg
    /// accounts (the ones that have one).
    pub async fn seeds(&self, phase: u64) -> Result<Vec<SeedRow>, ReadError> {
        const QUERY: &str = "query S($id: ID!, $page: Int!, $per: Int!) { phase(id: $id) {
            seeds(query: {page: $page, perPage: $per}) { pageInfo { totalPages }
              nodes { id seedNum entrant { id name participants { id gamerTag user { id } } } } } } }";
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let data = self.gql(QUERY, json!({"id": phase, "page": page, "per": SEEDS_PER_PAGE})).await?;
            let seeds = &data["phase"]["seeds"];
            if data["phase"].is_null() {
                return Err(ReadError::Missing("phase"));
            }
            let nodes: Vec<SeedRow> =
                serde_json::from_value(seeds["nodes"].clone()).map_err(|_| ReadError::Shape("seed"))?;
            all.extend(nodes);
            if page as u64 >= seeds["pageInfo"]["totalPages"].as_u64().unwrap_or(1) {
                break;
            }
        }
        Ok(all)
    }

    /// Everyone signed up for a tournament (its name in its address, `tournament/<name>` or the
    /// name alone): its id, its name and its participants, each with their start.gg user (none
    /// for someone added by name).
    pub async fn participants(&self, slug: &str) -> Result<(u64, String, Vec<ParticipantRow>), ReadError> {
        const QUERY: &str = "query T($slug: String!, $page: Int!, $per: Int!) { tournament(slug: $slug) {
            id name participants(query: {page: $page, perPage: $per}) { pageInfo { totalPages }
              nodes { id gamerTag user { id } } } } }";
        let slug = slug.strip_prefix("tournament/").unwrap_or(slug);
        let mut all = Vec::new();
        let (mut id, mut name) = (0, String::new());
        for page in 1..=MAX_PAGES {
            let data = self.gql(QUERY, json!({"slug": slug, "page": page, "per": SEEDS_PER_PAGE})).await?;
            let tournament = &data["tournament"];
            if tournament.is_null() {
                return Err(ReadError::Missing("tournament"));
            }
            id = tournament["id"].as_u64().ok_or(ReadError::Shape("tournament"))?;
            name = tournament["name"].as_str().unwrap_or_default().to_string();
            let participants = &tournament["participants"];
            let nodes: Vec<ParticipantRow> =
                serde_json::from_value(participants["nodes"].clone()).map_err(|_| ReadError::Shape("participant"))?;
            all.extend(nodes);
            if page as u64 >= participants["pageInfo"]["totalPages"].as_u64().unwrap_or(1) {
                break;
            }
        }
        Ok((id, name, all))
    }

    /// Every set of a phase group, the ones nobody plays too, as start.gg sends them.
    pub async fn sets(&self, group: u64) -> Result<Vec<SetNode>, ReadError> {
        const QUERY: &str = "query G($id: ID!, $page: Int!, $per: Int!) { phaseGroup(id: $id) {
            sets(page: $page, perPage: $per, sortType: ROUND, filters: {showByes: true, hideEmpty: false}) {
              pageInfo { totalPages }
              nodes { id identifier round fullRoundText state winnerId displayScore wPlacement lPlacement
                stream { id }
                slots(includeByes: true) { slotIndex prereqId prereqType prereqPlacement entrant { id }
                  standing { stats { score { value } } } } } } } }";
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let data = self.gql(QUERY, json!({"id": group, "page": page, "per": SETS_PER_PAGE})).await?;
            if data["phaseGroup"].is_null() {
                return Err(ReadError::Missing("phase group"));
            }
            let sets = &data["phaseGroup"]["sets"];
            let nodes: Vec<SetNode> =
                serde_json::from_value(sets["nodes"].clone()).map_err(|_| ReadError::Shape("set"))?;
            all.extend(nodes);
            if page as u64 >= sets["pageInfo"]["totalPages"].as_u64().unwrap_or(1) {
                break;
            }
        }
        Ok(all)
    }

    /// A tournament's events (its name in its address, or `tournament/<name>`).
    pub async fn events(&self, slug: &str) -> Result<Vec<EventRow>, ReadError> {
        const QUERY: &str = "query T($slug: String!) { tournament(slug: $slug) {
            events { id slug name state videogame { id } } } }";
        let slug = slug.strip_prefix("tournament/").unwrap_or(slug);
        let data = self.gql(QUERY, json!({ "slug": slug })).await?;
        if data["tournament"].is_null() {
            return Err(ReadError::Missing("tournament"));
        }
        serde_json::from_value(data["tournament"]["events"].clone()).map_err(|_| ReadError::Shape("event"))
    }

    /// An event's entrants, each with its players (an entrant has them before it has a seed).
    pub async fn entrants(&self, event: u64) -> Result<Vec<Entrant>, ReadError> {
        const QUERY: &str = "query N($id: ID!, $page: Int!, $per: Int!) { event(id: $id) {
            entrants(query: {page: $page, perPage: $per}) { pageInfo { totalPages }
              nodes { id name participants { id gamerTag user { id } } } } } }";
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let data = self.gql(QUERY, json!({"id": event, "page": page, "per": SEEDS_PER_PAGE})).await?;
            if data["event"].is_null() {
                return Err(ReadError::Missing("event"));
            }
            let entrants = &data["event"]["entrants"];
            let nodes: Vec<Entrant> =
                serde_json::from_value(entrants["nodes"].clone()).map_err(|_| ReadError::Shape("entrant"))?;
            all.extend(nodes);
            if page as u64 >= entrants["pageInfo"]["totalPages"].as_u64().unwrap_or(1) {
                break;
            }
        }
        Ok(all)
    }

    // Writing (§7.2). A set's id is start.gg's number: a `preview_...` set is refused ("Must start
    // bracket before performing action").

    async fn mutate(&self, mutation: &str, variables: Value) -> Result<Value, ReadError> {
        self.gql(mutation, variables).await
    }

    /// The set is called: state 6.
    pub async fn call(&self, set: &str) -> Result<(), ReadError> {
        const M: &str = "mutation C($id: ID!) { markSetCalled(setId: $id) { id state } }";
        self.mutate(M, json!({ "id": set })).await.map(drop)
    }

    /// The set is being played: state 2.
    pub async fn in_progress(&self, set: &str) -> Result<(), ReadError> {
        const M: &str = "mutation P($id: ID!) { markSetInProgress(setId: $id) { id state } }";
        self.mutate(M, json!({ "id": set })).await.map(drop)
    }

    /// Finishes a set: `winner` an entrant of it, `games` start.gg's `BracketSetGameDataInput`s
    /// (none: the set has no score). `again`: it has a result already, whose games these replace
    /// (`updateBracketSet`; the winner stays).
    pub async fn report(
        &self,
        set: &str,
        winner: &str,
        dq: bool,
        games: Option<Vec<Value>>,
        again: bool,
    ) -> Result<(), ReadError> {
        const REPORT: &str = "mutation R($id: ID!, $w: ID, $dq: Boolean, $g: [BracketSetGameDataInput]) {
            reportBracketSet(setId: $id, winnerId: $w, isDQ: $dq, gameData: $g) { id state } }";
        const UPDATE: &str = "mutation U($id: ID!, $w: ID, $dq: Boolean, $g: [BracketSetGameDataInput]) {
            updateBracketSet(setId: $id, winnerId: $w, isDQ: $dq, gameData: $g) { id state } }";
        let variables = json!({"id": set, "w": winner, "dq": dq, "g": games});
        self.mutate(if again { UPDATE } else { REPORT }, variables).await.map(drop)
    }

    /// Takes a set's result back, with the results of the sets its players went on to.
    pub async fn reset(&self, set: &str) -> Result<(), ReadError> {
        const M: &str = "mutation X($id: ID!) { resetSet(setId: $id, resetDependentSets: true) { id state } }";
        self.mutate(M, json!({ "id": set })).await.map(drop)
    }

    /// Enters a start.gg user in an event (§6.6): a registration token for them, which registers
    /// them. The token's user has to administer the tournament.
    pub async fn register(&self, event: u64, user: u64) -> Result<(), ReadError> {
        const MAKE: &str = "mutation G($reg: TournamentRegistrationInput!, $user: ID!) {
            generateRegistrationToken(registration: $reg, userId: $user) }";
        const USE: &str = "mutation R($reg: TournamentRegistrationInput, $t: String) {
            registerForTournament(registration: $reg, registrationToken: $t) { id } }";
        let registration = json!({ "eventIds": [event] });
        let made = self.mutate(MAKE, json!({"reg": registration, "user": user})).await?;
        let token = made["generateRegistrationToken"].as_str().ok_or(ReadError::Shape("registration token"))?;
        self.mutate(USE, json!({"reg": registration, "t": token})).await.map(drop)
    }
}

/// One of a tournament's events.
#[derive(Debug, Clone, Deserialize)]
pub struct EventRow {
    pub id: u64,
    /// `tournament/<name>/event/<name>`.
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub videogame: Option<Admin>,
}

/// start.gg's ids are numbers in some answers and strings in others (a set's id is a number once
/// its bracket started and `preview_...` before; a slot's `prereqId` is always a string).
fn id_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        other => return Err(serde::de::Error::custom(format!("an id, not {other}"))),
    })
}

fn maybe_id_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Null => None,
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        other => return Err(serde::de::Error::custom(format!("an id, not {other}"))),
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: u64,
    pub name: String,
    pub slug: String,
    /// `CREATED`, `ACTIVE`, `COMPLETED`.
    pub state: String,
    /// 1: singles. 5: teams.
    #[serde(rename = "type")]
    pub kind: i64,
    #[serde(default)]
    pub num_entrants: Option<u32>,
    #[serde(default)]
    pub team_roster_size: Option<RosterSize>,
    pub tournament: EventTournament,
    #[serde(default)]
    pub phases: Vec<Phase>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RosterSize {
    #[serde(default)]
    pub max_players: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EventTournament {
    pub id: u64,
    pub name: String,
    pub slug: String,
    /// Its admins, when the token may see them (an admin's own).
    #[serde(default)]
    pub admins: Option<Vec<Admin>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Admin {
    pub id: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phase {
    pub id: u64,
    pub name: String,
    /// `SINGLE_ELIMINATION`, `DOUBLE_ELIMINATION`, `ROUND_ROBIN`, ...
    pub bracket_type: String,
    pub state: String,
    #[serde(default)]
    pub group_count: Option<u32>,
    #[serde(default)]
    pub num_seeds: Option<u32>,
    pub phase_groups: Groups,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Groups {
    #[serde(default)]
    pub nodes: Vec<Group>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Group {
    pub id: u64,
    /// 1 not started, 2 being played, 3 finished.
    #[serde(default)]
    pub state: Option<i64>,
    #[serde(default)]
    pub rounds: Option<Vec<Round>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub number: i32,
    #[serde(default)]
    pub best_of: Option<u8>,
}

impl Event {
    /// The one bracket this can follow: an event of one phase with one group, single or double
    /// elimination. `Err` says what it is instead.
    pub fn bracket(&self) -> Result<(&Phase, &Group), &'static str> {
        let [phase] = &self.phases[..] else {
            return Err(if self.phases.is_empty() { "no bracket yet" } else { "several phases" });
        };
        if !matches!(phase.bracket_type.as_str(), "SINGLE_ELIMINATION" | "DOUBLE_ELIMINATION") {
            return Err("not an elimination bracket");
        }
        match &phase.phase_groups.nodes[..] {
            [group] if phase.group_count.unwrap_or(1) == 1 => Ok((phase, group)),
            _ => Err("several pools"),
        }
    }

    /// Players a side: 1, or a teams event's roster size.
    pub fn players(&self) -> u32 {
        self.team_roster_size.as_ref().and_then(|size| size.max_players).unwrap_or(1).max(1)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedRow {
    #[serde(deserialize_with = "id_text")]
    pub id: String,
    pub seed_num: Seed,
    #[serde(default)]
    pub entrant: Option<Entrant>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Entrant {
    pub id: u64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub participants: Option<Vec<Participant>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    /// The tournament's participant (someone added by name is known by this alone).
    #[serde(default)]
    pub id: Option<u64>,
    #[serde(default)]
    pub gamer_tag: Option<String>,
    /// None for a player added by hand, without a start.gg account.
    #[serde(default)]
    pub user: Option<Admin>,
}

/// Someone signed up for a tournament.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantRow {
    pub id: u64,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub gamer_tag: String,
    /// None for a player added by hand, without a start.gg account.
    #[serde(default)]
    pub user: Option<Admin>,
}

fn text_or_nothing<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetNode {
    #[serde(deserialize_with = "id_text")]
    pub id: String,
    #[serde(default)]
    pub identifier: Option<String>,
    pub round: i32,
    #[serde(default)]
    pub full_round_text: Option<String>,
    #[serde(default)]
    pub state: Option<i64>,
    #[serde(default)]
    pub winner_id: Option<u64>,
    #[serde(default)]
    pub display_score: Option<String>,
    #[serde(default)]
    pub w_placement: Option<u32>,
    #[serde(default)]
    pub l_placement: Option<u32>,
    #[serde(default)]
    pub slots: Option<Vec<SlotNode>>,
    /// The stream it is given, when it has one.
    #[serde(default)]
    pub stream: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotNode {
    #[serde(default)]
    pub slot_index: Option<usize>,
    #[serde(default, deserialize_with = "maybe_id_text")]
    pub prereq_id: Option<String>,
    #[serde(default)]
    pub prereq_type: Option<String>,
    #[serde(default)]
    pub prereq_placement: Option<u8>,
    #[serde(default)]
    pub entrant: Option<Admin>,
    #[serde(default)]
    pub standing: Option<Value>,
}

impl SetNode {
    /// Its bracket has started on start.gg: before that a set's id is `preview_...`, and nothing
    /// can be written to it.
    pub fn started(&self) -> bool {
        !self.id.starts_with("preview_")
    }
}

/// start.gg's sets as the bracket engine takes them. `seeds`: the phase's ([`Client::seeds`]).
pub fn platform_sets(nodes: &[SetNode], seeds: &[SeedRow]) -> Result<Vec<PlatformSet>, ReadError> {
    let number: HashMap<&str, Seed> = seeds.iter().map(|seed| (seed.id.as_str(), seed.seed_num)).collect();
    nodes
        .iter()
        .map(|node| {
            let mut slots = node.slots.clone().unwrap_or_default();
            slots.sort_by_key(|slot| slot.slot_index.unwrap_or(0));
            let [a, b] = &slots[..] else { return Err(ReadError::Shape("set without two slots")) };
            let slot = |slot: &SlotNode| -> Result<PlatformSlot, ReadError> {
                let feed = match (slot.prereq_type.as_deref(), &slot.prereq_id) {
                    (Some("seed"), Some(id)) => {
                        Feed::Seed(*number.get(id.as_str()).ok_or(ReadError::Shape("slot of an unknown seed"))?)
                    }
                    (Some("set"), Some(id)) => Feed::Set { set: id.clone(), place: slot.prereq_placement.unwrap_or(1) },
                    // A bye is nobody, whichever set it names.
                    _ => Feed::Nobody,
                };
                let score = slot.standing.as_ref().and_then(|s| s["stats"]["score"]["value"].as_f64());
                Ok(PlatformSlot {
                    feed,
                    score: score.map(|score| score as i32),
                    entrant: slot.entrant.as_ref().map(|e| e.id),
                })
            };
            Ok(PlatformSet {
                id: node.id.clone(),
                round: node.round,
                slots: [slot(a)?, slot(b)?],
                winner: node.winner_id.filter(|_| node.state == Some(COMPLETED)),
                forfeit: node.display_score.as_deref() == Some("DQ"),
                winner_place: node.w_placement,
                loser_place: node.l_placement,
            })
        })
        .collect()
}

/// Each mirrored set's length, where start.gg has one for its round (`rounds`: the phase
/// group's) that a set here can be (best of 3, 5 or 7).
pub fn lengths(mirror: &Mirror, sets: &[PlatformSet], rounds: &[Round]) -> BTreeMap<SetId, u8> {
    let best_of: HashMap<i32, u8> = rounds
        .iter()
        .filter_map(|round| Some((round.number, round.best_of.filter(|n| [3, 5, 7].contains(n))?)))
        .collect();
    let round: HashMap<&str, i32> = sets.iter().map(|set| (set.id.as_str(), set.round)).collect();
    mirror
        .platform
        .iter()
        .enumerate()
        .filter_map(|(id, platform)| Some((id as SetId, *best_of.get(round.get(platform.as_str())?)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot as start.gg sends it.
    fn slot(index: usize, kind: &str, id: Value, place: Value, entrant: Value, score: Value) -> Value {
        json!({
            "slotIndex": index, "prereqId": id, "prereqType": kind, "prereqPlacement": place,
            "entrant": if entrant.is_null() { Value::Null } else { json!({"id": entrant}) },
            "standing": if score.is_null() { Value::Null } else { json!({"stats": {"score": {"value": score}}}) },
        })
    }

    #[test]
    fn sets_as_startgg_sends_them() {
        let n = Value::Null;
        // Three seeds: 1 has a bye, 2 beat 3 by a DQ, the final is to come. Ids as start.gg has
        // them: a set's a number, a slot's `prereqId` a string, slots in any order.
        let nodes: Vec<SetNode> = serde_json::from_value(json!([
            {"id": 103, "identifier": "C", "round": 2, "fullRoundText": "Grand Final", "state": 1, "winnerId": null,
             "displayScore": null, "wPlacement": 1, "lPlacement": 2,
             "slots": [slot(1, "set", json!("102"), json!(1), json!(7002), n.clone()), slot(0, "set", json!("101"), json!(1), json!(7001), n.clone())]},
            {"id": 101, "identifier": "A", "round": 1, "state": 3, "winnerId": 7001, "displayScore": null,
             "wPlacement": 2, "lPlacement": 3,
             "slots": [slot(0, "seed", json!("9001"), n.clone(), json!(7001), json!(0)), slot(1, "bye", n.clone(), n.clone(), n.clone(), n.clone())]},
            {"id": 102, "identifier": "B", "round": 1, "state": 3, "winnerId": 7002, "displayScore": "DQ",
             "wPlacement": 2, "lPlacement": 3,
             "slots": [slot(0, "seed", json!("9002"), n.clone(), json!(7002), json!(0)), slot(1, "seed", json!("9003"), n.clone(), json!(7003), json!(-1))]},
        ]))
        .unwrap();
        let seeds: Vec<SeedRow> = serde_json::from_value(json!([
            {"id": 9001, "seedNum": 1, "entrant": {"id": 7001, "name": "one", "participants": [{"gamerTag": "one", "user": {"id": 5}}]}},
            {"id": "9002", "seedNum": 2, "entrant": {"id": 7002, "name": "two", "participants": [{"gamerTag": "two", "user": null}]}},
            {"id": 9003, "seedNum": 3, "entrant": null},
        ]))
        .unwrap();
        assert!(nodes.iter().all(SetNode::started));
        let sets = platform_sets(&nodes, &seeds).unwrap();
        assert_eq!(sets[0].slots[0].feed, Feed::Set { set: "101".into(), place: 1 }, "slot 0 first");
        assert_eq!((sets[1].slots[0].feed.clone(), sets[1].slots[1].feed.clone()), (Feed::Seed(1), Feed::Nobody));
        assert_eq!((sets[2].forfeit, sets[2].winner, sets[2].slots[1].score), (true, Some(7002), Some(-1)));
        assert_eq!(sets[0].winner, None);
        let m = tournament::mirror(&sets).unwrap();
        assert_eq!((m.entrants, m.platform.clone()), (3, vec!["102".to_string(), "103".to_string()]));
        assert_eq!(m.results[0].map(|r| (r.winner, r.how)), Some((0, tournament::How::Forfeit)));
        // The final's length is its round's on start.gg; round 1 has none there, and a best of 1
        // is not a length a set here has.
        let rounds: Vec<Round> =
            serde_json::from_value(json!([{"number": 2, "bestOf": 5}, {"number": 1, "bestOf": 1}])).unwrap();
        assert_eq!(lengths(&m, &sets, &rounds), BTreeMap::from([(1, 5)]));
        // A seed the phase does not have, and a set with one slot, are not read.
        assert!(platform_sets(&nodes, &seeds[..1]).is_err());
        let preview: Vec<SetNode> =
            serde_json::from_value(json!([{"id": "preview_1_1_0", "round": 1, "slots": [slot(0, "bye", n.clone(), n.clone(), n.clone(), n.clone())]}])).unwrap();
        assert!(!preview[0].started() && platform_sets(&preview, &seeds).is_err());
    }

    #[test]
    fn the_one_bracket_of_an_event() {
        let event = |phases: Value| -> Event {
            serde_json::from_value(json!({
                "id": 1, "name": "Singles", "slug": "tournament/x/event/singles", "state": "CREATED", "type": 1,
                "numEntrants": 8, "teamRosterSize": null,
                "tournament": {"id": 2, "name": "X", "slug": "tournament/x", "admins": null}, "phases": phases,
            }))
            .unwrap()
        };
        let phase = |kind: &str, groups: u32| {
            json!({"id": 3, "name": "Bracket", "bracketType": kind, "state": "CREATED", "groupCount": groups, "numSeeds": 8,
                   "phaseGroups": {"nodes": (0..groups.min(2)).map(|g| json!({"id": 10 + g, "state": 1, "rounds": null})).collect::<Vec<_>>()}})
        };
        let one = event(json!([phase("DOUBLE_ELIMINATION", 1)]));
        assert_eq!((one.bracket().map(|(p, g)| (p.id, g.id)), one.players()), (Ok((3, 10)), 1));
        assert_eq!(event(json!([])).bracket().err(), Some("no bracket yet"));
        assert_eq!(event(json!([phase("DOUBLE_ELIMINATION", 4)])).bracket().err(), Some("several pools"));
        assert_eq!(event(json!([phase("ROUND_ROBIN", 1)])).bracket().err(), Some("not an elimination bracket"));
        let two = event(json!([phase("DOUBLE_ELIMINATION", 1), phase("DOUBLE_ELIMINATION", 1)]));
        assert_eq!(two.bracket().err(), Some("several phases"));
    }

    /// Against start.gg itself, reading only: `STARTGG_TOKEN_FILE=<file> cargo test -p accounts --lib
    /// startgg -- --ignored`. The finished Catfight #1 (48 entrants).
    #[tokio::test]
    #[ignore = "reads start.gg with a personal token"]
    async fn a_real_finished_event_is_read() {
        let token = std::fs::read_to_string(std::env::var("STARTGG_TOKEN_FILE").unwrap()).unwrap();
        let client = Client::new("https://api.start.gg/gql/alpha", token.trim());
        let event = client.event("tournament/catfight-1-brawl-online/event/project-singles").await.unwrap();
        assert_eq!((event.state.as_str(), event.kind, event.players()), ("COMPLETED", 1, 1));
        let (phase, group) = event.bracket().unwrap();
        let seeds = client.seeds(phase.id).await.unwrap();
        assert_eq!(seeds.len(), 48);
        assert!(seeds
            .iter()
            .all(|seed| seed.entrant.as_ref().is_some_and(|e| e.participants.as_ref().is_some_and(|p| p.len() == 1))));
        let nodes = client.sets(group.id).await.unwrap();
        assert_eq!(nodes.len(), 190);
        let sets = platform_sets(&nodes, &seeds).unwrap();
        let m = tournament::mirror(&sets).unwrap();
        assert_eq!((m.entrants, m.sets.len()), (48, 94));
        let rounds = group.rounds.clone().unwrap_or_default();
        let lengths = lengths(&m, &sets, &rounds);
        assert_eq!(lengths.len(), 94);
        let rules = tournament::Rules::default();
        let run = tournament::Run::mirror(&m, lengths, 0, rules).unwrap();
        assert!(run.bracket().is_complete());
        // The winner is seed 1's entrant, as on start.gg.
        let first = seeds.iter().find(|seed| seed.seed_num == 1).and_then(|seed| seed.entrant.as_ref()).map(|e| e.id);
        let final_set = m.sets.iter().find(|set| set.side == tournament::Side::GrandFinal).unwrap();
        let theirs = nodes.iter().find(|node| node.id == m.platform[final_set.id as usize]).unwrap();
        assert_eq!((run.bracket().champion(), theirs.winner_id), (Some(1), first));
        assert_eq!((run.best_of(final_set.id, rules), run.best_of(0, rules)), (Ok(5), Ok(3)));
        assert!(matches!(
            client.event("tournament/catfight-1-brawl-online/event/nothing").await,
            Err(ReadError::Missing("event"))
        ));
        let bad = Client::new("https://api.start.gg/gql/alpha", "not-a-token");
        assert!(matches!(bad.event("tournament/x/event/y").await, Err(ReadError::Token)));
    }
}
