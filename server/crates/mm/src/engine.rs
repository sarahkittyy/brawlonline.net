//! The matchmaking state machine, free of I/O so it can be unit-tested.
//!
//! The ENet loop ([`crate::server`]) feeds it [`Input`]s and carries out the
//! [`Output`]s it returns. Database reads happen outside: the engine asks for
//! an account with [`Output::FetchUser`] and gets [`Input::UserFetched`] back.
//!
//! Per connection the states are:
//!
//! ```text
//! Idle --create-ticket--> Validating --account ok--> Waiting --paired--> Done
//!   |                        |                          |
//!   |                        +--error/timeout--> Done   +--TTL--> Done (get-ticket-resp error)
//!   +--no ticket within idle_timeout--> Done
//!   +-- (client disconnect at any point removes the connection)
//! ```
//!
//! Abuse limits, all checked before the database is asked anything: at most
//! `max_conns_per_ip` connections per source address (IPv6: per /64), tickets per source
//! address (`ip_ticket_window`), and one account lookup in flight per connection. The
//! per-account limit (`ticket_interval`) is checked only after the play key is verified, so
//! nobody can use up someone else's limit by sending tickets with their uid.
//!
//! Every refusal is an explicit `error` the game shows: tickets are never
//! dropped silently.
//!
//! Three queues:
//! - **Direct**: two tickets that name each other's codes are paired.
//! - **Unranked**: a FIFO. The oldest waiting ticket is paired with a later ticket that is in its
//!   region (any region once either has waited `region_widen`), within the ping limit, within the
//!   Unranked rating band, not the opponent it just played (until the hold) and that it did not
//!   just fail to connect to; of those, the one whose pair needed the least waiting for its ping
//!   and its rating gap together (`Engine::unranked_wait`), then the lowest ping (ties: arrival
//!   order). The rating is the hidden Unranked one ([`common::unranked`], the Ranked rating until
//!   a player's first rated Unranked game) and the band works as Ranked's: `unranked_band`
//!   points, widened by `unranked_band_step` for every `unranked_band_interval` the
//!   longer-waiting of the two has waited (±150, +50 every 15 s; 2026-10-31: no hard limit in
//!   Unranked, only a longer wait the bigger the gap), and gone
//!   once that one has waited `unranked_band_max_wait` (30 s; 45 s from 2026-11-03, after the
//!   top-rated players' median wait went from 12 s to 104 s; shortened again 2026-11-04, as
//!   Unranked and 2v2 need not be strict about rating). Slippi's
//!   tickets carry no region field, so the region comes from the ticket's source address
//!   ([`crate::region`]); with no region table there is one bucket.
//! - **Ranked**: like Unranked, but the oldest ticket takes the closest-rated opponent whose
//!   rating is within the rating band: `ranked_band` points, widened by `ranked_band_step` for
//!   every `ranked_band_interval` the longer-waiting of the two has waited (±150, +50 every 10 s,
//!   with no cap; design 2.3's +50 every 15 s until 2026-11-05, the ping band unchanged). The
//!   ratings are the accounts' Elo ([`common::ranked`]).
//!
//! - **2v2** (`docs/design/2v2.md`, 2026-11-02): four players on two teams. A ticket may name the
//!   player's 2v2 party (a room of kind `twos`, [`crate::rooms`]); a party's players search as one
//!   unit once all of its tickets are in, and stay on one team. The oldest unit takes the units
//!   that make four with it (two pairs, a pair and two players, or four players) whose every pair
//!   from different units is within the ping limit (Unranked's) and has not just failed to
//!   connect, and whose most even split into two teams (by the hidden 2v2 rating,
//!   [`common::twos`], a pair counting [`common::twos::PAIR_BONUS`] above its average) is within
//!   Unranked's rating band, any gap once the longest-waiting has waited `twos_band_max_wait`
//!   (15 s, 2026-11-04); of those, the group that needed the least waiting for its highest
//!   ping and its teams' gap together, as Unranked's pairs. The match lists the team splits it
//!   may play, the most even first: the session shuffles the teams every game. A search that
//!   starts again by itself after its group broke up (`search.requeue`) goes first.
//!
//! The queues hold back a pair whose estimated ping ([`crate::geo`]: GeoIP distance) is above the
//! ping limit, `ping_limit` ms widened by `ping_limit_step` for every `ping_limit_interval` the
//! shorter-waiting of the two has waited, up to `ping_limit_max` however long either waits, or
//! `ranked_ping_limit_max` in Ranked (100 ms, +20 every 20 s, 200 at most in Unranked and 150 in
//! Ranked: a 140 ms pair waits until both have searched 40 s, a 150 ms one 60 s and a 200 ms
//! Unranked one 100 s, for someone closer, and a pair above the cap is never made, but for Ranked's
//! "best they'll get" ([`Engine::best_they_will_get`], 2026-12-10: a player who has searched 30 s
//! and is unlikely to see anyone closer in the next minute takes an opponent up to 200 ms); 2026-10-29,
//! after a 182 ms Ranked set between Alberta and Tokyo: Ranked's cap lowered to 150 and widened
//! more slowly, Unranked's kept higher; +20 every 10 s and 200 for both from
//! 2026-10-27). The shorter wait, so
//! a new search does not take a far opponent at once just because that one has searched a while
//! (2026-10-21). Players set no limit of their own (an older build's `pingLimit` is ignored). A
//! pair without an estimate (an address the database does not place, or no database) is never
//! held back. Two
//! players who just played each other (each one's last Unranked or Ranked opponent, within
//! `rematch_memory`) are held back the same way until both have waited `rematch_hold` (60 s), so
//! anyone else searching meanwhile is paired first, and one who searches a minute after the other
//! still waits a minute (2026-11-09; the longer-waiting's 60 s until then). Two whose last two or more matches were
//! with each other wait until both have waited `rematch_repeat_hold` (5 min) instead (bug report
//! #273: one player was paired with the same opponent for three Ranked sets in a row, each after
//! the 60 s, as nobody else searched in that minute; a week of prod Ranked searches replayed with
//! 5 min for a third match in a row: third-or-later matches 46 -> 17 a week, median and p90 waits
//! unchanged, p99 301 -> 313 s). A match whose P2P connect failed (a search
//! again within `FAILED_REQUEUE` of it) was never played, so it makes nobody a last opponent: each
//! of the two goes back to the one before (prod 2026-11-09, one of two who had just played failed to connect to someone
//! else and was paired with the first again 30 s later). A match one of whose players searched again
//! within `UNPLAYED_SET` (60 s) of it was quit at the start: it holds those two back but does not end
//! a run with the opponent before (prod 2026-12-17: a third player's 12 s quit let the same two meet
//! twice more after a minute each). A restart (every deploy) keeps the last opponents: they are
//! read back with the recent matches ([`Input::MatchesRestored`]). Two Ranked players
//! whose set ended in its ping check (bug report #226: the real round trip was one the game's
//! match quality aborts a game for, and either chose not to play it) are not paired again for
//! `ranked_avoid` (3 h): each game's next search names the other (`search.avoid`, `after`), which
//! counts only when it is that player's last opponent.
//!
//! Rooms (`crate::rooms`, `docs/rooms-protocol.md`) live on **online connections**: a game that
//! is running and logged in keeps one connection open (`hello`, then `room-*` requests), which is
//! also what the online count counts. A room's game starts with ordinary tickets in mode 3 (Teams)
//! naming the room code; every member gets one `get-ticket-resp` listing all of them.
//!
//! Chat (`crate::chat`, `docs/chat-protocol.md`) rides on the online connections too: a `hello`
//! with an identity key (`chatKey`) can chat. A room's players are a chat group, kept in step with
//! the room after every input; a Direct, Unranked or Ranked match makes a group of its players
//! that are online, which a player leaves with a new ticket, a room, `chat-leave` or by
//! disconnecting. mm relays boxes it cannot open; reports go to the database
//! ([`Output::ChatReport`]), as do the identity keys ([`Output::RecordChatKey`]).
//!
//! The queues share the failed-connect rule: Slippi's 1v1 client requeues with a new ticket when
//! its 8 s P2P window fails, so a pair matched again within `requeue_window` is taken to have
//! failed when one of them searched again within `FAILED_REQUEUE` (12 s) of that match (a later
//! search means the two connected and played: Unranked and Ranked hold them back as a rematch).
//! Direct holds such a pair back (P2P window + `repair_backoff` × failures) and errors
//! after `max_connect_failures`; Unranked and Ranked pair each of them with someone else when they
//! can, re-pair them only after the same backoff, and after `max_connect_failures` stop pairing
//! them with each other (they keep searching) for `unconnectable_hold` (30 min). Bug report #310:
//! that used to last only until the window had passed (60 s after the last match), so two players
//! whose networks cannot reach each other were paired three times a minute, minute after minute
//! (UWU#684 and RASH#34: 12 failed matches in 6 minutes). Prod 2026-11-10..17: 165 matches of a
//! pair within 30 min of its third failed connect in a row, 162 of them failed again. In these two
//! queues a failed connect counts for as long, not only within `requeue_window`: a pair the rating
//! band lets meet after 100 s only never got to three (bug report #1148).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use common::chat::ChatRequest;
use common::codes::{decode_search_code, ConnectCode};
use common::cooldown;
use common::db::{MmUser, NetEventKind, QueueSearchRecord, SpeedCheckRecord, SpeedReportRecord};
use common::net::{ip_key, sanitize_lan_addr, to_v4};
use common::playkey::PlayKeySecret;
use common::proto::{
    clamp_error, parse_client_message, ClientMessage, CreateTicket, CreateTicketResp, GetTicketResp, Mode, PlayIn,
    Player, Rank, GET_TICKET_RESP,
};
use common::ratelimit::{RateLimiter, Window};
use common::rules::{all_know, NO_MAX_AURA_RELEASE, RANKED_BANS_RELEASE};
use common::rooms::{
    decode_room_search_code, HelloResp, MmStatus, QueueCounts, QueueMatch, QueueMatchPlayer, QueuePlayer,
    QueueSearcher, RoomError, RoomRequest,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::chat::{chat_error, Candidate, ChatBook, ChatConfig, ChatReportRecord, GroupKind};
use crate::geo::{estimate_rtt_ms, GeoDb, Loc};
use crate::live::{LiveBook, LiveConfig, LiveStore, RestoredMatch};
use crate::messages as msg;
use crate::mod_rooms::{ModRoomBook, ModRoomsConfig};
use crate::region::RegionMap;
use crate::rooms::{MemberInfo, RoomBook, RoomsConfig};
use crate::games::Games;
use crate::ruleset::Rulesets;
use crate::versions::FeedVersions;

/// How often the update feed (`update_feed_dir`) is read again.
const FEED_REFRESH: Duration = Duration::from_secs(10);
/// How often the GeoIP database file is checked for a new one.
const GEOIP_REFRESH: Duration = Duration::from_secs(600);

pub type ConnId = u64;

/// Largest client packet we accept. A real `create-ticket` is about 400 bytes.
pub const MAX_PACKET: usize = 8 * 1024;

/// Slippi's P2P connect window: 8 s, after which a 1v1 client requeues
/// with a new ticket (`SlippiNetplay.cpp:778-779`, `SlippiMatchmaking.cpp:891-898`).
pub const P2P_CONNECT_WINDOW: Duration = Duration::from_secs(8);

/// A pair matched again within `requeue_window` failed its P2P connect only if one of the two
/// searched again within this long of that match. Prod's failed connects requeue 8.0-8.8 s after
/// "matched"; a pair whose tickets both came later connected and played (a quick quit, a short
/// game), so the rematch hold applies to it, not the re-pair backoff (board card 229).
pub const FAILED_REQUEUE: Duration = Duration::from_secs(12);

/// A match one of whose two players searched again within this long of it was over before a game
/// could be played (one quit at the start or in the ping check): it does not end a run of matches
/// in a row with the opponent before (prod 2026-12-17, board card: a third player quit 12 s into a
/// set and searched again 22 s after it, so two who had played twice in a row met a third and a
/// fourth time after a minute's hold each, not five).
pub const UNPLAYED_SET: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// A waiting ticket gets an explicit error after this long (design: 10 min).
    pub ticket_ttl: Duration,
    /// How long an account lookup may take before the ticket is refused. The
    /// client gives up on `create-ticket-resp` after 5 s.
    pub auth_timeout: Duration,
    /// Tickets per uid: at most 1 per this interval (design 3: 1 per 2 s). Checked once the
    /// play key is verified.
    pub ticket_interval: Duration,
    /// Tickets per source address (IPv6: per /64), checked before the account lookup.
    pub ip_ticket_window: Window,
    /// Connections per source address (IPv6: per /64). Further connections are refused at once.
    pub max_conns_per_ip: usize,
    /// A connection that has sent no ticket this long after connecting is closed. The game sends
    /// its ticket right after the ENet handshake.
    pub idle_timeout: Duration,
    /// A pair that is matched again within this window of its last match is
    /// assumed to have failed the P2P connect.
    pub requeue_window: Duration,
    /// Extra delay before re-pairing, per consecutive failure.
    pub repair_backoff: Duration,
    /// After this many consecutive failed connects (counting the first match),
    /// stop re-pairing and tell both players.
    pub max_connect_failures: u32,
    /// Refuse tickets from clients older than this (`appVersion`), if set.
    pub min_app_version: Option<String>,
    /// Sent with version errors so the client can show the update option.
    pub latest_version: Option<String>,
    /// The launcher's update feed folder (`versions`): a game older than its platform's newest
    /// published build is refused (`hello`, tickets, a room's ready), read again every
    /// [`FEED_REFRESH`].
    pub update_feed_dir: Option<PathBuf>,
    /// EmissaryRecomp's latest release on GitHub (`versions::EMISSARY_RELEASE_URL`), read with
    /// `update_feed_dir` only: the recomp feed of the platforms without a `latest-emissary*.yml`
    /// ([`Engine::set_emissary_release`]). None: recomps are held to the Dolphin feeds.
    pub emissary_release_url: Option<String>,
    /// The releases on GitHub of `versions::APPS` (the Android app, the PlayStation 3 port), by
    /// platform, read with `update_feed_dir` only ([`Engine::set_app_release`]). An app not here:
    /// its games are held to the Dolphin feeds.
    pub app_releases_urls: BTreeMap<&'static str, String>,
    /// Where the accounts service answers mm (`MM_ACCOUNTS_URL`), for a console's `account-call`s.
    pub accounts_url: String,
    pub rulesets: Rulesets,
    /// The builds of the game that may play, each with its modes and stage lists.
    pub games: Games,
    /// Play a newer table published in the database (`pp-admin games publish`, read by `crate::server`) in place of
    /// `games`. Off with `MM_GAMES_FILE`: that file is the table.
    pub published_games: bool,
    /// How often they are read (`common::db::GAMES_TABLE_POLL`).
    pub published_games_poll: Duration,
    /// Region of a ticket's source address (Unranked buckets).
    pub regions: RegionMap,
    /// An Unranked or Ranked ticket that has waited this long takes an opponent from any region.
    pub region_widen: Duration,
    /// Ranked: the largest rating difference of a pair at first ...
    pub ranked_band: f64,
    /// ... widened by this much ...
    pub ranked_band_step: f64,
    /// ... for every this long the longer-waiting player has waited.
    pub ranked_band_interval: Duration,
    /// Unranked: the same for the players' hidden Unranked ratings ([`common::unranked`]).
    pub unranked_band: f64,
    pub unranked_band_step: f64,
    pub unranked_band_interval: Duration,
    /// Unranked: once the longer-waiting player has waited this long, any rating gap is allowed.
    pub unranked_band_max_wait: Duration,
    /// 2v2 (Unranked's band): once the longest-waiting player has waited this long, any gap
    /// between the teams is allowed.
    pub twos_band_max_wait: Duration,
    /// Where an address is, for the ping estimate of a pair (`MM_GEOIP_FILE`).
    pub geoip: GeoDb,
    /// Unranked and Ranked: the highest estimated ping (ms) of a pair at first ...
    pub ping_limit: f64,
    /// ... raised by this much ...
    pub ping_limit_step: f64,
    /// ... for every this long the shorter-waiting player has waited ...
    pub ping_limit_interval: Duration,
    /// ... up to this in Unranked, however long either has waited ...
    pub ping_limit_max: f64,
    /// ... and this in Ranked.
    pub ranked_ping_limit_max: f64,
    /// Ranked, "the best they'll get" ([`Engine::best_they_will_get`]): a player who has searched this
    /// long may take an opponent above the ping limit, whatever that one's wait ...
    pub ranked_boost_wait: Duration,
    /// ... at up to this ping (at or under `ranked_ping_limit_max`: off) ...
    pub ranked_boost_max: f64,
    /// ... when fewer than this many searchers closer than that opponent are expected ...
    pub ranked_boost_closer: f64,
    /// ... in the next this long, at the rate of the game's Ranked searches of the last
    /// [`BOOST_HISTORY`].
    pub ranked_boost_lookahead: Duration,
    /// Two players who just played each other are paired again only once both have waited this
    /// long ...
    pub rematch_hold: Duration,
    /// ... or this long if their last two or more matches were with each other (no hold at all if
    /// `rematch_hold` is zero) ...
    pub rematch_repeat_hold: Duration,
    /// ... if their match was made within this long.
    pub rematch_memory: Duration,
    /// Rooms: timeouts and limits. Their stages, items and rules are Direct's ruleset.
    pub rooms: RoomsConfig,
    /// Brawl Mods rooms (`mod_rooms.rs`).
    pub mod_rooms: ModRoomsConfig,
    /// `hello`s per account (a game opens its online connection once per start or reconnect).
    pub hello_window: Window,
    /// Chat: rate limits.
    pub chat: ChatConfig,
    /// Spectating: the kill switch and the upload limits.
    pub live: LiveConfig,
    /// A game that sends `game-alive` and sent none for this long stopped running (frozen, or its
    /// emulation paused) while its online connection stayed up: its recent Ranked sets record it
    /// (`ranked_presence.stalled_since`), so an "opponent left" about it counts (bug report #105).
    pub game_stall: Duration,
    /// 2v2: two players one of whose connect to the other failed are grouped again only after this
    /// long (`search.avoid`).
    pub twos_avoid: Duration,
    /// Ranked: two players whose set ended in its ping check (`search.avoid`) are paired again only
    /// after this long.
    pub ranked_avoid: Duration,
    /// Unranked and Ranked: two players whose connect failed `max_connect_failures` times in a row
    /// are paired again only after this long (bug report #310).
    pub unconnectable_hold: Duration,
}

/// Where accounts listens in production (`server/deploy/sarahvps2/accounts.env.example`), beside mm's
/// own status port. Everything else (staging, the harness, the e2e tests) says `MM_ACCOUNTS_URL`.
pub const ACCOUNTS_URL: &str = "http://127.0.0.1:43180";

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            ticket_ttl: Duration::from_secs(600),
            auth_timeout: Duration::from_secs(4),
            ticket_interval: Duration::from_secs(2),
            ip_ticket_window: Window::new(30, Duration::from_secs(10)),
            max_conns_per_ip: 8,
            idle_timeout: Duration::from_secs(10),
            requeue_window: Duration::from_secs(60),
            repair_backoff: Duration::from_secs(5),
            max_connect_failures: 3,
            min_app_version: None,
            latest_version: None,
            update_feed_dir: None,
            emissary_release_url: None,
            app_releases_urls: BTreeMap::new(),
            accounts_url: ACCOUNTS_URL.into(),
            rulesets: Rulesets::default(),
            games: Games::default(),
            published_games: true,
            published_games_poll: common::db::GAMES_TABLE_POLL,
            regions: RegionMap::default(),
            region_widen: Duration::from_secs(30),
            ranked_band: 150.0,
            ranked_band_step: 50.0,
            ranked_band_interval: Duration::from_secs(10),
            unranked_band: 150.0,
            unranked_band_step: 50.0,
            unranked_band_interval: Duration::from_secs(15),
            unranked_band_max_wait: Duration::from_secs(30),
            twos_band_max_wait: Duration::from_secs(15),
            geoip: GeoDb::default(),
            ping_limit: 100.0,
            ping_limit_step: 20.0,
            ping_limit_interval: Duration::from_secs(20),
            ping_limit_max: 200.0,
            ranked_ping_limit_max: 150.0,
            ranked_boost_wait: Duration::from_secs(30),
            ranked_boost_max: 200.0,
            ranked_boost_closer: 0.5,
            ranked_boost_lookahead: Duration::from_secs(60),
            rematch_hold: Duration::from_secs(60),
            rematch_repeat_hold: Duration::from_secs(300),
            rematch_memory: Duration::from_secs(30 * 60),
            rooms: RoomsConfig::default(),
            mod_rooms: ModRoomsConfig::default(),
            hello_window: Window::new(10, Duration::from_secs(60)),
            chat: ChatConfig::default(),
            live: LiveConfig::default(),
            game_stall: Duration::from_secs(30),
            twos_avoid: Duration::from_secs(600),
            ranked_avoid: Duration::from_secs(3 * 3600),
            unconnectable_hold: Duration::from_secs(30 * 60),
        }
    }
}

/// A room's ruleset lookup ([`Output::FetchRuleset`]): who asked, for which room, and what.
#[derive(Debug, Clone, PartialEq)]
pub struct RulesetFetch {
    pub conn: ConnId,
    pub uid: Uuid,
    pub room: String,
    /// The code; `None`: the account's remembered ruleset.
    pub code: Option<String>,
    /// The room request it answers (`room-create`, `room-ruleset`), for its errors.
    pub op: &'static str,
    /// Make the code the account's remembered ruleset (a host's in-game choice).
    pub remember: bool,
    /// The build of the game the room plays ([`common::rules::Ruleset::game`]: empty for P+): a
    /// ruleset of another build is not remembered, and a remembered one of another is not the
    /// room's.
    pub game: String,
}

/// Result of the account lookup the engine asked for.
#[derive(Debug, Clone)]
pub enum FetchResult {
    Found(MmUser),
    NotFound,
    Error(String),
}

#[derive(Debug)]
pub enum Input {
    Connected {
        conn: ConnId,
        addr: SocketAddr,
    },
    Packet {
        conn: ConnId,
        data: Vec<u8>,
    },
    Disconnected {
        conn: ConnId,
    },
    /// A packet on the spectate data channel (`common::spectate::DATA_CHANNEL`).
    Data {
        conn: ConnId,
        data: Vec<u8>,
    },
    UserFetched {
        conn: ConnId,
        seq: u64,
        result: FetchResult,
    },
    /// What came of [`Output::WiiSignin`].
    WiiSignin {
        conn: ConnId,
        step: crate::wii_signin::Step,
    },
    /// What came of [`Output::AccountCall`].
    AccountAnswer(crate::account_calls::Answer),
    /// EmissaryRecomp's latest release, read again (`emissary_release_url`; only when it changed):
    /// [`Engine::set_emissary_release`], and a new version is told to the running recomps older
    /// than it (`emissary-update`).
    EmissaryRelease(crate::versions::EmissaryRelease),
    /// The Brawl Online release of an app's newest release, by its platform (`app_releases_urls`).
    AppRelease(&'static str, String),
    /// accounts: a launcher invite to the P+ room `code` was accepted by `uid`, who may now join it
    /// while it is invite only ([`RoomBook::allow_invited`], `docs/design/rooms.md` §1.5).
    RoomInviteAccepted {
        code: String,
        uid: Uuid,
    },
    /// The answer to [`Output::FetchRuleset`].
    RulesetFetched(RulesetFetch, Result<Option<(String, common::rules::Ruleset)>, String>),
    /// The rooms accounts wants kept for tournaments' sets (`PUT /tournament-rooms`), all of them.
    TournamentRooms(Vec<common::rooms::TournamentRoomSpec>),
    /// The Other Games rooms tournaments' sets may be played in (`PUT /tournament-mod-rooms`).
    TournamentModRooms(Vec<common::rooms::TournamentModRoomSpec>),
    /// The answer to [`Output::FetchRulesetList`].
    RulesetListFetched {
        conn: ConnId,
        result: Result<Vec<common::rooms::RulesetEntry>, String>,
    },
    /// Accounts whose row changed in the database (`common::db::changed_users`): a ban ends
    /// everything the account has on mm, a rename and a mute apply to its connections at once.
    AccountsChanged(Vec<MmUser>),
    /// Pairs of launcher searches accounts made (`migrations/0057_search_pairs.sql`,
    /// docs/design/every-game.md): each is the two players' reserved pair for a while.
    SearchPairs(Vec<common::db::SearchPair>),
    /// A games table to play from now on (a table published with `pp-admin games publish`, read by
    /// `crate::server`): new hellos, tickets and rooms take it; what is under way keeps its game.
    GamesTable(Box<Games>),
    /// The matches made in the last `LiveConfig::match_ttl`, read back from the database once
    /// when mm starts (`common::db::recent_matches`): the sets under way go on being streamed.
    MatchesRestored(Vec<common::db::RecentMatch>),
    /// Each connection's round trip as ENet has it (ms), every [`RTT_EVERY`]: a lag on a Ranked
    /// player's own connection is recorded ([`Output::RankedNetEvent`]).
    Rtt(Vec<(ConnId, u32)>),
    /// An IPv6 probe (`common::probe6`) came from `addr` with `token` (the server loop checked
    /// it): the game's IPv6 address, for the match its ticket gets or its Brawl Mods room.
    Ipv6Probe {
        token: String,
        addr: SocketAddrV6,
    },
    Tick,
}

/// How long an IPv6 probe's address is kept: a ticket waits at most `ticket_ttl` (600 s by
/// default) for its match, and a Brawl Mods session probes again every 15 s.
/// The most games one search of several games plays besides its own (`search.games`).
const MAX_SEARCH_GAMES: usize = 8;

const IPV6_SEEN_TTL: Duration = Duration::from_secs(900);
/// At most this many tokens at once (a probe for a new one is dropped while it is full).
const IPV6_SEEN_MAX: usize = 50_000;

/// How often the server loop sends [`Input::Rtt`].
pub const RTT_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub struct MatchRecord {
    pub match_id: String,
    pub mode: Mode,
    pub players: Vec<Uuid>,
    pub host: Uuid,
    pub stages: Vec<u16>,
    /// The players' region, or `a+b` when they differ.
    pub region: String,
    /// A room's game: the room, each player's slot and team.
    pub room: Option<common::db::MatchRoom>,
    /// The build of the game it is played on (`crate::games`): empty for P+.
    pub game: String,
    /// Its Ranked ladder (`Games::ladder`, `mm_matches.ladder`): the game's, or an older release's
    /// that a new release carries on; empty for P+.
    pub ladder: String,
    /// 2v2: each player's pair (`mm_matches.pairs`), in `players` order: 0 searched alone, else the
    /// same number for two who queued together. Zeros in every other mode.
    pub pairs: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Send this JSON reliably on channel 0.
    Send {
        conn: ConnId,
        json: String,
    },
    /// Send these bytes reliably on `channel` (a room's game to its watchers:
    /// `common::spectate::WATCH_CHANNEL`).
    SendData {
        conn: ConnId,
        channel: u8,
        data: Vec<u8>,
    },
    /// Disconnect after queued packets are delivered.
    Disconnect {
        conn: ConnId,
    },
    /// Disconnect after queued packets are delivered, without the grace period: a connection the
    /// engine refused as soon as it connected (it does not track it).
    Close {
        conn: ConnId,
    },
    FetchUser {
        conn: ConnId,
        seq: u64,
        uid: Uuid,
    },
    /// Get this connection's Wii a sign-in code and wait for its approval ([`crate::wii_signin::run`]); comes back as
    /// [`Input::WiiSignin`]s, until the connection is gone.
    WiiSignin {
        conn: ConnId,
    },
    /// Ask accounts for a console ([`crate::account_calls::run`]); comes back as [`Input::AccountAnswer`].
    AccountCall(Box<crate::account_calls::Job>),
    RecordMatch(Box<MatchRecord>),
    /// Look a ruleset up (a code, or the account's remembered one) for a room; comes back as
    /// [`Input::RulesetFetched`].
    FetchRuleset(RulesetFetch),
    /// A player's rulesets to offer (recent, then their own published); comes back as
    /// [`Input::RulesetListFetched`]. Only those the room's build plays: of `game`
    /// ([`common::rules::Ruleset::game`], empty for P+) and with no stage outside its stage select
    /// `stages` (empty: any).
    FetchRulesetList {
        conn: ConnId,
        uid: Uuid,
        game: String,
        stages: Vec<u16>,
    },
    /// An account's online connection carries this chat identity key (`chat_identity_keys`).
    RecordChatKey {
        uid: Uuid,
        key: [u8; 32],
    },
    /// A `chat-report`: check its signatures and store it (`chat_reports`).
    ChatReport(ChatReportRecord),
    /// A room game was played with this published ruleset (`ruleset_plays`).
    RulesetPlayed {
        code: String,
    },
    /// Whether a Ranked set's player's game is connected to mm (`ranked_presence`), and since when
    /// it stopped running if it did (`stalled_since`): the newest `at` wins.
    RankedPresence {
        match_id: String,
        uid: Uuid,
        online: bool,
        stalled_since: Option<DateTime<Utc>>,
        at: DateTime<Utc>,
    },
    /// Trouble on a Ranked set's player's own connection to mm (`ranked_net_events`): a silence
    /// (their game's `game-alive`s came late or stopped) or a lag (their round trip jumped), from
    /// `from` to `to`. `peak_ms`/`base_ms`: a lag's highest and usual round trips.
    RankedNetEvent {
        match_id: String,
        uid: Uuid,
        kind: common::db::NetEventKind,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        peak_ms: Option<u32>,
        base_ms: Option<u32>,
    },
    /// How a Ranked set's game ended as one player's own game said it (`ranked_game_results`).
    RankedGameResult {
        match_id: String,
        game_index: u32,
        uid: Uuid,
        winner: Option<Uuid>,
        end_method: String,
    },
    /// A player's game's word on its speed over a game (`speed_reports`, `common::speed`).
    SpeedReport(Box<SpeedReportRecord>),
    /// A waiting-room speed check (`speed_checks`).
    SpeedCheck(Box<SpeedCheckRecord>),
    /// An Unranked, Ranked or 2v2 ticket ended, matched or given up (`queue_searches`).
    QueueSearch(QueueSearchRecord),
}

/// `speed-check`s an account may send: 3 a minute, 60 an hour.
const SPEED_CHECK_WINDOWS: [Window; 2] =
    [Window::new(3, Duration::from_secs(60)), Window::new(60, Duration::from_secs(3600))];

/// `account-call`s an account may send: a Ranked set's end asks for its result every 2 s, beside its reports.
const ACCOUNT_CALL_WINDOWS: [Window; 1] = [Window::new(90, Duration::from_secs(60))];

#[derive(Debug, Clone)]
struct Pending {
    seq: u64,
    since: Instant,
    play_key: String,
    mode: Mode,
    /// Direct: the code typed in-game. Unranked: none (Slippi sends `[]`).
    target: Option<ConnectCode>,
    lan: String,
    /// A `hello` (opens an online connection) rather than a ticket.
    hello: bool,
    /// A room game ticket (mode 3): the room code.
    room: Option<String>,
    client: ClientBuild,
    /// `hello`: the chat identity key, if it sent a valid one.
    chat_key: Option<[u8; 32]>,
    /// `hello`: the game sends `game-alive` while its emulation runs.
    game_alive: bool,
    /// `hello`: the game plays a 2v2 party's pair room (`common::rooms::Hello::pair_room`).
    pair_room: bool,
    /// A 2v2 ticket's own fields.
    twos: Option<TwosSearch>,
    /// A Ranked ticket after a set that ended in its ping check: that opponent and that match.
    ranked_avoid: Option<(Uuid, Option<String>)>,
    /// The ticket's `ipv6Token` (`common::probe6`), if valid.
    ipv6_token: Option<String>,
    /// Unranked / Ranked: the other games the search plays (`search.games`), each as (mm's id, the
    /// key the ticket named it by).
    also: Vec<(String, String)>,
}

/// What a 2v2 ticket says besides its mode (`search.connectCode`, `requeue`, `avoid`, `after`).
#[derive(Debug, Clone, Default)]
struct TwosSearch {
    /// The player's 2v2 party (its code), if they are in one.
    party: Option<String>,
    /// The search started again by itself after its group broke up: it goes first.
    requeue: bool,
    /// Players this game's last match could not connect to, and that match.
    avoid: Vec<Uuid>,
    after: Option<String>,
}

/// The build a game says it is (`appVersion`, `platform`, `engine`, `engineVersion`, `netcode`),
/// and the build of the game it runs (`game`, resolved in [`crate::games`]: its id there, empty
/// for P+).
#[derive(Debug, Clone, Default)]
struct ClientBuild {
    app_version: String,
    platform: String,
    /// [`common::client_engine::name`]: `dolphin` (also from builds before the field), `emissary`.
    engine: String,
    engine_version: String,
    /// [`common::client_engine::netcode`]: only games of the same one can play each other (bug
    /// report #406: a recomp of the old netcode was paired with a Dolphin of the new while its
    /// release was still building, and every game ended at the barrier, "match setup differs").
    netcode: u32,
    game: String,
}

impl ClientBuild {
    fn new(app_version: String, platform: String, engine: &str, engine_version: &str, netcode: Option<u32>) -> Self {
        ClientBuild {
            platform,
            engine: common::client_engine::name(engine),
            engine_version: common::client_engine::version(engine_version),
            netcode: common::client_engine::netcode(netcode, parse_version(&app_version)),
            app_version,
            game: String::new(),
        }
    }

    /// A real Wii (`docs/wii.md`): the other players' launchers show it beside the name.
    fn wii(&self) -> bool {
        self.platform == crate::versions::WII
    }

    /// `dolphin`, `emissary 0.7.0`: for log lines.
    fn engine_label(&self) -> String {
        common::client_engine::label(&self.engine, &self.engine_version)
    }
}

#[derive(Debug, Clone)]
struct Waiting {
    since: Instant,
    /// `since` on the wall clock (the launcher's queue box, `MmStatus::searching`).
    started: DateTime<Utc>,
    user: MmUser,
    code: String,
    mode: Mode,
    /// Direct only; empty for Unranked.
    target: String,
    lan: String,
    region: String,
    /// Where the ticket's address is (GeoIP), for the ping estimate.
    loc: Option<Loc>,
    /// The ticket's build (its engine for the match lines).
    client: ClientBuild,
    /// 2v2: the player's party (its code); its players search as one unit.
    party: Option<String>,
    /// 2v2: the search started again by itself after its group broke up (`queue_searches`).
    requeue: bool,
    /// The game's IPv6 probe token, and the address it came from if it came by the ticket.
    ipv6_token: Option<String>,
    addr6: Option<SocketAddrV6>,
    /// The build of the game ([`ClientBuild::game`]): only tickets of one build are paired.
    game: String,
    /// Its Ranked ladder ([`crate::games::Games::ladder`]): the key of the player's rating of it.
    ladder: String,
    /// A search of several games (`docs/design/game-switch.md` §4.2): the other games it plays,
    /// each as (mm's id, the key the ticket named it by); `game` is the one it runs.
    also: Vec<(String, String)>,
}

/// An online connection: a running, logged-in game (rooms, the online count).
#[derive(Debug, Clone)]
struct Online {
    user: MmUser,
    code: String,
    /// Checked again on a room's ready: a game left running across a release is refused then.
    client: ClientBuild,
    /// The chat identity key of the `hello`; without one the connection can't chat.
    chat_key: Option<[u8; 32]>,
    /// A game that sends `game-alive` (its `hello` said so): when the last one came (from the
    /// `hello` until the first), on both clocks. `None`: an older build, never taken as frozen.
    alive: Option<(Instant, DateTime<Utc>)>,
    /// No `game-alive` for [`EngineConfig::game_stall`]: the game stopped running while its
    /// connection stayed up (frozen, or its emulation paused). Recorded for its recent Ranked sets.
    stalled: bool,
    /// The game plays a Ranked set (its `game-alive`s say `ranked`, every
    /// [`common::proto::GAME_ALIVE_RANKED_EVERY`]): the last one, on both clocks. A late one is a
    /// silence on this player's own connection ([`SILENCE_MIN`]).
    ranked_beat: Option<(Instant, DateTime<Utc>)>,
    /// The round trips of this connection ([`Input::Rtt`]).
    rtt: RttWatch,
    /// The game plays a 2v2 party's pair room (its `hello` said so).
    pair_room: bool,
    /// When the connection came online (a game booted for a held pair is on its way from then, [`HOLD_ARRIVAL`]).
    since: Instant,
}

// Whose end a Ranked set's trouble was on (2026-10-29: a player losing a set must not get it
// voided by slowing their game down or pulling the cable, and only when it is certainly their
// fault): mm is a third party to the players' link, so trouble on only one player's
// connection to mm is that player's own (`common::ranked::NetTrouble`, `ranked_net_events`).
//
// - A silence: a Ranked game's `game-alive` came SILENCE_MIN or more after it was due (its network
//   went, or the game stopped running), from when it was due until it came; written in
//   SILENCE_FLUSH pieces while it lasts, and at a close that ends one (a timeout).
// - A lag: the connection's round trip LAG_RISE_MS or more above its usual one (the lowest lately:
//   it follows a higher one over minutes) for LAG_MIN or more, until it falls back under
//   LAG_END_MS above it. A lag tool on one's own connection shows here too.

pub const SILENCE_MIN: Duration = Duration::from_millis(600);
pub const SILENCE_FLUSH: Duration = Duration::from_secs(5);
pub const LAG_RISE_MS: u32 = 100;
pub const LAG_END_MS: u32 = 50;
pub const LAG_MIN: Duration = Duration::from_secs(1);
/// The usual round trip follows a higher one by 1/[`RTT_BASE_FOLLOW`] of the difference per sample
/// (a time constant of about 5 minutes at [`RTT_EVERY`]); a lower one is taken at once.
const RTT_BASE_FOLLOW: u32 = 600;

#[derive(Debug, Clone, Default)]
struct RttWatch {
    /// The usual round trip (ms), once there is a sample.
    base: Option<u32>,
    /// A lag under way: since when (both clocks), its peak and the usual round trip at its start.
    lag: Option<(Instant, DateTime<Utc>, u32, u32)>,
}

impl RttWatch {
    /// A sample; returns a lag that ended with it (`in_set`: the game is in a Ranked set, else a
    /// lag ends now).
    fn sample(&mut self, now: Instant, wall: DateTime<Utc>, rtt: u32, in_set: bool) -> Option<Lag> {
        let base = match self.base {
            Some(b) if rtt < b => rtt,
            Some(b) => b + (rtt - b) / RTT_BASE_FOLLOW,
            None => rtt,
        };
        self.base = Some(base);
        match &mut self.lag {
            None if in_set && rtt >= base + LAG_RISE_MS => {
                self.lag = Some((now, wall, rtt, base));
                None
            }
            Some((_, _, peak, base_then)) if in_set && rtt >= *base_then + LAG_END_MS => {
                *peak = (*peak).max(rtt);
                None
            }
            Some(_) => self.end(now),
            None => None,
        }
    }

    /// Ends a lag under way; returns it if it lasted [`LAG_MIN`] (timed on the monotonic clock).
    fn end(&mut self, now: Instant) -> Option<Lag> {
        let (at, from, peak, base) = self.lag.take()?;
        let lasted = now.saturating_duration_since(at);
        let to = from + chrono::Duration::from_std(lasted).unwrap_or_default();
        (lasted >= LAG_MIN).then_some(Lag { from, to, peak, base })
    }
}

#[derive(Debug, Clone, Copy)]
struct Lag {
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    peak: u32,
    base: u32,
}

/// A Ranked game's `game-alive` last came at `beat` (both clocks): the silence since it was due,
/// if it is [`SILENCE_MIN`] or more by `now`.
fn overdue(beat: (Instant, DateTime<Utc>), now: Instant) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let every = common::proto::GAME_ALIVE_RANKED_EVERY;
    let late = now.saturating_duration_since(beat.0).checked_sub(every)?;
    if late < SILENCE_MIN {
        return None;
    }
    let due = beat.1 + chrono::Duration::from_std(every).unwrap_or_default();
    Some((due, due + chrono::Duration::from_std(late).unwrap_or_default()))
}

impl Online {
    /// Since when its game had stopped running (its last `game-alive`), if it has.
    fn stalled_since(&self) -> Option<DateTime<Utc>> {
        self.alive.filter(|_| self.stalled).map(|(_, wall)| wall)
    }

    /// This connection as a chat member, if it can chat.
    fn candidate(&self, conn: ConnId) -> Option<Candidate> {
        Some(Candidate {
            uid: self.user.uid,
            conn,
            display_name: self.user.display_name.clone(),
            connect_code: self.code.clone(),
            id_key: self.chat_key?,
            wii: self.client.wii(),
        })
    }
}

#[derive(Debug, Clone)]
enum State {
    Idle,
    Validating(Pending),
    Waiting(Waiting),
    Online(Online),
    /// A real Wii with no account that shows a sign-in code (`crate::wii_signin`): the key its account is sealed to.
    WiiSignin([u8; 32]),
    Done,
}

#[derive(Debug)]
struct Conn {
    addr: SocketAddr,
    /// When the connection was made (for `idle_timeout`).
    since: Instant,
    state: State,
    /// The last ticket's `openPort`: where the player's peers reach them ([`Engine::tell_open_ports`]).
    open_port: Option<u16>,
}

/// Gives a match's player the others' open ports (`open`, [`Engine::open_ports`]) in place of the
/// ports mm sees them at. Their own entry keeps what mm sees: it tells their game that the router
/// changes the port, so it lets the others' packets in first.
fn tell_open_ports(open: &HashMap<String, String>, players: &mut [Player]) {
    for p in players.iter_mut().filter(|p| !p.is_local_player) {
        if let Some(to) = open.get(&p.ip_address) {
            p.ip_address = to.clone();
        }
    }
}

/// A player's last Unranked or Ranked opponent, when that match was made and how many matches in a
/// row the two have had (1: this one only), and the one before it (taken back when that match
/// turns out not to have connected). `unplayed`: one of the two searched again within
/// [`UNPLAYED_SET`] of the match, so it was over before a game could be (a quit at the start): it
/// still holds those two back, but does not end a run of matches with the one before.
#[derive(Debug, Clone, Copy)]
struct LastOpponent {
    opponent: Uuid,
    at: Instant,
    in_a_row: u32,
    before: Option<(Uuid, Instant, u32)>,
    unplayed: bool,
}

#[derive(Debug, Clone, Copy)]
struct PairHistory {
    last_match: Instant,
    /// Failed connects in a row before that match.
    failures: u32,
    /// That match's connect failed too (Unranked and Ranked: [`Engine::forget_failed_opponent`]).
    failed: bool,
}

pub struct Engine {
    cfg: EngineConfig,
    secret: PlayKeySecret,
    conns: HashMap<ConnId, Conn>,
    /// Where each IPv6 probe token's probes came from, and when the last one did
    /// ([`Input::Ipv6Probe`]); forgotten after [`IPV6_SEEN_TTL`].
    ipv6_seen: HashMap<String, (SocketAddrV6, Instant)>,
    ipv6_pruned: Option<Instant>,
    /// Direct tickets waiting, keyed by (own code, target code).
    direct: HashMap<(String, String), ConnId>,
    /// Unranked tickets waiting, oldest first.
    unranked: Vec<ConnId>,
    /// Ranked tickets waiting, oldest first.
    ranked: Vec<ConnId>,
    /// 2v2 tickets waiting, oldest first (a requeued search first of all).
    twos: Vec<ConnId>,
    /// 2v2: pairs of players (sorted uids) one of whose connect to the other failed, and when.
    twos_avoid: HashMap<(Uuid, Uuid), Instant>,
    /// Ranked: pairs of players (sorted uids) whose set ended in its ping check, and when.
    ranked_avoid: HashMap<(Uuid, Uuid), Instant>,
    /// Ranked: the searches of the last [`BOOST_HISTORY`], oldest first, and when the first search
    /// since mm started came ([`Engine::best_they_will_get`]).
    ranked_arrivals: VecDeque<RankedArrival>,
    ranked_arrivals_from: Option<Instant>,
    /// Unranked and Ranked: pairs of players (sorted uids) whose connect failed
    /// `max_connect_failures` times in a row, and when the last one failed.
    unconnectable: HashMap<(Uuid, Uuid), Instant>,
    /// Launcher searches accounts paired (`Input::SearchPairs`): each player's reserved partner, mode
    /// and game until a while after; their searches of that game pair with each other first and with
    /// nobody else meanwhile.
    reserved: HashMap<Uuid, Reserved>,
    /// 2v2 matches made lately: their players and when, for `twos-off` (a player's connect failed).
    twos_matches: HashMap<String, (Vec<Uuid>, Instant)>,
    /// Recently matched pairs (sorted uids), to space out re-pairing after a
    /// failed P2P connect.
    history: HashMap<(Uuid, Uuid), PairHistory>,
    /// Each player's last Unranked or Ranked opponent they connected to (as far as mm knows), for
    /// the rematch hold.
    last_opponent: HashMap<Uuid, LastOpponent>,
    ticket_limiter: RateLimiter<Uuid>,
    ip_limiter: RateLimiter<IpAddr>,
    hello_limiter: RateLimiter<Uuid>,
    /// `speed-check`s per account (each search sends one): every one is a row.
    speed_check_limiter: RateLimiter<Uuid>,
    account_call_limiter: RateLimiter<Uuid>,
    /// Wii sign-in codes asked for, per source address.
    wii_code_limiter: RateLimiter<IpAddr>,
    rooms: RoomBook,
    mod_rooms: ModRoomBook,
    chat: ChatBook,
    live: LiveBook,
    next_seq: u64,
    match_counter: u64,
    /// The newest build of each platform (`update_feed_dir`), and when it was read.
    feed: FeedVersions,
    /// The feed files as read, before the recomp release is added to them.
    feed_files: FeedVersions,
    feed_read: Option<Instant>,
    /// The recomp's latest release (`emissary_release_url`): its core release per platform with a
    /// download. None until it is first read.
    emissary_release: Option<Vec<(&'static str, String)>>,
    /// That release's own version (`v0.7.2`), for `emissary-update` and the recomp's refusals.
    emissary_tag: Option<String>,
    /// The apps' newest releases (`app_releases_urls`), by platform, once first read.
    app_releases: BTreeMap<&'static str, String>,
    geoip_read: Option<Instant>,
}

/// `layout`: the client's build's places on its screens (games.json `layout`), if its art is not P+'s;
/// `banned_characters`: the characters it does not play online (games.json `bannedCharacters`).
fn hello_ok((layout, game, banned_characters): BuildOfConn) -> HelloResp {
    HelloResp {
        kind: common::rooms::HELLO_RESP.into(),
        error: None,
        latest_version: None,
        game_alive: true,
        layout,
        game,
        banned_characters,
    }
}

/// A connection's build as its `hello-resp` names it: layout, id and banned characters
/// ([`HelloResp::layout`], [`HelloResp::game`], [`HelloResp::banned_characters`]).
type BuildOfConn = (Option<common::rooms::Layout>, Option<String>, Vec<u8>);

/// The rating a queue pairs by: the Ranked rating of the ticket's game in Ranked, the hidden
/// Unranked one in Unranked.
fn queue_rating(ranked: bool, w: &Waiting) -> f64 {
    queue_rating_in(ranked, w, &w.ladder)
}

/// [`queue_rating`] in the game whose Ranked ladder is `ladder` (a search of several games plays a pair in one of
/// them): Unranked's hidden rating is one for every game.
fn queue_rating_in(ranked: bool, w: &Waiting, ladder: &str) -> f64 {
    if ranked {
        w.user.ranked_standing(ladder).0
    } else {
        w.user.unranked_rating
    }
}

/// The game two searches play (`docs/design/game-switch.md` §4.2), `older` the one that waited longer: the game
/// both run; else the older's own game if the other plays it too; else the other's own game if the older plays
/// it; else the first of the older's other games the other plays. None: they play no game in common.
fn shared_game(older: &Waiting, other: &Waiting) -> Option<String> {
    let plays = |w: &Waiting, g: &str| w.game == g || w.also.iter().any(|(id, _)| id == g);
    if older.game == other.game || plays(other, &older.game) {
        return Some(older.game.clone());
    }
    if plays(older, &other.game) {
        return Some(other.game.clone());
    }
    older.also.iter().map(|(id, _)| id).find(|g| plays(other, g)).cloned()
}

/// The record of an Unranked, Ranked or 2v2 search that ends now (`queue_searches`, `pp-admin
/// stats`); None for the other modes' tickets, whose wait is for a friend or a room.
fn search_ended(now: Instant, w: &Waiting, matched: bool) -> Option<Output> {
    matches!(w.mode, Mode::Unranked | Mode::Ranked | Mode::Twos).then(|| {
        Output::QueueSearch(QueueSearchRecord {
            uid: w.user.uid,
            mode: w.mode.name(),
            waited_ms: now.saturating_duration_since(w.since).as_millis().min(u32::MAX as u128) as u32,
            matched,
            requeue: w.requeue,
            game: w.game.clone(),
            ladder: w.ladder.clone(),
            area: w.loc.map_or("", Loc::area),
        })
    })
}

/// Whole `interval`s in `waited` (none for a zero interval: the limit never widens).
fn steps(waited: Duration, interval: Duration) -> f64 {
    if interval.is_zero() {
        0.0
    } else {
        (waited.as_secs_f64() / interval.as_secs_f64()).floor()
    }
}

/// Seconds until a limit that widens by `step` every `interval` has grown by `excess`.
fn wait_for(excess: f64, step: f64, interval: Duration) -> f64 {
    if excess <= 0.0 || step <= 0.0 {
        return 0.0;
    }
    (excess / step).ceil() * interval.as_secs_f64()
}

// How long a launcher search's reserved pair holds (`Input::SearchPairs`).
use common::db::SEARCH_PAIR_HOLD;

/// A player's reserved partner of a launcher search (`Engine::reserved`).
#[derive(Debug, Clone)]
struct Reserved {
    /// The pair's id (`search_pairs.id`).
    pair: i64,
    partner: Uuid,
    mode: Mode,
    /// mm's id of the build, empty for P+ (as `Waiting::game`).
    game: String,
    until: Instant,
    /// When this player's search started, for a pair mm made of a search of several games in a game that player
    /// does not run ([`Engine::play_elsewhere`]): its ticket in that game goes on with this start, taken once, so
    /// the waits it had served (the rematch hold, the widening ping limit) are not served again. None for a
    /// launcher search's pair.
    since: Option<Instant>,
    /// When the pair was made (a launcher search's: when accounts made it).
    made: Instant,
    /// This player has searched the pair's game since it was made. A player who did and stopped (cancelled, or
    /// their ticket ended) is not on the way ([`Engine::blocking_hold`]).
    arrived: bool,
}

/// A held player is kept from everyone else only while their partner is on the way ([`Engine::blocking_hold`]):
/// searching the pair's game, or with a running game (an online connection whose last `game-alive` came within
/// this) that has not searched yet since the pair was made, for at most [`HOLD_ARRIVAL`] after the pair or after
/// that game came online, the later. A game that closes frees the held player at once, one that stops running
/// without a word within this, a search cancelled at once; the hold itself stays a preference (both searching,
/// they pair with each other first) until [`SEARCH_PAIR_HOLD`]. mm sees nothing of a partner between games (a
/// launcher starting one): nobody is held up then.
/// Ranked, "the best they'll get": the searches whose rate tells how many closer opponents a player may
/// still expect are those of the last hour ...
const BOOST_HISTORY: Duration = Duration::from_secs(3600);
/// ... and the rule waits until mm has seen this long of them (after a start every rate would be 0).
const BOOST_MIN_HISTORY: Duration = Duration::from_secs(600);

/// A Ranked pair made above the ping limit by [`Engine::best_they_will_get`]: its estimated ping and
/// how many closer searches the waiter could expect meanwhile.
#[derive(Debug, Clone, Copy)]
struct Boost {
    ping: f64,
    closer: f64,
}

/// How good a queue pair is, lower first ([`Engine::next_queue_pair`]).
type PairScore = (f64, f64);

/// A Ranked search as it came, for [`Engine::best_they_will_get`]: when, whose, from where, and the
/// games it searched (its own and its `also`).
#[derive(Debug, Clone)]
struct RankedArrival {
    at: Instant,
    uid: Uuid,
    loc: Option<Loc>,
    games: Vec<String>,
}

const HOLD_ALIVE: Duration = Duration::from_secs(5);

/// How long after a pair is made (or its partner's game came online, the later) a partner whose game runs but has
/// not searched keeps the held player from others ([`HOLD_ALIVE`]): a switch from a snapshot searches within a
/// second or two, a restarted game seconds after it is online (staging 2026-12-08: 10-11 s from the pair in all),
/// an Unranked search when its player presses START.
const HOLD_ARRIVAL: Duration = Duration::from_secs(20);

/// Whether a reserved pair, both searching, may play now ([`Engine::hold_check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoldCheck {
    Pair,
    /// Not yet: a wait (region, ping limit, rematch hold) that widens in the hold's time.
    Wait,
    /// Never in the hold's time: it ends, and both search with anyone.
    Never,
}

fn pair_key(a: Uuid, b: Uuid) -> (Uuid, Uuid) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// The ways four players split into two teams of two (team 0 has player 0), as a team per player.
const TWOS_SPLITS: [[u8; 4]; 3] = [[0, 0, 1, 1], [0, 1, 0, 1], [0, 1, 1, 0]];

/// How many of the 2v2 queue's units are looked at (the oldest).
const TWOS_UNITS_MAX: usize = 64;

/// How long a 2v2 match is remembered for `twos-off` (its players' connects are long over by then).
const TWOS_MATCH_MEMORY: Duration = Duration::from_secs(120);

/// The team splits four players with these 2v2 ratings and units (players of one unit queued
/// together and stay on one team) may play, with each split's gap between the teams' strengths
/// ([`common::twos::team_strength`]), the most even first (ties: [`TWOS_SPLITS`]' order).
fn twos_splits(ratings: &[f64], units: &[usize]) -> Vec<([u8; 4], f64)> {
    let mut out: Vec<([u8; 4], f64)> = Vec::new();
    if ratings.len() != 4 || units.len() != 4 {
        return out;
    }
    for split in TWOS_SPLITS {
        let together = (0..4).all(|a| (0..4).all(|b| units[a] != units[b] || split[a] == split[b]));
        if !together {
            continue;
        }
        let strength = |t: u8| {
            let team: Vec<usize> = (0..4).filter(|&i| split[i] == t).collect();
            let pair = units[team[0]] == units[team[1]];
            common::twos::team_strength(ratings[team[0]], ratings[team[1]], pair)
        };
        out.push((split, (strength(0) - strength(1)).abs()));
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

fn uid_hash(uid: Uuid) -> [u8; 32] {
    Sha256::digest(uid.as_bytes()).into()
}

/// Parses `major.minor.patch[-suffix]` into a comparable tuple. Missing parts are 0.
pub fn parse_version(v: &str) -> (u64, u64, u64) {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let mut it = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// Each mod of P+ for rooms: its Direct rules and its default ruleset's stages (`crate::games`).
fn room_game_defaults(games: &Games, rulesets: &Rulesets) -> HashMap<String, crate::rooms::GameDefaults> {
    games
        .mods()
        .map(|g| {
            let d = crate::rooms::GameDefaults {
                name: g.name.clone(),
                rules: games.rules(g, Mode::Direct, rulesets),
                starters: g.starters.clone(),
                counterpicks: g.counterpicks.clone(),
                casual: games.rules(g, Mode::Unranked, rulesets).stages,
                hazards: common::rooms::hazards_of(g.layout.as_ref()),
                stage_select: g.stage_select.clone(),
                mk_stage_clause: games.rules(g, Mode::Ranked, rulesets).rules.mk_stage_clause,
                ics_fd_clause: games.rules(g, Mode::Ranked, rulesets).rules.ics_fd_clause,
                ledge_grab_limit: games.rules(g, Mode::Ranked, rulesets).rules.ledge_grab_limit,
                no_max_aura: g.no_max_aura,
            };
            (g.id.clone(), d)
        })
        .collect()
}

impl Engine {
    pub fn new(cfg: EngineConfig, secret: PlayKeySecret) -> Self {
        let ticket_limiter = RateLimiter::new(&[Window::new(1, cfg.ticket_interval)]);
        let ip_limiter = RateLimiter::new(&[cfg.ip_ticket_window]);
        let hello_limiter = RateLimiter::new(&[cfg.hello_window]);
        let mut rooms_cfg = cfg.rooms.clone();
        rooms_cfg.rules = cfg.rulesets.for_mode(Mode::Direct);
        // A room on its game's default lists draws its random stages from the casual list (Unranked's).
        rooms_cfg.casual = cfg.rulesets.for_mode(Mode::Unranked).stages;
        rooms_cfg.games = room_game_defaults(&cfg.games, &cfg.rulesets);
        let chat = ChatBook::new(cfg.chat.clone());
        let mod_rooms_cfg = cfg.mod_rooms.clone();
        let live = LiveBook::new(cfg.live.clone());
        Engine {
            cfg,
            secret,
            conns: HashMap::new(),
            ipv6_seen: HashMap::new(),
            ipv6_pruned: None,
            direct: HashMap::new(),
            unranked: Vec::new(),
            ranked: Vec::new(),
            twos: Vec::new(),
            twos_avoid: HashMap::new(),
            ranked_avoid: HashMap::new(),
            ranked_arrivals: VecDeque::new(),
            ranked_arrivals_from: None,
            unconnectable: HashMap::new(),
            reserved: HashMap::new(),
            twos_matches: HashMap::new(),
            history: HashMap::new(),
            last_opponent: HashMap::new(),
            ticket_limiter,
            ip_limiter,
            hello_limiter,
            speed_check_limiter: RateLimiter::new(&SPEED_CHECK_WINDOWS),
            account_call_limiter: RateLimiter::new(&ACCOUNT_CALL_WINDOWS),
            wii_code_limiter: RateLimiter::new(&common::ratelimit::WII_CODE_IP_WINDOWS),
            mod_rooms: ModRoomBook::new(mod_rooms_cfg),
            rooms: RoomBook::new(rooms_cfg),
            chat,
            live,
            next_seq: 1,
            match_counter: 0,
            feed: FeedVersions::default(),
            feed_files: FeedVersions::default(),
            feed_read: None,
            emissary_release: None,
            emissary_tag: None,
            app_releases: BTreeMap::new(),
            geoip_read: None,
        }
    }

    /// The players of these connections whose own forwarded port is open and is not the port mm
    /// sees them at: the address mm sees, and the one to give the others.
    fn open_ports(&self, conns: impl Iterator<Item = ConnId>) -> HashMap<String, String> {
        conns
            .filter_map(|id| {
                let c = self.conns.get(&id)?;
                let (seen, open) = (to_v4(c.addr)?, c.open_port?);
                (seen.port() != open).then(|| (seen.to_string(), format!("{}:{open}", seen.ip())))
            })
            .collect()
    }

    fn tell_matched_open_ports(&self, matched: &mut [(ConnId, GetTicketResp)]) {
        let open = self.open_ports(matched.iter().map(|(id, _)| *id));
        for players in matched.iter_mut().filter_map(|(_, resp)| resp.players.as_mut()) {
            tell_open_ports(&open, players);
        }
    }

    /// The address a probe token's IPv6 probes came from, if any came.
    fn addr6_of(&self, token: Option<&str>) -> Option<SocketAddrV6> {
        self.ipv6_seen.get(token?).map(|(a, _)| *a)
    }

    fn on_ipv6_probe(&mut self, now: Instant, token: String, addr: SocketAddrV6, out: &mut Vec<Output>) {
        if !common::probe6::valid_token(&token) {
            return;
        }
        if !self.ipv6_seen.contains_key(&token) && self.ipv6_seen.len() >= IPV6_SEEN_MAX {
            self.prune_ipv6(now, true);
            if self.ipv6_seen.len() >= IPV6_SEEN_MAX {
                tracing::warn!("IPv6 probe table full: a probe not noted");
                return;
            }
        }
        // A Brawl Mods member's session probes with its endpoint token.
        self.mod_rooms.endpoint6(&token, addr, out);
        self.ipv6_seen.insert(token, (addr, now));
    }

    /// Forgets tokens not probed for [`IPV6_SEEN_TTL`] (once a minute, or now if `force`).
    fn prune_ipv6(&mut self, now: Instant, force: bool) {
        if !force && self.ipv6_pruned.is_some_and(|t| now.duration_since(t) < Duration::from_secs(60)) {
            return;
        }
        self.ipv6_pruned = Some(now);
        self.ipv6_seen.retain(|_, (_, at)| now.duration_since(*at) < IPV6_SEEN_TTL);
    }

    fn refresh_geoip(&mut self, now: Instant) {
        if self.geoip_read.is_some_and(|t| now.duration_since(t) < GEOIP_REFRESH) {
            return;
        }
        self.geoip_read = Some(now);
        self.cfg.geoip.refresh();
    }

    /// Replaces the newest build of each platform (what reading `update_feed_dir` gives).
    pub fn set_feed_versions(&mut self, feed: FeedVersions) {
        self.feed_files = feed;
        self.merge_feed();
    }

    /// The recomp's latest release (`emissary_release_url`): the Brawl Online release of its core
    /// for each platform it has a download for, empty for a release without a manifest. A recomp
    /// of a platform there is held to it instead of that platform's Dolphin feed.
    pub fn set_emissary_release(&mut self, pairs: Vec<(&'static str, String)>) {
        if self.emissary_release.as_ref() != Some(&pairs) {
            let named: Vec<String> = pairs.iter().map(|(p, v)| format!("{p} {v}")).collect();
            tracing::info!(release = %named.join(", "), "EmissaryRecomp's latest release");
        }
        self.emissary_release = Some(pairs);
        self.merge_feed();
    }

    /// The Brawl Online release of the newest release of the app of `platform`
    /// (`app_releases_urls`): the oldest its games may be, whatever the launcher's newest build is.
    pub fn set_app_release(&mut self, platform: &'static str, version: String) {
        self.app_releases.insert(platform, version);
        self.merge_feed();
    }

    fn on_emissary_release(&mut self, release: crate::versions::EmissaryRelease, out: &mut Vec<Output>) {
        let new_tag = release.tag.is_some() && release.tag != self.emissary_tag;
        self.emissary_tag = release.tag;
        self.set_emissary_release(release.platforms);
        if !new_tag {
            return;
        }
        let behind: Vec<ConnId> = self
            .conns
            .iter()
            .filter_map(|(id, c)| match &c.state {
                State::Online(o) if self.emissary_update_for(&o.client).is_some() => Some(*id),
                _ => None,
            })
            .collect();
        if !behind.is_empty() {
            tracing::info!(count = behind.len(), tag = ?self.emissary_tag, "EmissaryRecomp update told to running recomps");
        }
        for conn in behind {
            self.send_emissary_update(out, conn);
        }
    }

    /// The release a running recomp should update to (`emissary-update`): the latest release's
    /// version when `client` is a recomp older than it, on a platform that release has a download
    /// for. Never for a build whose version isn't one (a development build says `0.0.0` or nothing).
    fn emissary_update_for(&self, client: &ClientBuild) -> Option<&str> {
        if client.engine != common::client_engine::EMISSARY {
            return None;
        }
        let tag = self.emissary_tag.as_deref()?;
        let have = parse_version(&client.engine_version);
        if have == (0, 0, 0) || have >= parse_version(tag) {
            return None;
        }
        let has_download = self.emissary_release.as_ref()?.iter().any(|(p, _)| *p == client.platform);
        has_download.then_some(tag)
    }

    fn send_emissary_update(&self, out: &mut Vec<Output>, conn: ConnId) {
        let Some(Conn { state: State::Online(o), .. }) = self.conns.get(&conn) else { return };
        if let Some(tag) = self.emissary_update_for(&o.client) {
            let msg = common::rooms::EmissaryUpdate { kind: common::rooms::EMISSARY_UPDATE.into(), version: tag.into() };
            Self::send(out, conn, &msg);
        }
    }

    /// What a game too old to play is told: [`msg::update_to`], or for a recomp
    /// [`msg::update_emissary_to`] with its latest release's version (not in the Android app,
    /// which has releases of its own), or on a PlayStation 3 [`msg::update_ps3_to`], or on a
    /// Wii [`msg::UPDATE_WII`].
    fn update_message(&self, client: &ClientBuild, latest: &str) -> String {
        if client.platform == crate::versions::PS3 {
            return msg::update_ps3_to(latest);
        }
        if client.wii() {
            return msg::UPDATE_WII.into();
        }
        if client.engine == common::client_engine::EMISSARY {
            let tag = self.emissary_tag.as_deref().filter(|_| client.platform != crate::versions::ANDROID);
            msg::update_emissary_to(tag)
        } else {
            msg::update_to(latest)
        }
    }

    fn merge_feed(&mut self) {
        let mut feed = self.feed_files.clone();
        if let Some(pairs) = &self.emissary_release {
            feed = feed.with_emissary_release(pairs);
        }
        for (platform, v) in &self.app_releases {
            feed = feed.with_app_release(platform, v);
        }
        if feed != self.feed {
            tracing::info!(%feed, "newest client builds");
        }
        self.feed = feed;
    }

    fn refresh_feed(&mut self, now: Instant) {
        let Some(dir) = self.cfg.update_feed_dir.clone() else { return };
        if self.feed_read.is_some_and(|t| now.duration_since(t) < FEED_REFRESH) {
            return;
        }
        self.feed_read = Some(now);
        let feed = FeedVersions::read(&dir);
        if feed.is_empty() && !self.feed.is_empty() {
            // pp-release replaces a feed file by renaming, so it is never missing; an empty read
            // is a mistake (permissions, a moved folder): keep what was known.
            tracing::warn!(dir = %dir.display(), "no update feed found; keeping the last versions");
            return;
        }
        self.set_feed_versions(feed);
    }

    /// The version to update to when `client` is older than what it must have: its platform's
    /// newest published build (`update_feed_dir`; a recomp's own feed once it has one, else the
    /// one a Dolphin of its core's version is held to: [`FeedVersions::required`]), or
    /// `min_app_version`.
    fn outdated(&self, client: &ClientBuild) -> Option<String> {
        let have = parse_version(&client.app_version);
        // Until the recomp's release is first read (mm just started), a recomp is not held to the
        // Dolphin feed, which a launcher release moves past every recomp build. The same for the
        // games of an app with releases of its own.
        let release_unread = if self.cfg.app_releases_urls.contains_key(client.platform.as_str()) {
            self.feed.app(&client.platform).is_none()
        } else {
            client.engine == common::client_engine::EMISSARY
                && self.cfg.emissary_release_url.is_some()
                && self.emissary_release.is_none()
        };
        let required = if release_unread {
            None
        } else {
            self.feed.required(&client.engine, &client.platform, &client.app_version)
        };
        if let Some(f) = required.filter(|f| have < parse_version(f)) {
            return Some(f.to_string());
        }
        let min = self.cfg.min_app_version.as_deref().filter(|m| have < parse_version(m))?;
        Some(self.cfg.latest_version.clone().unwrap_or_else(|| min.to_string()))
    }

    pub fn connection_count(&self) -> usize {
        self.conns.len()
    }

    pub fn waiting_count(&self) -> usize {
        self.conns.values().filter(|c| matches!(c.state, State::Waiting(_))).count()
    }

    /// Players whose game is running and logged in: accounts with an online connection.
    pub fn online_count(&self) -> usize {
        let mut uids: Vec<Uuid> = self
            .conns
            .values()
            .filter_map(|c| match &c.state {
                State::Online(o) => Some(o.user.uid),
                _ => None,
            })
            .collect();
        uids.sort_unstable();
        uids.dedup();
        uids.len()
    }

    pub fn room_count(&self) -> usize {
        self.rooms.room_count()
    }

    /// The rooms, saved when mm is stopped: P+ rooms ([`RoomBook::save`]) and Brawl Mods rooms
    /// ([`ModRoomBook::save`]).
    pub fn save_rooms(&self) -> serde_json::Value {
        serde_json::json!({"rooms": self.rooms.save(), "modRooms": self.mod_rooms.save()})
    }

    /// The rooms the last mm saved ([`Self::save_rooms`]), put back before anyone is online
    /// ([`RoomBook::restore`], [`ModRoomBook::restore`]). An mm from before Brawl Mods rooms were
    /// saved left the P+ rooms' list alone.
    pub fn restore_rooms(&mut self, now: Instant, saved: serde_json::Value) {
        match saved {
            serde_json::Value::Object(mut o) => {
                self.rooms.restore(now, o.remove("rooms").unwrap_or_default());
                match o.remove("modRooms") {
                    Some(serde_json::Value::Array(mods)) => self.mod_rooms.restore(now, mods),
                    _ => tracing::error!("saved mod rooms are not a list: none put back"),
                }
            }
            list => self.rooms.restore(now, list),
        }
    }

    pub fn mod_room_count(&self) -> usize {
        self.mod_rooms.room_count()
    }

    pub fn chat_group_count(&self) -> usize {
        self.chat.group_count()
    }

    /// The snapshot the launcher sees: the online count, the public rooms, the queues and the
    /// players in their matches.
    pub fn status(&self, wall: DateTime<Utc>) -> MmStatus {
        let members = self.rooms.member_rooms(4000);
        MmStatus {
            searching: self.searchers(&members),
            matched: self.queue_matches(),
            on_wii: self.on_wii().iter().map(Uuid::to_string).collect(),
            members,
            online: self.online_count(),
            rooms: self.rooms.public_rooms(200),
            queues: QueueCounts { unranked: self.unranked.len(), ranked: self.ranked.len(), twos: self.twos.len() },
            playing: QueueCounts {
                unranked: self.chat.match_players(Mode::Unranked),
                ranked: self.chat.match_players(Mode::Ranked),
                twos: self.chat.match_players(Mode::Twos),
            },
            updated_at: wall.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            mod_rooms: self.mod_rooms.public_rooms(200),
            mod_room_index: self.mod_rooms.all_rooms(4000),
            tournament_rooms: self.rooms.tournament_status(Instant::now()),
            tournament_mod_rooms: self.mod_rooms.tournament_status(),
            live: self.live.store().entries(),
            mod_members: self.mod_rooms.member_rooms(4000),
            your_room: None,
            friend_rooms: self.rooms.friend_rooms(200),
            queue_eta: None,
            by_game: self.counts_by_game(),
            game_modes: self
                .cfg
                .games
                .all()
                .iter()
                .map(|g| (g.id.clone(), self.cfg.games.mode_names(g)))
                .collect(),
            ranked_band: Some(common::rooms::RankedBand {
                band: self.cfg.ranked_band,
                step: self.cfg.ranked_band_step,
                step_secs: self.cfg.ranked_band_interval.as_secs_f64(),
            }),
        }
    }

    /// [`MmStatus::by_game`]: each game's searches (its tickets' build, and every other game a search
    /// of several plays) and players in matches (its match's build), `pplus` for Project+'s.
    fn counts_by_game(&self) -> std::collections::BTreeMap<String, common::rooms::GameCounts> {
        let key = |g: &str| if g.is_empty() { "pplus".to_string() } else { g.to_string() };
        let mut by: std::collections::BTreeMap<String, common::rooms::GameCounts> = Default::default();
        for (mode, queue) in [(Mode::Unranked, &self.unranked), (Mode::Ranked, &self.ranked), (Mode::Twos, &self.twos)] {
            for id in queue.iter() {
                let Some(Conn { state: State::Waiting(w), .. }) = self.conns.get(id) else { continue };
                for game in std::iter::once(&w.game).chain(w.also.iter().map(|(id, _)| id)) {
                    let c = by.entry(key(game)).or_default();
                    match mode {
                        Mode::Unranked => c.queues.unranked += 1,
                        Mode::Ranked => c.queues.ranked += 1,
                        _ => c.queues.twos += 1,
                    }
                }
            }
        }
        for (id, mode, who) in self.chat.match_groups() {
            let c = by.entry(key(self.live.match_game(id).unwrap_or(""))).or_default();
            match mode {
                Mode::Unranked => c.playing.unranked += who.len(),
                Mode::Ranked => c.playing.ranked += who.len(),
                Mode::Twos => c.playing.twos += who.len(),
                _ => {}
            }
        }
        by
    }

    /// A player as the queue box names them: their online connection's name and code, else their
    /// search's.
    fn queue_player(&self, uid: Uuid) -> Option<QueuePlayer> {
        let mut found = None;
        for c in self.conns.values() {
            match &c.state {
                State::Online(o) if o.user.uid == uid => {
                    return Some(QueuePlayer {
                        uid: uid.to_string(),
                        display_name: o.user.display_name.clone(),
                        connect_code: o.code.clone(),
                        wii: o.client.wii(),
                    });
                }
                State::Waiting(w) if w.user.uid == uid => {
                    found = Some(QueuePlayer {
                        uid: uid.to_string(),
                        display_name: w.user.display_name.clone(),
                        connect_code: w.code.clone(),
                        wii: w.client.wii(),
                    })
                }
                _ => {}
            }
        }
        found
    }

    /// [`MmStatus::searching`]: the Unranked, Ranked and 2v2 tickets waiting, with a 2v2 party's
    /// other player (from `members`, the rooms' members).
    fn searchers(&self, members: &[common::rooms::RoomMember]) -> Vec<QueueSearcher> {
        self.unranked
            .iter()
            .chain(&self.ranked)
            .chain(&self.twos)
            .filter_map(|id| match &self.conns.get(id)?.state {
                State::Waiting(w) => Some(w),
                _ => None,
            })
            .map(|w| {
                let me = w.user.uid.to_string();
                let partner = w
                    .party
                    .as_ref()
                    .and_then(|party| members.iter().find(|m| m.twos && m.code == *party && m.uid != me))
                    .and_then(|m| Uuid::parse_str(&m.uid).ok())
                    .and_then(|u| self.queue_player(u));
                QueueSearcher {
                    uid: me,
                    mode: w.mode.name().to_string(),
                    since: w.started.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    partner,
                    game: if w.game.is_empty() { "pplus".to_string() } else { w.game.clone() },
                    held: self.reserved.contains_key(&w.user.uid),
                }
            })
            .collect()
    }

    /// The accounts online on a real Wii.
    fn on_wii(&self) -> HashSet<Uuid> {
        self.conns
            .values()
            .filter_map(|c| match &c.state {
                State::Online(o) if o.client.wii() => Some(o.user.uid),
                _ => None,
            })
            .collect()
    }

    /// [`MmStatus::matched`]: the Direct, Unranked, Ranked and 2v2 matches whose chat group still
    /// has two or more players (their games are on the match's CSS or in its games), with the
    /// set's game and wins from its stream when there is one.
    fn queue_matches(&self) -> Vec<QueueMatch> {
        let wiis = self.on_wii();
        let mut v: Vec<QueueMatch> = self
            .chat
            .match_groups()
            .into_iter()
            .filter(|(_, mode, _)| matches!(mode, Mode::Direct | Mode::Unranked | Mode::Ranked | Mode::Twos))
            .filter_map(|(id, mode, who)| {
                // None: a set its stream saw end is no longer under way.
                let p = self.live.match_progress(id)?;
                let players = who
                    .iter()
                    .map(|c| QueueMatchPlayer {
                        player: QueuePlayer {
                            uid: c.uid.to_string(),
                            display_name: c.display_name.clone(),
                            connect_code: c.connect_code.clone(),
                            wii: wiis.contains(&c.uid),
                        },
                        wins: p.wins.get(&c.uid).copied().unwrap_or(0),
                        team: p.teams.get(&c.uid).copied(),
                        pair: p.pairs.get(&c.uid).copied().unwrap_or(0),
                    })
                    .collect();
                Some(QueueMatch { mode: mode.name().to_string(), players, game: p.game, live_id: p.live_id })
            })
            .collect();
        v.sort_by(|a, b| a.players.first().map(|p| &p.player.uid).cmp(&b.players.first().map(|p| &p.player.uid)));
        v
    }

    /// The live store the loopback listener serves spectators from.
    pub fn live_store(&self) -> std::sync::Arc<LiveStore> {
        self.live.store()
    }

    pub fn live_stream_count(&self) -> usize {
        self.live.stream_count()
    }

    pub fn handle(&mut self, now: Instant, wall: DateTime<Utc>, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        match input {
            Input::Connected { conn, addr } => self.on_connect(now, conn, addr, &mut out),
            Input::Disconnected { conn } => {
                if let Some(c) = self.conns.remove(&conn) {
                    match &c.state {
                        State::Waiting(w) => {
                            tracing::info!(code = %w.code, target = %w.target, "ticket cancelled by client disconnect");
                            out.extend(search_ended(now, w, false));
                        }
                        State::Online(o) => tracing::info!(code = %o.code, "online connection closed"),
                        _ => {}
                    }
                    self.unindex(conn);
                    self.chat.conn_gone(conn, &mut out);
                    self.live.conn_gone(now, conn, &mut out);
                    if let State::Online(o) = &c.state {
                        self.online_gone(now, o, &mut out);
                    }
                    self.rooms.conn_gone(now, conn, &mut out);
                    self.mod_rooms.conn_gone(conn, &mut out);
                    self.fail_room_tickets(&mut out);
                }
            }
            Input::Packet { conn, data } => self.on_packet(now, wall, conn, &data, &mut out),
            Input::Data { conn, data } => {
                // Only an online connection uploads; anything else on the data channel is dropped.
                if matches!(self.conns.get(&conn), Some(Conn { state: State::Online(_), .. })) {
                    self.live.data(now, conn, &data, &mut out);
                }
            }
            Input::UserFetched { conn, seq, result } => self.on_user(now, wall, conn, seq, result, &mut out),
            Input::WiiSignin { conn, step } => self.on_wii_signin_step(wall, conn, step, &mut out),
            Input::AccountAnswer(a) => self.on_account_answer(a, &mut out),
            Input::AccountsChanged(users) => {
                for u in users {
                    self.on_account_changed(now, wall, u, &mut out);
                }
            }
            Input::GamesTable(games) => {
                tracing::info!(version = games.version(), "games table: playing a new one");
                self.rooms.set_games(room_game_defaults(&games, &self.cfg.rulesets));
                self.cfg.games = *games;
            }
            Input::SearchPairs(pairs) => {
                for p in pairs {
                    let mode = match p.mode.as_str() {
                        "unranked" => Mode::Unranked,
                        "ranked" => Mode::Ranked,
                        _ => continue,
                    };
                    if p.ended {
                        // A player cancelled, or their launcher could not hand the game off: both search with
                        // anyone at once.
                        self.end_hold(p.id, "ended by a launcher");
                        self.pair_queue(mode, now, wall, &mut out);
                        continue;
                    }
                    // What is left of its hold (a restarted mm reads the pairs still holding).
                    let left = SEARCH_PAIR_HOLD.saturating_sub(Duration::from_secs_f64(p.age_secs.max(0.0)));
                    if left.is_zero() {
                        continue;
                    }
                    let game = if p.game == "pplus" { String::new() } else { p.game.clone() };
                    let until = now + left;
                    let made = now - SEARCH_PAIR_HOLD.saturating_sub(left);
                    for (x, y) in [(p.uid_a, p.uid_b), (p.uid_b, p.uid_a)] {
                        // A player's newer pair replaces their older one; that one's partner is free again.
                        if let Some(old) = self.reserved.get(&x).map(|r| r.pair).filter(|old| *old != p.id) {
                            self.end_hold(old, "replaced by a newer pair");
                        }
                        let arrived = self.is_searching(mode, x, &game);
                        let r = Reserved {
                            pair: p.id,
                            partner: y,
                            mode,
                            game: game.clone(),
                            until,
                            since: None,
                            made,
                            arrived,
                        };
                        self.reserved.insert(x, r);
                    }
                    tracing::info!(a = %p.uid_a, b = %p.uid_b, mode = mode.name(), game = %p.game, left = left.as_secs(), "launcher search pair reserved");
                    // Both may be searching already.
                    self.pair_queue(mode, now, wall, &mut out);
                }
            }
            Input::MatchesRestored(rows) => self.on_matches_restored(now, rows, &mut out),
            Input::EmissaryRelease(release) => self.on_emissary_release(release, &mut out),
            Input::AppRelease(platform, version) => self.set_app_release(platform, version),
            Input::RoomInviteAccepted { code, uid } => {
                self.rooms.allow_invited(&code, uid);
            }
            Input::RulesetFetched(f, result) => self.rooms.ruleset_fetched(f, result, &mut out),
            Input::TournamentRooms(specs) => self.rooms.reconcile_tournaments(now, specs, &mut out),
            Input::TournamentModRooms(specs) => self.mod_rooms.reconcile_tournaments(specs, &mut out),
            Input::RulesetListFetched { conn, result } => match result {
                Ok(rulesets) => Self::send(
                    &mut out,
                    conn,
                    &common::rooms::RulesetList { kind: common::rooms::RULESET_LIST.into(), rulesets },
                ),
                Err(e) => {
                    tracing::warn!(conn, "ruleset list failed: {e}");
                    Self::send(
                        &mut out,
                        conn,
                        &RoomError {
                            kind: common::rooms::ROOM_ERROR.into(),
                            op: common::rooms::ROOM_RULESETS.into(),
                            error: msg::RULESETS_UNAVAILABLE.into(),
                        },
                    );
                }
            },
            Input::Ipv6Probe { token, addr } => self.on_ipv6_probe(now, token, addr, &mut out),
            Input::Tick => {
                self.prune_ipv6(now, false);
                self.on_tick(now, wall, &mut out)
            }
            Input::Rtt(samples) => self.on_rtt(now, wall, samples, &mut out),
        }
        self.sync_room_chat(&mut out);
        self.register_live_matches(now, &mut out);
        // A player who left their match's or room's chat group left the match: its stream ends
        // once no game of it is going on, instead of 120 s later.
        for (kind, group, uid) in self.chat.take_left() {
            self.live.player_left(kind == crate::chat::GroupKind::Room, &group, uid);
        }
        out
    }

    /// The recent matches an earlier mm made (it restarted): back in the live book, with the names
    /// of the players whose game is online again already, and the Unranked and Ranked ones back as
    /// their players' last opponents ([`Self::remember_opponents`]; board card, prod 2026-12-29: a
    /// deploy during a Ranked set forgot it, and its two players were paired again at once).
    fn on_matches_restored(&mut self, now: Instant, rows: Vec<common::db::RecentMatch>, out: &mut Vec<Output>) {
        let online: HashMap<Uuid, (String, String)> = self
            .conns
            .values()
            .filter_map(|c| match &c.state {
                State::Online(o) => Some((o.user.uid, (o.user.display_name.clone(), o.code.clone()))),
                _ => None,
            })
            .collect();
        let n = rows.len();
        for r in rows {
            let Some(mode) = u8::try_from(r.mode).ok().and_then(Mode::from_u8) else { continue };
            let age = Duration::from_millis(r.age_ms.max(0) as u64);
            // (one this mm made itself before the rows came is remembered already)
            if matches!(mode, Mode::Unranked | Mode::Ranked) && r.room_code.is_none() && !self.live.knows(&r.match_id) {
                if let ([a, b], Some(at)) = (r.players.as_slice(), now.checked_sub(age)) {
                    self.restore_opponents(now, at, *a, *b);
                }
            }
            let names = online.iter().filter(|(u, _)| r.players.contains(u)).map(|(u, n)| (*u, n.clone())).collect();
            let restored = RestoredMatch {
                match_id: r.match_id,
                mode,
                players: r.players,
                host: r.is_host,
                room: r.room_code,
                age,
                game: r.game,
            };
            self.live.restore_match(now, restored, names, out);
        }
        tracing::info!(matches = n, "matches read back from the database");
    }

    /// `a` and `b`'s Unranked or Ranked match of `at`, made by an earlier mm: remembered as if this
    /// one had made it. The searches between the matches are not in the database, so a player's
    /// next match stands for the search before it: one within `FAILED_REQUEUE` means the two did
    /// not connect, as in [`Self::forget_failed_opponent`].
    fn restore_opponents(&mut self, now: Instant, at: Instant, a: Uuid, b: Uuid) {
        if now.saturating_duration_since(at) >= self.cfg.rematch_memory {
            return;
        }
        // This mm has paired one of them since.
        if [a, b].iter().any(|x| self.last_opponent.get(x).is_some_and(|l| l.at > at)) {
            return;
        }
        self.forget_failed_opponent(at, a);
        self.forget_failed_opponent(at, b);
        let failures = self.failures_in_a_row(at, a, b);
        self.history.insert(pair_key(a, b), PairHistory { last_match: at, failures, failed: false });
        self.remember_opponents(at, a, b);
    }

    /// `a` and `b` were paired in Unranked or Ranked at `at`: each is the other's last opponent.
    fn remember_opponents(&mut self, at: Instant, a: Uuid, b: Uuid) {
        let in_a_row = self.in_a_row(at, a, b) + 1;
        for (x, y) in [(a, b), (b, a)] {
            let before = self.last_opponent.get(&x).map(|l| (l.opponent, l.at, l.in_a_row));
            self.last_opponent.insert(x, LastOpponent { opponent: y, at, in_a_row, before, unplayed: false });
        }
    }

    /// `uid`'s online connection (`o`) closed: if it was their last, their recent Ranked sets
    /// record their game as gone from mm (and since when it had stopped running, if it had).
    fn online_gone(&mut self, now: Instant, o: &Online, out: &mut Vec<Output>) {
        let uid = o.user.uid;
        // A close that ends a silence (the connection timed out) or a lag.
        if let Some(beat) = o.ranked_beat {
            if let Some((from, to)) = overdue(beat, now) {
                self.live.net_event(now, uid, NetEventKind::Silence, from, to, None, out);
            }
            if let Some(lag) = o.rtt.clone().end(now) {
                self.live.net_event(now, uid, NetEventKind::Lag, lag.from, lag.to, Some((lag.peak, lag.base)), out);
            }
        }
        let still = self.conns.values().any(|c| matches!(&c.state, State::Online(o) if o.user.uid == uid));
        if !still {
            self.live.presence(now, uid, false, o.stalled_since(), out);
        }
    }

    /// `game-alive` on an online connection: its game runs. One that had stopped running runs
    /// again: its recent Ranked sets record it.
    fn game_alive(&mut self, now: Instant, wall: DateTime<Utc>, conn: ConnId, ranked: bool, out: &mut Vec<Output>) {
        let Some(Conn { state: State::Online(o), .. }) = self.conns.get_mut(&conn) else { return };
        o.alive = Some((now, wall));
        // Also the first plain one after a set (the game sends it at once): a silence under way
        // ends with it.
        let silence = o.ranked_beat.and_then(|beat| overdue(beat, now));
        o.ranked_beat = ranked.then_some((now, wall));
        let lag = if ranked { None } else { o.rtt.end(now) };
        let uid = o.user.uid;
        if let Some((from, to)) = silence {
            tracing::info!(conn, %uid, %from, %to, "ranked game silent on its connection");
            self.live.net_event(now, uid, NetEventKind::Silence, from, to, None, out);
        }
        if let Some(lag) = lag {
            self.live.net_event(now, uid, NetEventKind::Lag, lag.from, lag.to, Some((lag.peak, lag.base)), out);
        }
        let Some(Conn { state: State::Online(o), .. }) = self.conns.get_mut(&conn) else { return };
        if std::mem::take(&mut o.stalled) {
            let uid = o.user.uid;
            tracing::info!(conn, code = %o.code, "the game runs again");
            self.live.presence(now, uid, true, None, out);
        }
    }

    /// Ranked games silent for [`SILENCE_FLUSH`] past their due `game-alive`: the silence so far
    /// is written (the rest follows when one comes, or at the close).
    fn flush_ranked_silences(&mut self, now: Instant, out: &mut Vec<Output>) {
        let every = common::proto::GAME_ALIVE_RANKED_EVERY;
        let mut silent = Vec::new();
        for c in self.conns.values_mut() {
            let State::Online(o) = &mut c.state else { continue };
            let Some(beat) = o.ranked_beat else { continue };
            if now.saturating_duration_since(beat.0) < every + SILENCE_FLUSH {
                continue;
            }
            let Some((from, to)) = overdue(beat, now) else { continue };
            // The next piece starts where this one ends: as if a beat had come one interval before.
            o.ranked_beat = Some((now - every, to - chrono::Duration::from_std(every).unwrap_or_default()));
            silent.push((o.user.uid, from, to));
        }
        for (uid, from, to) in silent {
            tracing::info!(%uid, %from, %to, "ranked game silent on its connection");
            self.live.net_event(now, uid, NetEventKind::Silence, from, to, None, out);
        }
    }

    /// ENet's round trips ([`Input::Rtt`]): lags on Ranked players' connections.
    fn on_rtt(&mut self, now: Instant, wall: DateTime<Utc>, samples: Vec<(ConnId, u32)>, out: &mut Vec<Output>) {
        let mut lags = Vec::new();
        for (conn, rtt) in samples {
            let Some(Conn { state: State::Online(o), .. }) = self.conns.get_mut(&conn) else { continue };
            if rtt == 0 {
                continue;
            }
            if let Some(lag) = o.rtt.sample(now, wall, rtt, o.ranked_beat.is_some()) {
                lags.push((o.user.uid, lag));
            }
        }
        for (uid, lag) in lags {
            tracing::info!(%uid, from = %lag.from, to = %lag.to, peak = lag.peak, base = lag.base, "ranked game lagged on its connection");
            self.live.net_event(now, uid, NetEventKind::Lag, lag.from, lag.to, Some((lag.peak, lag.base)), out);
        }
    }

    /// Games that sent no `game-alive` for `game_stall` while connected: stopped running.
    fn find_stalled_games(&mut self, now: Instant, out: &mut Vec<Output>) {
        let stall = self.cfg.game_stall;
        let mut stalled = Vec::new();
        for (conn, c) in self.conns.iter_mut() {
            let State::Online(o) = &mut c.state else { continue };
            let Some((at, wall)) = o.alive else { continue };
            if o.stalled || now.saturating_duration_since(at) < stall {
                continue;
            }
            o.stalled = true;
            tracing::warn!(conn, code = %o.code, last_alive = %wall, "the game stopped running (no game-alive)");
            stalled.push((o.user.uid, wall));
        }
        for (uid, since) in stalled {
            self.live.presence(now, uid, true, Some(since), out);
        }
    }

    /// Every match made (a pairing, a room's start) can be streamed: the live book learns its
    /// players, with the names and codes of their online connections for the spectators' list.
    fn register_live_matches(&mut self, now: Instant, out: &mut Vec<Output>) {
        let mut more = Vec::new();
        for o in out.iter() {
            let Output::RecordMatch(m) = o else { continue };
            let names: HashMap<Uuid, (String, String)> = self
                .conns
                .values()
                .filter_map(|c| match &c.state {
                    State::Online(o) if m.players.contains(&o.user.uid) => {
                        Some((o.user.uid, (o.user.display_name.clone(), o.code.clone())))
                    }
                    _ => None,
                })
                .collect();
            self.live.register_match(now, m, names, &mut more);
        }
        out.extend(more);
    }

    /// Keeps the chat group of every room whose players changed in step with it: the players
    /// whose online connection can chat, in joining order (`room-<CODE>-<n>`).
    fn sync_room_chat(&mut self, out: &mut Vec<Output>) {
        for (code, serial) in self.rooms.take_changed() {
            let wanted: Vec<Candidate> = self
                .rooms
                .players(&code, serial)
                .into_iter()
                .filter_map(|(conn, _)| match self.conns.get(&conn) {
                    Some(Conn { state: State::Online(o), .. }) => o.candidate(conn),
                    _ => None,
                })
                .collect();
            self.chat.sync_room(&format!("room-{code}-{serial}"), &wanted, out);
        }
        // Brawl Mods rooms too: their members chat as a room's players do (docs/chat-protocol.md).
        for (code, serial) in self.mod_rooms.take_changed() {
            let wanted: Vec<Candidate> = self
                .mod_rooms
                .players(&code, serial)
                .into_iter()
                .filter_map(|conn| match self.conns.get(&conn) {
                    Some(Conn { state: State::Online(o), .. }) => o.candidate(conn),
                    _ => None,
                })
                .collect();
            self.chat.sync_room(&format!("mods-{code}-{serial}"), &wanted, out);
        }
    }

    fn send(out: &mut Vec<Output>, conn: ConnId, msg: &impl serde::Serialize) {
        let json = serde_json::to_string(msg).expect("protocol messages serialize");
        out.push(Output::Send { conn, json });
    }

    /// Refuses a ticket before it was accepted: `create-ticket-resp {error}`.
    fn refuse(&mut self, out: &mut Vec<Output>, conn: ConnId, msg: impl Into<String>) {
        let msg = msg.into();
        tracing::info!(conn, "ticket refused: {msg}");
        Self::send(out, conn, &CreateTicketResp::error(msg));
        self.finish(out, conn);
    }

    /// A real Wii with no account opened its sign-in screen (`docs/wii.md`, "Signing in").
    fn on_wii_signin(&mut self, now: Instant, conn: ConnId, w: &common::wii_signin::WiiSignin, out: &mut Vec<Output>) {
        let Some(c) = self.conns.get_mut(&conn) else { return };
        let Some(key) = common::chat::decode_hex_exact::<32>(&w.kx) else {
            return self.wii_signin_failed(conn, msg::INVALID_REQUEST, out);
        };
        if self.wii_code_limiter.check(&ip_key(c.addr.ip()), now).is_err() {
            return self.wii_signin_failed(conn, msg::TOO_MANY_CODES, out);
        }
        c.state = State::WiiSignin(key);
        out.push(Output::WiiSignin { conn });
    }

    fn on_wii_signin_step(
        &mut self,
        wall: DateTime<Utc>,
        conn: ConnId,
        step: crate::wii_signin::Step,
        out: &mut Vec<Output>,
    ) {
        use crate::wii_signin::Step;
        use common::wii_signin::{seal_account, WII_SIGNIN_ACCOUNT, WII_SIGNIN_CODE};
        let Some(Conn { state: State::WiiSignin(key), .. }) = self.conns.get(&conn) else { return };
        let user = match step {
            Step::Code(code) => {
                return Self::send(out, conn, &serde_json::json!({"type": WII_SIGNIN_CODE, "code": code}));
            }
            Step::Failed(why) => return self.wii_signin_failed(conn, why, out),
            Step::Approved(user) if user.is_banned(wall) => return self.wii_signin_failed(conn, msg::BANNED, out),
            Step::Approved(user) => user,
        };
        let Some(code) = user.connect_code.as_deref() else {
            return self.wii_signin_failed(conn, msg::NO_CONNECT_CODE, out);
        };
        let play_key = self.secret.derive(user.uid, user.play_key_version);
        let account = [&user.uid.to_string(), &play_key, code, &user.display_name];
        let Some((kx, sealed)) = seal_account(key, account) else {
            return self.wii_signin_failed(conn, msg::INVALID_REQUEST, out);
        };
        tracing::info!(conn, uid = %user.uid, "signed in on a Wii with a code, in the game");
        Self::send(out, conn, &serde_json::json!({"type": WII_SIGNIN_ACCOUNT, "kx": kx, "box": sealed}));
        self.finish(out, conn);
    }

    fn wii_signin_failed(&mut self, conn: ConnId, why: &str, out: &mut Vec<Output>) {
        tracing::info!(conn, "Wii sign-in ended: {why}");
        Self::send(out, conn, &serde_json::json!({"type": common::wii_signin::WII_SIGNIN_CODE, "error": why}));
        self.finish(out, conn);
    }

    /// Ends an accepted ticket: `get-ticket-resp {error}`.
    fn fail_ticket(&mut self, out: &mut Vec<Output>, conn: ConnId, msg: impl Into<String>, latest: Option<String>) {
        let msg = msg.into();
        tracing::info!(conn, "ticket ended: {msg}");
        Self::send(out, conn, &GetTicketResp::error(msg, latest));
        self.finish(out, conn);
    }

    fn finish(&mut self, out: &mut Vec<Output>, conn: ConnId) {
        if let Some(Conn { state: State::Waiting(w), .. }) = self.conns.get(&conn) {
            out.extend(search_ended(Instant::now(), w, false));
        }
        self.unindex(conn);
        self.chat.conn_gone(conn, out);
        let online = match self.conns.get(&conn) {
            Some(Conn { state: State::Online(o), .. }) => Some(o.clone()),
            _ => None,
        };
        if online.is_some() {
            self.live.conn_gone(Instant::now(), conn, out);
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.state = State::Done;
        }
        if let Some(o) = online {
            self.online_gone(Instant::now(), &o, out);
        }
        out.push(Output::Disconnect { conn });
        self.rooms.conn_gone(Instant::now(), conn, out);
        self.mod_rooms.conn_gone(conn, out);
    }

    /// Answers the room game tickets the room book gave up on (a start that timed out, a member
    /// who left during the start).
    fn fail_room_tickets(&mut self, out: &mut Vec<Output>) {
        for (conn, why) in self.rooms.take_failed_tickets() {
            if matches!(self.conns.get(&conn), Some(Conn { state: State::Waiting(_), .. })) {
                self.fail_ticket(out, conn, why, None);
            }
        }
    }

    /// A fatal error on an online connection (or a room message before `hello`): `error`, then
    /// the connection is closed.
    fn fail_online(&mut self, out: &mut Vec<Output>, conn: ConnId, msg: &str) {
        tracing::info!(conn, "online connection ended: {msg}");
        Self::send(out, conn, &serde_json::json!({"type": common::rooms::ERROR, "error": clamp_error(msg.into())}));
        self.finish(out, conn);
    }

    /// An account changed in the database. Banned: its online connection is told
    /// [`msg::BANNED`] and closed (its game leaves its room or match and stops trying to
    /// reconnect), and a waiting ticket ends the same way, so it is out of every room, queue and
    /// chat at once. Otherwise a new name reaches its room and chat group, and a mute its chat.
    fn on_account_changed(&mut self, now: Instant, wall: DateTime<Utc>, user: MmUser, out: &mut Vec<Output>) {
        let mine: Vec<(ConnId, bool)> = self
            .conns
            .iter()
            .filter_map(|(id, c)| match &c.state {
                State::Online(o) if o.user.uid == user.uid => Some((*id, true)),
                State::Waiting(w) if w.user.uid == user.uid => Some((*id, false)),
                _ => None,
            })
            .collect();
        if user.is_banned(wall) {
            if !mine.is_empty() {
                tracing::info!(uid = %user.uid, conns = mine.len(), "account banned: its connections end");
            }
            for (conn, online) in mine {
                if online {
                    self.rooms.banned(now, conn, out);
                    self.fail_online(out, conn, msg::BANNED);
                } else {
                    self.fail_ticket(out, conn, msg::BANNED, None);
                }
            }
            self.fail_room_tickets(out);
            return;
        }
        self.chat.set_muted(user.uid, user.chat_muted);
        let mut renamed = false;
        let mut room_named = false;
        let mut mods_room_named = false;
        for (conn, _) in mine {
            let Some(c) = self.conns.get_mut(&conn) else { continue };
            let held = match &mut c.state {
                State::Online(o) => &mut o.user,
                State::Waiting(w) => &mut w.user,
                _ => continue,
            };
            renamed |= held.display_name != user.display_name;
            room_named |= held.room_name != user.room_name;
            mods_room_named |= held.mods_room_name != user.mods_room_name;
            // The rest (play key version, rating) is read again with the next ticket.
            held.display_name = user.display_name.clone();
            held.chat_muted = user.chat_muted;
            held.room_name = user.room_name.clone();
            held.mods_room_name = user.mods_room_name.clone();
        }
        // The launcher named the account's rooms (`PUT /v1/me/room-name`): the room it hosts
        // shows the name in the room lists at the next status snapshot.
        if room_named {
            self.rooms.set_name(user.uid, user.room_name.as_deref());
        }
        if mods_room_named {
            self.mod_rooms.set_name(user.uid, user.mods_room_name.as_deref());
        }
        if renamed {
            tracing::info!(uid = %user.uid, "account renamed: its room and chat show the new name");
            self.rooms.rename(user.uid, &user.display_name, out);
            self.mod_rooms.rename(user.uid, &user.display_name, out);
            self.chat.rename(user.uid, &user.display_name, out);
        }
    }

    fn unindex(&mut self, conn: ConnId) {
        self.direct.retain(|_, c| *c != conn);
        self.unranked.retain(|c| *c != conn);
        self.ranked.retain(|c| *c != conn);
        self.twos.retain(|c| *c != conn);
    }

    fn on_connect(&mut self, now: Instant, conn: ConnId, addr: SocketAddr, out: &mut Vec<Output>) {
        let key = ip_key(addr.ip());
        let from_key = self.conns.values().filter(|c| ip_key(c.addr.ip()) == key).count();
        if from_key >= self.cfg.max_conns_per_ip {
            tracing::warn!(conn, %addr, from_key, "connection refused: too many from this address");
            // The game reads this as the answer to the ticket it sends next.
            Self::send(out, conn, &CreateTicketResp::error(msg::TOO_MANY_CONNECTIONS));
            out.push(Output::Close { conn });
            return;
        }
        self.conns.insert(conn, Conn { addr, since: now, state: State::Idle, open_port: None });
    }

    fn on_packet(&mut self, now: Instant, wall: DateTime<Utc>, conn: ConnId, data: &[u8], out: &mut Vec<Output>) {
        let Some(c) = self.conns.get(&conn) else { return };
        let online = match &c.state {
            State::Done => return,
            // One account lookup in flight per connection: the game never sends a second
            // ticket before the answer to its first.
            State::Validating(_) => return self.refuse(out, conn, msg::INVALID_REQUEST),
            // A sign-in screen has nothing more to say.
            State::WiiSignin(_) => return self.refuse(out, conn, msg::INVALID_REQUEST),
            State::Online(o) => Some(o.clone()),
            State::Idle | State::Waiting(_) => None,
        };
        if data.len() > MAX_PACKET {
            if online.is_some() {
                return self.fail_online(out, conn, msg::INVALID_REQUEST);
            }
            self.refuse(out, conn, msg::INVALID_REQUEST);
            return;
        }
        let parsed = parse_client_message(data);
        if let Some(o) = online {
            return self.on_online_packet(now, wall, conn, o, parsed, out);
        }
        let ticket = match parsed {
            Ok(ClientMessage::CreateTicket(t)) => t,
            Ok(ClientMessage::Hello(h)) => {
                if matches!(self.conns.get(&conn), Some(Conn { state: State::Waiting(_), .. })) {
                    return self.refuse(out, conn, msg::INVALID_REQUEST);
                }
                return self.on_hello(now, conn, *h, out);
            }
            Ok(
                ClientMessage::Room(_)
                | ClientMessage::Chat(_)
                | ClientMessage::Mods(_)
                | ClientMessage::Spectate(_)
                | ClientMessage::SpeedCheck(_)
                | ClientMessage::GameAlive { .. }
                | ClientMessage::AccountCall(_),
            ) => {
                // Rooms, chat, Brawl Mods rooms and spectating need an online connection: `hello`
                // first.
                return self.fail_online(out, conn, msg::NOT_LOGGED_IN);
            }
            Ok(ClientMessage::WiiSignin(w)) => {
                if matches!(self.conns.get(&conn), Some(Conn { state: State::Waiting(_), .. })) {
                    return self.refuse(out, conn, msg::INVALID_REQUEST);
                }
                return self.on_wii_signin(now, conn, &w, out);
            }
            Ok(ClientMessage::ModsEndpoint(probe)) => {
                // A Brawl Mods member's session, from its P2P socket: where its peers reach it.
                let addr = self.conns.get(&conn).map(|c| c.addr);
                let open = probe.open_port.filter(|p| *p >= common::port_check::PORT_MIN);
                let known = addr.is_some_and(|mut a| {
                    a.set_port(open.unwrap_or(a.port()));
                    self.mod_rooms.endpoint(&probe.token, a, probe.lan_addr(), out)
                });
                let resp = if known {
                    // `port`: the one mm saw, which tells the session whether its router changes it.
                    serde_json::json!({"type": common::mods::MODS_ENDPOINT_RESP, "port": addr.map(|a| a.port())})
                } else {
                    serde_json::json!({"type": common::mods::MODS_ENDPOINT_RESP, "error": crate::mod_rooms::NOT_FOUND})
                };
                Self::send(out, conn, &resp);
                self.conns.remove(&conn);
                out.push(Output::Disconnect { conn });
                return;
            }
            Ok(ClientMessage::Unknown(kind)) => {
                tracing::warn!(conn, %kind, "unknown message type");
                self.refuse(out, conn, msg::UNKNOWN_REQUEST);
                return;
            }
            Err(e) => {
                tracing::warn!(conn, "malformed packet: {e}");
                self.refuse(out, conn, msg::INVALID_REQUEST);
                return;
            }
        };
        // A second ticket on the same connection replaces the first.
        self.unindex(conn);
        self.on_create_ticket(now, conn, *ticket, out);
    }

    /// A packet on an online connection: `hello` and room requests only. Mistakes are answered
    /// (`room-error`) and the connection stays.
    fn on_online_packet(
        &mut self,
        now: Instant,
        wall: DateTime<Utc>,
        conn: ConnId,
        o: Online,
        parsed: Result<ClientMessage, common::proto::ParseError>,
        out: &mut Vec<Output>,
    ) {
        let room_error = |out: &mut Vec<Output>, op: &str, error: &str| {
            Self::send(
                out,
                conn,
                &RoomError { kind: common::rooms::ROOM_ERROR.into(), op: op.into(), error: error.into() },
            )
        };
        match parsed {
            Ok(ClientMessage::Room(Ok(req))) => {
                // Starting a game on a build older than the newest one: refused (red on the CSS),
                // so the player closes Dolphin and updates.
                if matches!(req, RoomRequest::Ready { ready: true, .. }) {
                    if let Some(latest) = self.outdated(&o.client) {
                        tracing::info!(conn, version = %o.client.app_version, %latest, "ready refused: out of date");
                        let text = self.update_message(&o.client, &latest);
                        return room_error(out, common::rooms::ROOM_READY, &text);
                    }
                }
                let who = MemberInfo {
                    uid: o.user.uid,
                    display_name: o.user.display_name.clone(),
                    connect_code: o.code.clone(),
                    room_name: o.user.room_name.clone(),
                    pair_room: o.pair_room,
                    netcode: o.client.netcode,
                    release: parse_version(&o.client.app_version),
                    game: o.client.game.clone(),
                    wii: o.client.wii(),
                };
                // Going to a room ends the match chat (the room's own group comes with the room).
                if matches!(req, RoomRequest::Create { .. } | RoomRequest::Join { .. }) {
                    self.chat.leave(o.user.uid, Some(GroupKind::Match), true, out);
                }
                self.rooms.request(now, conn, &who, req, out);
                self.fail_room_tickets(out);
            }
            Ok(ClientMessage::Room(Err(why))) => {
                tracing::warn!(conn, "bad room request: {why}");
                room_error(out, "invalid", msg::INVALID_REQUEST);
            }
            Ok(ClientMessage::Mods(Ok(req))) => {
                let who = MemberInfo {
                    uid: o.user.uid,
                    display_name: o.user.display_name.clone(),
                    connect_code: o.code.clone(),
                    room_name: o.user.mods_room_name.clone(),
                    pair_room: o.pair_room,
                    netcode: o.client.netcode,
                    release: parse_version(&o.client.app_version),
                    game: o.client.game.clone(),
                    wii: o.client.wii(),
                };
                // One room at a time: a mod room leaves the P+ room.
                if matches!(req, common::mods::ModsRequest::Create { .. } | common::mods::ModsRequest::Join { .. })
                    && self.rooms.room_of(conn).is_some()
                {
                    self.rooms.request(now, conn, &who, RoomRequest::Leave, out);
                    self.fail_room_tickets(out);
                }
                let rooms = &self.rooms;
                self.mod_rooms.request(now, conn, &who, req, &|c| rooms.has_code(c), out);
            }
            Ok(ClientMessage::Mods(Err(why))) => {
                tracing::warn!(conn, "bad mods request: {why}");
                Self::send(
                    out,
                    conn,
                    &RoomError { kind: common::mods::MODS_ERROR.into(), op: "invalid".into(), error: msg::INVALID_REQUEST.into() },
                );
            }
            Ok(ClientMessage::ModsEndpoint(_)) => room_error(out, common::mods::MODS_ENDPOINT, msg::INVALID_REQUEST),
            Ok(ClientMessage::WiiSignin(_)) => room_error(out, common::wii_signin::WII_SIGNIN, msg::INVALID_REQUEST),
            Ok(ClientMessage::Chat(req)) => self.on_chat(now, conn, &o, req, out),
            Ok(ClientMessage::Spectate(Ok(req))) => {
                if let common::spectate::SpectateRequest::End(e) = &req {
                    self.speed_report(&o, e, out);
                }
                self.live.request(now, conn, o.user.uid, req, out)
            }
            Ok(ClientMessage::SpeedCheck(Ok(check))) => {
                // Log only for now (docs/design/speed-check.md): recorded, nothing refused.
                if self.speed_check_limiter.check(&o.user.uid, now).is_err() {
                    return tracing::warn!(conn, uid = %o.user.uid, "speed check dropped: too many");
                }
                tracing::info!(
                    uid = %o.user.uid, mode = %check.mode, windows = ?check.windows, gaps = check.gaps,
                    backend = %check.backend, platform = %o.client.platform, engine = %o.client.engine_label(),
                    verdict = ?check.verdict(), "speed check"
                );
                out.push(Output::SpeedCheck(Box::new(SpeedCheckRecord {
                    uid: o.user.uid,
                    check,
                    app_version: o.client.app_version.clone(),
                    platform: o.client.platform.clone(),
                    engine: o.client.engine.clone(),
                    engine_version: o.client.engine_version.clone(),
                })));
            }
            // A newer build's or a broken one: nothing to answer (the game expects no reply).
            Ok(ClientMessage::SpeedCheck(Err(why))) => tracing::warn!(conn, "bad speed check: {why}"),
            Ok(ClientMessage::AccountCall(Ok(call))) => self.on_account_call(now, conn, &o, call, out),
            Ok(ClientMessage::AccountCall(Err(why))) => {
                tracing::warn!(conn, "bad account call: {why}");
                room_error(out, common::account_call::ACCOUNT_CALL, msg::INVALID_REQUEST);
            }
            Ok(ClientMessage::GameAlive { ranked }) => self.game_alive(now, wall, conn, ranked, out),
            Ok(ClientMessage::Spectate(Err((op, why)))) => {
                tracing::warn!(conn, "bad spectate request: {why}");
                Self::send(
                    out,
                    conn,
                    &common::spectate::SpectateErrorMsg {
                        kind: common::spectate::SPECTATE_ERROR.into(),
                        op: op.into(),
                        error: crate::live::errors::INVALID.into(),
                    },
                );
            }
            Ok(ClientMessage::Hello(_)) => Self::send(out, conn, &hello_ok(self.layout_of(conn))),
            Ok(ClientMessage::CreateTicket(_)) => Self::send(out, conn, &CreateTicketResp::error(msg::INVALID_REQUEST)),
            Ok(ClientMessage::Unknown(kind)) => room_error(out, &kind, msg::UNKNOWN_REQUEST),
            Err(e) => {
                tracing::warn!(conn, "malformed packet on an online connection: {e}");
                room_error(out, "invalid", msg::INVALID_REQUEST);
            }
        }
    }

    /// A console's call to accounts, made as the account this connection signed in as.
    fn on_account_call(
        &mut self,
        now: Instant,
        conn: ConnId,
        o: &Online,
        call: common::account_call::AccountCall,
        out: &mut Vec<Output>,
    ) {
        use common::account_call::{Call, TOO_MANY};
        let uid = o.user.uid;
        if self.account_call_limiter.check(&uid, now).is_err() {
            tracing::warn!(conn, %uid, "account call refused: too many");
            let body = serde_json::Value::Null;
            let refused = crate::account_calls::Answer { conn, id: call.id, code: TOO_MANY, body };
            return self.on_account_answer(refused, out);
        }
        let body = match call.call {
            Call::ReportGame | Call::ReportLeave => call.report_body(
                uid,
                &self.secret.derive(uid, o.user.play_key_version),
                &o.client.engine,
                &o.client.engine_version,
            ),
            Call::Result | Call::Rank => serde_json::Value::Null,
        };
        out.push(Output::AccountCall(Box::new(crate::account_calls::Job {
            conn,
            id: call.id,
            call: call.call,
            uid,
            match_id: call.match_id().to_string(),
            game: o.client.game.clone(),
            body,
        })));
    }

    fn on_account_answer(&mut self, a: crate::account_calls::Answer, out: &mut Vec<Output>) {
        if !matches!(self.conns.get(&a.conn), Some(Conn { state: State::Online(_), .. })) {
            return; // gone meanwhile: the console asks again on its next connection
        }
        let kind = common::account_call::ACCOUNT_CALL_RESP;
        Self::send(out, a.conn, &serde_json::json!({"type": kind, "id": a.id, "code": a.code, "body": a.body}));
    }

    /// A `spectate-end` with this PC's speed over the game: recorded when its player plays in that
    /// match (`speed_reports`).
    fn speed_report(&self, o: &Online, e: &common::spectate::EndReport, out: &mut Vec<Output>) {
        let Some(perf) = e.perf.clone() else { return };
        let Some(mode) = self.live.speed_mode(&e.match_id, o.user.uid) else { return };
        if perf.slow_game() {
            tracing::info!(
                uid = %o.user.uid, match_id = %e.match_id, mode, fps = perf.fps, own_late = perf.own_late,
                platform = %o.client.platform, engine = %o.client.engine_label(),
                "slow game: this player's PC could not keep full speed"
            );
        }
        out.push(Output::SpeedReport(Box::new(SpeedReportRecord {
            uid: o.user.uid,
            match_id: e.match_id.clone(),
            mode: mode.to_string(),
            game_uid: e.game_uid.clone(),
            set_game: e.set_game,
            end_method: e.end_method.clone(),
            perf,
            app_version: o.client.app_version.clone(),
            platform: o.client.platform.clone(),
            engine: o.client.engine.clone(),
            engine_version: o.client.engine_version.clone(),
        })));
    }

    /// A `chat-*` request on an online connection. Refusals are `chat-error`; the connection stays.
    fn on_chat(
        &mut self,
        now: Instant,
        conn: ConnId,
        o: &Online,
        req: Result<ChatRequest, (&'static str, String)>,
        out: &mut Vec<Output>,
    ) {
        let req = match req {
            Ok(req) => req,
            Err((op, why)) => {
                tracing::warn!(conn, "bad chat request: {why}");
                return chat_error(out, conn, op, msg::CHAT_INVALID);
            }
        };
        let Some(who) = o.candidate(conn) else {
            return chat_error(out, conn, req.op(), msg::CHAT_UPDATE);
        };
        match req {
            ChatRequest::Rejoin { group, members } => self.chat.rejoin(now, &who, &group, &members, out),
            req => self.chat.request(now, conn, o.user.uid, req, out),
        }
    }

    /// `hello`: the same checks as a ticket (version, uid, play key), then the connection stays
    /// open as an online connection.
    fn on_hello(&mut self, now: Instant, conn: ConnId, h: common::rooms::Hello, out: &mut Vec<Output>) {
        let mut client = ClientBuild::new(h.app_version, h.platform, &h.engine, &h.engine_version, h.netcode);
        if let Some(latest) = self.outdated(&client) {
            let text = self.update_message(&client, &latest);
            return self.refuse_hello(out, conn, &text, Some(latest.clone()));
        }
        match self.cfg.games.resolve(&h.game) {
            Ok(game) => client.game = self.cfg.games.record_id(game),
            Err(crate::games::UnknownGame(folder)) => {
                tracing::info!(conn, game = %h.game.chars().take(96).collect::<String>(), "hello refused: unknown game");
                return self.refuse_hello(out, conn, &msg::unknown_game(&folder), None);
            }
        }
        let Ok(uid) = Uuid::parse_str(h.user.uid.trim()) else {
            return self.refuse_hello(out, conn, msg::NOT_LOGGED_IN, None);
        };
        if h.user.play_key.is_empty() || h.user.play_key.len() > 128 {
            return self.refuse_hello(out, conn, msg::NOT_LOGGED_IN, None);
        }
        let Some(addr) = self.conns.get(&conn).map(|c| c.addr) else { return };
        if self.ip_limiter.check(&ip_key(addr.ip()), now).is_err() {
            return self.refuse_hello(out, conn, msg::TOO_MANY_SEARCHES, None);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let pending = Pending {
            seq,
            since: now,
            play_key: h.user.play_key,
            mode: Mode::Direct,
            target: None,
            lan: String::new(),
            hello: true,
            room: None,
            client,
            // A malformed key is ignored: the connection works, it just can't chat.
            chat_key: common::chat::parse_identity_key(&h.chat_key),
            game_alive: h.game_alive,
            pair_room: h.pair_room,
            twos: None,
            ranked_avoid: None,
            ipv6_token: None,
            also: Vec::new(),
        };
        if let Some(c) = self.conns.get_mut(&conn) {
            c.state = State::Validating(pending);
        }
        out.push(Output::FetchUser { conn, seq, uid });
    }

    /// An online connection's build's places on its screens (games.json `layout`, for its
    /// `hello-resp`); none for P+'s art and for a connection that is not online.
    /// The connection's build's layout, its id and its banned characters ([`BuildOfConn`]).
    fn layout_of(&self, conn: ConnId) -> BuildOfConn {
        match self.conns.get(&conn) {
            Some(Conn { state: State::Online(o), .. }) => {
                let g = self.cfg.games.get(&o.client.game);
                (
                    self.hello_layout(g),
                    (!o.client.game.is_empty()).then(|| o.client.game.clone()),
                    g.banned_characters.clone(),
                )
            }
            _ => (None, None, Vec::new()),
        }
    }

    /// A build's `hello-resp` layout: games.json's, and with auto L-cancel on in its Unranked
    /// rules (Cobalt's), `autoLCancel` 1, which the game plays before a match has rules of its own
    /// (the waiting room's practice match; before, it played P+'s, off, there). Off: nothing
    /// added, as the game's own default is off.
    fn hello_layout(&self, g: &crate::games::Game) -> Option<common::rooms::Layout> {
        let mut layout = g.layout.clone();
        if self.cfg.games.rules(g, Mode::Unranked, &self.cfg.rulesets).rules.auto_l_cancel {
            layout.get_or_insert_with(Default::default).auto_l_cancel = Some([1.0]);
        }
        layout
    }

    /// Refuses a `hello`: `hello-resp {error}`, then the connection is closed.
    fn refuse_hello(&mut self, out: &mut Vec<Output>, conn: ConnId, msg: &str, latest: Option<String>) {
        tracing::info!(conn, "hello refused: {msg}");
        Self::send(
            out,
            conn,
            &HelloResp {
                kind: common::rooms::HELLO_RESP.into(),
                error: Some(clamp_error(msg.into())),
                latest_version: latest,
                game_alive: false,
                layout: None,
                game: None,
                banned_characters: Vec::new(),
            },
        );
        self.finish(out, conn);
    }

    fn on_create_ticket(&mut self, now: Instant, conn: ConnId, t: CreateTicket, out: &mut Vec<Output>) {
        let Some(mode) = Mode::from_u8(t.search.mode) else {
            return self.refuse(out, conn, msg::UNKNOWN_MODE);
        };
        let unsupported = match mode {
            // Mode 3 is a room's game ticket (the room code in `search.connectCode`).
            Mode::Direct | Mode::Unranked | Mode::Ranked | Mode::Teams | Mode::Twos => None,
            Mode::Party => Some("Party"),
        };
        if let Some(name) = unsupported {
            return self.refuse(out, conn, msg::not_available(name));
        }
        let mut client = ClientBuild::new(t.app_version, t.platform, &t.engine, &t.engine_version, t.netcode);
        if let Some(latest) = self.outdated(&client) {
            let text = self.update_message(&client, &latest);
            return self.refuse(out, conn, text);
        }
        // The build of the game: a mod must be one mm knows, and plays only its own modes.
        match self.cfg.games.resolve(&t.game) {
            Ok(game) => {
                if !self.cfg.games.plays(game, mode) {
                    let name = match mode {
                        Mode::Ranked => "Ranked",
                        Mode::Twos => "2v2",
                        Mode::Unranked => "Unranked",
                        Mode::Direct => "Direct",
                        Mode::Teams | Mode::Party => "Rooms",
                    };
                    return self.refuse(out, conn, msg::mode_not_on(name, &game.name));
                }
                client.game = self.cfg.games.record_id(game);
            }
            Err(crate::games::UnknownGame(folder)) => {
                tracing::info!(conn, game = %t.game.chars().take(96).collect::<String>(), "ticket refused: unknown game");
                return self.refuse(out, conn, msg::unknown_game(&folder));
            }
        }
        let Ok(uid) = Uuid::parse_str(t.user.uid.trim()) else {
            return self.refuse(out, conn, msg::NOT_LOGGED_IN);
        };
        if t.user.play_key.is_empty() || t.user.play_key.len() > 128 {
            return self.refuse(out, conn, msg::NOT_LOGGED_IN);
        }
        // Queue modes send an empty code; whatever they send is ignored.
        let target = match mode {
            Mode::Direct => match decode_search_code(&t.search.connect_code) {
                Ok(c) => Some(c),
                Err(_) => return self.refuse(out, conn, msg::INVALID_CODE),
            },
            _ => None,
        };
        let room = match mode {
            Mode::Teams => match decode_room_search_code(&t.search.connect_code) {
                Some(code) => Some(code),
                None => return self.refuse(out, conn, msg::ROOM_NOT_FOUND),
            },
            _ => None,
        };
        // 2v2: the party (none: searching alone, outside one), and what a search started again
        // after a failed connect says.
        let twos = match mode {
            Mode::Twos => Some(TwosSearch {
                party: if t.search.connect_code.is_empty() {
                    None
                } else {
                    match decode_room_search_code(&t.search.connect_code) {
                        Some(code) => Some(code),
                        None => return self.refuse(out, conn, msg::ROOM_NOT_FOUND),
                    }
                },
                requeue: t.search.requeue,
                avoid: t.search.avoid.iter().take(3).filter_map(|u| Uuid::parse_str(u.trim()).ok()).collect(),
                after: t.search.after.clone().filter(|m| m.len() <= 128),
            }),
            _ => None,
        };
        // Ranked: the opponent of the last set, which ended in its ping check.
        let ranked_avoid = match mode {
            Mode::Ranked => t
                .search
                .avoid
                .first()
                .and_then(|u| Uuid::parse_str(u.trim()).ok())
                .map(|u| (u, t.search.after.clone().filter(|m| m.len() <= 128))),
            _ => None,
        };
        // A search of several games: the other games it plays, each checked as the ticket's own game is. One
        // that is not known, does not play the mode, or is the ticket's own game is left out, not refused.
        let mut also: Vec<(String, String)> = Vec::new();
        if matches!(mode, Mode::Unranked | Mode::Ranked) {
            for key in t.search.games.iter().take(MAX_SEARCH_GAMES) {
                let Ok(game) = self.cfg.games.resolve(key) else { continue };
                let id = self.cfg.games.record_id(game);
                if !self.cfg.games.plays(game, mode) || id == client.game || also.iter().any(|(x, _)| *x == id) {
                    continue;
                }
                also.push((id, key.chars().take(crate::games::MAX_KEY_LEN).collect()));
            }
        }
        let Some(addr) = self.conns.get(&conn).map(|c| c.addr) else { return };
        // The game cannot use an IPv6 peer address (it splits `ipAddress` on ':'), and an empty
        // one crashes older clients, so such tickets are refused before they can be matched.
        if to_v4(addr).is_none() {
            return self.refuse(out, conn, msg::NEEDS_IPV4);
        }
        if self.ip_limiter.check(&ip_key(addr.ip()), now).is_err() {
            return self.refuse(out, conn, msg::TOO_MANY_SEARCHES);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let pending = Pending {
            seq,
            since: now,
            play_key: t.user.play_key,
            mode,
            target,
            lan: sanitize_lan_addr(&t.ip_address_lan),
            hello: false,
            room,
            client,
            chat_key: None,
            game_alive: false,
            pair_room: false,
            twos,
            ranked_avoid,
            ipv6_token: t.ipv6_token.filter(|k| common::probe6::valid_token(k)),
            also,
        };
        if let Some(c) = self.conns.get_mut(&conn) {
            c.state = State::Validating(pending);
            c.open_port = t.open_port.filter(|p| *p >= common::port_check::PORT_MIN);
        }
        out.push(Output::FetchUser { conn, seq, uid });
    }

    fn on_user(
        &mut self,
        now: Instant,
        wall: DateTime<Utc>,
        conn: ConnId,
        seq: u64,
        result: FetchResult,
        out: &mut Vec<Output>,
    ) {
        let Some(c) = self.conns.get(&conn) else { return };
        let State::Validating(p) = &c.state else { return };
        if p.seq != seq {
            return;
        }
        let p = p.clone();
        let user = match result {
            FetchResult::Found(u) => u,
            FetchResult::NotFound => return self.refuse(out, conn, msg::ACCOUNT_NOT_FOUND),
            FetchResult::Error(e) => {
                tracing::error!("account lookup failed: {e}");
                return self.refuse(out, conn, msg::UNAVAILABLE);
            }
        };
        if p.hello {
            return self.on_hello_user(now, wall, conn, p, user, out);
        }
        if !self.secret.verify(user.uid, user.play_key_version, &p.play_key) {
            return self.refuse(out, conn, msg::LOGIN_EXPIRED);
        }
        // A party ticket (a room game ticket naming a 2v2 party): the pair room of a party that
        // searches, beside the player's 2v2 ticket. It replaces no ticket and is no search.
        if let Some(party) = p.room.clone().filter(|code| self.rooms.is_party(code)) {
            return self.on_pair_ticket(now, wall, conn, p, user, party, out);
        }
        // A new search (of any mode) ends the account's match chat; only a verified ticket can.
        self.chat.leave(user.uid, Some(GroupKind::Match), true, out);
        // Only after the play key: otherwise anyone knowing a uid (opponents see it) could keep
        // that account from searching. A room's game ticket is accepted only from a member of a
        // starting room, so it needs no limit of its own (and must not be held up by one).
        // The search a held pair's player makes in the game the pair plays (a `play-in` switched the game there, a
        // launcher search handed it off) is the pair's own, made seconds after the one before: not limited.
        let held = self
            .reserved
            .get(&user.uid)
            .is_some_and(|r| r.until > now && r.mode == p.mode && r.game == p.client.game);
        if p.room.is_none() && !held && self.ticket_limiter.check(&user.uid, now).is_err() {
            return self.refuse(out, conn, msg::SEARCHING_TOO_OFTEN);
        }
        if user.is_banned(wall) {
            return self.refuse(out, conn, msg::BANNED);
        }
        // Sets ended on this player's own end (common::ranked::COOLDOWN_FAULTS in a day), or a
        // `cooldowns` row: Ranked sets cancelled for desyncs against two opponents in a day
        // (common::ranked::DESYNC_OPPONENTS), or `pp-admin cooldown add`.
        if let Some(left) = user.ranked_cooldown(wall).filter(|_| p.mode == Mode::Ranked && p.room.is_none()) {
            let reason = user.ranked_cooldown_reason.as_deref();
            tracing::info!(conn, uid = %user.uid, until = ?user.ranked_cooldown_until, ?reason, "ranked search in a cooldown");
            let text = match reason {
                Some(cooldown::REASON_DESYNC) => msg::desync_cooldown(&cooldown::left_in_words(left)),
                Some(cooldown::REASON_FAULTS) | None => msg::ranked_cooldown(((left.num_seconds() + 59) / 60).max(1)),
                Some(_) => msg::cooldown(&cooldown::left_in_words(left)),
            };
            return self.refuse(out, conn, text);
        }
        let Some(code) = user.connect_code.clone() else {
            return self.refuse(out, conn, msg::NO_CONNECT_CODE);
        };
        let target = p.target.as_ref().map(|t| t.to_string()).unwrap_or_default();
        if p.mode == Mode::Direct && target == code {
            return self.refuse(out, conn, msg::OWN_CODE);
        }
        // A 2v2 ticket for a party: the party takes it first (its player searches with this one, so
        // the older ticket replaced below no longer counts as the party's search).
        if let Some(party) = p.twos.as_ref().and_then(|t| t.party.clone()) {
            if let Err(e) = self.rooms.party_ticket(conn, user.uid, &party, out) {
                return self.refuse(out, conn, e);
            }
        }
        // One active ticket per account: a newer search replaces an older one.
        let older: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(id, c)| **id != conn && matches!(&c.state, State::Waiting(w) if w.user.uid == user.uid))
            .map(|(id, _)| *id)
            .collect();
        for old in older {
            self.fail_ticket(out, old, msg::REPLACED, None);
        }
        if let Some(room) = p.room.clone() {
            return self.on_room_ticket(now, wall, conn, p, user, code, room, out);
        }
        Self::send(out, conn, &CreateTicketResp::ok());
        let Some(c) = self.conns.get_mut(&conn) else { return };
        let region = self.cfg.regions.region_of(c.addr);
        let loc = self.cfg.geoip.locate(c.addr);
        let uid = user.uid;
        // The ticket of a search of several games that switched to its pair's game (`play_elsewhere`): the same
        // search goes on, from when it started. Else the pair would serve the rematch hold a second time after the
        // switch (two who had just played each other: a minute more, staging 2026-12-08).
        // (Its search of the pair's game: it arrived, [`Engine::blocking_hold`].)
        let since = self
            .reserved
            .get_mut(&uid)
            .filter(|r| r.until > now && r.mode == p.mode && r.game == p.client.game)
            .and_then(|r| {
                r.arrived = true;
                r.since.take()
            })
            .unwrap_or(now);
        c.state = State::Waiting(Waiting {
            since,
            user,
            code: code.clone(),
            mode: p.mode,
            target: target.clone(),
            started: wall,
            lan: p.lan,
            region: region.clone(),
            loc,
            client: p.client.clone(),
            party: p.twos.as_ref().and_then(|t| t.party.clone()),
            requeue: p.twos.as_ref().is_some_and(|t| t.requeue),
            addr6: self.ipv6_seen.get(p.ipv6_token.as_deref().unwrap_or_default()).map(|(a, _)| *a),
            ipv6_token: p.ipv6_token.clone(),
            ladder: self.cfg.games.ladder(&p.client.game),
            game: p.client.game.clone(),
            also: p.also.clone(),
        });
        self.fail_room_tickets(out);
        if let Some(t) = p.twos {
            self.twos_failed_connect(now, uid, &t, out);
            let rating = self.conns.get(&conn).and_then(|c| match &c.state {
                State::Waiting(w) => Some(w.user.twos_rating.round()),
                _ => None,
            });
            tracing::info!(conn, %code, %region, ?loc, ?rating, party = ?t.party, requeue = t.requeue,
                queued = self.twos.len() + 1, "2v2 ticket waiting");
            if t.requeue {
                self.twos.insert(0, conn);
            } else {
                self.twos.push(conn);
            }
            self.group_twos(now, wall, out);
        } else if p.mode == Mode::Unranked {
            // The hidden Unranked rating.
            let rating = self.conns.get(&conn).and_then(|c| match &c.state {
                State::Waiting(w) => Some(w.user.unranked_rating.round()),
                _ => None,
            });
            tracing::info!(conn, %code, %region, ?loc, ?rating, queued = self.unranked.len() + 1, "unranked ticket waiting");
            self.forget_failed_opponent(now, uid);
            self.unranked.push(conn);
            self.pair_queue(Mode::Unranked, now, wall, out);
        } else if p.mode == Mode::Ranked {
            if let Some((other, after)) = &p.ranked_avoid {
                self.ranked_ping_declined(now, uid, *other, after.as_deref());
            }
            let rating = self.conns.get(&conn).and_then(|c| match &c.state {
                State::Waiting(w) => Some(w.user.ranked_standing(&w.ladder).0),
                _ => None,
            });
            tracing::info!(conn, %code, %region, ?loc, ?rating, queued = self.ranked.len() + 1, "ranked ticket waiting");
            let games = std::iter::once(p.client.game.clone()).chain(p.also.iter().map(|(id, _)| id.clone())).collect();
            self.record_ranked_arrival(now, uid, loc, games);
            // After `ranked_ping_declined`, which needs the last opponent a quick CANCEL forgets.
            self.forget_failed_opponent(now, uid);
            self.ranked.push(conn);
            self.pair_queue(Mode::Ranked, now, wall, out);
        } else {
            tracing::info!(conn, %code, %target, "direct ticket waiting");
            self.direct.insert((code, target), conn);
            self.try_pair(now, wall, conn, out);
        }
    }

    /// The account behind a `hello` is known: verify it and open the online connection.
    fn on_hello_user(
        &mut self,
        now: Instant,
        wall: DateTime<Utc>,
        conn: ConnId,
        p: Pending,
        user: MmUser,
        out: &mut Vec<Output>,
    ) {
        if !self.secret.verify(user.uid, user.play_key_version, &p.play_key) {
            return self.refuse_hello(out, conn, msg::LOGIN_EXPIRED, None);
        }
        if self.hello_limiter.check(&user.uid, now).is_err() {
            return self.refuse_hello(out, conn, msg::TOO_MANY_REQUESTS, None);
        }
        if user.is_banned(wall) {
            return self.refuse_hello(out, conn, msg::BANNED, None);
        }
        let Some(code) = user.connect_code.clone() else {
            return self.refuse_hello(out, conn, msg::NO_CONNECT_CODE, None);
        };
        // One online connection per account: a newer game replaces the older one (which leaves
        // its room).
        let older: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(id, c)| **id != conn && matches!(&c.state, State::Online(o) if o.user.uid == user.uid))
            .map(|(id, _)| *id)
            .collect();
        for old in older {
            self.fail_online(out, old, msg::SIGNED_IN_ELSEWHERE);
        }
        self.fail_room_tickets(out);
        tracing::info!(conn, %code, chat = p.chat_key.is_some(), engine = %p.client.engine_label(), "online");
        if let Some(key) = p.chat_key {
            out.push(Output::RecordChatKey { uid: user.uid, key });
        }
        let uid = user.uid;
        self.chat.set_muted(uid, user.chat_muted);
        if let Some(c) = self.conns.get_mut(&conn) {
            c.state = State::Online(Online {
                user,
                code,
                client: p.client,
                chat_key: p.chat_key,
                alive: p.game_alive.then_some((now, wall)),
                stalled: false,
                ranked_beat: None,
                rtt: RttWatch::default(),
                pair_room: p.pair_room,
                since: now,
            });
        }
        if let Some(Conn { state: State::Online(o), .. }) = self.conns.get(&conn) {
            self.live.named(uid, &o.user.display_name, &o.code);
        }
        self.live.presence(now, uid, true, None, out);
        Self::send(out, conn, &hello_ok(self.layout_of(conn)));
        self.send_emissary_update(out, conn);
    }

    /// A room's game ticket from a verified account.
    #[allow(clippy::too_many_arguments)]
    /// A party ticket (`RoomBook::pair_ticket`, `docs/design/2v2.md`, "The pair room"): waits for
    /// the partner's, then both get their `get-ticket-resp` and are done. No match is recorded.
    #[allow(clippy::too_many_arguments)]
    fn on_pair_ticket(
        &mut self,
        now: Instant,
        wall: DateTime<Utc>,
        conn: ConnId,
        p: Pending,
        user: MmUser,
        party: String,
        out: &mut Vec<Output>,
    ) {
        if user.is_banned(wall) {
            return self.refuse(out, conn, msg::BANNED);
        }
        let Some(code) = user.connect_code.clone() else {
            return self.refuse(out, conn, msg::NO_CONNECT_CODE);
        };
        let Some(addr) = self.conns.get(&conn).and_then(|c| to_v4(c.addr)) else { return };
        let addr6 = self.addr6_of(p.ipv6_token.as_deref());
        let mut outcome = match self.rooms.pair_ticket(conn, addr, addr6, p.lan.clone(), user.uid, &party) {
            Ok(o) => o,
            Err(e) => return self.refuse(out, conn, e),
        };
        self.tell_matched_open_ports(&mut outcome.matched);
        Self::send(out, conn, &CreateTicketResp::ok());
        let region = self.cfg.regions.region_of(SocketAddr::V4(addr));
        if let Some(c) = self.conns.get_mut(&conn) {
            c.state = State::Waiting(Waiting {
                since: now,
                user,
                code,
                mode: Mode::Teams,
                target: party.clone(),
                started: wall,
                ladder: self.cfg.games.ladder(&p.client.game),
                game: p.client.game.clone(),
                also: Vec::new(),
                lan: p.lan,
                region,
                loc: None,
                client: p.client.clone(),
                party: None,
                requeue: false,
                ipv6_token: None,
                addr6: None,
            });
        }
        if let Some(old) = outcome.replaced {
            self.fail_ticket(out, old, msg::REPLACED, None);
        }
        for (c, resp) in &outcome.matched {
            Self::send(out, *c, resp);
        }
        for (c, _) in &outcome.matched {
            self.finish(out, *c);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_room_ticket(
        &mut self,
        now: Instant,
        wall: DateTime<Utc>,
        conn: ConnId,
        p: Pending,
        user: MmUser,
        code: String,
        room: String,
        out: &mut Vec<Output>,
    ) {
        let Some(addr) = self.conns.get(&conn).and_then(|c| to_v4(c.addr)) else { return };
        let addr6 = self.addr6_of(p.ipv6_token.as_deref());
        // (The ticket comes on its own connection: its game must be the build the room plays.)
        if self.rooms.game_of(&room).is_some_and(|g| g != p.client.game) {
            return self.refuse(out, conn, msg::ROOM_OTHER_GAME);
        }
        let mut outcome = match self.rooms.ticket(conn, addr, addr6, p.lan.clone(), user.uid, &room) {
            Ok(o) => o,
            Err(e) => return self.refuse(out, conn, e),
        };
        self.tell_matched_open_ports(&mut outcome.matched);
        Self::send(out, conn, &CreateTicketResp::ok());
        let region = self.cfg.regions.region_of(SocketAddr::V4(addr));
        if let Some(c) = self.conns.get_mut(&conn) {
            c.state = State::Waiting(Waiting {
                since: now,
                user,
                code,
                mode: Mode::Teams,
                target: room.clone(),
                started: wall,
                ladder: self.cfg.games.ladder(&p.client.game),
                game: p.client.game.clone(),
                also: Vec::new(),
                lan: p.lan,
                region,
                loc: None,
                client: p.client.clone(),
                party: None,
                requeue: false,
                ipv6_token: None,
                addr6: None,
            });
        }
        if let Some(old) = outcome.replaced {
            self.fail_ticket(out, old, msg::REPLACED, None);
        }
        if outcome.matched.is_empty() {
            return;
        }
        for (c, resp) in &outcome.matched {
            Self::send(out, *c, resp);
        }
        if let Some(rec) = outcome.record {
            // Which engine each player's game runs (the "room matched" line has their codes).
            let engines: Vec<String> = outcome
                .matched
                .iter()
                .filter_map(|(c, _)| match self.conns.get(c).map(|c| &c.state) {
                    Some(State::Waiting(w)) => Some(format!("{} {}", w.code, w.client.engine_label())),
                    _ => None,
                })
                .collect();
            tracing::info!(match_id = %rec.match_id, ?engines, "room match engines");
            // For the match history (`docs/rooms-protocol.md` §3): the players' games report it.
            let mut regions: Vec<String> = outcome
                .matched
                .iter()
                .filter_map(|(c, _)| match self.conns.get(c).map(|c| &c.state) {
                    Some(State::Waiting(w)) => Some(w.region.clone()),
                    _ => None,
                })
                .collect();
            regions.sort_unstable();
            regions.dedup();
            out.push(Output::RecordMatch(Box::new(MatchRecord {
                match_id: rec.match_id,
                mode: Mode::Teams,
                players: rec.players,
                host: rec.host,
                stages: rec.stages,
                region: regions.join("+"),
                room: Some(rec.room),
                ladder: self.cfg.games.ladder(&rec.game),
                game: rec.game,
                pairs: [0; 4],
            })));
        }
        for (c, _) in &outcome.matched {
            self.finish(out, *c);
        }
        self.rooms.announce(&room, out);
    }

    fn on_tick(&mut self, now: Instant, wall: DateTime<Utc>, out: &mut Vec<Output>) {
        self.refresh_feed(now);
        self.refresh_geoip(now);
        let mut expired = Vec::new();
        let mut auth_late = Vec::new();
        let mut idle = Vec::new();
        let mut waiting = Vec::new();
        for (id, c) in &self.conns {
            match &c.state {
                State::Idle if now.saturating_duration_since(c.since) >= self.cfg.idle_timeout => idle.push(*id),
                State::Waiting(w) if now.saturating_duration_since(w.since) >= self.cfg.ticket_ttl => {
                    expired.push((*id, w.mode, w.target.clone()))
                }
                State::Waiting(w) if w.mode == Mode::Direct => waiting.push(*id),
                // Room game tickets end with their room's start (`RoomBook::tick`).
                State::Validating(p) if now.saturating_duration_since(p.since) >= self.cfg.auth_timeout => {
                    auth_late.push(*id)
                }
                _ => {}
            }
        }
        for id in idle {
            self.refuse(out, id, msg::NO_REQUEST);
        }
        for id in auth_late {
            self.refuse(out, id, msg::UNAVAILABLE);
        }
        for (id, mode, target) in expired {
            let text = if mode == Mode::Direct { msg::did_not_connect(&target) } else { msg::NO_OPPONENT.to_string() };
            self.fail_ticket(out, id, text, None);
        }
        // Retry pairs that were held back by the re-pair backoff, and queued tickets whose
        // region search, rating band or ping limit has widened or whose rematch hold is over.
        waiting.sort_unstable();
        for id in waiting {
            self.try_pair(now, wall, id, out);
        }
        self.pair_queue(Mode::Unranked, now, wall, out);
        self.pair_queue(Mode::Ranked, now, wall, out);
        self.group_twos(now, wall, out);
        let avoid = self.cfg.twos_avoid;
        self.twos_avoid.retain(|_, at| now.saturating_duration_since(*at) < avoid);
        let avoid = self.cfg.ranked_avoid;
        self.ranked_avoid.retain(|_, at| now.saturating_duration_since(*at) < avoid);
        let hold = self.cfg.unconnectable_hold;
        self.unconnectable.retain(|_, at| now.saturating_duration_since(*at) < hold);
        self.twos_matches.retain(|_, (_, at)| now.saturating_duration_since(*at) < TWOS_MATCH_MEMORY);
        let window = self.cfg.requeue_window;
        let hold = self.cfg.unconnectable_hold;
        self.history.retain(|_, h| {
            now.saturating_duration_since(h.last_match) < if h.failed { window.max(hold) } else { window }
        });
        let memory = self.cfg.rematch_memory;
        self.last_opponent.retain(|_, l| now.saturating_duration_since(l.at) < memory);
        for (code, match_id) in self.rooms.tournament_games() {
            self.rooms.game_characters(&code, &self.live.match_characters(&match_id));
        }
        self.rooms.tick(now, out);
        self.mod_rooms.tick(now, out);
        self.fail_room_tickets(out);
        self.live.tick(now, out);
        self.find_stalled_games(now, out);
        self.flush_ranked_silences(now, out);
        // Room members watching their room's game (`room-watch`): its chunks as they are kept.
        let stops = self.rooms.take_watch_stops();
        let targets = self.rooms.watch_targets();
        self.live.feed_watchers(&targets, &stops, out);
    }

    fn try_pair(&mut self, now: Instant, wall: DateTime<Utc>, conn: ConnId, out: &mut Vec<Output>) {
        let Some(Conn { state: State::Waiting(me), .. }) = self.conns.get(&conn) else { return };
        let Some(&other) = self.direct.get(&(me.target.clone(), me.code.clone())) else { return };
        let Some(Conn { state: State::Waiting(them), .. }) = self.conns.get(&other) else { return };
        let key = pair_key(me.user.uid, them.user.uid);
        let (my_code, their_code) = (me.code.clone(), them.code.clone());
        // Games that cannot play each other (`ClientBuild::netcode`): each is told the other's is
        // another version, instead of a match that ends at its barrier.
        let (mine, theirs) = (me.client.netcode, them.client.netcode);
        if mine != theirs {
            tracing::info!(%my_code, %their_code, mine, theirs, "Direct pair refused: netcode differs");
            self.fail_ticket(out, conn, msg::netcode_differs(&their_code, theirs > mine), None);
            self.fail_ticket(out, other, msg::netcode_differs(&my_code, mine > theirs), None);
            return;
        }
        let searched = me.since.min(them.since);
        // Two builds of the game can't play each other: each is told what the other plays.
        if me.game != them.game {
            let (mine, theirs) =
                (self.cfg.games.get(&me.game).name.clone(), self.cfg.games.get(&them.game).name.clone());
            tracing::info!(%my_code, %their_code, %mine, %theirs, "direct: two builds of the game");
            self.fail_ticket(out, conn, msg::other_game(&their_code, &theirs), None);
            self.fail_ticket(out, other, msg::other_game(&my_code, &mine), None);
            return;
        }

        if let Some(h) = self.history.get(&key).copied() {
            if self.failed_connect(now, &h, searched) {
                // Both searched for each other again right after a match: the
                // P2P connect failed. Space the retries out, and give up after a few.
                let failures = h.failures + 1;
                if failures >= self.cfg.max_connect_failures {
                    self.history.remove(&key);
                    let n = failures;
                    tracing::info!(%my_code, %their_code, tries = n, "giving up on a pair that cannot connect");
                    self.fail_ticket(out, conn, msg::cannot_connect(&their_code), None);
                    self.fail_ticket(out, other, msg::cannot_connect(&my_code), None);
                    return;
                }
                let not_before = h.last_match + P2P_CONNECT_WINDOW + self.cfg.repair_backoff * failures;
                if now < not_before {
                    return; // on_tick retries
                }
                self.history.insert(key, PairHistory { last_match: now, failures, failed: false });
            } else {
                self.history.insert(key, PairHistory { last_match: now, failures: 0, failed: false });
            }
        } else {
            self.history.insert(key, PairHistory { last_match: now, failures: 0, failed: false });
        }
        self.make_match(now, wall, &[conn, other], None, out);
    }

    fn queue(&self, mode: Mode) -> &Vec<ConnId> {
        if mode == Mode::Ranked {
            &self.ranked
        } else {
            &self.unranked
        }
    }

    /// Pairs the tickets of a queue (Unranked or Ranked) until no pair is possible.
    fn pair_queue(&mut self, mode: Mode, now: Instant, wall: DateTime<Utc>, out: &mut Vec<Output>) {
        self.end_impossible_holds(mode, now);
        while let Some((a, b, game, boost)) = self.next_queue_pair(mode, now) {
            let (ua, ub, both_in) = match (self.conns.get(&a), self.conns.get(&b)) {
                (Some(Conn { state: State::Waiting(x), .. }), Some(Conn { state: State::Waiting(y), .. })) => {
                    if let Some(b) = boost {
                        let (waiter, other) = if x.since <= y.since { (x, y) } else { (y, x) };
                        tracing::info!(waiter = %waiter.code, other = %other.code, %game, ping_ms = b.ping.round(),
                            waited_s = now.saturating_duration_since(waiter.since).as_secs(),
                            closer_expected = format!("{:.2}", b.closer),
                            "ranked pair above the ping limit: the best the waiter is likely to get");
                    }
                    (x.user.uid, y.user.uid, x.game == game && y.game == game)
                }
                _ => break,
            };
            // A search of several games found its pair in a game one of them does not run: that one switches
            // to it and searches there, and the two are held for each other meanwhile.
            if !both_in {
                let before = self.queue(mode).len();
                self.play_elsewhere(now, mode, [a, b], &game, out);
                if self.queue(mode).len() == before {
                    break;
                }
                continue;
            }
            let failures = self.failures_in_a_row(now, ua, ub);
            self.history.insert(pair_key(ua, ub), PairHistory { last_match: now, failures, failed: false });
            let before = self.queue(mode).len();
            self.make_match(now, wall, &[a, b], None, out);
            if self.queue(mode).len() == before {
                break; // make_match refused; never loop forever
            }
            // A launcher search's reserved pair is made: it holds no more.
            for x in [ua, ub] {
                if self.reserved.get(&x).is_some_and(|r| r.partner == if x == ua { ub } else { ua }) {
                    self.reserved.remove(&x);
                }
            }
            self.remember_opponents(now, ua, ub);
        }
    }

    /// A pair of a search of several games found in `game`, a game one or both of them do not run
    /// (`docs/design/game-switch.md` §4.2): the two are held for each other in that game for
    /// [`SEARCH_PAIR_HOLD`] (as a launcher search's pair, [`Reserved`]), the ticket of each player not in it ends
    /// with `play-in` (the game switches and searches there), and a player in it keeps waiting.
    fn play_elsewhere(&mut self, now: Instant, mode: Mode, pair: [ConnId; 2], game: &str, out: &mut Vec<Output>) {
        let waiting: Vec<(ConnId, Waiting)> = pair
            .iter()
            .filter_map(|id| match self.conns.get(id) {
                Some(Conn { state: State::Waiting(w), .. }) => Some((*id, w.clone())),
                _ => None,
            })
            .collect();
        let [(ca, wa), (cb, wb)] = waiting.as_slice() else { return };
        // Its own ids, below the launcher's (`search_pairs.id`, from 1).
        self.next_seq += 1;
        let id = -(self.next_seq as i64);
        let until = now + SEARCH_PAIR_HOLD;
        for (x, y, w) in [(wa.user.uid, wb.user.uid, wa), (wb.user.uid, wa.user.uid, wb)] {
            if let Some(old) = self.reserved.get(&x).map(|r| r.pair) {
                self.end_hold(old, "replaced by a newer pair");
            }
            // One who runs the game searches there already; the other is on the way.
            let (since, arrived) = (Some(w.since), w.game == game);
            let r = Reserved { pair: id, partner: y, mode, game: game.to_string(), until, since, made: now, arrived };
            self.reserved.insert(x, r);
        }
        let name = self.cfg.games.get(game).name.clone();
        tracing::info!(a = %wa.code, b = %wb.code, mode = mode.name(), %game, a_runs = %wa.game, b_runs = %wb.game,
            "search of several games paired in another game");
        for ((conn, w), (_, them)) in [((*ca, wa), (*cb, wb)), ((*cb, wb), (*ca, wa))] {
            if w.game == game {
                continue;
            }
            let key = w.also.iter().find(|(g, _)| g == game).map(|(_, k)| k.clone()).unwrap_or_default();
            let resp = GetTicketResp {
                kind: GET_TICKET_RESP.into(),
                play_in: Some(PlayIn {
                    game: key,
                    name: name.clone(),
                    opponent_name: them.user.display_name.clone(),
                    opponent_code: them.code.clone(),
                }),
                ..Default::default()
            };
            Self::send(out, conn, &resp);
            // Not a search given up: it goes on in that game (`queue_searches` records that one).
            if let Some(c) = self.conns.get_mut(&conn) {
                c.state = State::Done;
            }
            self.finish(out, conn);
        }
    }

    /// Ends a launcher search's pair (`Input::SearchPairs`): its two players search with anyone again.
    fn end_hold(&mut self, pair: i64, why: &str) {
        let before = self.reserved.len();
        self.reserved.retain(|_, r| r.pair != pair);
        if self.reserved.len() != before {
            tracing::info!(pair, why, "launcher search pair ended");
        }
    }

    /// A ticket's launcher search hold in this queue: its reserved partner, while the hold lasts, when it is for this
    /// mode and the ticket's game. A hold for another mode or game keeps nobody from anyone here.
    fn hold_of(&self, mode: Mode, now: Instant, w: &Waiting) -> Option<&Reserved> {
        self.reserved.get(&w.user.uid).filter(|r| r.until > now && r.mode == mode && r.game == w.game)
    }

    /// A ticket's hold ([`Engine::hold_of`]) that keeps it from everyone else now: only while its partner is on
    /// the way, so a partner whose game closed, stopped running or never searches holds nobody up
    /// ([`HOLD_ALIVE`], [`HOLD_ARRIVAL`]). `searching`: the players searching this queue's tickets, by game;
    /// `running`: the players whose game runs ([`Engine::running_games`]).
    fn blocking_hold(
        &self,
        mode: Mode,
        now: Instant,
        w: &Waiting,
        searching: &HashSet<(Uuid, &str)>,
        running: &HashMap<Uuid, Instant>,
    ) -> Option<&Reserved> {
        let r = self.hold_of(mode, now, w)?;
        if searching.contains(&(r.partner, r.game.as_str())) {
            return Some(r);
        }
        let partner = self.reserved.get(&r.partner).filter(|p| p.pair == r.pair)?;
        let online = running.get(&r.partner)?;
        let on_the_way = !partner.arrived && now.saturating_duration_since(r.made.max(*online)) < HOLD_ARRIVAL;
        on_the_way.then_some(r)
    }

    /// The players whose game runs (an online connection whose last `game-alive` came within [`HOLD_ALIVE`]) and
    /// since when it is online. Empty when nobody is held (nothing to ask it for).
    fn running_games(&self, now: Instant) -> HashMap<Uuid, Instant> {
        if self.reserved.is_empty() {
            return HashMap::new();
        }
        self.conns
            .values()
            .filter_map(|c| match &c.state {
                State::Online(o)
                    if !o.stalled && o.alive.is_some_and(|(at, _)| now.saturating_duration_since(at) < HOLD_ALIVE) =>
                {
                    Some((o.user.uid, o.since))
                }
                _ => None,
            })
            .collect()
    }

    /// Whether `uid` has a ticket waiting in `mode`'s queue for `game`.
    fn is_searching(&self, mode: Mode, uid: Uuid, game: &str) -> bool {
        self.queue(mode).iter().any(|id| {
            matches!(self.conns.get(id), Some(Conn { state: State::Waiting(w), .. }) if w.user.uid == uid && w.game == game)
        })
    }

    /// Whether a reserved pair, both searching that game, may play now: the rules of any pair of the queue
    /// ([`Engine::next_queue_pair`]) but the rating band, which accounts checked as it paired them (Ranked's). Games
    /// that cannot play each other, a Ranked pair kept apart (#226), one that could not connect, a ping above the
    /// queue's highest limit or a rematch hold longer than the hold has left never pair: the hold ends.
    fn hold_check(&self, mode: Mode, now: Instant, wa: &Waiting, wb: &Waiting, until: Instant) -> HoldCheck {
        let ranked = mode == Mode::Ranked;
        let key = pair_key(wa.user.uid, wb.user.uid);
        if wa.client.netcode != wb.client.netcode
            || (ranked && self.ranked_avoid.contains_key(&key))
            || self
                .unconnectable
                .get(&key)
                .is_some_and(|at| now.saturating_duration_since(*at) < self.cfg.unconnectable_hold)
        {
            return HoldCheck::Never;
        }
        let waited = |w: &Waiting| now.saturating_duration_since(w.since);
        let shorter = waited(wa).min(waited(wb));
        let left = until.saturating_duration_since(now);
        let ping = wa.loc.zip(wb.loc).map(|(la, lb)| estimate_rtt_ms(la, lb));
        let max_ping = if ranked { self.ranked_ping_max() } else { self.cfg.ping_limit_max };
        let rematch = self.rematch_hold(now, wa.user.uid, wb.user.uid);
        if ping.is_some_and(|p| p > max_ping) || rematch.saturating_sub(shorter) > left {
            return HoldCheck::Never;
        }
        let widened = |w: &Waiting| waited(w) >= self.cfg.region_widen;
        let over_limit = ping.is_some_and(|p| {
            p > self.ping_limit(ranked, shorter) && !(ranked && self.best_they_will_get(now, &wa.game, wa, wb, p).is_some())
        });
        if (wa.region != wb.region && !widened(wa) && !widened(wb)) || over_limit || shorter < rematch {
            return HoldCheck::Wait;
        }
        HoldCheck::Pair
    }

    /// Ends the holds of this queue's reserved pairs, both searching, that can never pair ([`HoldCheck::Never`]),
    /// and forgets the holds that are over.
    fn end_impossible_holds(&mut self, mode: Mode, now: Instant) {
        self.reserved.retain(|_, r| r.until > now);
        if self.reserved.is_empty() {
            return;
        }
        let waiting: Vec<&Waiting> = self
            .queue(mode)
            .iter()
            .filter_map(|id| match self.conns.get(id) {
                Some(Conn { state: State::Waiting(w), .. }) => Some(w),
                _ => None,
            })
            .collect();
        let mut never = Vec::new();
        for wa in &waiting {
            let Some(r) = self.hold_of(mode, now, wa) else { continue };
            let Some(wb) = waiting.iter().find(|wb| wb.user.uid == r.partner && wb.game == wa.game) else { continue };
            if self.hold_check(mode, now, wa, wb, r.until) == HoldCheck::Never {
                never.push(r.pair);
            }
        }
        for pair in never {
            self.end_hold(pair, "they can't play each other");
        }
    }

    /// `uid` searches again within `FAILED_REQUEUE` of its last match (Slippi requeues 8 s after a
    /// failed P2P connect): the two never played, so neither counts the other as their last
    /// opponent; each goes back to the one before. If that was the pair's `max_connect_failures`th
    /// failed connect in a row, the two are kept apart for `unconnectable_hold`. Within
    /// [`UNPLAYED_SET`]: the two connected but did not play a game; that match stays their last
    /// (the rematch hold applies to them) but is `unplayed`.
    fn forget_failed_opponent(&mut self, now: Instant, uid: Uuid) {
        let Some(last) = self.last_opponent.get(&uid).copied() else { return };
        let since = now.saturating_duration_since(last.at);
        if since >= FAILED_REQUEUE {
            if since < UNPLAYED_SET {
                for (x, y) in [(uid, last.opponent), (last.opponent, uid)] {
                    if let Some(l) = self.last_opponent.get_mut(&x).filter(|l| l.opponent == y && l.at == last.at) {
                        l.unplayed = true;
                    }
                }
            }
            return;
        }
        let key = pair_key(uid, last.opponent);
        let failures = self.history.get_mut(&key).filter(|h| h.last_match == last.at).map(|h| {
            h.failed = true;
            h.failures + 1
        });
        if failures.is_some_and(|n| n >= self.cfg.max_connect_failures) && !self.unconnectable.contains_key(&key) {
            tracing::info!(%uid, other = %last.opponent, tries = failures, "queue pair kept apart: could not connect");
            self.unconnectable.insert(key, now);
        }
        for (x, y) in [(uid, last.opponent), (last.opponent, uid)] {
            let Some(l) = self.last_opponent.get(&x).copied() else { continue };
            if l.opponent != y || l.at != last.at {
                continue;
            }
            match l.before {
                Some((opponent, at, in_a_row)) => {
                    self.last_opponent
                        .insert(x, LastOpponent { opponent, at, in_a_row, before: None, unplayed: false });
                }
                None => {
                    self.last_opponent.remove(&x);
                }
            }
        }
    }

    /// The largest rating difference a pair (2v2: two teams) in this queue accepts once the
    /// longest-waiting of them has waited `waited`: of Ranked ratings in Ranked, of hidden Unranked
    /// ratings in Unranked, of hidden 2v2 ratings in 2v2.
    fn rating_band(&self, mode: Mode, waited: Duration) -> f64 {
        if self.band_max_wait(mode).is_some_and(|max| waited >= max) {
            return f64::INFINITY;
        }
        let (band, step, interval) = self.band_rule(mode == Mode::Ranked);
        band + step * steps(waited, interval)
    }

    /// How long a search waits at most before any rating gap is allowed (Ranked: no limit).
    fn band_max_wait(&self, mode: Mode) -> Option<Duration> {
        match mode {
            Mode::Ranked => None,
            Mode::Twos => Some(self.cfg.twos_band_max_wait),
            _ => Some(self.cfg.unranked_band_max_wait),
        }
    }

    fn band_rule(&self, ranked: bool) -> (f64, f64, Duration) {
        if ranked {
            (self.cfg.ranked_band, self.cfg.ranked_band_step, self.cfg.ranked_band_interval)
        } else {
            (self.cfg.unranked_band, self.cfg.unranked_band_step, self.cfg.unranked_band_interval)
        }
    }

    /// Unranked: how long (seconds) a pair has to wait before the ping limit and the rating band
    /// allow it, the two added up. The pair that needs least is the best one (a close opponent
    /// at a higher ping and a farther-rated one at a lower ping weigh against each other this way).
    /// The rating gap's wait is at most the queue's [`Engine::band_max_wait`] (`mode`: Unranked or
    /// 2v2).
    fn unranked_wait(&self, mode: Mode, ping: Option<f64>, gap: f64) -> f64 {
        let ping_wait = ping
            .map_or(0.0, |p| wait_for(p - self.cfg.ping_limit, self.cfg.ping_limit_step, self.cfg.ping_limit_interval));
        let gap_wait =
            wait_for(gap - self.cfg.unranked_band, self.cfg.unranked_band_step, self.cfg.unranked_band_interval);
        let max_wait = self.band_max_wait(mode).map_or(f64::INFINITY, |d| d.as_secs_f64());
        ping_wait + gap_wait.min(max_wait)
    }

    /// The highest estimated ping (ms) a pair in this queue may have when the shorter-waiting of
    /// the two has waited `waited`.
    fn ping_limit(&self, ranked: bool, waited: Duration) -> f64 {
        let max = if ranked { self.cfg.ranked_ping_limit_max } else { self.cfg.ping_limit_max };
        (self.cfg.ping_limit + self.cfg.ping_limit_step * steps(waited, self.cfg.ping_limit_interval)).min(max)
    }

    /// The highest estimated ping a Ranked pair is ever made at: the limit's cap, or
    /// [`EngineConfig::ranked_boost_max`] when that is higher ("the best they'll get").
    fn ranked_ping_max(&self) -> f64 {
        self.cfg.ranked_ping_limit_max.max(self.cfg.ranked_boost_max)
    }

    /// Keeps a Ranked search for [`Engine::best_they_will_get`]'s arrival rate, and forgets those
    /// older than [`BOOST_HISTORY`].
    fn record_ranked_arrival(&mut self, now: Instant, uid: Uuid, loc: Option<Loc>, games: Vec<String>) {
        self.ranked_arrivals_from.get_or_insert(now);
        while self.ranked_arrivals.front().is_some_and(|a| now.saturating_duration_since(a.at) > BOOST_HISTORY) {
            self.ranked_arrivals.pop_front();
        }
        self.ranked_arrivals.push_back(RankedArrival { at: now, uid, loc, games });
    }

    /// Ranked, "the best they'll get" (board card, 2026-12-10): a pair `wa`-`wb` in `game` above the
    /// ping limit at an estimated `ping` ms may still be made when the one of the two who has
    /// searched longer has searched [`EngineConfig::ranked_boost_wait`] and is unlikely to see anyone
    /// closer soon. At the rate the game's Ranked searches came in the last [`BOOST_HISTORY`] (all
    /// of mm's time since its first one, once that is [`BOOST_MIN_HISTORY`]), fewer than
    /// `ranked_boost_closer` searches by someone closer to them than `ping` (or with no estimate)
    /// are expected in the next `ranked_boost_lookahead`. The other's wait does not count, and the
    /// pair is never above `ranked_boost_max`. So a player far from the others (Europe in a queue of
    /// North Americans) takes the nearest who comes after a while, where the limit by the shorter
    /// wait let the newcomer pair with someone close first; someone who will find a closer opponent
    /// soon keeps waiting for one.
    fn best_they_will_get(&self, now: Instant, game: &str, wa: &Waiting, wb: &Waiting, ping: f64) -> Option<Boost> {
        if ping > self.cfg.ranked_boost_max {
            return None;
        }
        let waiter = if wa.since <= wb.since { wa } else { wb };
        if now.saturating_duration_since(waiter.since) < self.cfg.ranked_boost_wait {
            return None;
        }
        let loc = waiter.loc?;
        let span = now.saturating_duration_since(self.ranked_arrivals_from?).min(BOOST_HISTORY);
        if span < BOOST_MIN_HISTORY {
            return None;
        }
        let closer = self
            .ranked_arrivals
            .iter()
            .filter(|a| now.saturating_duration_since(a.at) <= span && a.uid != waiter.user.uid)
            .filter(|a| a.games.iter().any(|g| g == game))
            .filter(|a| a.loc.is_none_or(|l| estimate_rtt_ms(loc, l) < ping))
            .count();
        let expected = closer as f64 * self.cfg.ranked_boost_lookahead.as_secs_f64() / span.as_secs_f64();
        (expected < self.cfg.ranked_boost_closer).then_some(Boost { ping, closer: expected })
    }

    /// Whether a pair with this history, the earlier of whose current tickets came at `searched`,
    /// is retrying a failed P2P connect: matched within `requeue_window`, and one of them searched
    /// again within `FAILED_REQUEUE` of that match. Otherwise the two connected (or it was long
    /// ago) and the pair is fresh.
    fn failed_connect(&self, now: Instant, h: &PairHistory, searched: Instant) -> bool {
        now.saturating_duration_since(h.last_match) < self.cfg.requeue_window
            && searched.saturating_duration_since(h.last_match) < FAILED_REQUEUE
    }

    /// How many connects between `a` and `b` have failed in a row (Unranked and Ranked), however long
    /// the two waited in between: a failure counts for `unconnectable_hold`. Bug report #1148: it
    /// counted for `requeue_window` (60 s), and two players 642 rating points apart meet only after
    /// 100 s of searching (`rating_band`), so every failure was their first and they were paired
    /// again and again (8 failed matches in 26 minutes).
    fn failures_in_a_row(&self, now: Instant, a: Uuid, b: Uuid) -> u32 {
        self.history
            .get(&pair_key(a, b))
            .filter(|h| h.failed && now.saturating_duration_since(h.last_match) < self.cfg.unconnectable_hold)
            .map_or(0, |h| h.failures + 1)
    }

    /// How many matches in a row `a` and `b` have just had with each other: 0 unless they were
    /// each other's last opponent (within `rematch_memory`), or the last before an `unplayed` one.
    fn in_a_row(&self, now: Instant, a: Uuid, b: Uuid) -> u32 {
        let recent = |at: Instant| now.saturating_duration_since(at) < self.cfg.rematch_memory;
        let last = |x: Uuid, y: Uuid| match self.last_opponent.get(&x) {
            Some(l) if l.opponent == y => {
                if recent(l.at) {
                    l.in_a_row
                } else {
                    0
                }
            }
            Some(LastOpponent { unplayed: true, before: Some((o, at, n)), .. }) if *o == y && recent(*at) => *n,
            _ => 0,
        };
        last(a, b).min(last(b, a))
    }

    /// How long both of two players must have waited before they are paired again: nothing if
    /// they did not just play each other, `rematch_hold` after one match, `rematch_repeat_hold`
    /// after two or more in a row. A `rematch_hold` of zero turns both off (the test harness).
    fn rematch_hold(&self, now: Instant, a: Uuid, b: Uuid) -> Duration {
        if self.cfg.rematch_hold.is_zero() {
            return Duration::ZERO;
        }
        match self.in_a_row(now, a, b) {
            0 => Duration::ZERO,
            1 => self.cfg.rematch_hold,
            _ => self.cfg.rematch_repeat_hold.max(self.cfg.rematch_hold),
        }
    }

    /// The pair a queue makes next: the oldest ticket and a later one it can play. Same region
    /// unless either has waited `region_widen`; estimated ping within the ping limit of the
    /// shorter-waiting of the two (no estimate: always within), and ratings within the rating
    /// band of the longer-waiting of the two (Ranked ratings in Ranked, hidden Unranked ratings in
    /// Unranked). Ranked takes the closest-rated such ticket; Unranked the one whose pair needed
    /// the least waiting for its ping and rating gap together ([`Engine::unranked_wait`]), then
    /// the lowest ping (no estimate counts as `ping_limit`). Ties: arrival order. Two who just played each other wait until both have waited
    /// `rematch_hold` (`rematch_repeat_hold` after two or more matches in a row). A pair matched within `requeue_window` whose new search came within
    /// `FAILED_REQUEUE` of it failed its P2P connect (Slippi requeues with a new ticket): anyone
    /// else in the queue goes first; the same two again only after the backoff, and not for
    /// `unconnectable_hold` after `max_connect_failures`. Returns (older, newer, game, boost).
    fn next_queue_pair(&self, mode: Mode, now: Instant) -> Option<(ConnId, ConnId, String, Option<Boost>)> {
        let ranked = mode == Mode::Ranked;
        let queue: Vec<(ConnId, &Waiting)> = self
            .queue(mode)
            .iter()
            .filter_map(|id| match self.conns.get(id) {
                Some(Conn { state: State::Waiting(w), .. }) => Some((*id, w)),
                _ => None,
            })
            .collect();
        let waited = |w: &Waiting| now.saturating_duration_since(w.since);
        let widened = |w: &Waiting| waited(w) >= self.cfg.region_widen;
        // A reserved pair (a launcher search accounts paired) that are both searching that game: each other
        // first, by the queue's rules but the rating band (accounts checked it).
        let held = |w: &Waiting| self.hold_of(mode, now, w);
        // A held player waits for their partner only while the partner is on the way (`blocking_hold`).
        let searching: HashSet<(Uuid, &str)> = queue.iter().map(|(_, w)| (w.user.uid, w.game.as_str())).collect();
        let running = self.running_games(now);
        let blocked = |w: &Waiting| self.blocking_hold(mode, now, w, &searching, &running).is_some();
        for (i, (a, wa)) in queue.iter().enumerate() {
            let Some(r) = held(wa) else { continue };
            if let Some((b, _)) = queue[i + 1..].iter().find(|(_, wb)| {
                wb.user.uid == r.partner
                    && wb.game == wa.game
                    && self.hold_check(mode, now, wa, wb, r.until) == HoldCheck::Pair
            }) {
                return Some((*a, *b, wa.game.clone(), None));
            }
        }
        for (i, (a, wa)) in queue.iter().enumerate() {
            // A reserved player waits for their partner while the partner is on the way, in this mode and game only.
            if blocked(wa) {
                continue;
            }
            // (ticket, how good the pair is: lower is better); the first of equals wins.
            let mut fresh: Option<(ConnId, PairScore, String, Option<Boost>)> = None;
            let mut retry: Option<(ConnId, PairScore, String, Option<Boost>)> = None;
            for (b, wb) in &queue[i + 1..] {
                if wa.user.uid == wb.user.uid {
                    continue;
                }
                if blocked(wb) {
                    continue;
                }
                // Games that cannot play each other (`ClientBuild::netcode`) wait for their own.
                if wa.client.netcode != wb.client.netcode {
                    continue;
                }
                // Two builds of the game can't play each other (`crate::games`): a pair plays a game both search
                // (a search of several games, `shared_game`), by the ratings of that game.
                let Some(game) = shared_game(wa, wb) else { continue };
                if ranked && self.ranked_avoid.contains_key(&pair_key(wa.user.uid, wb.user.uid)) {
                    continue;
                }
                if self
                    .unconnectable
                    .get(&pair_key(wa.user.uid, wb.user.uid))
                    .is_some_and(|at| now.saturating_duration_since(*at) < self.cfg.unconnectable_hold)
                {
                    continue;
                }
                if wa.region != wb.region && !widened(wa) && !widened(wb) {
                    continue;
                }
                let longer = waited(wa).max(waited(wb));
                let shorter = waited(wa).min(waited(wb));
                let ping = wa.loc.zip(wb.loc).map(|(la, lb)| estimate_rtt_ms(la, lb));
                // Above the limit: in Ranked, still allowed when the one who has waited longer is
                // unlikely to see anyone closer soon (`best_they_will_get`).
                let mut boost = None;
                if let Some(p) = ping.filter(|p| *p > self.ping_limit(ranked, shorter)) {
                    boost = if ranked { self.best_they_will_get(now, &game, wa, wb, p) } else { None };
                    if boost.is_none() {
                        continue;
                    }
                }
                let ladder = self.cfg.games.ladder(&game);
                let gap = (queue_rating_in(ranked, wa, &ladder) - queue_rating_in(ranked, wb, &ladder)).abs();
                if gap > self.rating_band(mode, longer) {
                    continue;
                }
                // Among the allowed: Ranked the closest rating, a pair within the ping limit before one
                // above it; Unranked the pair that needed the least waiting for its ping and its
                // rating gap, then the lowest ping.
                let diff = if ranked {
                    (if boost.is_some() { 1.0 } else { 0.0 }, gap)
                } else {
                    (self.unranked_wait(mode, ping, gap), ping.unwrap_or(self.cfg.ping_limit))
                };
                let recent = self
                    .history
                    .get(&pair_key(wa.user.uid, wb.user.uid))
                    .filter(|h| self.failed_connect(now, h, wa.since.min(wb.since)));
                let Some(h) = recent else {
                    if shorter < self.rematch_hold(now, wa.user.uid, wb.user.uid) {
                        continue;
                    }
                    if fresh.as_ref().is_none_or(|(_, d, _, _)| diff < *d) {
                        fresh = Some((*b, diff, game, boost));
                    }
                    continue;
                };
                let failures = h.failures + 1;
                let not_before = h.last_match + P2P_CONNECT_WINDOW + self.cfg.repair_backoff * failures;
                if failures < self.cfg.max_connect_failures
                    && now >= not_before
                    && retry.as_ref().is_none_or(|(_, d, _, _)| diff < *d)
                {
                    retry = Some((*b, diff, game, boost));
                }
            }
            if let Some((b, _, game, boost)) = fresh.or(retry) {
                return Some((*a, b, game, boost));
            }
        }
        None
    }

    /// Matches the tickets `conns`. `units` (2v2): each ticket's unit (the same number for a
    /// party's players, who play on one team).
    fn make_match(
        &mut self,
        now: Instant,
        wall: DateTime<Utc>,
        conns: &[ConnId],
        units: Option<&[usize]>,
        out: &mut Vec<Output>,
    ) {
        let mut entrants: Vec<(ConnId, SocketAddr, Waiting)> = conns
            .iter()
            .filter_map(|id| match self.conns.get(id) {
                Some(Conn { addr, state: State::Waiting(w), .. }) => Some((*id, *addr, w.clone())),
                _ => None,
            })
            .collect();
        if entrants.len() != conns.len() {
            return;
        }
        // Each player's unit (2v2), by connection, before the players are put in port order.
        let unit_of: HashMap<ConnId, usize> =
            units.map(|u| conns.iter().copied().zip(u.iter().copied()).collect()).unwrap_or_default();
        // Deterministic host ("decider"): the lowest hash of the uid (design 2.3).
        entrants.sort_by_key(|(_, _, w)| uid_hash(w.user.uid));
        let mode = entrants[0].2.mode;
        let game = entrants[0].2.game.clone();
        let rules = self.cfg.games.rules(self.cfg.games.get(&game), mode, &self.cfg.rulesets);
        // (without the rules a player's build is too old to know)
        let releases = || entrants.iter().map(|(_, _, w)| parse_version(&w.client.app_version));
        let played = rules.rules.for_releases(releases());
        let mk_ics_strikes = played.mk_ics_strikes(releases()).then_some(true);
        let bans = rules.bans.filter(|_| all_know(RANKED_BANS_RELEASE, releases()));
        let no_max_aura =
            (self.cfg.games.get(&game).no_max_aura && all_know(NO_MAX_AURA_RELEASE, releases())).then_some(true);
        // (held to what the build's stages can do with hazards: common::rooms::Layout::hazards)
        let hazard_kind = common::rooms::hazards_of(self.cfg.games.get(&game).layout.as_ref());
        let mut played_here = common::rooms::hazards_for(hazard_kind, &played);
        if hazard_kind == common::rooms::HAZARDS_NONE {
            // (the stages of the build's own rules that the game code stops itself)
            played_here.hazard_stages = played.frozen_stages(releases());
        }
        self.match_counter += 1;
        let match_id = format!(
            "mode.{}-{}-{:x}",
            mode.name(),
            wall.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            self.match_counter
        );
        let host_uid = entrants[0].2.user.uid;
        let players: Vec<Player> = entrants
            .iter()
            .enumerate()
            .map(|(i, (_, addr, w))| Player {
                uid: w.user.uid.to_string(),
                display_name: w.user.display_name.clone(),
                connect_code: w.code.clone(),
                port: (i + 1) as u8,
                is_local_player: false,
                // Never empty: tickets without an IPv4 address are refused in on_create_ticket.
                ip_address: to_v4(*addr).map(|a| a.to_string()).unwrap_or_default(),
                ip_address_lan: w.lan.clone(),
                // The probe may have come after the ticket: looked up again now.
                ip_address6: w
                    .addr6
                    .or_else(|| self.addr6_of(w.ipv6_token.as_deref()))
                    .map(common::probe6::endpoint_text),
                chat_messages: common::DEFAULT_CHAT_MESSAGES.iter().map(|s| s.to_string()).collect(),
                // Slippi sends each player's rank with a ranked match: ours is the rating, the sets and the
                // held rank's index (its badge on the game's stage select; none while placing).
                rank: (mode == Mode::Ranked).then(|| {
                    let (rating, sets) = w.user.ranked_standing(&w.ladder);
                    Rank {
                        rating: rating as f32,
                        update_count: sets.max(0) as u32,
                        global_placement: 0,
                        regional_placement: 0,
                        index: w.user.ranked_rank(&w.ladder).and_then(|r| u8::try_from(r).ok()),
                    }
                }),
                is_bot: false,
            })
            .collect();
        let mut regions: Vec<&str> = entrants.iter().map(|(_, _, w)| w.region.as_str()).collect();
        regions.sort_unstable();
        regions.dedup();
        let region = regions.join("+");
        let ping_ms = match entrants.as_slice() {
            [(_, _, a), (_, _, b)] => a.loc.zip(b.loc).map(|(la, lb)| estimate_rtt_ms(la, lb).round()),
            _ => None,
        };
        // The rating difference the queue paired by (Ranked, or the hidden Unranked rating).
        let rating_gap = match entrants.as_slice() {
            [(_, _, a), (_, _, b)] if matches!(mode, Mode::Ranked | Mode::Unranked) => {
                let ranked = mode == Mode::Ranked;
                Some((queue_rating(ranked, a) - queue_rating(ranked, b)).abs().round())
            }
            _ => None,
        };
        // 2v2: the team splits by port, the most even first, and each player's pair (`mm_matches.pairs`).
        let (splits, pairs) = if mode == Mode::Twos && entrants.len() == 4 {
            let units: Vec<usize> =
                entrants.iter().map(|(c, _, _)| unit_of.get(c).copied().unwrap_or(usize::MAX)).collect();
            let ratings: Vec<f64> = entrants.iter().map(|(_, _, w)| w.user.twos_rating).collect();
            let splits: Vec<Vec<u8>> = twos_splits(&ratings, &units).into_iter().map(|(s, _)| s.to_vec()).collect();
            let mut pair_ids: HashMap<usize, u8> = HashMap::new();
            let mut pairs = [0u8; 4];
            for (p, u) in pairs.iter_mut().zip(&units) {
                if units.iter().filter(|x| *x == u).count() == 2 {
                    let next = pair_ids.len() as u8 + 1;
                    *p = *pair_ids.entry(*u).or_insert(next);
                }
            }
            (Some(splits), pairs)
        } else {
            (None, [0; 4])
        };
        tracing::info!(
            %match_id,
            %region,
            ?ping_ms,
            ?rating_gap,
            ?splits,
            players = ?entrants.iter().map(|(_, a, w)| format!("{}@{}", w.code, a)).collect::<Vec<_>>(),
            engines = ?entrants.iter().map(|(_, _, w)| w.client.engine_label()).collect::<Vec<_>>(),
            "matched"
        );
        let open_ports = self.open_ports(entrants.iter().map(|(id, _, _)| *id));
        for (i, (conn, _, _)) in entrants.iter().enumerate() {
            let mut ps = players.clone();
            ps[i].is_local_player = true;
            tell_open_ports(&open_ports, &mut ps);
            let resp = GetTicketResp {
                kind: GET_TICKET_RESP.into(),
                match_id: Some(match_id.clone()),
                is_host: Some(i == 0),
                players: Some(ps),
                stages: Some(rules.stages.clone()),
                starters: (mode == Mode::Ranked && !rules.starters.is_empty()).then(|| rules.starters.clone()),
                items: Some(rules.items),
                rules: Some(played_here.clone()),
                // The friends' modes keep P+'s alternate stages on the loser's pick (Slippi does
                // not restrict Direct's pick); Unranked has no pick, Ranked's steps none.
                alternate_stages: matches!(mode, Mode::Direct | Mode::Teams).then_some(true),
                // Direct: both players pick every game's stage at once, the first pick played
                // (Sarah's board, 2026-10-29), not Slippi's game 1 random then the loser's pick.
                anyone_picks: (mode == Mode::Direct).then_some(true),
                mk_ics_strikes,
                bans,
                no_max_aura,
                splits: splits.clone(),
                ..Default::default()
            };
            Self::send(out, *conn, &resp);
        }
        // The match's chat group: the players whose game is online with a chat key.
        let chatters: Vec<Candidate> = entrants
            .iter()
            .filter_map(|(_, _, w)| {
                self.conns.iter().find_map(|(id, c)| match &c.state {
                    State::Online(o) if o.user.uid == w.user.uid => o.candidate(*id),
                    _ => None,
                })
            })
            .collect();
        self.chat.start_match(&match_id, mode, &chatters, out);
        let uids: Vec<Uuid> = entrants.iter().map(|(_, _, w)| w.user.uid).collect();
        if mode == Mode::Twos {
            // Every party of the match is in it now (its tickets end with the match, not as a
            // cancel), and the match is remembered for `twos-off`.
            let mut parties: Vec<String> = entrants.iter().filter_map(|(_, _, w)| w.party.clone()).collect();
            parties.sort();
            parties.dedup();
            for code in parties {
                self.rooms.party_matched(&code, &uids, out);
            }
            self.twos_matches.insert(match_id.clone(), (uids.clone(), Instant::now()));
        }
        out.push(Output::RecordMatch(Box::new(MatchRecord {
            match_id,
            mode,
            players: uids,
            host: host_uid,
            stages: rules.stages.clone(),
            region,
            room: None,
            ladder: self.cfg.games.ladder(&game),
            game,
            pairs,
        })));
        for (conn, _, w) in &entrants {
            out.extend(search_ended(now, w, true));
            // Not Waiting any more, so `finish` does not record the search again as given up.
            if let Some(c) = self.conns.get_mut(conn) {
                c.state = State::Done;
            }
            self.finish(out, *conn);
        }
    }

    /// A Ranked search after a set that ended in its ping check (`avoid`, `after`): that opponent is
    /// kept apart from this player for `ranked_avoid`. Only this player's last opponent counts, so a
    /// game cannot keep anyone else away.
    fn ranked_ping_declined(&mut self, now: Instant, uid: Uuid, other: Uuid, after: Option<&str>) {
        let last = self.last_opponent.get(&uid).is_some_and(|l| l.opponent == other);
        if !last || other == uid {
            tracing::info!(%uid, %other, ?after, "ranked avoid ignored: not the last opponent");
            return;
        }
        tracing::info!(%uid, %other, ?after, "ranked pair kept apart: the set ended in its ping check");
        self.ranked_avoid.insert(pair_key(uid, other), now);
    }

    /// A 2v2 search that comes after a failed connect (`avoid`, `after`): those players are kept
    /// out of this player's groups for a while, and the other players of that match are told it is
    /// off (`twos-off`), so their games stop waiting for it and search again.
    fn twos_failed_connect(&mut self, now: Instant, uid: Uuid, t: &TwosSearch, out: &mut Vec<Output>) {
        for other in t.avoid.iter().filter(|o| **o != uid) {
            self.twos_avoid.insert(pair_key(uid, *other), now);
        }
        let Some(match_id) = t.after.as_ref().filter(|_| !t.avoid.is_empty()) else { return };
        let Some((players, _)) = self.twos_matches.remove(match_id) else { return };
        if !players.contains(&uid) {
            self.twos_matches.insert(match_id.clone(), (players, now));
            return;
        }
        tracing::info!(%match_id, %uid, avoid = ?t.avoid, "2v2 match off: a connect failed");
        let off = serde_json::json!({"type": common::rooms::TWOS_OFF, "matchId": match_id});
        let to: Vec<ConnId> = self
            .conns
            .iter()
            .filter_map(|(id, c)| match &c.state {
                State::Online(o) if o.user.uid != uid && players.contains(&o.user.uid) => Some(*id),
                _ => None,
            })
            .collect();
        for conn in to {
            Self::send(out, conn, &off);
        }
    }

    /// Makes 2v2 matches until no group of four is possible.
    fn group_twos(&mut self, now: Instant, wall: DateTime<Utc>, out: &mut Vec<Output>) {
        while let Some((conns, units)) = self.next_twos_group(now) {
            let before = self.twos.len();
            self.make_match(now, wall, &conns, Some(&units), out);
            if self.twos.len() == before {
                break; // make_match refused; never loop forever
            }
        }
    }

    /// The 2v2 queue's units in queue order: each searching player alone, or a party's players
    /// once every one of them searches (until then the party waits). At most [`TWOS_UNITS_MAX`].
    fn twos_units(&self) -> Vec<Vec<ConnId>> {
        let mut units: Vec<(Option<String>, Vec<ConnId>)> = Vec::new();
        for &c in &self.twos {
            let Some(Conn { state: State::Waiting(w), .. }) = self.conns.get(&c) else { continue };
            match &w.party {
                Some(code) => match units.iter_mut().find(|(p, _)| p.as_ref() == Some(code)) {
                    Some((_, conns)) => conns.push(c),
                    None => units.push((Some(code.clone()), vec![c])),
                },
                None => units.push((None, vec![c])),
            }
        }
        units
            .into_iter()
            .filter(|(party, conns)| {
                conns.len() <= 2 && party.as_ref().is_none_or(|p| self.rooms.party_size(p) == Some(conns.len()))
            })
            .map(|(_, conns)| conns)
            .take(TWOS_UNITS_MAX)
            .collect()
    }

    /// The group of four the 2v2 queue makes next, as (tickets, each ticket's unit), if any: the
    /// oldest unit with the units that make four with it, as the module docs say.
    fn next_twos_group(&self, now: Instant) -> Option<(Vec<ConnId>, Vec<usize>)> {
        let units = self.twos_units();
        for i in 0..units.len() {
            let need = 4 - units[i].len();
            let mut best: Option<((f64, f64), Vec<usize>)> = None;
            let mut consider = |combo: Vec<usize>| {
                let mut all = vec![i];
                all.extend(&combo);
                if let Some(score) = self.twos_group_score(now, &units, &all) {
                    if best.as_ref().is_none_or(|(b, _)| score < *b) {
                        best = Some((score, all));
                    }
                }
            };
            let rest: Vec<usize> = (i + 1..units.len()).collect();
            for (x, &j) in rest.iter().enumerate() {
                let nj = units[j].len();
                if nj == need {
                    consider(vec![j]);
                }
                for (y, &k) in rest.iter().enumerate().skip(x + 1) {
                    let nk = units[k].len();
                    if nj + nk == need {
                        consider(vec![j, k]);
                    }
                    for &l in rest.iter().skip(y + 1) {
                        if nj + nk + units[l].len() == need {
                            consider(vec![j, k, l]);
                        }
                    }
                }
            }
            if let Some((_, all)) = best {
                let mut conns = Vec::with_capacity(4);
                let mut of = Vec::with_capacity(4);
                for u in all {
                    for &c in &units[u] {
                        conns.push(c);
                        of.push(u);
                    }
                }
                return Some((conns, of));
            }
        }
        None
    }

    /// How good a group of units is (lower is better: the waiting its highest ping and its teams'
    /// gap needed, then that ping), or `None` if it may not be made yet: a player twice, regions
    /// apart before either has waited `region_widen`, games that cannot play each other
    /// (`ClientBuild::netcode`), a pair from different units above the ping limit of the
    /// shorter-waiting of the two or that just failed to connect, or teams further apart than the
    /// rating band of the longest-waiting player.
    fn twos_group_score(&self, now: Instant, units: &[Vec<ConnId>], group: &[usize]) -> Option<(f64, f64)> {
        let mut players: Vec<(&Waiting, usize)> = Vec::with_capacity(4);
        for &u in group {
            for c in &units[u] {
                let Some(Conn { state: State::Waiting(w), .. }) = self.conns.get(c) else { return None };
                players.push((w, u));
            }
        }
        if players.len() != 4 {
            return None;
        }
        if players.iter().any(|(w, _)| w.game != players[0].0.game) {
            return None;
        }
        let waited = |w: &Waiting| now.saturating_duration_since(w.since);
        let mut uids: Vec<Uuid> = players.iter().map(|(w, _)| w.user.uid).collect();
        uids.sort_unstable();
        uids.dedup();
        if uids.len() != 4 {
            return None;
        }
        if players.iter().any(|(w, _)| w.client.netcode != players[0].0.client.netcode) {
            return None;
        }
        let widened = players.iter().any(|(w, _)| waited(w) >= self.cfg.region_widen);
        if !widened && players.iter().any(|(w, _)| w.region != players[0].0.region) {
            return None;
        }
        let mut max_ping: Option<f64> = None;
        for (a, (wa, ua)) in players.iter().enumerate() {
            for (wb, ub) in players.iter().skip(a + 1) {
                if ua == ub {
                    continue; // a party's players chose each other
                }
                if self.twos_avoid.contains_key(&pair_key(wa.user.uid, wb.user.uid)) {
                    return None;
                }
                if let Some(p) = wa.loc.zip(wb.loc).map(|(la, lb)| estimate_rtt_ms(la, lb)) {
                    if p > self.ping_limit(false, waited(wa).min(waited(wb))) {
                        return None;
                    }
                    max_ping = Some(max_ping.map_or(p, |m: f64| m.max(p)));
                }
            }
        }
        let ratings: Vec<f64> = players.iter().map(|(w, _)| w.user.twos_rating).collect();
        let of: Vec<usize> = players.iter().map(|(_, u)| *u).collect();
        let gap = twos_splits(&ratings, &of).first().map(|(_, g)| *g)?;
        let longest = players.iter().map(|(w, _)| waited(w)).max().unwrap_or_default();
        if gap > self.rating_band(Mode::Twos, longest) {
            return None;
        }
        Some((self.unranked_wait(Mode::Twos, max_ping, gap), max_ping.unwrap_or(self.cfg.ping_limit)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::codes::encode_search_code_fullwidth;
    use serde_json::{json, Value};

    struct Harness {
        e: Engine,
        t0: Instant,
        now: Instant,
        secret: PlayKeySecret,
        users: HashMap<Uuid, MmUser>,
    }

    fn user(code: &str, name: &str) -> MmUser {
        MmUser {
            uid: Uuid::new_v4(),
            display_name: name.into(),
            connect_code: Some(code.into()),
            play_key_version: 1,
            banned_until: None,
            email_verified: true,
            rating: common::ranked::DEFAULT_RATING,
            ranked_sets: 0,
            unranked_rating: common::ranked::DEFAULT_RATING,
            twos_rating: common::ranked::DEFAULT_RATING,
            chat_muted: false,
            room_name: None,
            mods_room_name: None,
            ranked_cooldown_until: None,
            ranked_cooldown_reason: None,
            mod_ratings: Default::default(),
            ranked_rank: None,
            mod_ranks: Default::default(),
        }
    }

    impl Harness {
        fn new(cfg: EngineConfig) -> Self {
            let secret = PlayKeySecret::parse(&"42".repeat(32)).unwrap();
            let t0 = Instant::now();
            Harness { e: Engine::new(cfg, secret.clone()), t0, now: t0, secret, users: HashMap::new() }
        }
        fn add(&mut self, u: &MmUser) {
            self.users.insert(u.uid, u.clone());
        }
        fn input(&mut self, i: Input) -> Vec<Output> {
            self.e.handle(self.now, Utc::now(), i)
        }
        fn advance(&mut self, d: Duration) -> Vec<Output> {
            self.now += d;
            self.input(Input::Tick)
        }
        fn connect(&mut self, conn: ConnId, port: u16) {
            self.connect_from(conn, &format!("203.0.113.{}:{port}", conn));
        }
        fn connect_from(&mut self, conn: ConnId, addr: &str) {
            let addr: SocketAddr = addr.parse().unwrap();
            assert!(self.input(Input::Connected { conn, addr }).is_empty());
        }
        fn ticket_json(&self, u: &MmUser, target: &str, mode: u8) -> Value {
            json!({
                "type": "create-ticket",
                "user": {"uid": u.uid.to_string(), "playKey": self.secret.derive(u.uid, u.play_key_version),
                         "connectCode": u.connect_code, "displayName": u.display_name},
                "search": {"mode": mode, "connectCode": encode_search_code_fullwidth(target)},
                "appVersion": "3.4.0",
                "ipAddressLan": "192.168.1.10:41234"
            })
        }
        /// Sends a ticket and answers the account lookup like the DB would.
        fn ticket(&mut self, conn: ConnId, u: &MmUser, target: &str) -> Vec<Output> {
            let v = self.ticket_json(u, target, 2);
            self.raw(conn, v.to_string().as_bytes())
        }
        fn raw(&mut self, conn: ConnId, data: &[u8]) -> Vec<Output> {
            let mut out = self.input(Input::Packet { conn, data: data.to_vec() });
            let mut i = 0;
            while i < out.len() {
                if let Output::FetchUser { conn, seq, uid } = out[i].clone() {
                    let result = match self.users.get(&uid) {
                        Some(u) => FetchResult::Found(u.clone()),
                        None => FetchResult::NotFound,
                    };
                    let more = self.input(Input::UserFetched { conn, seq, result });
                    out.extend(more);
                }
                i += 1;
            }
            out
        }
    }

    fn sent(out: &[Output], conn: ConnId) -> Vec<Value> {
        out.iter()
            .filter_map(|o| match o {
                Output::Send { conn: c, json } if *c == conn => Some(serde_json::from_str(json).unwrap()),
                _ => None,
            })
            .collect()
    }

    fn disconnected(out: &[Output], conn: ConnId) -> bool {
        out.contains(&Output::Disconnect { conn })
    }

    #[test]
    fn a_wii_with_no_account_is_signed_in_with_a_code() {
        use crate::wii_signin::Step;
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AAAA#1", "alice");
        let own = common::chat::random_secret();
        let ask = json!({"type": "wii-signin", "kx": hex::encode(common::chat::kx_public(&own))}).to_string();
        h.connect(1, 1);
        assert_eq!(h.raw(1, ask.as_bytes()), vec![Output::WiiSignin { conn: 1 }]);
        let out = h.input(Input::WiiSignin { conn: 1, step: Step::Code("012345".into()) });
        assert_eq!(sent(&out, 1), vec![json!({"type": "wii-signin-code", "code": "012345"})]);
        // The screen may stay open far past the time a silent connection gets.
        assert!(h.advance(Duration::from_secs(1200)).is_empty());
        let out = h.input(Input::WiiSignin { conn: 1, step: Step::Approved(Box::new(a.clone())) });
        let answer = &sent(&out, 1)[0];
        assert_eq!(answer["type"], "wii-signin-account");
        let (kx, sealed) = (answer["kx"].as_str().unwrap(), answer["box"].as_str().unwrap());
        let key = h.secret.derive(a.uid, a.play_key_version);
        assert!(!answer.to_string().contains(&key));
        let opened = common::wii_signin::open_account(&own, kx, sealed).unwrap();
        assert_eq!(opened, [a.uid.to_string(), key, "AAAA#1".into(), "alice".into()]);
        assert!(disconnected(&out, 1));

        // Banned meanwhile, a code that ran out, no key at all, and an answer for a connection that is gone.
        let mut banned = a.clone();
        banned.banned_until = Some(Utc::now() + chrono::Duration::days(3650));
        for (conn, step, why) in [
            (2, Step::Approved(Box::new(banned)), msg::BANNED),
            (3, Step::Failed(msg::CODE_RAN_OUT), msg::CODE_RAN_OUT),
        ] {
            h.connect(conn, 1);
            h.raw(conn, ask.as_bytes());
            let out = h.input(Input::WiiSignin { conn, step });
            assert_eq!(sent(&out, conn), vec![json!({"type": "wii-signin-code", "error": why})]);
            assert!(disconnected(&out, conn));
        }
        h.connect(4, 1);
        let out = h.raw(4, br#"{"type": "wii-signin", "kx": "12"}"#);
        assert_eq!(sent(&out, 4)[0]["error"], msg::INVALID_REQUEST);
        assert!(h.input(Input::WiiSignin { conn: 9, step: Step::Code("1".into()) }).is_empty());

        // Ten codes a minute from one address.
        for i in 0..11u32 {
            h.connect_from(20 + i as ConnId, "198.51.100.7:5000");
            let out = h.raw(20 + i as ConnId, ask.as_bytes());
            if i < 10 {
                assert_eq!(out.len(), 1);
                h.input(Input::Disconnected { conn: 20 + i as ConnId });
            } else {
                assert_eq!(sent(&out, 30)[0]["error"], msg::TOO_MANY_CODES);
            }
        }
    }

    #[test]
    fn direct_pairing_gives_matching_peer_info() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);

        let out = h.ticket(1, &a, "bb#22");
        assert_eq!(sent(&out, 1), vec![json!({"type": "create-ticket-resp"})]);
        assert!(!disconnected(&out, 1));
        assert_eq!(h.e.waiting_count(), 1);

        let out = h.ticket(2, &b, "AAAA#1");
        let ra = sent(&out, 1);
        let rb = sent(&out, 2);
        assert_eq!(ra.len(), 1);
        assert_eq!(rb.len(), 2); // create-ticket-resp, then get-ticket-resp
        let (ga, gb) = (&ra[0], &rb[1]);
        assert_eq!(ga["type"], "get-ticket-resp");
        assert_eq!(ga["matchId"], gb["matchId"]);
        assert!(ga["matchId"].as_str().unwrap().starts_with("mode.direct-"));
        assert_ne!(ga["isHost"], gb["isHost"]);
        // Direct's loser picks P+'s alternate stages (Unranked and Ranked never).
        assert_eq!((&ga["alternateStages"], &gb["alternateStages"]), (&json!(true), &json!(true)));
        // Anyone picks every game's stage in Direct (2026-10-29).
        assert_eq!((&ga["anyonePicks"], &gb["anyonePicks"]), (&json!(true), &json!(true)));
        assert_eq!(ga["players"].as_array().unwrap().len(), 2);
        // Same player list for both, except the isLocalPlayer flag.
        for i in 0..2 {
            for key in ["uid", "connectCode", "port", "ipAddress", "ipAddressLan", "displayName"] {
                assert_eq!(ga["players"][i][key], gb["players"][i][key]);
            }
            assert_ne!(ga["players"][i]["isLocalPlayer"], gb["players"][i]["isLocalPlayer"]);
        }
        let local_a = ga["players"].as_array().unwrap().iter().find(|p| p["isLocalPlayer"] == true).unwrap();
        assert_eq!(local_a["connectCode"], "AAAA#1");
        assert_eq!(local_a["ipAddress"], "203.0.113.1:41001");
        assert_eq!(local_a["ipAddressLan"], "192.168.1.10:41234");
        // The host takes port 1.
        let host_players = if ga["isHost"] == true { &ga } else { &gb };
        let host_local =
            host_players["players"].as_array().unwrap().iter().find(|p| p["isLocalPlayer"] == true).unwrap();
        assert_eq!(host_local["port"], 1);
        assert!(disconnected(&out, 1) && disconnected(&out, 2));
        assert!(out.iter().any(|o| matches!(o, Output::RecordMatch(m) if m.players.len() == 2)));
        assert_eq!(h.e.waiting_count(), 0);
    }

    fn ticket6(h: &mut Harness, conn: ConnId, u: &MmUser, target: &str, token: Option<&str>) -> Vec<Output> {
        let mut v = h.ticket_json(u, target, 2);
        if let Some(t) = token {
            v["ipv6Token"] = json!(t);
        }
        h.raw(conn, v.to_string().as_bytes())
    }

    fn probe6(h: &mut Harness, token: &str, addr: &str) -> Vec<Output> {
        h.input(Input::Ipv6Probe { token: token.into(), addr: addr.parse().unwrap() })
    }

    fn players_of(resp: &Value) -> Vec<Value> {
        resp["players"].as_array().unwrap().clone()
    }

    #[test]
    fn ipv6_probes_give_the_players_each_others_ipv6_address() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        probe6(&mut h, "tokenAAAA0001", "[2600:1700:1::a]:41001");
        // Bob's probe comes after his ticket (but before the match): looked up at the match.
        ticket6(&mut h, 1, &a, "bb#22", Some("tokenAAAA0001"));
        probe6(&mut h, "tokenBBBB0002", "[2a01:4f8:2::b]:41002");
        let out = ticket6(&mut h, 2, &b, "AAAA#1", Some("tokenBBBB0002"));
        let ga = &sent(&out, 1)[0];
        let gb = &sent(&out, 2)[1];
        for g in [ga, gb] {
            for p in players_of(g) {
                let want = if p["connectCode"] == "AAAA#1" { "[2600:1700:1::a]:41001" } else { "[2a01:4f8:2::b]:41002" };
                assert_eq!(p["ipAddress6"], want);
                // IPv4 as ever, beside it.
                assert!(p["ipAddress"].as_str().unwrap().starts_with("203.0.113."));
            }
        }
    }

    #[test]
    fn others_are_told_a_players_open_port_and_the_player_what_mm_sees() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        let mut ticket = |conn, u: &MmUser, target: &str, open: u16| {
            let mut v = h.ticket_json(u, target, 2);
            v["openPort"] = json!(open);
            h.raw(conn, v.to_string().as_bytes())
        };
        ticket(1, &a, "bb#22", 2626);
        // (a system port is no game's: ignored)
        let out = ticket(2, &b, "AAAA#1", 53);
        let port_of = |resp: &Value, code: &str| {
            let p = players_of(resp).into_iter().find(|p| p["connectCode"] == code).unwrap();
            p["ipAddress"].as_str().unwrap().rsplit_once(':').unwrap().1.to_string()
        };
        let (ga, gb) = (&sent(&out, 1)[0], &sent(&out, 2)[1]);
        assert_eq!((port_of(ga, "AAAA#1"), port_of(ga, "BB#22")), ("41001".into(), "41002".into()));
        assert_eq!((port_of(gb, "AAAA#1"), port_of(gb, "BB#22")), ("2626".into(), "41002".into()));
    }

    #[test]
    fn players_without_an_ipv6_probe_get_no_ipv6_address() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        // Alice probed; Bob's game has no IPv6 (no token); a token nobody probed with names nothing.
        probe6(&mut h, "tokenAAAA0001", "[2600:1700:1::a]:41001");
        ticket6(&mut h, 1, &a, "bb#22", Some("tokenAAAA0001"));
        let out = ticket6(&mut h, 2, &b, "AAAA#1", None);
        let ga = &sent(&out, 1)[0];
        for p in players_of(ga) {
            if p["connectCode"] == "AAAA#1" {
                assert_eq!(p["ipAddress6"], "[2600:1700:1::a]:41001");
            } else {
                assert!(p.get("ipAddress6").is_none(), "{p}");
            }
        }
        // Neither probed: the get-ticket-resp is exactly as before (no ipAddress6 key at all).
        let mut h = Harness::new(EngineConfig::default());
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        ticket6(&mut h, 1, &a, "bb#22", Some("neverProbed01"));
        let out = ticket6(&mut h, 2, &b, "AAAA#1", None);
        let text = out
            .iter()
            .find_map(|o| match o {
                Output::Send { conn: 1, json } if json.contains("get-ticket-resp") => Some(json.clone()),
                _ => None,
            })
            .unwrap();
        assert!(!text.contains("ipAddress6"), "{text}");
    }

    #[test]
    fn bad_ipv6_tokens_are_ignored() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        // A probe with an invalid token is not noted; a ticket with one is taken without it.
        probe6(&mut h, "bad token!", "[2600:1700:1::a]:41001");
        assert!(h.e.ipv6_seen.is_empty());
        ticket6(&mut h, 1, &a, "bb#22", Some("bad token!"));
        let out = ticket6(&mut h, 2, &b, "AAAA#1", Some("x"));
        let ga = &sent(&out, 1)[0];
        assert_eq!(ga["type"], "get-ticket-resp");
        assert!(players_of(ga).iter().all(|p| p.get("ipAddress6").is_none()));
    }

    #[test]
    fn ipv6_probes_are_forgotten_after_a_while() {
        let mut h = Harness::new(EngineConfig::default());
        probe6(&mut h, "tokenAAAA0001", "[2600:1700:1::a]:41001");
        assert_eq!(h.e.addr6_of(Some("tokenAAAA0001")), Some("[2600:1700:1::a]:41001".parse().unwrap()));
        h.advance(IPV6_SEEN_TTL + Duration::from_secs(61));
        assert_eq!(h.e.addr6_of(Some("tokenAAAA0001")), None);
        // A later probe moves it.
        probe6(&mut h, "tokenAAAA0001", "[2600:1700:1::c]:41009");
        probe6(&mut h, "tokenAAAA0001", "[2600:1700:1::d]:41010");
        assert_eq!(h.e.addr6_of(Some("tokenAAAA0001")), Some("[2600:1700:1::d]:41010".parse().unwrap()));
    }

    #[test]
    fn host_choice_is_deterministic() {
        for _ in 0..20 {
            let mut h = Harness::new(EngineConfig::default());
            let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
            h.add(&a);
            h.add(&b);
            h.connect(1, 1);
            h.connect(2, 2);
            h.ticket(2, &b, "AA#1");
            let out = h.ticket(1, &a, "BB#1");
            let rec = out
                .iter()
                .find_map(|o| match o {
                    Output::RecordMatch(m) => Some((**m).clone()),
                    _ => None,
                })
                .unwrap();
            let expected = if uid_hash(a.uid) < uid_hash(b.uid) { a.uid } else { b.uid };
            assert_eq!(rec.host, expected);
        }
    }

    #[test]
    fn wrong_code_does_not_match_and_expires_with_error() {
        let mut h = Harness::new(EngineConfig { ticket_ttl: Duration::from_secs(30), ..Default::default() });
        let (a, b, c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        for u in [&a, &b, &c] {
            h.add(u);
        }
        h.connect(1, 1);
        h.connect(2, 2);
        h.ticket(1, &a, "BB#1");
        let out = h.ticket(2, &b, "CC#1"); // b names someone else
        assert_eq!(sent(&out, 2), vec![json!({"type": "create-ticket-resp"})]);
        assert!(sent(&out, 1).is_empty());
        assert!(h.advance(Duration::from_secs(29)).is_empty());
        let out = h.advance(Duration::from_secs(1));
        for (conn, target) in [(1, "BB#1"), (2, "CC#1")] {
            let msgs = sent(&out, conn);
            assert_eq!(msgs.len(), 1);
            assert_eq!(msgs[0]["type"], "get-ticket-resp");
            assert_eq!(msgs[0]["error"], msg::did_not_connect(target));
            assert!(disconnected(&out, conn));
        }
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn bad_play_key_and_unknown_account_are_refused() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        let mut v = h.ticket_json(&a, "BB#1", 2);
        v["user"]["playKey"] = json!("not-the-key");
        let out = h.raw(1, v.to_string().as_bytes());
        assert_eq!(sent(&out, 1)[0]["error"], msg::LOGIN_EXPIRED);
        assert!(disconnected(&out, 1));

        // Rotated key (password change): the old key stops working.
        let mut rotated = a.clone();
        rotated.play_key_version = 2;
        h.add(&rotated);
        h.connect(2, 2);
        h.now += Duration::from_secs(3);
        let v = h.ticket_json(&a, "BB#1", 2);
        let out = h.raw(2, v.to_string().as_bytes());
        assert_eq!(sent(&out, 2)[0]["error"], msg::LOGIN_EXPIRED);

        let stranger = user("ZZ#9", "z");
        h.connect(3, 3);
        let out = h.ticket(3, &stranger, "AA#1");
        assert_eq!(sent(&out, 3)[0]["error"], msg::ACCOUNT_NOT_FOUND);

        h.connect(4, 4);
        let mut v = h.ticket_json(&a, "BB#1", 2);
        v["user"]["uid"] = json!("not-a-uuid");
        let out = h.raw(4, v.to_string().as_bytes());
        assert_eq!(sent(&out, 4)[0]["error"], msg::NOT_LOGGED_IN);
    }

    #[test]
    fn banned_no_code_and_self_target() {
        let mut h = Harness::new(EngineConfig::default());
        let mut banned = user("BA#1", "b");
        banned.banned_until = Some(Utc::now() + chrono::Duration::days(1));
        let mut nocode = user("XX#1", "n");
        nocode.connect_code = None;
        let me = user("ME#1", "me");
        for u in [&banned, &nocode, &me] {
            h.add(u);
        }
        h.connect(1, 1);
        assert_eq!(sent(&h.ticket(1, &banned, "AA#1"), 1)[0]["error"], msg::BANNED);
        h.connect(2, 2);
        assert_eq!(sent(&h.ticket(2, &nocode, "AA#1"), 2)[0]["error"], msg::NO_CONNECT_CODE);
        h.connect(3, 3);
        let err = &sent(&h.ticket(3, &me, "me#1"), 3)[0]["error"];
        assert_eq!(err, msg::OWN_CODE);
    }

    #[test]
    fn party_is_not_supported_and_teams_needs_a_room() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        // Mode 3 is a room's game ticket now: without a live room it is refused.
        for (i, (mode, code, err)) in [
            (3u8, "", msg::ROOM_NOT_FOUND.to_string()),
            (3, "KFQB", msg::ROOM_NOT_FOUND.to_string()),
            (4, "", msg::not_available("Party")),
        ]
        .into_iter()
        .enumerate()
        {
            let conn = 10 + i as u64;
            h.connect(conn, conn as u16);
            let v = h.ticket_json(&a, code, mode);
            let out = h.raw(conn, v.to_string().as_bytes());
            let msgs = sent(&out, conn);
            assert_eq!(msgs[0]["type"], "create-ticket-resp");
            assert_eq!(msgs[0]["error"], err);
            assert!(disconnected(&out, conn));
        }
        h.connect(20, 20);
        let v = h.ticket_json(&a, "BB#1", 9);
        assert_eq!(sent(&h.raw(20, v.to_string().as_bytes()), 20)[0]["error"], "Unknown game mode");
    }

    #[test]
    fn malformed_packets_get_an_error_not_a_crash() {
        let mut h = Harness::new(EngineConfig::default());
        let garbage: Vec<Vec<u8>> = vec![
            vec![],
            b"\x00\x01\x02".to_vec(),
            b"{".to_vec(),
            b"null".to_vec(),
            br#"{"type":"create-ticket","user":5}"#.to_vec(),
            br#"{"type":"create-ticket","user":{"uid":"x","playKey":"y"},"search":{"mode":2,"connectCode":"ABCD#1"}}"#
                .to_vec(),
            br#"{"type":"get-ticket"}"#.to_vec(),
            vec![b'a'; MAX_PACKET + 1],
        ];
        for (i, g) in garbage.into_iter().enumerate() {
            let conn = i as u64 + 1;
            h.connect(conn, 1);
            let out = h.raw(conn, &g);
            let msgs = sent(&out, conn);
            assert_eq!(msgs.len(), 1, "case {i}");
            assert_eq!(msgs[0]["type"], "create-ticket-resp");
            assert!(msgs[0]["error"].is_string());
            assert!(disconnected(&out, conn));
            // Further packets on a finished connection are ignored.
            assert!(h.raw(conn, b"{}").is_empty());
        }
        // Invalid target code.
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(100, 1);
        let mut v = h.ticket_json(&a, "", 2);
        v["search"]["connectCode"] = json!([0x41, 0x41]);
        assert_eq!(sent(&h.raw(100, v.to_string().as_bytes()), 100)[0]["error"], "Invalid connect code");
        // Packets for unknown connections are ignored.
        assert!(h.input(Input::Packet { conn: 999, data: b"{}".to_vec() }).is_empty());
    }

    #[test]
    fn disconnect_cancels_ticket() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.ticket(1, &a, "BB#1");
        h.input(Input::Disconnected { conn: 1 });
        assert_eq!(h.e.connection_count(), 0);
        h.connect(2, 2);
        let out = h.ticket(2, &b, "AA#1");
        assert_eq!(sent(&out, 2), vec![json!({"type": "create-ticket-resp"})]);
        assert_eq!(h.e.waiting_count(), 1);
    }

    #[test]
    fn newer_ticket_replaces_older_one_for_same_account() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        h.connect(2, 2);
        h.ticket(1, &a, "BB#1");
        h.now += Duration::from_secs(3);
        let out = h.ticket(2, &a, "CC#1");
        assert_eq!(sent(&out, 1)[0]["error"], msg::REPLACED);
        assert!(disconnected(&out, 1));
        assert_eq!(sent(&out, 2), vec![json!({"type": "create-ticket-resp"})]);
    }

    #[test]
    fn ticket_rate_limit_per_account() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        h.connect(2, 2);
        h.ticket(1, &a, "BB#1");
        let out = h.ticket(2, &a, "BB#1");
        assert_eq!(sent(&out, 2)[0]["error"], msg::SEARCHING_TOO_OFTEN);
    }

    /// Anyone can send a ticket with someone else's uid (opponents see it, `/user/{uid}` is
    /// public). Without the play key such tickets must not use up that account's ticket limit.
    #[test]
    fn uid_rate_limit_needs_the_play_key() {
        let mut h = Harness::new(EngineConfig::default());
        let (victim, b) = (user("VI#1", "victim"), user("BB#1", "b"));
        h.add(&victim);
        h.add(&b);
        for conn in 1..=5 {
            h.connect(conn, 1);
            let mut v = h.ticket_json(&victim, "BB#1", 2);
            v["user"]["playKey"] = json!("x");
            let out = h.raw(conn, v.to_string().as_bytes());
            assert_eq!(sent(&out, conn)[0]["error"], msg::LOGIN_EXPIRED);
        }
        h.connect(10, 1);
        let out = h.ticket(10, &victim, "BB#1");
        assert_eq!(sent(&out, 10), vec![json!({"type": "create-ticket-resp"})]);
        assert_eq!(h.e.waiting_count(), 1);
    }

    /// Tickets per source address are limited before the account lookup, so random uids cannot
    /// flood the database.
    #[test]
    fn ip_ticket_limit_applies_before_the_account_lookup() {
        let mut h = Harness::new(EngineConfig {
            ip_ticket_window: Window::new(3, Duration::from_secs(10)),
            ..Default::default()
        });
        let fetches = |out: &[Output]| out.iter().filter(|o| matches!(o, Output::FetchUser { .. })).count();
        for conn in 1..=3 {
            h.connect_from(conn, &format!("198.51.100.7:{}", 40000 + conn));
            let v = h.ticket_json(&user("RA#1", "r"), "BB#1", 2);
            let out = h.raw(conn, v.to_string().as_bytes());
            assert_eq!(fetches(&out), 1);
            assert_eq!(sent(&out, conn)[0]["error"], msg::ACCOUNT_NOT_FOUND);
        }
        h.connect_from(4, "198.51.100.7:40004");
        let v = h.ticket_json(&user("RA#1", "r"), "BB#1", 2);
        let out = h.raw(4, v.to_string().as_bytes());
        assert_eq!(fetches(&out), 0);
        assert_eq!(sent(&out, 4)[0]["error"], msg::TOO_MANY_SEARCHES);
        assert!(disconnected(&out, 4));
        // Another address is not affected; the limit frees up after its window.
        h.connect_from(5, "198.51.100.8:40000");
        let v = h.ticket_json(&user("RA#1", "r"), "BB#1", 2);
        assert_eq!(fetches(&h.raw(5, v.to_string().as_bytes())), 1);
        h.now += Duration::from_secs(10);
        h.connect_from(6, "198.51.100.7:40006");
        let a = user("AA#1", "a");
        h.add(&a);
        let out = h.ticket(6, &a, "BB#1");
        assert_eq!(sent(&out, 6), vec![json!({"type": "create-ticket-resp"})]);
    }

    /// One account lookup in flight per connection: a second ticket before the first is answered
    /// is refused, and the late answer to the first is ignored.
    #[test]
    fn second_ticket_during_lookup_is_refused() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        let v = h.ticket_json(&a, "BB#1", 2);
        let out = h.input(Input::Packet { conn: 1, data: v.to_string().into_bytes() });
        let Some(Output::FetchUser { seq, .. }) = out.last().cloned() else { panic!("{out:?}") };
        let out = h.input(Input::Packet { conn: 1, data: v.to_string().into_bytes() });
        assert!(!out.iter().any(|o| matches!(o, Output::FetchUser { .. })));
        assert_eq!(sent(&out, 1)[0]["error"], msg::INVALID_REQUEST);
        assert!(disconnected(&out, 1));
        assert!(h.input(Input::UserFetched { conn: 1, seq, result: FetchResult::Found(a) }).is_empty());
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn idle_connection_is_closed() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        h.connect(2, 2);
        h.ticket(2, &a, "BB#1");
        assert!(h.advance(Duration::from_secs(9)).is_empty());
        let out = h.advance(Duration::from_secs(1));
        assert_eq!(sent(&out, 1), vec![json!({"type": "create-ticket-resp", "error": msg::NO_REQUEST})]);
        assert!(disconnected(&out, 1));
        // The searching connection is not idle.
        assert!(sent(&out, 2).is_empty() && !disconnected(&out, 2));
        assert_eq!(h.e.waiting_count(), 1);
        // A closed connection is not closed again.
        assert!(h.advance(Duration::from_secs(10)).is_empty());
    }

    #[test]
    fn connections_per_address_are_capped() {
        let mut h = Harness::new(EngineConfig { max_conns_per_ip: 3, ..Default::default() });
        for conn in 1..=3 {
            h.connect_from(conn, &format!("198.51.100.7:{}", 40000 + conn));
        }
        let addr: SocketAddr = "198.51.100.7:40004".parse().unwrap();
        let out = h.input(Input::Connected { conn: 4, addr });
        assert_eq!(sent(&out, 4)[0]["error"], msg::TOO_MANY_CONNECTIONS);
        assert!(out.contains(&Output::Close { conn: 4 }));
        assert_eq!(h.e.connection_count(), 3);
        // The refused connection is not tracked: its packets and disconnect are ignored.
        let a = user("AA#1", "a");
        h.add(&a);
        assert!(h.ticket(4, &a, "BB#1").is_empty());
        assert!(h.input(Input::Disconnected { conn: 4 }).is_empty());
        // Other addresses are not affected, and a slot frees up when a connection goes away.
        h.connect_from(5, "198.51.100.8:40000");
        h.input(Input::Disconnected { conn: 1 });
        h.connect_from(6, "198.51.100.7:40006");
        assert_eq!(h.e.connection_count(), 4);

        // IPv6 addresses count per /64; IPv4-mapped ones as their IPv4 address.
        for conn in 10..=12 {
            h.connect_from(conn, &format!("[2001:db8:1:2::{conn}]:41000"));
        }
        let addr: SocketAddr = "[2001:db8:1:2:ffff::1]:41000".parse().unwrap();
        assert!(h.input(Input::Connected { conn: 13, addr }).contains(&Output::Close { conn: 13 }));
        let addr: SocketAddr = "[::ffff:198.51.100.7]:41000".parse().unwrap();
        assert!(h.input(Input::Connected { conn: 14, addr }).contains(&Output::Close { conn: 14 }));
    }

    /// The game cannot use an IPv6 peer address, and an empty `ipAddress` crashes older clients:
    /// such tickets get an explicit error before the account lookup. IPv4-mapped addresses work.
    #[test]
    fn ipv6_tickets_are_refused_ipv4_mapped_work() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect_from(1, "[2001:db8::1]:41000");
        let v = h.ticket_json(&a, "BB#1", 2);
        let out = h.raw(1, v.to_string().as_bytes());
        assert!(!out.iter().any(|o| matches!(o, Output::FetchUser { .. })));
        assert_eq!(sent(&out, 1)[0]["error"], msg::NEEDS_IPV4);
        assert!(disconnected(&out, 1));

        h.now += Duration::from_secs(3);
        h.connect_from(2, "[::ffff:198.51.100.9]:41002");
        h.connect(3, 41003);
        h.ticket(2, &a, "BB#1");
        let out = h.ticket(3, &b, "AA#1");
        let g = &sent(&out, 2)[0];
        let ips: Vec<&str> =
            g["players"].as_array().unwrap().iter().map(|p| p["ipAddress"].as_str().unwrap()).collect();
        assert!(ips.contains(&"198.51.100.9:41002"), "{ips:?}");
        assert!(ips.contains(&"203.0.113.3:41003"), "{ips:?}");
    }

    #[test]
    fn slow_account_lookup_times_out_with_error() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.connect(1, 1);
        let v = h.ticket_json(&a, "BB#1", 2);
        let out = h.input(Input::Packet { conn: 1, data: v.to_string().into_bytes() });
        let seq = match out[0] {
            Output::FetchUser { seq, .. } => seq,
            _ => panic!(),
        };
        let out = h.advance(Duration::from_secs(4));
        assert_eq!(sent(&out, 1)[0]["error"], msg::UNAVAILABLE);
        // A late answer is ignored.
        assert!(h.input(Input::UserFetched { conn: 1, seq, result: FetchResult::Found(a) }).is_empty());
        // A database error is reported the same way.
        let b = user("BB#1", "b");
        h.connect(2, 2);
        let v = h.ticket_json(&b, "AA#1", 2);
        let out = h.input(Input::Packet { conn: 2, data: v.to_string().into_bytes() });
        let seq = match out[0] {
            Output::FetchUser { seq, .. } => seq,
            _ => panic!(),
        };
        let out = h.input(Input::UserFetched { conn: 2, seq, result: FetchResult::Error("down".into()) });
        assert_eq!(sent(&out, 2)[0]["error"], msg::UNAVAILABLE);
    }

    #[test]
    fn version_gate() {
        let mut h = Harness::new(EngineConfig {
            min_app_version: Some("3.5.0".into()),
            latest_version: Some("3.5.2".into()),
            ..Default::default()
        });
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        let out = h.ticket(1, &a, "BB#1"); // sends 3.4.0
        assert_eq!(sent(&out, 1)[0]["error"], msg::update_to("3.5.2"));
        assert!(parse_version("3.5.0-beta.1") >= parse_version("3.5.0"));
        assert!(parse_version("v10.0") > parse_version("9.9.9"));
        assert_eq!(parse_version("garbage"), (0, 0, 0));
    }

    /// The Slippi client requeues with a new ticket after its 8 s P2P window
    /// fails. The same two players must not be re-paired straight away, and
    /// after repeated failures both get an explicit error.
    #[test]
    fn failed_connects_back_off_then_error() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        let mut conn = 0;
        let mut pair = |h: &mut Harness| -> Vec<Output> {
            conn += 2;
            h.connect(conn - 1, 1);
            h.connect(conn, 2);
            let mut out = h.ticket(conn - 1, &a, "BB#1");
            out.extend(h.ticket(conn, &b, "AA#1"));
            out
        };
        let matched = |out: &[Output]| out.iter().any(|o| matches!(o, Output::RecordMatch(_)));

        assert!(matched(&pair(&mut h)), "first search pairs at once");
        let first_match = h.now;

        // Requeue after the 8 s connect window: held back, not re-paired.
        h.now = first_match + Duration::from_secs(9);
        let out = pair(&mut h);
        assert!(!matched(&out));
        assert_eq!(h.e.waiting_count(), 2);
        // Released at last_match + 8 s + 5 s.
        assert!(!matched(&h.advance(Duration::from_secs(3))));
        let out = h.advance(Duration::from_secs(1));
        assert!(matched(&out), "re-paired after the backoff");
        let second = h.now;

        // Second failure: + 10 s.
        h.now = second + Duration::from_secs(9);
        assert!(!matched(&pair(&mut h)));
        h.now = second + Duration::from_secs(17);
        assert!(!matched(&h.advance(Duration::ZERO)));
        h.now = second + Duration::from_secs(18);
        assert!(matched(&h.advance(Duration::ZERO)));
        let third = h.now;

        // Third failure: give up with an explicit error to both.
        h.now = third + Duration::from_secs(9);
        let out = pair(&mut h);
        assert!(!matched(&out));
        let errors: Vec<String> = out
            .iter()
            .filter_map(|o| match o {
                Output::Send { json, .. } => {
                    serde_json::from_str::<Value>(json).ok()?["error"].as_str().map(String::from)
                }
                _ => None,
            })
            .collect();
        assert!(errors.contains(&msg::cannot_connect("BB#1")));
        assert!(errors.contains(&msg::cannot_connect("AA#1")));
        assert_eq!(h.e.waiting_count(), 0);

        // Searching again later starts fresh.
        h.now += Duration::from_secs(120);
        h.advance(Duration::ZERO);
        assert!(matched(&pair(&mut h)));
        let _ = h.t0;
    }

    #[test]
    fn rematch_long_after_a_good_connection_is_immediate() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.connect(2, 2);
        h.ticket(1, &a, "BB#1");
        assert!(h.ticket(2, &b, "AA#1").iter().any(|o| matches!(o, Output::RecordMatch(_))));
        h.advance(Duration::from_secs(61));
        h.connect(3, 1);
        h.connect(4, 2);
        h.ticket(3, &a, "BB#1");
        assert!(h.ticket(4, &b, "AA#1").iter().any(|o| matches!(o, Output::RecordMatch(_))));
    }

    // ------------------------------------------------------------------ Unranked

    impl Harness {
        /// An Unranked ticket as Slippi's client sends it (mode 1, `connectCode: []`).
        fn unranked(&mut self, conn: ConnId, u: &MmUser) -> Vec<Output> {
            let v = self.ticket_json(u, "", 1);
            self.raw(conn, v.to_string().as_bytes())
        }
        /// An Unranked ticket with `pingLimit`, as launchers before 2026-10-27 sent it.
        fn with_ping_limit(&mut self, conn: ConnId, u: &MmUser, ping_limit: f64) -> Vec<Output> {
            let mut v = self.ticket_json(u, "", 1);
            v["pingLimit"] = json!(ping_limit);
            self.raw(conn, v.to_string().as_bytes())
        }
        fn users(&mut self, n: usize) -> Vec<MmUser> {
            (0..n)
                .map(|i| {
                    let u = user(&format!("U{}#{}", (b'A' + i as u8) as char, i + 1), &format!("p{i}"));
                    self.add(&u);
                    u
                })
                .collect()
        }
    }

    fn matches(out: &[Output]) -> Vec<MatchRecord> {
        out.iter()
            .filter_map(|o| match o {
                Output::RecordMatch(m) => Some((**m).clone()),
                _ => None,
            })
            .collect()
    }

    fn pair_of(m: &MatchRecord) -> (Uuid, Uuid) {
        pair_key(m.players[0], m.players[1])
    }

    fn default_rules() -> EngineConfig {
        EngineConfig { rulesets: Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap(), ..Default::default() }
    }

    #[test]
    fn unranked_pairs_strangers_in_arrival_order() {
        let mut h = Harness::new(default_rules());
        let u = h.users(4);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        let out = h.unranked(1, &u[0]);
        assert_eq!(sent(&out, 1), vec![json!({"type": "create-ticket-resp"})]);
        assert!(!disconnected(&out, 1));
        h.now += Duration::from_secs(1);

        let out = h.unranked(2, &u[1]);
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        assert_eq!(m[0].mode, Mode::Unranked);
        assert_eq!(m[0].region, crate::region::DEFAULT_REGION);
        let (ga, gb) = (&sent(&out, 1)[0], &sent(&out, 2)[1]);
        for g in [ga, gb] {
            assert_eq!(g["type"], "get-ticket-resp");
            assert!(g["matchId"].as_str().unwrap().starts_with("mode.unranked-"), "{g}");
            assert_eq!(g["players"].as_array().unwrap().len(), 2);
            assert_eq!(g["players"].as_array().unwrap().iter().filter(|p| p["isLocalPlayer"] == true).count(), 1);
            assert!(g.get("starters").is_none(), "only Ranked strikes starters: {g}");
            // The ruleset's stage list, as Slippi's server sends it for the mode.
            assert_eq!(g["stages"], json!([1, 2, 4, 5, 6, 9, 12, 13, 28, 31, 33, 35, 45, 46]));
            assert_eq!(g["items"], 0);
            // The mode's rules: P+'s competitive set, hold-START pause in Unranked, hazards on
            // Fountain of Dreams only.
            let rules: common::rules::MatchRules = serde_json::from_value(g["rules"].clone()).unwrap();
            let want = common::rules::MatchRules {
                pause: common::rules::Pause::Hold,
                hazard_stages: vec![0x1F],
                ..Default::default()
            };
            assert_eq!(rules, want);
            for p in g["players"].as_array().unwrap() {
                assert_eq!(p["chatMessages"].as_array().unwrap().len(), 16);
                assert!(p["ipAddress"].as_str().unwrap().starts_with("203.0.113."));
            }
        }
        assert_eq!(ga["matchId"], gb["matchId"]);
        assert_ne!(ga["isHost"], gb["isHost"]);
        assert!(disconnected(&out, 1) && disconnected(&out, 2));

        // The third waits; the fourth is paired with it.
        assert!(matches(&h.unranked(3, &u[2])).is_empty());
        assert_eq!(h.e.waiting_count(), 1);
        let m = matches(&h.unranked(4, &u[3]));
        assert_eq!(pair_of(&m[0]), pair_key(u[2].uid, u[3].uid));
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn unranked_ignores_the_code_and_never_meets_direct() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(3);
        for c in 1..=3 {
            h.connect(c, c as u16);
        }
        // A Direct ticket naming u1's code does not take u1's Unranked ticket, nor the reverse.
        h.ticket(1, &u[0], &u[1].connect_code.clone().unwrap());
        // Whatever bytes an Unranked ticket carries as its code are ignored.
        let mut v = h.ticket_json(&u[1], "", 1);
        v["search"]["connectCode"] = json!([0x41, 0x41]);
        let out = h.raw(2, v.to_string().as_bytes());
        assert_eq!(sent(&out, 2), vec![json!({"type": "create-ticket-resp"})]);
        assert!(matches(&out).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
        let m = matches(&h.unranked(3, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[2].uid));
        assert_eq!(h.e.waiting_count(), 1, "the Direct ticket still waits");
    }

    #[test]
    fn unranked_expiry_is_an_explicit_error() {
        let mut h = Harness::new(EngineConfig { ticket_ttl: Duration::from_secs(30), ..Default::default() });
        let u = h.users(1);
        h.connect(1, 1);
        h.unranked(1, &u[0]);
        assert!(h.advance(Duration::from_secs(29)).is_empty());
        let out = h.advance(Duration::from_secs(1));
        let msgs = sent(&out, 1);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["type"], "get-ticket-resp");
        assert!(msgs[0].get("alternateStages").is_none());
        assert!(msgs[0].get("anyonePicks").is_none());
        assert_eq!(msgs[0]["error"], msg::NO_OPPONENT);
        assert!(disconnected(&out, 1));
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn unranked_cancel_and_replacement() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(3);
        for c in 1..=5 {
            h.connect(c, c as u16);
        }
        // Cancelled (the CSS's Z disconnects): never paired.
        h.unranked(1, &u[0]);
        h.input(Input::Disconnected { conn: 1 });
        assert!(matches(&h.unranked(2, &u[1])).is_empty());
        // A second search from the same account replaces the first, and is not paired with it.
        h.now += Duration::from_secs(3);
        let out = h.unranked(3, &u[1]);
        assert_eq!(sent(&out, 2)[0]["error"], msg::REPLACED);
        assert!(matches(&out).is_empty());
        assert_eq!(h.e.waiting_count(), 1);
        let m = matches(&h.unranked(4, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[2].uid));
    }

    /// Slippi's client requeues with a new ticket when the P2P connect fails. The two players who
    /// just failed are not paired again while someone else is searching, and only after a backoff
    /// when they are alone.
    #[test]
    fn unranked_failed_connect_prefers_someone_else() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(4);
        for c in 1..=8 {
            h.connect(c, c as u16);
        }
        h.unranked(1, &u[0]);
        let t = h.now;
        assert_eq!(matches(&h.unranked(2, &u[1])).len(), 1);

        // Both requeue after the 8 s window: held back from each other.
        h.now = t + Duration::from_secs(9);
        assert!(matches(&h.unranked(3, &u[0])).is_empty());
        assert!(matches(&h.unranked(4, &u[1])).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
        // A third player arrives: the oldest of the two gets them.
        h.now = t + Duration::from_secs(10);
        let m = matches(&h.unranked(5, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        h.now = t + Duration::from_secs(11);
        let m = matches(&h.unranked(6, &u[3]));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
    }

    #[test]
    fn unranked_failed_pair_backs_off_then_stops_pairing_them() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(3);
        let mut conn = 0;
        let mut requeue = |h: &mut Harness| -> Vec<Output> {
            conn += 2;
            h.connect(conn - 1, 1);
            h.connect(conn, 2);
            let mut out = h.unranked(conn - 1, &u[0]);
            out.extend(h.unranked(conn, &u[1]));
            out
        };
        assert_eq!(matches(&requeue(&mut h)).len(), 1);
        let first = h.now;

        // Alone together after a failed connect: re-paired at last match + 8 s + 5 s.
        h.now = first + Duration::from_secs(9);
        assert!(matches(&requeue(&mut h)).is_empty());
        h.now = first + Duration::from_secs(12);
        assert!(matches(&h.advance(Duration::ZERO)).is_empty());
        h.now = first + Duration::from_secs(13);
        assert_eq!(matches(&h.advance(Duration::ZERO)).len(), 1);
        let second = h.now;

        // Second failure: + 10 s.
        h.now = second + Duration::from_secs(9);
        assert!(matches(&requeue(&mut h)).is_empty());
        h.now = second + Duration::from_secs(17);
        assert!(matches(&h.advance(Duration::ZERO)).is_empty());
        h.now = second + Duration::from_secs(18);
        assert_eq!(matches(&h.advance(Duration::ZERO)).len(), 1);
        let third = h.now;

        // Third failure: no more pairing of these two, but no error either: they keep searching
        // and anyone else is welcome.
        h.now = third + Duration::from_secs(9);
        let out = requeue(&mut h);
        assert!(matches(&out).is_empty());
        assert!(out.iter().all(|o| !matches!(o, Output::Send { json, .. } if json.contains("error"))));
        h.now = third + Duration::from_secs(50);
        assert!(matches(&h.advance(Duration::ZERO)).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
        h.connect(100, 3);
        let m = matches(&h.unranked(100, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        // Bug report #310: not again once the 60 s window has passed either; they kept failing
        // three times a minute. Searching on, they wait for anyone else.
        h.now = third + Duration::from_secs(61);
        h.advance(Duration::ZERO);
        assert!(matches(&requeue(&mut h)).is_empty());
        h.now = third + Duration::from_secs(29 * 60);
        assert!(matches(&h.advance(Duration::ZERO)).is_empty());
        assert!(matches(&requeue(&mut h)).is_empty());
        // `unconnectable_hold` (30 min) after the third failure showed (its requeue at 9 s) they
        // are strangers again: the two searches waiting since 29 min are paired.
        h.now = third + Duration::from_secs(9 + 30 * 60);
        let m = matches(&h.advance(Duration::ZERO));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    /// Bug report #1148: DDK#449 and ANGE#185, 642 rating points apart, met only after 100 s of
    /// searching each time; by then their last failed connect was forgotten and never added up.
    #[test]
    fn ranked_failures_add_up_however_long_the_pair_waits_in_between() {
        let mut h = Harness::new(EngineConfig::default());
        let mut u = h.users(2);
        (u[0].rating, u[1].rating) = (2176.0, 1534.0);
        for x in &u {
            h.add(x);
        }
        let mut conn = 0;
        let mut requeue = |h: &mut Harness| -> Vec<Output> {
            conn += 2;
            h.connect(conn - 1, 1);
            h.connect(conn, 2);
            let mut out = h.ranked(conn - 1, &u[0]);
            out.extend(h.ranked(conn, &u[1]));
            out
        };
        // Three matches, each 100 s into the search, each connect failed.
        for _ in 0..3 {
            assert!(matches(&requeue(&mut h)).is_empty());
            assert!(matches(&h.advance(Duration::from_secs(99))).is_empty());
            assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
            h.now += Duration::from_secs(9);
        }
        // Kept apart now.
        assert!(matches(&requeue(&mut h)).is_empty());
        for _ in 0..5 {
            assert!(matches(&h.advance(Duration::from_secs(100))).is_empty());
        }
        assert_eq!(h.e.waiting_count(), 2);
    }

    /// A connect that worked ends the run of failed ones.
    #[test]
    fn a_match_that_connected_ends_the_run_of_failed_connects() {
        let mut h = Harness::new(EngineConfig { rematch_hold: Duration::ZERO, ..Default::default() });
        let u = h.users(2);
        let mut conn = 0;
        // Two failed, one that lasted five minutes, two failed: never three in a row.
        for lasted in [9, 9, 300, 9, 9] {
            conn += 2;
            h.connect(conn - 1, 1);
            h.connect(conn, 2);
            let mut out = h.ranked(conn - 1, &u[0]);
            out.extend(h.ranked(conn, &u[1]));
            out.extend(h.advance(Duration::from_secs(20)));
            assert_eq!(matches(&out).len(), 1);
            h.now += Duration::from_secs(lasted);
        }
    }

    #[test]
    fn unranked_regions_then_widening() {
        let regions = RegionMap::parse(r#"{"na": ["203.0.113.0/28"], "eu": ["203.0.113.16/28"]}"#).unwrap();
        let mut h = Harness::new(EngineConfig { regions, ..Default::default() });
        let u = h.users(6);
        // conn n connects from 203.0.113.n: 1-15 are na, 16-31 eu.
        for c in [1, 2, 3, 16, 17, 18] {
            h.connect(c, 41000);
        }
        h.unranked(1, &u[0]); // na
        assert!(matches(&h.unranked(16, &u[1])).is_empty()); // eu: not with na yet
        let m = matches(&h.unranked(2, &u[2])); // na: takes the na ticket, not the older eu one
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        assert_eq!(m[0].region, "na");
        let m = matches(&h.unranked(17, &u[3]));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
        assert_eq!(m[0].region, "eu");

        // One na, one eu: they wait 30 s for their own region, then take each other.
        h.unranked(3, &u[4]);
        h.now += Duration::from_secs(5);
        assert!(matches(&h.unranked(18, &u[5])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(24))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[4].uid, u[5].uid));
        assert_eq!(m[0].region, "eu+na");
    }

    /// conn n connects from 203.0.113.n: 1-15 in New York, 16-31 in Sydney, 32-47 in Dallas,
    /// 48-63 in Anchorage, 64-79 in London (New York to Sydney about 319 ms, Sydney to Dallas 283,
    /// New York to Dallas 91, Dallas to Anchorage 136, New York to Anchorage 144, New York to
    /// London 147, London to Dallas 181).
    fn geo_rules() -> EngineConfig {
        let geoip = GeoDb::from_table(&[
            ("203.0.113.0/28", 40.71, -74.01),
            ("203.0.113.16/28", -33.87, 151.21),
            ("203.0.113.32/28", 32.78, -96.80),
            ("203.0.113.48/28", 61.22, -149.90),
            ("203.0.113.64/28", 51.51, -0.13),
        ]);
        EngineConfig { geoip, ..Default::default() }
    }

    #[test]
    fn unranked_high_ping_pair_waits_for_someone_closer() {
        let mut h = Harness::new(geo_rules());
        let u = h.users(5);
        for c in [1, 16] {
            h.connect(c, 41000);
        }
        // Sydney, then New York: about 319 ms apart, held back.
        h.unranked(16, &u[0]);
        assert!(matches(&h.unranked(1, &u[1])).is_empty());
        // The limit is 100 ms, +20 every 20 s of the shorter wait: 120 at 25 s, not enough.
        assert!(matches(&h.advance(Duration::from_secs(25))).is_empty());
        // Someone in Dallas comes: 91 ms to New York, taken at once; Sydney keeps waiting.
        h.connect(32, 41000);
        let m = matches(&h.unranked(32, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[2].uid));
        assert_eq!(h.e.waiting_count(), 1);
        // Another New York player, 26 s into Sydney's search: above 200 ms, so never paired,
        // however long both wait.
        h.now += Duration::from_secs(1);
        h.connect(2, 41000);
        assert!(matches(&h.unranked(2, &u[3])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(300))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);

        // A pair without an estimate (an address the database does not place) is never held:
        // such a player takes Sydney at once.
        h.connect_from(100, "198.51.100.7:41000");
        let m = matches(&h.unranked(100, &u[4]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[4].uid));
    }

    #[test]
    fn unranked_takes_the_lowest_ping_of_several_opponents() {
        let mut h = Harness::new(geo_rules());
        let u = h.users(3);
        for c in [16, 32] {
            h.connect(c, 41000);
        }
        h.connect(48, 41000);
        // Dallas and Anchorage (136 ms apart) wait until both have searched 40 s ...
        h.unranked(32, &u[0]);
        assert!(matches(&h.unranked(48, &u[1])).is_empty());
        h.now += Duration::from_secs(40);
        // ... and then New York comes: Dallas takes it (91 ms) over Anchorage (within the limit
        // by now, but the higher one).
        h.connect(1, 41000);
        let m = matches(&h.unranked(1, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    impl Harness {
        /// Players with these hidden Unranked ratings (and the default Ranked one).
        fn unranked_rated(&mut self, ratings: &[f64]) -> Vec<MmUser> {
            ratings
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut u = user(&format!("U{}#{}", (b'A' + i as u8) as char, i + 1), &format!("u{i}"));
                    u.unranked_rating = *r;
                    self.add(&u);
                    u
                })
                .collect()
        }
    }

    #[test]
    fn unranked_holds_back_far_hidden_ratings_until_the_band_widens() {
        let mut h = Harness::new(default_rules());
        let u = h.unranked_rated(&[1500.0, 1400.0, 1360.0, 1610.0]);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        // 100 apart, inside ±150: at once.
        h.unranked(1, &u[0]);
        let m = matches(&h.unranked(2, &u[1]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // 250 apart: the band grows 50 every 15 s of the longer wait, as Ranked's, so 30 s.
        h.unranked(3, &u[2]);
        assert!(matches(&h.unranked(4, &u[3])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(29))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[2].uid, u[3].uid));
    }

    #[test]
    fn unranked_pairs_by_the_hidden_rating_not_the_ranked_one() {
        let mut h = Harness::new(default_rules());
        let mut u = h.unranked_rated(&[1400.0, 2000.0]);
        // Equal Ranked ratings, 600 apart in Unranked: held back (the band reaches 600 at 135 s,
        // but any gap is allowed at 30 s).
        for x in u.iter_mut() {
            x.rating = 1700.0;
            x.ranked_sets = 20;
            h.add(x);
        }
        h.connect(1, 41001);
        h.connect(2, 41002);
        h.unranked(1, &u[0]);
        assert!(matches(&h.unranked(2, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(29))).is_empty());
        assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
    }

    #[test]
    fn unranked_allows_any_rating_gap_after_30_s() {
        // The top-rated player of 2026-11-03 (2388) and the one other searcher, 918 below: the
        // band would reach 918 at 240 s; the wait stops at 30 s of the longer-waiting one.
        let mut h = Harness::new(default_rules());
        let u = h.unranked_rated(&[2388.0, 1470.0]);
        h.connect(1, 41001);
        h.unranked(1, &u[0]);
        assert!(matches(&h.advance(Duration::from_secs(15))).is_empty());
        // The second searches after 15 s: 15 s more, as the first has waited the longest.
        h.connect(2, 41002);
        assert!(matches(&h.unranked(2, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(14))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    #[test]
    fn unranked_prefers_the_closer_hidden_rating_of_several_opponents() {
        let mut h = Harness::new(default_rules());
        let u = h.unranked_rated(&[1500.0, 1700.0, 1450.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        h.unranked(1, &u[0]);
        h.unranked(2, &u[1]);
        // After 15 s the band is ±200, so 1700 would fit 1500 now; but 1450 comes, and is closer.
        h.now += Duration::from_secs(15);
        let m = matches(&h.unranked(3, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    #[test]
    fn unranked_weighs_ping_against_the_rating_gap() {
        // Dallas (1400) and Anchorage (1400, 136 ms away) both search; then New York (91 ms from
        // Dallas, 144 from Anchorage) comes. Each pair "costs" the waiting its ping and its
        // rating gap need: Anchorage 40 s for 136 ms (+20 every 20 s), New York none for its ping
        // plus 15 s for every 50 points past 150 (here up to 60 s: the default 30 s cap would
        // make New York's cost the smaller one in both).
        for (waited, ny_rating, dallas_takes) in [(40, 1650.0, "New York"), (45, 1700.0, "Anchorage")] {
            let mut h = Harness::new(EngineConfig { unranked_band_max_wait: Duration::from_secs(60), ..geo_rules() });
            let u = h.unranked_rated(&[1400.0, 1400.0, ny_rating]);
            h.connect(32, 41000);
            h.connect(48, 41000);
            h.connect(1, 41000);
            h.unranked(32, &u[0]);
            assert!(matches(&h.unranked(48, &u[1])).is_empty());
            h.now += Duration::from_secs(waited);
            let m = matches(&h.unranked(1, &u[2]));
            assert_eq!(m.len(), 1);
            let other = if dallas_takes == "New York" { u[2].uid } else { u[1].uid };
            // 250 apart costs 30 s, under Anchorage's 40; 300 apart costs 45 s, over it.
            assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, other), "{dallas_takes} at {waited} s");
        }
    }

    #[test]
    fn unranked_wait_adds_the_ping_and_rating_waits() {
        let h = Harness::new(default_rules());
        let w = |ping, gap| h.e.unranked_wait(Mode::Unranked, ping, gap);
        assert_eq!(w(None, 0.0), 0.0);
        assert_eq!(w(Some(99.0), 150.0), 0.0);
        assert_eq!(w(Some(147.0), 0.0), 60.0);
        assert_eq!(w(None, 200.0), 15.0);
        // 125 ms needs the 140 ms limit (40 s), 250 points the ±250 band (30 s).
        assert_eq!(w(Some(125.0), 250.0), 70.0);
        // The rating gap's part is at most 30 s, in 2v2 15 s.
        assert_eq!(w(None, 918.0), 30.0);
        assert_eq!(w(Some(147.0), 918.0), 90.0);
        assert_eq!(h.e.unranked_wait(Mode::Twos, None, 918.0), 15.0);
        assert_eq!(h.e.unranked_wait(Mode::Twos, None, 150.0), 0.0);
    }

    #[test]
    fn a_new_search_does_not_take_a_far_opponent_at_once() {
        let mut h = Harness::new(geo_rules());
        let u = h.users(4);
        // Dallas has searched 60 s alone: its own limit would be 160 ms by now.
        h.connect(32, 41000);
        h.unranked(32, &u[0]);
        assert!(matches(&h.advance(Duration::from_secs(60))).is_empty());
        // Anchorage searches, 136 ms from Dallas: held back, as Anchorage has only just started
        // (100 ms).
        h.connect(48, 41000);
        assert!(matches(&h.unranked(48, &u[1])).is_empty());
        // New York comes 5 s later, 91 ms from Dallas: taken at once.
        h.now += Duration::from_secs(5);
        h.connect(1, 41000);
        let m = matches(&h.unranked(1, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        // Another Dallas player for Anchorage: the pair is held until the new one has searched
        // 40 s (140 ms).
        h.connect(33, 41000);
        assert!(matches(&h.unranked(33, &u[3])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(39))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
    }

    #[test]
    fn ranked_high_ping_pair_waits_too() {
        let mut h = Harness::new(geo_rules());
        let u = h.rated(&[1500.0, 1500.0, 1520.0]);
        for c in [1, 16] {
            h.connect(c, 41000);
        }
        h.ranked(1, &u[0]); // New York
        assert!(matches(&h.ranked(16, &u[1])).is_empty()); // Sydney, the same rating
        assert!(matches(&h.advance(Duration::from_secs(20))).is_empty());
        h.connect(2, 41000);
        // A New York player 20 points away beats the equal rating 319 ms away.
        let m = matches(&h.ranked(2, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    #[test]
    fn the_ping_limit_stops_at_200() {
        let mut h = Harness::new(geo_rules());
        let u = h.users(4);
        for c in [64, 32] {
            h.connect(c, 41000);
        }
        // London and Dallas, about 181 ms apart: 100, 120, ... 180 at 80 s, then 200 when both
        // have searched 100 s.
        h.unranked(64, &u[0]);
        assert!(matches(&h.unranked(32, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(99))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // New York and Sydney, about 319 ms apart: never, past the 200 ms limit at 100 s.
        for c in [1, 16] {
            h.connect(c, 41000);
        }
        h.ranked(1, &u[2]);
        assert!(matches(&h.ranked(16, &u[3])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(300))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
    }

    #[test]
    fn the_ranked_ping_limit_stops_at_150() {
        let mut h = Harness::new(geo_rules());
        let u = h.rated(&[1500.0; 4]);
        for c in [1, 64] {
            h.connect(c, 41000);
        }
        // New York and London, about 147 ms apart: 100, 120, 140 at 40 s, then 150 when both
        // have searched 60 s.
        h.ranked(1, &u[0]);
        assert!(matches(&h.ranked(64, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // London and Dallas, about 181 ms apart, which Unranked pairs at 100 s: never in Ranked.
        for c in [65, 32] {
            h.connect(c, 41000);
        }
        h.ranked(65, &u[2]);
        assert!(matches(&h.ranked(32, &u[3])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(300))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
    }

    /// Ranked searches from `conns` (in twos from one place, so each two pair at once), for
    /// [`Engine::best_they_will_get`]'s arrival rate.
    fn ranked_history(h: &mut Harness, conns: &[ConnId], users: &[MmUser]) {
        for (c, u) in conns.iter().zip(users) {
            h.connect(*c, 41000);
            h.ranked(*c, u);
        }
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn a_far_ranked_player_takes_the_best_they_will_get() {
        let mut h = Harness::new(geo_rules());
        let u = h.rated(&[1500.0; 4]);
        // Ten minutes of history: two Dallas players, who are no closer to London than Dallas.
        ranked_history(&mut h, &[32, 33], &u[..2]);
        h.advance(Duration::from_secs(600));
        // London, then Dallas 29 s later: about 181 ms, above the Ranked cap of 150.
        h.connect(64, 41000);
        assert!(matches(&h.ranked(64, &u[2])).is_empty());
        h.advance(Duration::from_secs(29));
        h.connect(34, 41000);
        assert!(matches(&h.ranked(34, &u[3])).is_empty());
        // London has searched 30 s and nobody closer is expected: the Dallas player, whose own wait
        // is 1 s, is the best London will get.
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[2].uid, u[3].uid));
    }

    #[test]
    fn a_far_ranked_player_waits_when_someone_closer_is_likely_to_come() {
        let mut h = Harness::new(geo_rules());
        let u = h.rated(&[1500.0; 14]);
        // Ten minutes of history with 12 New York searches (147 ms from London, closer than
        // Dallas): 12 in 600 s is 1.2 in the next 60 s, so London keeps waiting for one.
        ranked_history(&mut h, &(1..=12).collect::<Vec<_>>(), &u[..12]);
        h.advance(Duration::from_secs(600));
        h.connect(64, 41000);
        h.ranked(64, &u[12]);
        h.advance(Duration::from_secs(29));
        h.connect(34, 41000);
        assert!(matches(&h.ranked(34, &u[13])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(1))).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(60))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
    }

    #[test]
    fn the_best_they_will_get_waits_for_history_and_has_a_cap() {
        // mm has just started: no rate to go by, so the ping limit holds (London-Dallas never).
        let mut h = Harness::new(geo_rules());
        let u = h.rated(&[1500.0; 4]);
        h.connect(64, 41000);
        h.ranked(64, &u[0]);
        h.connect(32, 41000);
        assert!(matches(&h.ranked(32, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(300))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);

        // A cap of 180: London-Dallas (181) never, whatever the history.
        let mut h = Harness::new(EngineConfig { ranked_boost_max: 180.0, ..geo_rules() });
        let u = h.rated(&[1500.0; 4]);
        ranked_history(&mut h, &[32, 33], &u[..2]);
        h.advance(Duration::from_secs(600));
        h.connect(64, 41000);
        h.ranked(64, &u[2]);
        h.connect(34, 41000);
        assert!(matches(&h.ranked(34, &u[3])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(300))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
    }

    #[test]
    fn a_far_ranked_player_still_takes_someone_within_the_limit_first() {
        let mut h = Harness::new(geo_rules());
        let u = h.rated(&[1500.0, 1500.0, 1500.0, 1500.0, 1800.0]);
        ranked_history(&mut h, &[32, 33], &u[..2]);
        h.advance(Duration::from_secs(600));
        // London (1500), then a second later Dallas (1500, 181 ms) and another London player
        // (1800, 300 points away: within the band once the first has searched 30 s).
        h.connect(64, 41000);
        h.ranked(64, &u[2]);
        h.advance(Duration::from_secs(1));
        h.connect(34, 41000);
        assert!(matches(&h.ranked(34, &u[3])).is_empty());
        h.connect(65, 41000);
        assert!(matches(&h.ranked(65, &u[4])).is_empty());
        // At 30 s both are allowed; Ranked takes the closest rating, but a pair within the ping
        // limit before one above it: the two in London.
        assert!(matches(&h.advance(Duration::from_secs(28))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[2].uid, u[4].uid));
    }

    #[test]
    fn an_older_builds_own_ping_limit_is_ignored() {
        let mut h = Harness::new(geo_rules());
        let u = h.users(2);
        for c in [32, 48] {
            h.connect(c, 41000);
        }
        // Dallas and Anchorage, 136 ms apart, both sending pingLimit 100 (launchers before
        // 2026-10-27): paired at 40 s (140 ms) as anyone.
        h.with_ping_limit(32, &u[0], 100.0);
        assert!(matches(&h.with_ping_limit(48, &u[1], 100.0)).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(39))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    #[test]
    fn players_who_just_played_wait_before_meeting_again() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(3);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.unranked(conn, who)
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);

        // Their game is over (past the failed-connect window) and both search again: held back.
        h.now += Duration::from_secs(300);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0]);
        h.now += Duration::from_secs(2);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        // Someone else searching meanwhile is paired first.
        h.now += Duration::from_secs(8);
        let m = matches(&search(&mut h, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));

        // u1 still waits. Its last opponent was u0, but once u0 has played u2 (searching again
        // after that game, not right after the match: `UNPLAYED_SET`) u0's is u2: they meet at once.
        h.now += Duration::from_secs(90);
        h.advance(Duration::ZERO);
        let m = matches(&search(&mut h, &u[0]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));

        // u0 and u1 just played: alone in the queue, they meet once both have waited 60 s.
        h.now += Duration::from_secs(300);
        h.advance(Duration::ZERO);
        search(&mut h, &u[1]);
        h.now += Duration::from_secs(5);
        assert!(matches(&search(&mut h, &u[0])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    /// A game over within the failed-connect window (a quick quit) is a rematch, not a failed
    /// connect: the two searched again well after Slippi's 8 s window, so the rematch hold applies
    /// (board card 229: re-paired 13-55 s after a short game, the hold never ran).
    #[test]
    fn a_short_game_is_held_back_like_any_rematch() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(2);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.unranked(conn, who)
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
        let first = h.now;

        // One quits 20 s in; both search again: not paired at the failed-connect backoff ...
        h.now = first + Duration::from_secs(20);
        search(&mut h, &u[0]);
        h.now = first + Duration::from_secs(22);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(30))).is_empty());
        // ... but once both have waited 60 s.
        h.now = first + Duration::from_secs(81);
        assert!(matches(&h.advance(Duration::ZERO)).is_empty());
        h.now = first + Duration::from_secs(82);
        let m = matches(&h.advance(Duration::ZERO));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    /// The hold counts the shorter wait: one who searches a minute after the other is not paired
    /// with the opponent they just played at once, but after a minute of their own.
    #[test]
    fn rematch_hold_waits_for_both() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(2);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.unranked(conn, who)
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
        h.now += Duration::from_secs(300);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0]);
        assert!(matches(&h.advance(Duration::from_secs(60))).is_empty());
        assert!(matches(&search(&mut h, &u[1])).is_empty(), "the later one has not waited");
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
    }

    /// Bug report #273: the same two for three Ranked sets in a row, each after the 60 s hold, as
    /// nobody else searched in that minute. After two matches in a row they wait 5 min; a match
    /// with someone else in between starts over at one.
    #[test]
    fn a_third_match_in_a_row_waits_longer() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(3);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.unranked(conn, who)
        };
        let next_game = |h: &mut Harness| {
            h.now += Duration::from_secs(300);
            h.advance(Duration::ZERO);
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
        // Second match: 60 s.
        next_game(&mut h);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
        // Third match: 5 min.
        next_game(&mut h);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(60))).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(239))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // Fourth: 5 min as well, and anyone else searching meanwhile goes first.
        next_game(&mut h);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(120))).is_empty());
        let m = matches(&search(&mut h, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        // u1, still searching, meets u0 at once after its game with u2: the run is over ...
        next_game(&mut h);
        let m = matches(&search(&mut h, &u[0]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // ... and the next time they are held back 60 s, not 5 min.
        next_game(&mut h);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
    }

    /// Prod 2026-12-17: u0 and u1 had played; u1 met u2, who quit 12 s in, and searched again 22 s
    /// after that match. The set with u2 was never played, so it does not end u0 and u1's run: their
    /// second match still waits 60 s (it was at once), their third 5 min (it was 60 s).
    #[test]
    fn a_set_quit_at_the_start_does_not_end_a_run() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.rated(&[1500.0, 1510.0, 1490.0]);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.ranked(conn, who)
        };
        let next_game = |h: &mut Harness| {
            h.now += Duration::from_secs(300);
            h.advance(Duration::ZERO);
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
        // u1 meets u2, who quits; u1 searches again 22 s after that match, u0 is searching.
        next_game(&mut h);
        search(&mut h, &u[1]);
        let m = matches(&search(&mut h, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[2].uid));
        search(&mut h, &u[0]);
        h.now += Duration::from_secs(22);
        h.advance(Duration::ZERO);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        // u0 has waited 22 s: u1 and u0 are paired when u1 has waited 60 s.
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // Their next: the third in a row, 5 min.
        next_game(&mut h);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(299))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    /// Prod 2026-12-29: a deploy restarted mm during a Ranked set, and its two players, who searched
    /// again within 10 s of each other after it, were paired again at once. The matches read back
    /// when mm starts are its players' last opponents: 60 s after one, 5 min after two in a row.
    #[test]
    fn the_rematch_hold_outlives_a_restart() {
        let row = |id: &str, mode: Mode, p: [&MmUser; 2], age: u64| common::db::RecentMatch {
            match_id: id.into(),
            mode: mode.as_u8() as i16,
            players: vec![p[0].uid, p[1].uid],
            is_host: p[0].uid,
            room_code: None,
            age_ms: age as i64 * 1000,
            game: String::new(),
        };
        // The rows of an earlier mm, then u0 and u1 search: how long until they are paired.
        let waits = |rows: &dyn Fn(&[MmUser]) -> Vec<common::db::RecentMatch>| -> u64 {
            let mut h = Harness::new(EngineConfig::default());
            h.now += Duration::from_secs(3600);
            h.advance(Duration::ZERO);
            let u = h.rated(&[1500.0, 1510.0, 1490.0]);
            h.input(Input::MatchesRestored(rows(&u)));
            h.connect(1, 41000);
            h.connect(2, 41000);
            h.ranked(1, &u[0]);
            let mut out = h.ranked(2, &u[1]);
            for s in 0..=300 {
                if let [m] = &matches(&out)[..] {
                    assert_eq!(pair_of(m), pair_key(u[0].uid, u[1].uid));
                    return s;
                }
                out = h.advance(Duration::from_secs(1));
            }
            panic!("never paired");
        };
        let (r, un) = (Mode::Ranked, Mode::Unranked);
        assert_eq!(waits(&|_| vec![]), 0);
        assert_eq!(waits(&|u| vec![row("a", r, [&u[0], &u[1]], 540)]), 60);
        assert_eq!(waits(&|u| vec![row("a", un, [&u[1], &u[0]], 1100), row("b", r, [&u[0], &u[1]], 540)]), 300);
        // Someone else since, too long ago, or a Direct match: nothing to hold them back for.
        assert_eq!(waits(&|u| vec![row("a", r, [&u[0], &u[1]], 1100), row("b", r, [&u[0], &u[2]], 540)]), 0);
        assert_eq!(waits(&|u| vec![row("a", r, [&u[0], &u[1]], 1800)]), 0);
        assert_eq!(waits(&|u| vec![row("a", Mode::Direct, [&u[0], &u[1]], 540)]), 0);
        // u0 did not connect to u2 and was paired with u1 8 s later: their second in a row.
        let failed = |u: &[MmUser]| {
            let (a, b, c) = (&u[0], &u[1], &u[2]);
            vec![row("a", r, [a, b], 1100), row("b", r, [a, c], 548), row("c", r, [a, b], 540)]
        };
        assert_eq!(waits(&failed), 300);
    }

    /// The rows come up to a minute after mm started: a match it made meanwhile is the newer one,
    /// and its own row does not count it twice.
    #[test]
    fn restored_matches_do_not_replace_newer_ones() {
        let mut h = Harness::new(EngineConfig::default());
        h.now += Duration::from_secs(3600);
        h.advance(Duration::ZERO);
        let u = h.rated(&[1500.0, 1510.0, 1490.0]);
        h.connect(1, 41000);
        h.connect(2, 41000);
        h.ranked(1, &u[0]);
        let made = matches(&h.ranked(2, &u[1]));
        let id = made[0].match_id.clone();
        h.now += Duration::from_secs(30);
        h.advance(Duration::ZERO);
        let row = |id: &str, a: &MmUser, b: &MmUser, age_ms: i64| common::db::RecentMatch {
            match_id: id.into(),
            mode: Mode::Ranked.as_u8() as i16,
            players: vec![a.uid, b.uid],
            is_host: a.uid,
            room_code: None,
            age_ms,
            game: String::new(),
        };
        h.input(Input::MatchesRestored(vec![row("old", &u[0], &u[2], 600_000), row(&id, &u[0], &u[1], 29_990)]));
        let now = h.now;
        assert_eq!(h.e.in_a_row(now, u[0].uid, u[1].uid), 1);
        assert_eq!(h.e.in_a_row(now, u[0].uid, u[2].uid), 0);
    }

    /// `MM_REMATCH_HOLD_SECS=0` (the test harness) turns the 5 min hold off as well.
    #[test]
    fn no_rematch_hold_means_none_in_a_row_either() {
        let mut h = Harness::new(EngineConfig { rematch_hold: Duration::ZERO, ..EngineConfig::default() });
        let u = h.users(2);
        let mut conn = 0;
        for _ in 0..4 {
            h.now += Duration::from_secs(300);
            h.advance(Duration::ZERO);
            conn += 1;
            h.connect(conn, 41000);
            h.unranked(conn, &u[0]);
            conn += 1;
            h.connect(conn, 41000);
            assert_eq!(matches(&h.unranked(conn, &u[1])).len(), 1);
        }
    }

    /// Prod 2026-11-09: of two who had just played, one was paired with someone else, did not
    /// connect and searched again 8 s later, and the two were paired again 30 s on. A match that
    /// did not connect makes nobody a last opponent: the hold for the first one still applies.
    #[test]
    fn a_failed_connect_is_not_a_last_opponent() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(3);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.unranked(conn, who)
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
        // A game later u0 searches and meets u2, whose connect fails; u2 gives up, u0 requeues.
        h.now += Duration::from_secs(300);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0]);
        let m = matches(&search(&mut h, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        h.now += Duration::from_secs(8);
        h.advance(Duration::ZERO);
        assert!(matches(&search(&mut h, &u[0])).is_empty());
        // u1 searches: u0 and u1 are still each other's last opponent.
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // A match that connected (searched again well after it) does count.
        h.now += Duration::from_secs(300);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
    }

    /// Direct: friends who played a short game and search for each other again are paired at
    /// once, not backed off as a failed connect (and never told they cannot connect).
    #[test]
    fn direct_short_game_rematch_is_immediate() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        let mut conn = 0;
        let mut pair = |h: &mut Harness| -> Vec<Output> {
            conn += 2;
            h.connect(conn - 1, 1);
            h.connect(conn, 2);
            let mut out = h.ticket(conn - 1, &a, "BB#1");
            out.extend(h.ticket(conn, &b, "AA#1"));
            out
        };
        let matched = |out: &[Output]| out.iter().any(|o| matches!(o, Output::RecordMatch(_)));
        for _ in 0..4 {
            assert!(matched(&pair(&mut h)));
            h.now += Duration::from_secs(15);
            h.advance(Duration::ZERO);
        }
    }

    #[test]
    fn ranked_rematch_waits_too_and_memory_runs_out() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.rated(&[1500.0, 1510.0]);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            h.ranked(conn, who)
        };
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
        // A set later: held back for 60 s.
        h.now += Duration::from_secs(900);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0]);
        assert!(matches(&search(&mut h, &u[1])).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(59))).is_empty());
        assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
        // Over half an hour later they are strangers again.
        h.now += Duration::from_secs(31 * 60);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0]);
        assert_eq!(matches(&search(&mut h, &u[1])).len(), 1);
    }

    /// Bug report #226: two Ranked players whose set ended in its ping check search again naming
    /// each other (`avoid`, `after`): they are not paired for `ranked_avoid`, anyone else is, and
    /// an `avoid` naming someone who was not the player's last opponent keeps nobody away.
    #[test]
    fn ranked_players_who_declined_their_ping_are_kept_apart() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.rated(&[1500.0, 1510.0, 1520.0, 1530.0]);
        let mut conn = 0;
        let mut search = |h: &mut Harness, who: &MmUser, avoid: Option<&MmUser>| -> Vec<Output> {
            conn += 1;
            h.connect(conn, 41000);
            let mut v = h.ticket_json(who, "", 0);
            if let Some(a) = avoid {
                v["search"]["avoid"] = json!([a.uid.to_string()]);
                v["search"]["after"] = json!("mode.ranked-x");
            }
            h.raw(conn, v.to_string().as_bytes())
        };
        search(&mut h, &u[0], None);
        assert_eq!(matches(&search(&mut h, &u[1], None)).len(), 1);
        // Declined at the ping check a few seconds later: both search again at once.
        h.now += Duration::from_secs(25);
        h.advance(Duration::ZERO);
        search(&mut h, &u[0], Some(&u[1]));
        assert!(matches(&search(&mut h, &u[1], Some(&u[0]))).is_empty());
        // Not after the rematch hold either; someone else comes along and is paired.
        assert!(matches(&h.advance(Duration::from_secs(120))).is_empty());
        let m = matches(&search(&mut h, &u[2], None));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        // u3 names u1, whom it never played: nobody is kept away.
        assert_eq!(h.e.ranked_avoid.len(), 1);
        let m = matches(&search(&mut h, &u[3], Some(&u[1])));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
        assert_eq!(h.e.ranked_avoid.len(), 1);
        // Three hours on, u0 and u1 may meet again.
        h.now += Duration::from_secs(3 * 3600);
        h.advance(Duration::ZERO);
        assert!(h.e.ranked_avoid.is_empty());
        search(&mut h, &u[0], None);
        assert_eq!(matches(&search(&mut h, &u[1], None)).len(), 1);
    }

    #[test]
    fn stages_come_from_ruleset() {
        let rulesets = Rulesets::parse(r#"{"direct": {"stages": [1, 2, 3], "items": 0}}"#).unwrap();
        let mut h = Harness::new(EngineConfig { rulesets, ..Default::default() });
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.connect(2, 2);
        h.ticket(1, &a, "BB#1");
        let out = h.ticket(2, &b, "AA#1");
        assert_eq!(sent(&out, 1)[0]["stages"], json!([1, 2, 3]));
    }

    // ------------------------------------------------------------------ Ranked

    impl Harness {
        /// A Ranked ticket (mode 0, `connectCode: []`).
        fn ranked(&mut self, conn: ConnId, u: &MmUser) -> Vec<Output> {
            let v = self.ticket_json(u, "", 0);
            self.raw(conn, v.to_string().as_bytes())
        }
        /// Players with these ratings.
        fn rated(&mut self, ratings: &[f64]) -> Vec<MmUser> {
            ratings
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut u = user(&format!("R{}#{}", (b'A' + i as u8) as char, i + 1), &format!("r{i}"));
                    u.rating = *r;
                    u.ranked_sets = 12;
                    self.add(&u);
                    u
                })
                .collect()
        }
    }

    /// A launcher search of several games (docs/design/every-game.md): accounts paired two players, so their
    /// Ranked searches of that game pair with each other at once, 500 apart and with a closer opponent waiting,
    /// and that closer one is never given a reserved player while its partner's game is on its way.
    #[test]
    fn a_launcher_search_pair_is_paired_first_and_with_nobody_else() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        running_game(&mut h, 10, &u[1]);
        h.input(Input::SearchPairs(vec![common::db::SearchPair {
            id: 1,
            uid_a: u[0].uid,
            uid_b: u[1].uid,
            mode: "ranked".into(),
            game: "pplus".into(),
            age_secs: 0.0,
            ended: false,
        }]));
        assert!(matches(&h.ranked(1, &u[0])).is_empty());
        // 20 apart, but u[0] waits for its partner.
        assert!(matches(&h.ranked(3, &u[2])).is_empty());
        let m = matches(&h.ranked(2, &u[1]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        assert!(h.e.reserved.is_empty(), "made: it holds no more");
    }

    /// A launcher search accounts paired with a player already waiting (board card, 2026-12-08): mm's status lists
    /// the waiting player's game and, once the pair is read, that they are held; the launcher's player's ticket then
    /// meets them, though a closer opponent searched in between.
    #[test]
    fn a_waiting_player_held_for_a_launcher_search_is_listed_and_met() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        assert!(matches(&h.ranked(2, &u[1])).is_empty());
        let s = h.e.status(Utc::now());
        assert_eq!((s.searching[0].game.as_str(), s.searching[0].held), ("pplus", false));
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["searching"][0]["game"], "pplus");
        assert!(json["searching"][0].get("held").is_none());
        h.input(search_pair(1, &u[0], &u[1], "ranked", 0.0, false));
        assert!(h.e.status(Utc::now()).searching[0].held);
        assert!(matches(&h.ranked(3, &u[2])).is_empty(), "u[1] waits for its partner");
        let m = matches(&h.ranked(1, &u[0]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    fn search_pair(id: i64, a: &MmUser, b: &MmUser, mode: &str, age_secs: f64, ended: bool) -> Input {
        Input::SearchPairs(vec![common::db::SearchPair {
            id,
            uid_a: a.uid,
            uid_b: b.uid,
            mode: mode.into(),
            game: "pplus".into(),
            age_secs,
            ended,
        }])
    }

    /// A launcher search's hold is for its mode and game only (games-review.md §11): a Ranked pair's player who
    /// searches Unranked meets anyone there.
    #[test]
    fn a_launcher_search_hold_keeps_nobody_from_another_mode() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        h.input(search_pair(1, &u[0], &u[1], "ranked", 0.0, false));
        assert!(matches(&h.unranked(1, &u[0])).is_empty());
        let m = matches(&h.unranked(3, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    /// A pair a launcher ended (a cancel, a failed hand-off) holds no more: the waiting player meets anyone at once.
    #[test]
    fn a_launcher_search_hold_ends_when_a_launcher_ends_it() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        running_game(&mut h, 10, &u[1]);
        h.input(search_pair(1, &u[0], &u[1], "ranked", 0.0, false));
        assert!(matches(&h.ranked(1, &u[0])).is_empty());
        assert!(matches(&h.ranked(3, &u[2])).is_empty());
        let m = matches(&h.input(search_pair(1, &u[0], &u[1], "ranked", 2.0, true)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        assert!(h.e.reserved.is_empty());
    }

    /// A launcher search's partner that mm cannot see (its game not started yet, or never: the launcher or the PC
    /// died) holds nobody up: the waiting player meets anyone.
    #[test]
    fn a_launcher_search_pair_whose_partner_has_no_game_holds_nobody_up() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        h.input(search_pair(1, &u[0], &u[1], "ranked", 0.0, false));
        assert!(matches(&h.ranked(1, &u[0])).is_empty());
        let m = matches(&h.ranked(3, &u[2]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    /// A restarted mm reads the pairs still in their hold, and holds them only for what is left of it.
    #[test]
    fn a_launcher_search_pair_holds_only_what_is_left_of_its_hold() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0, 1410.0]);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        // Made longer ago than the hold: nothing.
        h.input(search_pair(1, &u[0], &u[1], "ranked", 181.0, false));
        assert!(h.e.reserved.is_empty());
        // 170 s ago: 10 s left. u[1]'s game has just come online.
        running_game(&mut h, 10, &u[1]);
        h.input(search_pair(2, &u[2], &u[1], "ranked", 170.0, false));
        assert!(matches(&h.ranked(3, &u[2])).is_empty());
        assert!(matches(&h.ranked(4, &u[3])).is_empty(), "held for its partner");
        for _ in 0..4 {
            game_alive(&mut h, 10);
            assert!(matches(&h.advance(Duration::from_secs(2))).is_empty());
        }
        game_alive(&mut h, 10);
        let m = matches(&h.advance(Duration::from_secs(3)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[2].uid, u[3].uid));
    }

    /// A reserved Ranked pair kept apart (#226) never plays: once both search, the hold ends and each meets anyone.
    #[test]
    fn a_launcher_search_pair_kept_apart_in_ranked_is_not_held() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1400.0, 1900.0, 1420.0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        running_game(&mut h, 10, &u[1]);
        let now = h.now;
        h.e.ranked_avoid.insert(pair_key(u[0].uid, u[1].uid), now);
        h.input(search_pair(1, &u[0], &u[1], "ranked", 0.0, false));
        assert!(matches(&h.ranked(1, &u[0])).is_empty());
        assert!(matches(&h.ranked(3, &u[2])).is_empty(), "held until its partner searches");
        let m = matches(&h.ranked(2, &u[1]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        assert!(h.e.reserved.is_empty());
    }

    #[test]
    fn ranked_pairs_close_ratings_and_sends_them() {
        let mut h = Harness::new(default_rules());
        let mut u = h.rated(&[1400.0, 1900.0, 1500.0]);
        // The first holds Gold 1 (index 8); the third is still placing (no rank).
        u[0].ranked_rank = Some(8);
        h.add(&u[0]);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        assert!(matches(&h.ranked(1, &u[0])).is_empty());
        // 500 apart: outside the band.
        assert!(matches(&h.ranked(2, &u[1])).is_empty());
        let out = h.ranked(3, &u[2]);
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].mode, Mode::Ranked);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        let g = &sent(&out, 3)[1];
        assert!(g["matchId"].as_str().unwrap().starts_with("mode.ranked-"), "{g}");
        assert_eq!(g["stages"].as_array().unwrap().len(), 9);
        // The starters struck for game 1, in the stage select's order (its bottom row, the user's,
        // 2026-10-16): Temple of Time, Smashville, Battlefield, PS2, Luigi's Mansion.
        assert_eq!(g["starters"], json!([9, 33, 1, 46, 4]));
        let ps = g["players"].as_array().unwrap();
        for p in ps {
            let me = if p["uid"] == u[0].uid.to_string() { &u[0] } else { &u[2] };
            assert_eq!(p["rank"]["rating"].as_f64().unwrap(), me.rating);
            assert_eq!(p["rank"]["updateCount"], 12);
            // The held rank's badge (Ranked's stage select), none while placing.
            let index = if me.uid == u[0].uid { json!(8) } else { Value::Null };
            assert_eq!(p["rank"]["index"], index, "{p}");
        }
        // The unmatched one keeps waiting, and never meets the Unranked queue.
        let v = h.users(1);
        h.connect(4, 41004);
        assert!(matches(&h.unranked(4, &v[0])).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
        // The launcher's "X in queue" under Play unranked / Play ranked.
        assert_eq!(h.e.status(Utc::now()).queues, QueueCounts { unranked: 1, ranked: 1, twos: 0 });
        h.input(Input::Disconnected { conn: 4 });
        assert_eq!(h.e.status(Utc::now()).queues, QueueCounts { unranked: 0, ranked: 1, twos: 0 });
    }

    #[test]
    fn ranked_takes_the_closest_rating_in_the_band() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1500.0, 1400.0, 1360.0, 1610.0]);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        // 1500 waits; 1400 is 100 away, inside ±150.
        h.ranked(1, &u[0]);
        let m = matches(&h.ranked(2, &u[1]));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        // Now 1360 waits; 1610 comes: 250 apart, outside ±150 at first.
        h.ranked(3, &u[2]);
        assert!(matches(&h.ranked(4, &u[3])).is_empty());
        // The band grows 50 every 10 s of the longer wait: 250 needs 20 s (150 + 2 × 50).
        assert!(matches(&h.advance(Duration::from_secs(19))).is_empty());
        let m = matches(&h.advance(Duration::from_secs(1)));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[2].uid, u[3].uid));
    }

    #[test]
    fn ranked_prefers_the_closer_of_several_opponents() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1500.0, 1700.0, 1450.0, 1520.0]);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        h.ranked(1, &u[0]);
        h.ranked(2, &u[1]);
        // After 10 s the band is ±200, so 1700 would fit 1500 now; but the next ticket, 1450, is
        // closer, and the closest goes first.
        h.now += Duration::from_secs(10);
        let m = matches(&h.ranked(3, &u[2]));
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        let m = matches(&h.ranked(4, &u[3]));
        // 1700 and 1520 (180 apart, 1700 waited 10 s: ±200) take each other.
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
    }

    impl Harness {
        fn hello(&mut self, conn: ConnId, u: &MmUser, version: &str) -> Vec<Output> {
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": self.secret.derive(u.uid, u.play_key_version)},
                "appVersion": version,
            });
            self.raw(conn, v.to_string().as_bytes())
        }
        fn room(&mut self, conn: ConnId, v: Value) -> Vec<Output> {
            self.raw(conn, v.to_string().as_bytes())
        }
    }

    fn state_of(out: &[Output], conn: ConnId) -> Value {
        sent(out, conn).into_iter().rev().find(|m| m["type"] == "room-state").expect("room-state")
    }

    #[test]
    fn hello_opens_an_online_connection() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.connect(2, 2);
        let out = h.hello(1, &a, "3.4.0");
        assert_eq!(sent(&out, 1), vec![json!({"type": "hello-resp", "gameAlive": true})]);
        assert!(!disconnected(&out, 1));
        h.hello(2, &b, "3.4.0");
        assert_eq!(h.e.online_count(), 2);
        // Online connections never hit the idle timeout (ENet's own keepalive times them out).
        assert!(!disconnected(&h.advance(Duration::from_secs(60)), 1));
        // A second game with the same account replaces the first.
        h.connect(3, 3);
        let out = h.hello(3, &a, "3.4.0");
        assert_eq!(sent(&out, 1)[0], json!({"type": "error", "error": msg::SIGNED_IN_ELSEWHERE}));
        assert!(disconnected(&out, 1));
        assert_eq!(h.e.online_count(), 2);
        h.input(Input::Disconnected { conn: 2 });
        assert_eq!(h.e.online_count(), 1);
        assert_eq!(h.e.status(Utc::now()).online, 1);
        // A ticket on an online connection is refused; the connection stays.
        let v = h.ticket_json(&a, "BB#1", 2);
        let out = h.raw(3, v.to_string().as_bytes());
        assert_eq!(sent(&out, 3)[0]["error"], msg::INVALID_REQUEST);
        assert!(!disconnected(&out, 3));
        // Garbage gets a room-error, not a disconnect.
        let out = h.raw(3, b"{");
        assert_eq!(sent(&out, 3)[0]["type"], "room-error");
        assert!(!disconnected(&out, 3));
    }

    fn speed_reports(out: &[Output]) -> Vec<SpeedReportRecord> {
        out.iter()
            .filter_map(|o| match o {
                Output::SpeedReport(r) => Some((**r).clone()),
                _ => None,
            })
            .collect()
    }

    fn speed_checks(out: &[Output]) -> Vec<SpeedCheckRecord> {
        out.iter()
            .filter_map(|o| match o {
                Output::SpeedCheck(r) => Some((**r).clone()),
                _ => None,
            })
            .collect()
    }

    /// A Ranked game's `spectate-end` with `perf`: recorded for the match's players only, with
    /// the connection's build; one without `perf` (or a broken one) records nothing and still
    /// counts as a game's end.
    #[test]
    fn speed_reports_come_from_the_matchs_players() {
        let mut h = Harness::new(default_rules());
        let u = h.rated(&[1500.0, 1500.0]);
        let stranger = user("ST#1", "st");
        h.add(&stranger);
        h.connect(1, 41001);
        h.connect(2, 41002);
        h.ranked(1, &u[0]);
        let m = matches(&h.ranked(2, &u[1])).remove(0);
        for (conn, who) in [(3, &u[0]), (4, &u[1]), (5, &stranger)] {
            h.connect(conn, 50000 + conn as u16);
            h.hello(conn, who, "3.4.0");
        }
        let end = |perf: Value| {
            json!({"type": "spectate-end", "matchId": m.match_id, "gameUid": "00112233445566778899aabbccddeeff",
                   "endMethod": "game", "winnerPort": 1, "setGame": 1, "perf": perf})
        };
        let slow = json!({"frames": 7000, "fps": 44.5, "ownLate": 0.9, "followed": 0.0, "slow": true, "peerSlow": false});
        let out = h.room(3, end(slow.clone()));
        let r = speed_reports(&out);
        assert_eq!(r.len(), 1, "{out:?}");
        assert_eq!((r[0].uid, r[0].mode.as_str(), r[0].set_game), (u[0].uid, "ranked", Some(1)));
        assert_eq!(r[0].app_version, "3.4.0");
        assert!(r[0].perf.slow_game());
        // The other player's game: slowed by the first one's PC, not its own.
        let followed = json!({"frames": 7000, "fps": 44.6, "ownLate": 0.02, "followed": 0.95, "peerFps": 44.5,
                              "slow": false, "peerSlow": true});
        let r = speed_reports(&h.room(4, end(followed)));
        assert_eq!(r.len(), 1);
        assert!(!r[0].perf.slow_game() && r[0].perf.peer_slow);
        // Someone else's match: nothing.
        assert!(speed_reports(&h.room(5, end(slow))).is_empty());
        // No perf (older builds) or a broken one: nothing, and no error.
        for perf in [Value::Null, json!({"frames": "many"})] {
            let out = h.room(3, end(perf));
            assert!(speed_reports(&out).is_empty());
            assert!(sent(&out, 3).iter().all(|m| m["type"] != "spectate-error"), "{out:?}");
        }
    }

    /// `speed-check` on an online connection: recorded with the connection's build, at most 3 a
    /// minute; a bad one is dropped without an answer; without `hello` it is refused.
    #[test]
    fn speed_checks_are_recorded_and_limited() {
        let mut h = Harness::new(EngineConfig::default());
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        h.hello(1, &a, "3.4.0");
        let check = json!({"type": "speed-check", "mode": "ranked", "windows": [59.9, 44.0, 43.5], "gaps": 1,
                           "backend": "Vulkan"});
        let out = h.room(1, check.clone());
        let c = speed_checks(&out);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].uid, c[0].check.verdict()), (a.uid, common::speed::Check::Slow));
        assert_eq!((c[0].check.backend.as_str(), c[0].app_version.as_str()), ("Vulkan", "3.4.0"));
        assert!(sent(&out, 1).is_empty());
        h.room(1, check.clone());
        h.room(1, check.clone());
        assert!(speed_checks(&h.room(1, check.clone())).is_empty());
        h.now += Duration::from_secs(61);
        assert_eq!(speed_checks(&h.room(1, check.clone())).len(), 1);
        let out = h.room(1, json!({"type": "speed-check", "mode": "direct", "windows": [59.9]}));
        assert!(speed_checks(&out).is_empty() && sent(&out, 1).is_empty() && !disconnected(&out, 1));
        h.connect(2, 2);
        let out = h.raw(2, check.to_string().as_bytes());
        assert!(speed_checks(&out).is_empty());
        assert_eq!(sent(&out, 2)[0]["error"], msg::NOT_LOGGED_IN);
    }

    /// `pp-admin user ban` while the player is in a room and another of their games searches:
    /// both connections are told and closed, the room goes on without them, and the next hello
    /// is refused.
    #[test]
    fn a_ban_ends_everything_the_account_has() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        for (conn, u) in [(1, &a), (2, &b)] {
            h.connect(conn, conn as u16);
            h.hello(conn, u, "3.4.0");
        }
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-join", "code": code}));
        h.connect(3, 3);
        h.unranked(3, &b);
        assert_eq!(h.e.waiting_count(), 1);
        let mut banned = b.clone();
        banned.banned_until = Some(Utc::now() + chrono::Duration::days(1));
        h.add(&banned);
        let out = h.input(Input::AccountsChanged(vec![banned.clone()]));
        assert_eq!(sent(&out, 2), vec![json!({"type": "error", "error": msg::BANNED})]);
        assert!(disconnected(&out, 2) && disconnected(&out, 3));
        assert_eq!(sent(&out, 3)[0]["error"], msg::BANNED);
        assert_eq!(h.e.waiting_count(), 0);
        assert_eq!(h.e.online_count(), 1);
        let s = state_of(&out, 1);
        assert!(s["slots"].as_array().unwrap().iter().all(|sl| sl["player"]["connectCode"] != "BB#1"), "{s}");
        // Seen again by the next look: nothing more happens.
        assert!(h.input(Input::AccountsChanged(vec![banned.clone()])).is_empty());
        h.connect(4, 4);
        let out = h.hello(4, &banned, "3.4.0");
        assert_eq!(sent(&out, 4)[0]["error"], msg::BANNED);
    }

    /// A rename reaches the player's room at once; the same row seen again sends nothing.
    #[test]
    fn a_rename_reaches_the_room() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        for (conn, u) in [(1, &a), (2, &b)] {
            h.connect(conn, conn as u16);
            h.hello(conn, u, "3.4.0");
        }
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-join", "code": code}));
        let mut renamed = b.clone();
        renamed.display_name = "Bee".into();
        let out = h.input(Input::AccountsChanged(vec![renamed.clone(), a.clone()]));
        assert!(!disconnected(&out, 2));
        let s = state_of(&out, 1);
        assert!(s["slots"].as_array().unwrap().iter().any(|sl| sl["player"]["displayName"] == "Bee"), "{s}");
        assert!(h.input(Input::AccountsChanged(vec![renamed])).is_empty());
    }

    /// Room names (`docs/design/rooms.md` §1.4): a room takes its creator's name for rooms of its
    /// kind; the host's new name (seen by the account poll) renames the room they host, a member's
    /// does not, and the room keeps its name when the host leaves.
    #[test]
    fn rooms_take_the_hosts_room_name() {
        const HASH: &str = "3f9a1c07aa00000000000000000000000000000000000000000000000000beef";
        let mut h = Harness::new(EngineConfig::default());
        let (mut a, b, mut c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        a.room_name = Some("friday doubles".into());
        a.mods_room_name = Some("NSMB races".into());
        c.mods_room_name = Some("REX nights".into());
        for (conn, u) in [(1, &a), (2, &b), (3, &c)] {
            h.add(u);
            h.connect(conn, conn as u16);
            h.hello(conn, u, "3.4.0");
        }
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-join", "code": code}));
        let st = h.e.status(Utc::now());
        assert_eq!(st.rooms[0].name.as_deref(), Some("friday doubles"));
        let host_of = |st: &MmStatus, u: &MmUser| {
            st.members.iter().find(|m| m.uid == u.uid.to_string()).map(|m| (m.host, m.name.clone()))
        };
        assert_eq!(host_of(&st, &a), Some((true, Some("friday doubles".into()))));
        assert_eq!(host_of(&st, &b), Some((false, Some("friday doubles".into()))));

        // A member's name is theirs for their own rooms: this one keeps its name.
        let mut b2 = b.clone();
        b2.room_name = Some("mine now".into());
        h.input(Input::AccountsChanged(vec![b2.clone()]));
        assert_eq!(h.e.status(Utc::now()).rooms[0].name.as_deref(), Some("friday doubles"));
        // The host's renames it, and clearing it leaves no name.
        let mut a2 = a.clone();
        a2.room_name = None;
        h.input(Input::AccountsChanged(vec![a2.clone()]));
        assert_eq!(h.e.status(Utc::now()).rooms[0].name, None);
        a2.room_name = Some("chill ffa".into());
        // Their Brawl Mods name is another one: it changes nothing here.
        a2.mods_room_name = Some("Mario Kart".into());
        h.input(Input::AccountsChanged(vec![a2.clone()]));
        assert_eq!(h.e.status(Utc::now()).rooms[0].name.as_deref(), Some("chill ffa"));
        // The host leaves: b hosts the room, which keeps its name.
        h.room(1, json!({"type": "room-leave"}));
        let st = h.e.status(Utc::now());
        assert_eq!(st.rooms[0].name.as_deref(), Some("chill ffa"));
        assert_eq!(host_of(&st, &b2), Some((true, Some("chill ffa".into()))));

        // Brawl Mods rooms take the Brawl Mods name.
        let out = h.room(3, json!({"type": "mods-create", "build": {"hash": HASH, "name": "REX"}}));
        assert!(sent(&out, 3).iter().any(|m| m["type"] == "mods-state"));
        let st = h.e.status(Utc::now());
        assert_eq!(st.mod_rooms[0].name.as_deref(), Some("REX nights"));
        assert_eq!(st.mod_members.iter().find(|m| m.uid == c.uid.to_string()).map(|m| m.host), Some(true));
        let mut c2 = c.clone();
        c2.mods_room_name = Some("REX tuesdays".into());
        h.input(Input::AccountsChanged(vec![c2]));
        let st = h.e.status(Utc::now());
        assert_eq!(st.mod_rooms[0].name.as_deref(), Some("REX tuesdays"));
        assert_eq!(st.mod_room_index[0].name.as_deref(), Some("REX tuesdays"));
    }

    #[test]
    fn mod_rooms_on_the_online_connection_and_the_endpoint_probe() {
        const HASH: &str = "3f9a1c07aa00000000000000000000000000000000000000000000000000beef";
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.connect(2, 2);
        // Before hello: refused.
        let out = h.room(1, json!({"type": "mods-create", "build": {"hash": HASH}}));
        assert!(disconnected(&out, 1));
        h.connect(1, 1);
        h.hello(1, &a, "3.4.0");
        h.hello(2, &b, "3.4.0");
        let out = h.room(1, json!({"type": "mods-create", "build": {"hash": HASH, "name": "Brawl Minus"}, "public": false}));
        let s1 = sent(&out, 1).into_iter().find(|m| m["type"] == "mods-state").expect("mods-state");
        let code = s1["code"].as_str().unwrap().to_string();
        let out = h.room(2, json!({"type": "mods-join", "code": code, "build": {"hash": HASH}, "controller": "wiimote"}));
        let s2 = sent(&out, 2).into_iter().find(|m| m["type"] == "mods-state").expect("mods-state");
        let token = s2["token"].as_str().unwrap().to_string();
        // Player 2's session probes from its P2P socket, on a connection of its own.
        h.connect_from(3, "203.0.113.9:51000");
        let out = h.raw(3, json!({"type": "mods-endpoint", "token": token}).to_string().as_bytes());
        assert_eq!(sent(&out, 3), vec![json!({"type": "mods-endpoint-resp", "port": 51000})]);
        assert!(disconnected(&out, 3));
        let s1 = sent(&out, 1).into_iter().rev().find(|m| m["type"] == "mods-state").expect("mods-state");
        assert_eq!(s1["slots"][1]["player"]["endpoint"], json!({"host": "203.0.113.9", "port": 51000}));
        // Its own forwarded port is open: the room gets that one, and it hears what mm saw.
        h.connect_from(5, "203.0.113.9:51001");
        let probe = json!({"type": "mods-endpoint", "token": token, "openPort": 2626});
        let out = h.raw(5, probe.to_string().as_bytes());
        assert_eq!(sent(&out, 5), vec![json!({"type": "mods-endpoint-resp", "port": 51001})]);
        let s1 = sent(&out, 1).into_iter().rev().find(|m| m["type"] == "mods-state").expect("mods-state");
        assert_eq!(s1["slots"][1]["player"]["endpoint"], json!({"host": "203.0.113.9", "port": 2626}));
        // An unknown token is answered with an error, and the connection closes too.
        h.connect_from(4, "203.0.113.10:51000");
        let out = h.raw(4, json!({"type": "mods-endpoint", "token": "00"}).to_string().as_bytes());
        assert!(sent(&out, 4)[0]["error"].is_string());
        assert!(disconnected(&out, 4));
        // The host leaving hands the room over.
        let out = h.input(Input::Disconnected { conn: 1 });
        let s2 = sent(&out, 2).into_iter().rev().find(|m| m["type"] == "mods-state").expect("mods-state");
        assert_eq!(s2["host"], 2);
    }

    fn hello_on(h: &mut Harness, conn: ConnId, u: &MmUser, version: &str, platform: &str) -> Vec<Output> {
        let v = json!({
            "type": "hello",
            "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
            "appVersion": version,
            "platform": platform,
        });
        h.raw(conn, v.to_string().as_bytes())
    }

    #[test]
    fn a_consoles_account_calls_go_out_as_its_own_account() {
        use crate::account_calls::Answer;
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(2);
        let game = json!({"type": "account-call", "id": 3, "call": "report-game",
            "body": {"matchId": "mode.x", "gameIndex": 1, "uid": u[1].uid, "playKey": "?"}});
        // Not before the hello.
        h.connect(1, 41000);
        let out = h.room(1, game.clone());
        assert!(disconnected(&out, 1) && !out.iter().any(|o| matches!(o, Output::AccountCall(_))));

        h.connect(2, 41000);
        h.hello(2, &u[0], "9.9.9");
        let out = h.room(2, game.clone());
        let [Output::AccountCall(job)] = &out[..] else { panic!("{out:?}") };
        assert_eq!((job.conn, job.id, job.uid), (2, 3, u[0].uid));
        assert_eq!(job.body["uid"], json!(u[0].uid));
        let key = h.secret.derive(u[0].uid, u[0].play_key_version);
        assert_eq!(job.body["playKey"], json!(key));
        assert!(!format!("{out:?}").contains(&key));

        let answer = |conn| Answer { conn, id: 3, code: 200, body: json!({"status": "ASSIGNED"}) };
        let out = h.input(Input::AccountAnswer(answer(2)));
        assert_eq!(
            sent(&out, 2),
            vec![json!({"type": "account-call-resp", "id": 3, "code": 200, "body": {"status": "ASSIGNED"}})]
        );
        assert!(h.input(Input::AccountAnswer(answer(9))).is_empty());
        // One that can't be read, and more than a set's end sends.
        let out = h.room(2, json!({"type": "account-call", "id": 4, "call": "delete"}));
        assert_eq!(sent(&out, 2)[0]["type"], "room-error");
        for _ in 1..90 {
            assert_eq!(h.room(2, game.clone()).len(), 1);
        }
        assert_eq!(sent(&h.room(2, game.clone()), 2)[0]["code"], 429);
        h.now += Duration::from_secs(61);
        assert!(matches!(h.room(2, game)[..], [Output::AccountCall(_)]));
    }

    #[test]
    fn each_platform_must_have_its_newest_build() {
        let mut h = Harness::new(EngineConfig::default());
        // The macOS build of 3.6.0 still waits for Apple.
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.6.0"), ("mac", "3.5.0"), ("linux", "3.6.0")]));
        let (a, b, c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        for u in [&a, &b, &c] {
            h.add(u);
        }
        h.connect(1, 1);
        let out = hello_on(&mut h, 1, &a, "3.5.0", "win");
        assert_eq!(
            sent(&out, 1),
            vec![json!({"type": "hello-resp", "error": msg::update_to("3.6.0"), "latestVersion": "3.6.0"})]
        );
        assert!(disconnected(&out, 1));
        h.connect(2, 2);
        let out = hello_on(&mut h, 2, &b, "3.5.0", "mac");
        assert_eq!(sent(&out, 2), vec![json!({"type": "hello-resp", "gameAlive": true})]);
        // A build older than the platform field is held to the oldest feed it can be from: a 3.5.0
        // may be a macOS build, a 3.5.5 cannot (the macOS feed has not reached it).
        h.connect(3, 3);
        let out = h.hello(3, &c, "3.5.0");
        assert_eq!(sent(&out, 3), vec![json!({"type": "hello-resp", "gameAlive": true})]);
        h.connect(6, 6);
        let out = h.hello(6, &c, "3.5.5");
        assert_eq!(sent(&out, 6)[0]["error"], msg::update_to("3.6.0"));

        // Tickets (Direct, Unranked, a room's game) the same way.
        h.connect(4, 4);
        let mut v = h.ticket_json(&a, "BB#1", 2);
        v["appVersion"] = json!("3.5.0");
        v["platform"] = json!("win");
        let out = h.raw(4, v.to_string().as_bytes());
        assert_eq!(sent(&out, 4), vec![json!({"type": "create-ticket-resp", "error": msg::update_to("3.6.0")})]);
        h.connect(5, 5);
        v["appVersion"] = json!("3.6.0");
        let out = h.raw(5, v.to_string().as_bytes());
        assert_eq!(sent(&out, 5), vec![json!({"type": "create-ticket-resp"})]);
    }

    /// The engine a game names (`hello.engine`, `engineVersion`; absent: our Dolphin) goes with its
    /// speed numbers, and EmissaryRecomp is held to an update as a Dolphin of its core's release,
    /// or to its own feed once there is one (docs/design/brawl-online-core.md §10, "Which engine").
    #[test]
    fn the_engine_goes_with_the_numbers_and_the_update_rule() {
        let mut h = Harness::new(EngineConfig::default());
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.6.0"), ("mac", "3.5.0")]));
        let users: Vec<MmUser> =
            (b'A'..b'G').map(|c| user(&format!("E{}#1", c as char), &format!("e{}", c as char))).collect();
        for u in &users {
            h.add(u);
        }
        let hello = |h: &mut Harness, conn: ConnId, u: &MmUser, version: &str, engine: Option<&str>| {
            let mut v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": version,
                "platform": "win",
            });
            if let Some(e) = engine {
                v["engine"] = json!(e);
                v["engineVersion"] = json!("0.7.0+771c27b");
            }
            h.connect(conn, conn as u16);
            h.raw(conn, v.to_string().as_bytes())
        };
        let check = json!({"type": "speed-check", "mode": "ranked", "windows": [59.9, 59.9], "gaps": 0,
                           "backend": "Vulkan"});

        // A recomp built from the 3.5.0 core: refused on Windows exactly as our Dolphin 3.5.0 is,
        // in its own name (its release's version isn't known without the release read).
        let out = hello(&mut h, 1, &users[0], "3.5.0", Some("emissary"));
        assert_eq!(sent(&out, 1)[0]["error"], msg::update_emissary_to(None));
        assert_eq!(sent(&out, 1)[0]["latestVersion"], "3.6.0");
        assert!(disconnected(&out, 1));
        // From the 3.6.0 core: in, and its numbers say which engine.
        let out = hello(&mut h, 2, &users[1], "3.6.0", Some(" Emissary "));
        assert!(sent(&out, 2)[0].get("error").is_none(), "{:?}", sent(&out, 2));
        let c = speed_checks(&h.room(2, check.clone()));
        assert_eq!((c[0].engine.as_str(), c[0].engine_version.as_str()), ("emissary", "0.7.0+771c27b"));
        // A game that does not say is our Dolphin (every build before the field); a malformed name
        // is "unknown", never taken for Dolphin.
        hello(&mut h, 3, &users[2], "3.6.0", None);
        let c = speed_checks(&h.room(3, check.clone()));
        assert_eq!((c[0].engine.as_str(), c[0].engine_version.as_str()), ("dolphin", ""));
        hello(&mut h, 4, &users[3], "3.6.0", Some("<b>x</b>"));
        assert_eq!(speed_checks(&h.room(4, check.clone()))[0].engine, "unknown");

        // Recomp builds published with their own Windows feed (its core's release, 3.5.0): a recomp
        // is held to that one, a Dolphin still to its own.
        h.e.set_feed_versions(
            FeedVersions::from_pairs(&[("win", "3.6.0"), ("mac", "3.5.0")]).with_emissary(&[("win", "3.5.0")]),
        );
        let out = hello(&mut h, 5, &users[4], "3.5.0", Some("emissary"));
        assert!(sent(&out, 5)[0].get("error").is_none(), "{:?}", sent(&out, 5));
        let out = hello(&mut h, 6, &users[5], "3.5.0", Some("dolphin"));
        assert_eq!(sent(&out, 6)[0]["error"], msg::update_to("3.6.0"));
        // Tickets the same way.
        h.connect(7, 7);
        let mut v = h.ticket_json(&users[0], "EB#1", 2);
        v["appVersion"] = json!("3.4.0");
        v["platform"] = json!("win");
        v["engine"] = json!("emissary");
        let out = h.raw(7, v.to_string().as_bytes());
        assert_eq!(sent(&out, 7), vec![json!({"type": "create-ticket-resp", "error": msg::update_emissary_to(None)})]);
        h.connect(8, 8);
        v["appVersion"] = json!("3.5.0");
        let out = h.raw(8, v.to_string().as_bytes());
        assert_eq!(sent(&out, 8), vec![json!({"type": "create-ticket-resp"})]);
    }

    /// With the recomp's GitHub release read (production): before its first answer a recomp is not
    /// held to the launcher's feed; after it, to the release's core, whatever the launcher's newest
    /// build is, so a launcher release leaves an unchanged recomp playing.
    #[test]
    fn a_recomp_is_held_to_the_newest_recomp_release() {
        let mut h = Harness::new(EngineConfig {
            emissary_release_url: Some("https://example.invalid/releases/latest".into()),
            ..Default::default()
        });
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.6.0"), ("mac", "3.6.0")]));
        let users: Vec<MmUser> =
            (b'A'..b'E').map(|c| user(&format!("R{}#1", c as char), &format!("r{}", c as char))).collect();
        for u in &users {
            h.add(u);
        }
        let hello = |h: &mut Harness, conn: ConnId, u: &MmUser, version: &str, engine: &str| {
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": version, "platform": "win", "engine": engine, "engineVersion": "0.7.0",
            });
            h.connect(conn, conn as u16);
            h.raw(conn, v.to_string().as_bytes())
        };
        // mm just started: the release is not read yet.
        let out = hello(&mut h, 1, &users[0], "3.5.0", "emissary");
        assert!(sent(&out, 1)[0].get("error").is_none(), "{:?}", sent(&out, 1));
        let out = hello(&mut h, 2, &users[1], "3.5.0", "dolphin");
        assert_eq!(sent(&out, 2)[0]["error"], msg::update_to("3.6.0"));
        // The latest recomp release has the 3.5.0 core for Windows: a launcher feed of 3.6.0 (or
        // more, read again) does not refuse it; an older recomp is told to update to 3.5.0.
        h.e.set_emissary_release(vec![("win", "3.5.0".into())]);
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.7.0"), ("mac", "3.6.0")]));
        let out = hello(&mut h, 3, &users[2], "3.5.0", "emissary");
        assert!(sent(&out, 3)[0].get("error").is_none(), "{:?}", sent(&out, 3));
        let out = hello(&mut h, 4, &users[3], "3.4.0", "emissary");
        assert_eq!(sent(&out, 4)[0]["error"], msg::update_emissary_to(None));
    }

    /// With the Android app's GitHub releases read (production): a launcher release leaves phones
    /// playing, in the app's recomp and its Dolphin, until the app has a newer release.
    #[test]
    fn the_android_app_plays_on_until_its_own_release() {
        let mut h = Harness::new(EngineConfig {
            emissary_release_url: Some("https://example.invalid/releases/latest".into()),
            app_releases_urls: BTreeMap::from([
                ("android", "https://example.invalid/releases".into()),
                ("ps3", "https://example.invalid/ps3/releases".into()),
            ]),
            ..Default::default()
        });
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.6.0"), ("mac", "3.6.0")]));
        h.input(Input::EmissaryRelease(crate::versions::EmissaryRelease {
            platforms: vec![("win", "3.6.0".into())],
            tag: Some("v0.7.3".into()),
        }));
        let u = user("PH#1", "ph");
        h.add(&u);
        let mut conn = 0;
        let mut refusal = |h: &mut Harness, engine: &str, platform: &str, version: &str| {
            conn += 1;
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": version, "platform": platform, "engine": engine, "engineVersion": "0.7.0",
            });
            h.connect(conn, conn as u16);
            let out = h.raw(conn, v.to_string().as_bytes());
            sent(&out, conn)[0].get("error").map(|e| e.as_str().unwrap().to_string())
        };
        // mm just started: the app's releases are not read yet.
        assert_eq!(refusal(&mut h, "emissary", "android", "3.5.0"), None);
        assert_eq!(refusal(&mut h, "dolphin", "android", "3.5.0"), None);
        // The app's newest release is 3.5.0, a launcher release behind.
        h.input(Input::AppRelease("android", "3.5.0".into()));
        assert_eq!(refusal(&mut h, "emissary", "android", "3.5.0"), None);
        assert_eq!(refusal(&mut h, "dolphin", "android", "3.5.0"), None);
        assert_eq!(refusal(&mut h, "dolphin", "android", "3.4.0"), Some(msg::update_to("3.5.0")));
        assert_eq!(refusal(&mut h, "dolphin", "win", "3.5.0"), Some(msg::update_to("3.6.0")));
        // The app catches up: its older version is refused, without the desktop recomp's version.
        h.input(Input::AppRelease("android", "3.6.0".into()));
        assert_eq!(refusal(&mut h, "emissary", "android", "3.5.0"), Some(msg::update_emissary_to(None)));
        assert_eq!(refusal(&mut h, "emissary", "android", "3.6.0"), None);
        // The PlayStation 3 port has its own: not read yet, then read.
        assert_eq!(refusal(&mut h, "dolphin", "ps3", "3.4.0"), None);
        h.input(Input::AppRelease("ps3", "3.4.0".into()));
        assert_eq!(refusal(&mut h, "dolphin", "ps3", "3.4.0"), None);
        assert_eq!(refusal(&mut h, "emissary", "ps3", "3.3.0"), Some(msg::update_ps3_to("3.4.0")));
        // A real Wii has no Dolphin to close.
        assert_eq!(refusal(&mut h, "wii-native", "wii", "3.3.0"), Some(msg::UPDATE_WII.into()));
        assert_eq!(refusal(&mut h, "emissary", "android", "3.5.0"), Some(msg::update_emissary_to(None)));
    }

    /// A running recomp older than the latest release is told so (`emissary-update`) as it comes
    /// online and, while it runs, as soon as mm reads a new release; a recomp on that release, a
    /// development build, a platform the release has no download for and Dolphins are not. A
    /// recomp refused for its core is told the release's version.
    #[test]
    fn a_running_recomp_hears_of_a_new_release() {
        let mut h = Harness::new(EngineConfig {
            emissary_release_url: Some("https://example.invalid/releases/latest".into()),
            ..Default::default()
        });
        let users: Vec<MmUser> =
            (b'A'..b'G').map(|c| user(&format!("U{}#1", c as char), &format!("u{}", c as char))).collect();
        for u in &users {
            h.add(u);
        }
        let hello = |h: &mut Harness, conn: ConnId, u: &MmUser, platform: &str, engine: &str, version: &str| {
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": "3.5.0", "platform": platform, "engine": engine, "engineVersion": version,
            });
            h.connect(conn, conn as u16);
            h.raw(conn, v.to_string().as_bytes())
        };
        let release = |tag: &str, platforms: &[&'static str]| crate::versions::EmissaryRelease {
            platforms: platforms.iter().map(|p| (*p, "3.5.0".to_string())).collect(),
            tag: Some(tag.into()),
        };
        let update = |v: &str| json!({"type": "emissary-update", "version": v});
        h.input(Input::EmissaryRelease(release("v0.7.1", &["win", "linux"])));
        let out = hello(&mut h, 1, &users[0], "win", "emissary", "0.7.0");
        assert_eq!(sent(&out, 1), vec![json!({"type": "hello-resp", "gameAlive": true}), update("v0.7.1")]);
        let out = hello(&mut h, 2, &users[1], "win", "emissary", "v0.7.1");
        assert_eq!(sent(&out, 2), vec![json!({"type": "hello-resp", "gameAlive": true})]);
        let out = hello(&mut h, 3, &users[2], "win", "emissary", "");
        assert_eq!(sent(&out, 3).len(), 1, "a build without a version is never told");
        let out = hello(&mut h, 4, &users[3], "mac", "emissary", "0.7.0");
        assert_eq!(sent(&out, 4).len(), 1, "no macOS download in this release");
        let out = hello(&mut h, 5, &users[4], "win", "dolphin", "0.7.0");
        assert_eq!(sent(&out, 5).len(), 1);

        // v0.7.2 comes out while they run: every recomp behind it, at once.
        let out = h.input(Input::EmissaryRelease(release("v0.7.2", &["win", "linux", "mac"])));
        for conn in [1, 2, 4] {
            assert_eq!(sent(&out, conn), vec![update("v0.7.2")], "conn {conn}");
        }
        assert!(sent(&out, 3).is_empty() && sent(&out, 5).is_empty());
        // The same release read again tells nobody again.
        assert!(h.input(Input::EmissaryRelease(release("v0.7.2", &["win", "linux", "mac"]))).is_empty());

        // A release with a newer core refuses the older recomps in their own words.
        let mut newer = release("v0.7.3", &["win"]);
        newer.platforms = vec![("win", "3.6.0".into())];
        h.input(Input::EmissaryRelease(newer));
        let out = hello(&mut h, 6, &users[5], "win", "emissary", "0.7.2");
        assert_eq!(sent(&out, 6)[0]["error"], msg::update_emissary_to(Some("v0.7.3")));
        assert_eq!(msg::update_emissary_to(Some("v0.7.3")), "Close Emissary and update to v0.7.3");
    }

    #[test]
    fn a_game_left_running_across_a_release_cannot_ready() {
        let mut h = Harness::new(EngineConfig::default());
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.5.0"), ("mac", "3.5.0")]));
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        for (conn, u) in [(1, &a), (2, &b)] {
            h.connect(conn, conn as u16);
            assert_eq!(sent(&hello_on(&mut h, conn, u, "3.5.0", "win"), conn), vec![json!({"type": "hello-resp", "gameAlive": true})]);
        }
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-join", "code": code}));
        // 3.6.0 is published for Windows while both games run 3.5.0.
        h.e.set_feed_versions(FeedVersions::from_pairs(&[("win", "3.6.0"), ("mac", "3.5.0")]));
        let out = h.room(1, json!({"type": "room-ready", "ready": true, "character": 3}));
        assert_eq!(
            sent(&out, 1),
            vec![json!({"type": "room-error", "op": "room-ready", "error": msg::update_to("3.6.0")})]
        );
        assert!(sent(&out, 2).is_empty(), "the room did not see a ready");
        assert!(!disconnected(&out, 1));
        // Taking the ready back and leaving still work.
        let out = h.room(1, json!({"type": "room-ready", "ready": false}));
        assert!(sent(&out, 1).iter().all(|m| m["type"] != "room-error"));
        let out = h.room(2, json!({"type": "room-leave"}));
        assert!(sent(&out, 2).iter().all(|m| m["type"] != "room-error"));
    }

    #[test]
    fn the_update_feed_is_read_again_while_mm_runs() {
        let dir = std::env::temp_dir().join(format!("mm-engine-feed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("latest.yml"), "version: 3.6.0\n").unwrap();
        let mut h = Harness::new(EngineConfig { update_feed_dir: Some(dir.clone()), ..Default::default() });
        let a = user("AA#1", "a");
        h.add(&a);
        h.advance(Duration::from_millis(100));
        h.connect(1, 1);
        assert_eq!(sent(&hello_on(&mut h, 1, &a, "3.5.0", "win"), 1)[0]["error"], msg::update_to("3.6.0"));
        // Rolled back to 3.5.0: let in after the next read, not before.
        std::fs::write(dir.join("latest.yml"), "version: 3.5.0\n").unwrap();
        h.advance(Duration::from_secs(1));
        h.connect(2, 2);
        assert_eq!(sent(&hello_on(&mut h, 2, &a, "3.5.0", "win"), 2)[0]["error"], msg::update_to("3.6.0"));
        h.advance(FEED_REFRESH);
        h.connect(3, 3);
        assert_eq!(sent(&hello_on(&mut h, 3, &a, "3.5.0", "win"), 3), vec![json!({"type": "hello-resp", "gameAlive": true})]);
        // A feed folder that reads empty keeps the last versions.
        std::fs::remove_dir_all(&dir).unwrap();
        h.advance(FEED_REFRESH);
        h.e.cfg.min_app_version = None;
        h.connect(4, 4);
        assert_eq!(sent(&hello_on(&mut h, 4, &a, "3.4.0", "win"), 4)[0]["error"], msg::update_to("3.5.0"));
    }

    #[test]
    fn hello_is_checked_like_a_ticket() {
        let mut h = Harness::new(EngineConfig {
            min_app_version: Some("3.5.0".into()),
            latest_version: Some("3.5.2".into()),
            ..Default::default()
        });
        let a = user("AA#1", "a");
        h.add(&a);
        h.connect(1, 1);
        let out = h.hello(1, &a, "3.4.0");
        assert_eq!(
            sent(&out, 1),
            vec![json!({"type": "hello-resp", "error": msg::update_to("3.5.2"), "latestVersion": "3.5.2"})]
        );
        assert!(disconnected(&out, 1));
        h.connect(2, 2);
        let mut rotated = a.clone();
        rotated.play_key_version = 2;
        h.add(&rotated);
        let out = h.hello(2, &a, "3.5.0");
        assert_eq!(sent(&out, 2)[0]["error"], msg::LOGIN_EXPIRED);
        assert_eq!(h.e.online_count(), 0);
        // Room requests need `hello` first.
        h.connect(3, 3);
        let out = h.room(3, json!({"type": "room-create"}));
        assert_eq!(sent(&out, 3)[0], json!({"type": "error", "error": msg::NOT_LOGGED_IN}));
        assert!(disconnected(&out, 3));
    }

    #[test]
    fn a_room_game_starts_with_tickets() {
        // Rooms play with Direct's ruleset.
        let mut h = Harness::new(EngineConfig { rulesets: Rulesets::load(None).unwrap(), ..Default::default() });
        let (a, b, c) = (user("AA#1", "alice"), user("BB#1", "bob"), user("CC#1", "carol"));
        for u in [&a, &b, &c] {
            h.add(u);
        }
        for (conn, u) in [(1, &a), (2, &b), (3, &c)] {
            h.connect(conn, conn as u16);
            h.hello(conn, u, "3.4.0");
        }
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        let out = h.room(2, json!({"type": "room-join", "code": code.to_lowercase()}));
        assert_eq!(state_of(&out, 1)["slots"][1]["player"]["connectCode"], "BB#1");
        let status = h.e.status(Utc::now());
        assert_eq!(status.rooms.len(), 1);
        assert_eq!(status.rooms[0].names, vec!["alice", "bob"]);
        h.room(1, json!({"type": "room-ready", "ready": true}));
        let out = h.room(2, json!({"type": "room-ready", "ready": true, "character": 3, "costume": 1}));
        for conn in [1, 2] {
            assert!(sent(&out, conn).iter().any(|m| m["type"] == "room-start" && m["code"] == code.as_str()));
        }
        // carol is not a member; her ticket for the room is refused.
        h.connect(13, 13);
        let v = h.ticket_json(&c, &code, 3);
        assert_eq!(sent(&h.raw(13, v.to_string().as_bytes()), 13)[0]["error"], msg::NOT_A_MEMBER);
        // The members' tickets, from their P2P ports (the code full width, as the keypad sends it).
        h.connect(11, 41011);
        h.connect(12, 41012);
        let v = h.ticket_json(&a, &code, 3);
        let out = h.raw(11, v.to_string().as_bytes());
        assert_eq!(sent(&out, 11), vec![json!({"type": "create-ticket-resp"})]);
        let v = h.ticket_json(&b, &code, 3);
        let out = h.raw(12, v.to_string().as_bytes());
        for (conn, port) in [(11, 1), (12, 2)] {
            let resp = sent(&out, conn).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
            assert!(resp["matchId"].as_str().unwrap().starts_with(&format!("mode.room-{code}-")));
            assert_eq!(resp["isHost"], conn == 11);
            let players = resp["players"].as_array().unwrap();
            assert_eq!(players.len(), 2);
            let local = players.iter().find(|p| p["isLocalPlayer"] == true).unwrap();
            assert_eq!(local["port"], port);
            assert_eq!(players[1]["ipAddress"], "203.0.113.12:41012");
            // P+ default: P+'s casual list (Unranked's fourteen), Ranked's starters first.
            assert_eq!(resp["stages"].as_array().unwrap().len(), 14);
            // Direct's rules (normal pause; hazards on Fountain of Dreams only).
            let want = common::rules::MatchRules { hazard_stages: vec![0x1F], ..Default::default() };
            assert_eq!(resp["rules"], serde_json::to_value(want).unwrap());
            assert!(disconnected(&out, conn));
        }
        // Recorded for the match history, as mode 3 with the room.
        let rec = out
            .iter()
            .find_map(|o| match o {
                Output::RecordMatch(m) => Some((**m).clone()),
                _ => None,
            })
            .expect("the room game is recorded");
        let resp = sent(&out, 11).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
        assert_eq!(rec.match_id, resp["matchId"].as_str().unwrap());
        assert_eq!((rec.mode, rec.players.clone(), rec.host), (Mode::Teams, vec![a.uid, b.uid], a.uid));
        assert_eq!(rec.stages.len(), 14);
        let room = rec.room.expect("room");
        assert_eq!((room.code, room.mode.as_str(), room.ports, room.teams), (code.clone(), "1v1", vec![1, 2], None));
        assert_eq!(state_of(&out, 1)["status"], "in-game");
        assert_eq!(h.e.status(Utc::now()).rooms[0].status, common::rooms::RoomStatus::InGame);
        // The ticket connections closing does not touch the room.
        h.input(Input::Disconnected { conn: 11 });
        h.input(Input::Disconnected { conn: 12 });
        h.room(1, json!({"type": "room-back"}));
        let out = h.room(2, json!({"type": "room-back"}));
        assert_eq!(state_of(&out, 2)["status"], "waiting");
        // The host's game closes (it leaves the room first): bob is the host, and the room stays.
        let mut out = h.room(1, json!({"type": "room-leave"}));
        out.extend(h.input(Input::Disconnected { conn: 1 }));
        out.extend(h.room(2, json!({"type": "room-public", "public": false})));
        let s = state_of(&out, 2);
        assert_eq!((s["host"].as_u64(), s["public"].as_bool()), (Some(2), Some(false)));
        assert!(h.e.status(Utc::now()).rooms.is_empty());
    }

    // Chat (`crate::chat`, `docs/chat-protocol.md`).

    fn id_key(u: &MmUser) -> [u8; 32] {
        common::chat::identity_public(&u.uid.as_bytes().repeat(2).try_into().unwrap())
    }

    impl Harness {
        /// `hello` with this `chatKey` value (any JSON).
        fn hello_key(&mut self, conn: ConnId, u: &MmUser, chat_key: Value) -> Vec<Output> {
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": self.secret.derive(u.uid, u.play_key_version)},
                "appVersion": "3.4.0",
                "chatKey": chat_key,
            });
            self.raw(conn, v.to_string().as_bytes())
        }
        /// An online game that can chat (its identity key derived from the uid).
        fn chatter(&mut self, conn: ConnId, u: &MmUser) -> Vec<Output> {
            self.add(u);
            self.connect(conn, conn as u16);
            let out = self.hello_key(conn, u, json!(hex::encode(id_key(u))));
            assert_eq!(sent(&out, conn), vec![json!({"type": "hello-resp", "gameAlive": true})]);
            out
        }
        /// `chat-key` with a made-up group key.
        fn chat_key(&mut self, conn: ConnId, group: &str) -> Vec<Output> {
            let v = json!({"type": "chat-key", "group": group, "kx": hex::encode([conn as u8; 32]), "sig": "ab".repeat(64)});
            self.raw(conn, v.to_string().as_bytes())
        }
        /// `chat-send` with a box for each of `to`.
        fn chat_send(&mut self, conn: ConnId, group: &str, to: &[&MmUser]) -> Vec<Output> {
            let boxes: serde_json::Map<String, Value> = to
                .iter()
                .map(|u| (u.uid.to_string(), json!(hex::encode([conn as u8; common::chat::MIN_BOX_BYTES]))))
                .collect();
            let v = json!({"type": "chat-send", "group": group, "boxes": boxes});
            self.raw(conn, v.to_string().as_bytes())
        }
    }

    /// The last `chat-group` sent to `conn`.
    fn chat_group(out: &[Output], conn: ConnId) -> Option<Value> {
        sent(out, conn).into_iter().rev().find(|m| m["type"] == "chat-group")
    }

    fn chat_members(g: &Value) -> Vec<String> {
        g["members"].as_array().unwrap().iter().map(|m| m["uid"].as_str().unwrap().to_string()).collect()
    }

    fn uid_list(us: &[&MmUser]) -> Vec<String> {
        us.iter().map(|u| u.uid.to_string()).collect()
    }

    fn chat_errors(out: &[Output], conn: ConnId) -> Vec<(String, String)> {
        sent(out, conn)
            .into_iter()
            .filter(|m| m["type"] == "chat-error")
            .map(|m| (m["op"].as_str().unwrap().to_string(), m["error"].as_str().unwrap().to_string()))
            .collect()
    }

    fn chat_msgs(out: &[Output], conn: ConnId) -> Vec<Value> {
        sent(out, conn).into_iter().filter(|m| m["type"] == "chat-msg").collect()
    }

    fn null_group() -> Value {
        json!({"type": "chat-group", "group": null})
    }

    #[test]
    fn hello_chat_key_is_recorded_and_bad_keys_only_stop_chat() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b, c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        let out = h.chatter(1, &a);
        assert!(out.contains(&Output::RecordChatKey { uid: a.uid, key: id_key(&a) }));
        // Malformed keys (not hex, not 32 bytes, not a point, a weak point, not a string) are
        // ignored: the connection is online, it just can't chat.
        let mut weak = [0u8; 32];
        weak[0] = 1;
        for (i, bad) in
            [json!("zz".repeat(32)), json!("ab"), json!(hex::encode(weak)), json!(5), json!(null), json!(["x"])]
                .into_iter()
                .enumerate()
        {
            let conn = 10 + i as u64;
            h.add(&b);
            h.connect(conn, conn as u16);
            let out = h.hello_key(conn, &b, bad.clone());
            assert_eq!(sent(&out, conn), vec![json!({"type": "hello-resp", "gameAlive": true})], "{bad}");
            assert!(!out.iter().any(|o| matches!(o, Output::RecordChatKey { .. })), "{bad}");
            let out = h.chat_key(conn, "room-KFQB-1");
            assert_eq!(chat_errors(&out, conn), [("chat-key".to_string(), msg::CHAT_UPDATE.to_string())]);
            assert!(!disconnected(&out, conn));
        }
        // No key at all (an older build): the same.
        h.add(&c);
        h.connect(3, 3);
        h.hello(3, &c, "3.4.0");
        let out = h.chat_send(3, "room-KFQB-1", &[&a]);
        assert_eq!(chat_errors(&out, 3), [("chat-send".to_string(), msg::CHAT_UPDATE.to_string())]);
        // Malformed chat requests: chat-error, the connection stays.
        let out = h.raw(1, br#"{"type":"chat-send","group":"room-KFQB-1","boxes":{"x":"00"}}"#);
        assert_eq!(chat_errors(&out, 1), [("chat-send".to_string(), msg::CHAT_INVALID.to_string())]);
        let out = h.raw(1, br#"{"type":"chat-bogus"}"#);
        assert_eq!(chat_errors(&out, 1), [("invalid".to_string(), msg::CHAT_INVALID.to_string())]);
        assert!(!disconnected(&out, 1));
        // Chat before `hello`: like a room request, refused and closed.
        h.connect(4, 4);
        let out = h.raw(4, br#"{"type":"chat-leave","group":"room-KFQB-1"}"#);
        assert_eq!(sent(&out, 4), vec![json!({"type": "error", "error": msg::NOT_LOGGED_IN})]);
        assert!(disconnected(&out, 4));
        // A ticket connection is no online connection either.
        h.connect(5, 5);
        h.ticket(5, &c, "AA#1");
        let out = h.raw(5, br#"{"type":"chat-leave","group":"room-KFQB-1"}"#);
        assert_eq!(sent(&out, 5)[0]["error"], msg::NOT_LOGGED_IN);
    }

    #[test]
    fn mod_room_members_chat_as_a_room() {
        const HASH: &str = "3f9a1c070000000000000000000000000000000000000000000000000000beef";
        let mut h = Harness::new(EngineConfig::default());
        let (a, b, c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        for (conn, u) in [(1, &a), (2, &b), (3, &c)] {
            h.chatter(conn, u);
        }
        let out = h.room(1, json!({"type": "mods-create", "build": {"hash": HASH, "name": "New Super Mario Bros. Wii"}}));
        let code = sent(&out, 1).into_iter().find(|m| m["type"] == "mods-state").expect("mods-state")["code"]
            .as_str()
            .unwrap()
            .to_string();
        let g = chat_group(&out, 1).expect("the host's group");
        let group = g["group"].as_str().unwrap().to_string();
        assert!(group.starts_with(&format!("mods-{code}-")), "{group}");
        assert_eq!(g["kind"], "room");
        assert_eq!(chat_members(&g), uid_list(&[&a]));
        // Joiners join the group, in joining order.
        h.room(2, json!({"type": "mods-join", "code": code, "build": {"hash": HASH}, "controller": "wiimote"}));
        let out = h.room(3, json!({"type": "mods-join", "code": code, "build": {"hash": HASH}}));
        for conn in [1, 2, 3] {
            assert_eq!(chat_members(&chat_group(&out, conn).expect("group")), uid_list(&[&a, &b, &c]), "{conn}");
        }
        // Messages go through to the members with a key.
        h.chat_key(1, &group);
        h.chat_key(2, &group);
        let out = h.chat_send(1, &group, &[&b]);
        assert!(chat_errors(&out, 1).is_empty(), "{:?}", chat_errors(&out, 1));
        assert_eq!(chat_msgs(&out, 2).len(), 1);
        // A member who leaves the room leaves the group; the last one out ends it.
        let out = h.room(2, json!({"type": "mods-leave"}));
        assert_eq!(chat_group(&out, 2), Some(null_group()));
        assert_eq!(chat_members(&chat_group(&out, 1).expect("group")), uid_list(&[&a, &c]));
        h.input(Input::Disconnected { conn: 3 });
        let out = h.room(1, json!({"type": "mods-leave"}));
        assert_eq!(chat_group(&out, 1), Some(null_group()));
        assert_eq!(h.e.chat_group_count(), 0);
    }

    #[test]
    fn room_chat_follows_joins_kicks_leaves_and_disconnects() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b, c, d) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"), user("DD#1", "d"));
        for (conn, u) in [(1, &a), (2, &b), (3, &c)] {
            h.chatter(conn, u);
        }
        // d's game is too old to chat.
        h.add(&d);
        h.connect(4, 4);
        h.hello(4, &d, "3.4.0");

        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        let id = format!("room-{code}-1");
        let g = chat_group(&out, 1).unwrap();
        assert_eq!((g["group"].as_str(), g["kind"].as_str()), (Some(id.as_str()), Some("room")));
        assert_eq!(g["you"], a.uid.to_string());
        assert_eq!(g["members"][0]["displayName"], "a");
        assert_eq!(g["members"][0]["connectCode"], "AA#1");
        assert_eq!(g["members"][0]["idKey"], hex::encode(id_key(&a)));

        let out = h.room(2, json!({"type": "room-join", "code": code}));
        for conn in [1, 2] {
            assert_eq!(chat_members(&chat_group(&out, conn).unwrap()), uid_list(&[&a, &b]));
        }
        h.room(1, json!({"type": "room-slot", "slot": 3, "open": true}));
        h.room(1, json!({"type": "room-slot", "slot": 4, "open": true}));
        h.room(3, json!({"type": "room-join", "code": code}));
        let out = h.room(4, json!({"type": "room-join", "code": code}));
        assert!(chat_group(&out, 4).is_none(), "d can't chat: not a member");
        assert!(out.iter().all(|o| !matches!(o, Output::Send { json, .. } if json.contains("chat-group"))));
        assert_eq!(h.e.chat.members(&id), [a.uid, b.uid, c.uid]);

        // Keys: every member gets the group again with the new key.
        let out = h.chat_key(1, &id);
        for conn in [1, 2, 3] {
            let g = chat_group(&out, conn).unwrap();
            assert_eq!(g["members"][0]["kx"], hex::encode([1u8; 32]));
            assert_eq!(g["members"][0]["kxSig"], "ab".repeat(64));
            assert!(g["members"][1]["kx"].is_null());
        }
        h.chat_key(2, &id);
        h.chat_key(3, &id);
        // A message: one box each, forwarded to its recipient only.
        let out = h.chat_send(1, &id, &[&b, &c]);
        for conn in [2, 3] {
            let m = chat_msgs(&out, conn);
            assert_eq!(m.len(), 1);
            assert_eq!(m[0]["from"], a.uid.to_string());
            assert_eq!(m[0]["group"], id.as_str());
        }
        assert!(sent(&out, 1).is_empty() && sent(&out, 4).is_empty());
        let out = h.chat_send(1, &id, &[&d]);
        assert_eq!(chat_errors(&out, 1), [("chat-send".to_string(), msg::CHAT_NOT_A_MEMBER.to_string())]);

        // The host closes c's slot: c is out of the chat at once and gets nothing more.
        let out = h.room(1, json!({"type": "room-slot", "slot": 3, "open": false}));
        assert_eq!(chat_group(&out, 3).unwrap(), null_group());
        assert_eq!(chat_members(&chat_group(&out, 2).unwrap()), uid_list(&[&a, &b]));
        let out = h.chat_send(1, &id, &[&b, &c]);
        assert_eq!(chat_errors(&out, 1), [("chat-send".to_string(), msg::CHAT_NOT_A_MEMBER.to_string())]);
        assert!(chat_msgs(&out, 2).is_empty() && chat_msgs(&out, 3).is_empty());
        let out = h.chat_key(3, &id);
        assert_eq!(chat_errors(&out, 3), [("chat-key".to_string(), msg::CHAT_NOT_IN_GROUP.to_string())]);

        // b leaves: told; a's group shrinks. A room's group ignores chat-leave.
        assert!(h.raw(1, json!({"type": "chat-leave", "group": id}).to_string().as_bytes()).is_empty());
        let out = h.room(2, json!({"type": "room-leave"}));
        assert_eq!(chat_group(&out, 2).unwrap(), null_group());
        assert_eq!(chat_members(&chat_group(&out, 1).unwrap()), uid_list(&[&a]));
        // b comes back: a new member without a key, at the end.
        let out = h.room(2, json!({"type": "room-join", "code": code}));
        let g = chat_group(&out, 1).unwrap();
        assert_eq!(chat_members(&g), uid_list(&[&a, &b]));
        assert!(g["members"][1]["kx"].is_null());
        // a's game closes: b is alone in the chat; then b's: the room keeps d, the chat is gone.
        let out = h.input(Input::Disconnected { conn: 1 });
        assert!(chat_group(&out, 1).is_none());
        assert_eq!(chat_members(&chat_group(&out, 2).unwrap()), uid_list(&[&b]));
        h.input(Input::Disconnected { conn: 2 });
        assert_eq!(h.e.chat_group_count(), 0);
        assert_eq!(h.e.room_count(), 1);
        // A new room is another group even with a code used before.
        h.input(Input::Disconnected { conn: 4 });
        let out = h.room(3, json!({"type": "room-create"}));
        let code2 = state_of(&out, 3)["code"].as_str().unwrap().to_string();
        assert_eq!(chat_group(&out, 3).unwrap()["group"], format!("room-{code2}-2"));
    }

    #[test]
    fn a_second_game_replaces_the_first_in_the_chat() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-join", "code": code}));
        // a's second game: the first leaves the room and the chat; a is no member any more.
        h.connect(5, 5);
        let out = h.hello_key(5, &a, json!(hex::encode(id_key(&a))));
        assert!(disconnected(&out, 1));
        assert_eq!(chat_members(&chat_group(&out, 2).unwrap()), uid_list(&[&b]));
        assert!(chat_group(&out, 5).is_none());
        assert_eq!(h.e.chat.group_of(a.uid), None);
    }

    #[test]
    fn status_lists_public_mod_rooms() {
        const HASH: &str = "3f9a1c07aa00000000000000000000000000000000000000000000000000beef";
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.connect(2, 2);
        h.hello(1, &a, "3.4.0");
        h.hello(2, &b, "3.4.0");
        h.room(1, json!({"type": "mods-create", "build": {"hash": HASH, "name": "Brawl Minus"}}));
        h.room(2, json!({"type": "mods-create", "build": {"hash": HASH}, "public": false}));
        let status = h.e.status(Utc::now());
        assert_eq!(status.mod_rooms.len(), 1, "the private room is not listed");
        assert_eq!(status.mod_room_index.len(), 2, "the index has the private room too");
        let r = &status.mod_rooms[0];
        assert_eq!((r.build.name.as_str(), r.players, r.open), ("Brawl Minus", 1, 4));
        assert_eq!(r.host_name, a.display_name);
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["modRooms"][0]["hostName"], json!(a.display_name));
        assert_eq!(json["modRooms"][0]["playerNames"], json!([a.display_name]));
    }

    #[test]
    fn status_counts_the_players_in_unranked_and_ranked_matches() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b, c, d) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"), user("DD#1", "d"));
        for (conn, u) in [(1, &a), (2, &b), (3, &c), (4, &d)] {
            h.chatter(conn, u);
        }
        let playing = |h: &Harness| h.e.status(Utc::now()).playing;
        // The tickets come from other connections (the games' P2P ports).
        for conn in 11..=14 {
            h.connect(conn, conn as u16);
        }
        h.unranked(11, &a);
        assert_eq!(playing(&h), QueueCounts { unranked: 0, ranked: 0, twos: 0 }, "searching is not playing");
        h.unranked(12, &b);
        h.ranked(13, &c);
        assert!(!matches(&h.ranked(14, &d)).is_empty());
        assert_eq!(playing(&h), QueueCounts { unranked: 2, ranked: 2, twos: 0 });
        // b's game leaves the online CSS: a is alone on it, in no match any more.
        h.raw(2, json!({"type": "chat-leave", "group": h.e.chat.group_of(b.uid).unwrap()}).to_string().as_bytes());
        assert_eq!(playing(&h), QueueCounts { unranked: 0, ranked: 2, twos: 0 });
        // d's game closes.
        h.input(Input::Disconnected { conn: 4 });
        assert_eq!(playing(&h), QueueCounts { unranked: 0, ranked: 0, twos: 0 });
    }

    #[test]
    fn matches_make_a_chat_group_and_a_new_search_ends_it() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b, c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        h.add(&c);
        // The tickets come from other connections (the games' P2P ports).
        h.connect(11, 11);
        h.connect(12, 12);
        h.ticket(11, &a, "BB#1");
        let out = h.ticket(12, &b, "AA#1");
        let match_id = sent(&out, 12).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap()["matchId"]
            .as_str()
            .unwrap()
            .to_string();
        for (conn, me) in [(1, &a), (2, &b)] {
            let g = chat_group(&out, conn).unwrap();
            assert_eq!((g["group"].as_str(), g["kind"].as_str()), (Some(match_id.as_str()), Some("match")));
            assert_eq!(g["you"], me.uid.to_string());
            assert_eq!(chat_members(&g).len(), 2);
        }
        h.chat_key(2, &match_id);
        let out = h.chat_send(1, &match_id, &[&b]);
        assert_eq!(chat_msgs(&out, 2).len(), 1);
        // a searches again (Slippi's requeue, or a new search): a's match chat ends; b stays alone.
        h.now += Duration::from_secs(3);
        h.connect(13, 13);
        let out = h.ticket(13, &a, "CC#1");
        assert_eq!(chat_group(&out, 1).unwrap(), null_group());
        assert_eq!(chat_members(&chat_group(&out, 2).unwrap()), uid_list(&[&b]));
        // b sends chat-leave (Dolphin's session ended): the group is gone.
        let out = h.raw(2, json!({"type": "chat-leave", "group": match_id}).to_string().as_bytes());
        assert_eq!(chat_group(&out, 2).unwrap(), null_group());
        assert_eq!(h.e.chat_group_count(), 0);

        // Only the players with an online connection that can chat are members.
        h.connect(14, 14);
        let out = h.ticket(14, &c, "AA#1");
        let g = chat_group(&out, 1).unwrap();
        assert_eq!(g["kind"], "match");
        assert_eq!(chat_members(&g), uid_list(&[&a]));
        // Going to a room ends it too.
        let out = h.room(1, json!({"type": "room-create"}));
        let g = chat_group(&out, 1).unwrap();
        assert_eq!(g["kind"], "room");
        assert_eq!(sent(&out, 1).iter().filter(|m| **m == null_group()).count(), 1);
        assert_eq!(h.e.chat_group_count(), 1);
    }

    #[test]
    fn mod_rooms_and_their_chat_come_back_after_a_restart() {
        // Bug report #199: after a deploy every member of a Brawl Mods room was in a room of their
        // own, with an empty chat, while their game went on.
        const HASH: &str = "3f9a1c07aa00000000000000000000000000000000000000000000000000beef";
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        let out = h.raw(1, json!({"type": "mods-create", "build": {"hash": HASH}}).to_string().as_bytes());
        let code = sent(&out, 1).into_iter().find(|m| m["type"] == "mods-state").unwrap()["code"].clone();
        let join = json!({"type": "mods-join", "code": code, "build": {"hash": HASH}});
        let out = h.raw(2, join.to_string().as_bytes());
        let group = chat_group(&out, 1).unwrap()["group"].clone();
        assert_eq!(chat_members(&chat_group(&out, 2).unwrap()), uid_list(&[&a, &b]));
        let saved: Value = serde_json::from_str(&h.e.save_rooms().to_string()).unwrap();

        // mm restarts: the room is there before anyone is online, and both games join it again.
        let mut h = Harness::new(EngineConfig::default());
        h.e.restore_rooms(Instant::now(), saved);
        assert_eq!(h.e.mod_room_count(), 1);
        assert_eq!(h.e.status(Utc::now()).mod_room_index[0].players, 2);
        h.chatter(1, &b);
        h.chatter(2, &a);
        let again = |slot: u8| json!({"type": "mods-join", "code": code, "build": {"hash": HASH}, "slot": slot});
        let out = h.raw(1, again(2).to_string().as_bytes());
        let s = sent(&out, 1).into_iter().find(|m| m["type"] == "mods-state").expect("mods-state");
        assert_eq!((s["code"].clone(), s["you"].clone(), s["host"].clone()), (code.clone(), json!(2), json!(1)));
        let out = h.raw(2, again(1).to_string().as_bytes());
        // The same chat group as before the restart, so the games keep its lines.
        for conn in [1, 2] {
            let g = chat_group(&out, conn).unwrap();
            assert_eq!((g["group"].clone(), g["kind"].as_str()), (group.clone(), Some("room")));
            assert_eq!(chat_members(&g), uid_list(&[&b, &a]), "in the order they came back");
        }
        assert_eq!(h.e.mod_room_count(), 1, "no room of their own");

        // What an mm from before this saved (the P+ rooms' list) is still read.
        let mut h = Harness::new(EngineConfig::default());
        h.e.restore_rooms(Instant::now(), json!([]));
        assert_eq!((h.e.room_count(), h.e.mod_room_count()), (0, 0));
    }

    #[test]
    fn match_chat_comes_back_after_a_reconnect_and_a_restart() {
        // Bug report #80: mm restarted during an Unranked set and the games came back online in
        // no group, so the chat was gone for the rest of the set.
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        h.connect(11, 11);
        h.connect(12, 12);
        h.ticket(11, &a, "BB#1");
        h.ticket(12, &b, "AA#1");
        let match_id = h.e.chat.group_of(a.uid).unwrap().to_string();
        let rejoin = json!({"type": "chat-rejoin", "group": match_id, "members": uid_list(&[&a, &b])});
        // a's online connection drops; its game comes back on another.
        let out = h.input(Input::Disconnected { conn: 1 });
        assert_eq!(chat_members(&chat_group(&out, 2).unwrap()), uid_list(&[&b]));
        h.connect(5, 5);
        h.hello_key(5, &a, json!(hex::encode(id_key(&a))));
        let out = h.raw(5, rejoin.to_string().as_bytes());
        assert!(chat_errors(&out, 5).is_empty());
        for conn in [5, 2] {
            let g = chat_group(&out, conn).unwrap();
            assert_eq!((g["group"].as_str(), g["kind"].as_str()), (Some(match_id.as_str()), Some("match")));
            assert_eq!(chat_members(&g), uid_list(&[&b, &a]));
        }
        h.chat_key(5, &match_id);
        assert_eq!(chat_msgs(&h.chat_send(2, &match_id, &[&a]), 5).len(), 1);

        // mm restarts: both games come back online and ask for the group.
        let mut h = Harness::new(EngineConfig::default());
        h.chatter(1, &a);
        h.chatter(2, &b);
        let out = h.raw(1, rejoin.to_string().as_bytes());
        assert!(sent(&out, 1).is_empty(), "waits for b");
        let b_rejoin = json!({"type": "chat-rejoin", "group": match_id, "members": uid_list(&[&b, &a])});
        let out = h.raw(2, b_rejoin.to_string().as_bytes());
        for conn in [1, 2] {
            assert_eq!(chat_members(&chat_group(&out, conn).unwrap()), uid_list(&[&b, &a]), "b's order");
        }
        assert_eq!(h.e.status(Utc::now()).playing, QueueCounts { unranked: 0, ranked: 0, twos: 0 }, "a direct match");
        // A game that can't chat is told so.
        let c = user("CC#1", "c");
        h.add(&c);
        h.connect(3, 3);
        h.hello(3, &c, "3.4.0");
        let out = h.raw(3, rejoin.to_string().as_bytes());
        assert_eq!(chat_errors(&out, 3), [("chat-rejoin".to_string(), msg::CHAT_UPDATE.to_string())]);
    }

    #[test]
    fn matches_read_back_after_a_restart_are_streamed_and_ranked_presence_goes_on() {
        // Bug report #80: after mm's restart every offer of the set's games was refused.
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        let match_id = "mode.ranked-2026-10-21T14:42:55.233Z-4cd";
        let offer = json!({"type": "spectate-offer", "matchId": match_id, "gameUid": "ab".repeat(16), "game": 3});
        let out = h.raw(1, offer.to_string().as_bytes());
        assert_eq!(sent(&out, 1)[0]["error"], crate::live::errors::NOT_YOUR_MATCH, "not read back yet");

        // Read back: a's game is online (recorded online), b's not yet (offline until it is).
        let row = common::db::RecentMatch {
            match_id: match_id.into(),
            mode: Mode::Ranked.as_u8() as i16,
            players: vec![a.uid, b.uid],
            is_host: a.uid,
            room_code: None,
            age_ms: 20 * 60 * 1000,
            game: String::new(),
        };
        let presence = |out: &[Output]| -> Vec<(Uuid, bool)> {
            out.iter()
                .filter_map(|o| match o {
                    Output::RankedPresence { uid, online, .. } => Some((*uid, *online)),
                    _ => None,
                })
                .collect()
        };
        let out = h.input(Input::MatchesRestored(vec![row]));
        assert_eq!(presence(&out), vec![(a.uid, true), (b.uid, false)]);
        let out = h.chatter(2, &b);
        assert_eq!(presence(&out), vec![(b.uid, true)]);
        // Both games offer the game under way again: a Ranked set is streamed for the record.
        h.raw(1, offer.to_string().as_bytes());
        let out = h.raw(2, offer.to_string().as_bytes());
        for conn in [1, 2] {
            let role = sent(&out, conn).into_iter().find(|m| m["type"] == "spectate-role").unwrap();
            assert!(role["role"] == "primary" || role["role"] == "witness", "{role}");
        }
    }

    /// Bug report #105 (2026-10-22): the opponent's game froze 18 s into a Ranked game and kept its
    /// online connection up for 19 minutes, so the other player's "opponent left" waited. A game
    /// whose `hello` says it sends `game-alive` and that sent none for `game_stall` is recorded as
    /// stopped in its Ranked sets, since its last one; it runs again on the next.
    #[test]
    fn a_game_that_stops_sending_game_alive_is_recorded_stalled_in_its_ranked_sets() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b, c) = (user("AA#1", "a"), user("BB#1", "b"), user("CC#1", "c"));
        for (conn, u, alive) in [(1, &a, true), (2, &b, true), (3, &c, false)] {
            h.add(u);
            h.connect(conn, conn as u16);
            let mut v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": "3.4.0",
            });
            if alive {
                v["gameAlive"] = json!(true);
            }
            h.raw(conn, v.to_string().as_bytes());
        }
        let set = |id: &str, players: Vec<Uuid>| common::db::RecentMatch {
            match_id: id.into(),
            mode: Mode::Ranked.as_u8() as i16,
            is_host: players[0],
            players,
            room_code: None,
            age_ms: 60 * 1000,
            game: String::new(),
        };
        h.input(Input::MatchesRestored(vec![set("ab", vec![a.uid, b.uid]), set("ac", vec![a.uid, c.uid])]));
        // (match, uid, online, stalled)
        let presence = |out: &[Output]| -> Vec<(String, Uuid, bool, bool)> {
            let mut v: Vec<_> = out
                .iter()
                .filter_map(|o| match o {
                    Output::RankedPresence { match_id, uid, online, stalled_since, .. } => {
                        Some((match_id.clone(), *uid, *online, stalled_since.is_some()))
                    }
                    _ => None,
                })
                .collect();
            v.sort();
            v
        };
        let alive = json!({"type": "game-alive"}).to_string();
        // a's game runs; b's sent one, then nothing; c's build sends none and is never judged.
        h.raw(2, alive.as_bytes());
        let mut seen = Vec::new();
        for _ in 0..14 {
            h.raw(1, alive.as_bytes());
            seen.extend(presence(&h.advance(Duration::from_secs(2))));
        }
        assert!(seen.is_empty(), "28 s without one is not a stall yet: {seen:?}");
        for _ in 0..30 {
            h.raw(1, alive.as_bytes());
            seen.extend(presence(&h.advance(Duration::from_secs(2))));
        }
        assert_eq!(seen, vec![("ab".to_string(), b.uid, true, true)], "once, b's set only");
        // b's game runs again.
        let out = h.raw(2, alive.as_bytes());
        assert_eq!(presence(&out), vec![("ab".to_string(), b.uid, true, false)]);
        assert!(presence(&h.raw(2, alive.as_bytes())).is_empty());
        // Stopped again and then closed: gone, and since when it had stopped.
        h.advance(Duration::from_secs(31));
        let out = h.input(Input::Disconnected { conn: 2 });
        assert_eq!(presence(&out), vec![("ab".to_string(), b.uid, false, true)]);
        // A connection that ran when it closed is gone without a stall.
        h.raw(1, alive.as_bytes());
        let out = h.input(Input::Disconnected { conn: 1 });
        assert_eq!(
            presence(&out),
            vec![("ab".to_string(), a.uid, false, false), ("ac".to_string(), a.uid, false, false)]
        );
    }

    /// Trouble on a Ranked player's own connection to mm (2026-10-29): `game-alive`s with `ranked`
    /// that come late are a silence, a round trip far above the usual one a lag, both recorded for
    /// the player's recent Ranked sets (`ranked_net_events`).
    #[test]
    fn a_ranked_games_silences_and_lags_on_its_own_connection_are_recorded() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        for (conn, u) in [(1, &a), (2, &b)] {
            h.add(u);
            h.connect(conn, conn as u16);
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": "3.4.0",
                "gameAlive": true,
            });
            h.raw(conn, v.to_string().as_bytes());
        }
        let set = common::db::RecentMatch {
            match_id: "ab".into(),
            mode: Mode::Ranked.as_u8() as i16,
            is_host: a.uid,
            players: vec![a.uid, b.uid],
            room_code: None,
            age_ms: 60 * 1000,
            game: String::new(),
        };
        h.input(Input::MatchesRestored(vec![set]));
        // (uid, kind, length in ms)
        let events = |out: &[Output]| -> Vec<(Uuid, &'static str, i64)> {
            out.iter()
                .filter_map(|o| match o {
                    Output::RankedNetEvent { match_id, uid, kind, from, to, .. } if match_id == "ab" => {
                        Some((*uid, kind.as_str(), (*to - *from).num_milliseconds()))
                    }
                    _ => None,
                })
                .collect()
        };
        let beat = json!({"type": "game-alive", "ranked": true}).to_string();
        let half = Duration::from_millis(500);
        let mut seen = Vec::new();
        // Both on time for 10 s, a little late now and then: nothing.
        for i in 0..20 {
            h.raw(1, beat.as_bytes());
            h.raw(2, beat.as_bytes());
            seen.extend(events(&h.advance(if i % 5 == 0 { half * 2 } else { half })));
        }
        assert!(seen.is_empty(), "{seen:?}");
        // b's network goes for 3 s; a's game goes on.
        for _ in 0..6 {
            h.raw(1, beat.as_bytes());
            seen.extend(events(&h.advance(half)));
        }
        let out = h.raw(2, beat.as_bytes());
        // Its last one came 3.5 s before: 3 s past due.
        assert_eq!(events(&out), vec![(b.uid, "silence", 3000)]);
        // b's game stops for good: written every 5 s while it lasts, the rest at the close.
        for _ in 0..12 {
            h.raw(1, beat.as_bytes());
            seen.extend(events(&h.advance(half)));
        }
        assert_eq!(seen, vec![(b.uid, "silence", 5000)]);
        h.advance(Duration::from_secs(2));
        assert_eq!(events(&h.input(Input::Disconnected { conn: 2 })), vec![(b.uid, "silence", 2500)]);
        // a's round trip: 40 ms, then a lag tool adds 300 for 4 s.
        let mut seen = Vec::new();
        for i in 0..40 {
            h.raw(1, beat.as_bytes());
            let rtt = if (20..28).contains(&i) { 340 } else { 40 };
            seen.extend(events(&h.input(Input::Rtt(vec![(1, rtt)]))));
            h.advance(half);
        }
        assert_eq!(seen, vec![(a.uid, "lag", 4000)]);
        // Outside Ranked (its beats say nothing) a lag is nobody's business.
        let plain = json!({"type": "game-alive"}).to_string();
        let mut seen = Vec::new();
        for i in 0..20 {
            seen.extend(events(&h.raw(1, plain.as_bytes())));
            seen.extend(events(&h.input(Input::Rtt(vec![(1, if i > 5 { 400 } else { 40 })]))));
            seen.extend(events(&h.advance(Duration::from_secs(2))));
        }
        assert!(seen.is_empty(), "{seen:?}");
    }

    /// 2026-10-29: a Ranked cooldown after 3 low quality aborts, only when they are certainly the
    /// player's fault. The account query says until when (common::db).
    #[test]
    fn a_ranked_search_in_a_cooldown_is_refused() {
        let mut h = Harness::new(default_rules());
        let mut u = h.rated(&[1400.0, 1400.0]);
        u[0].ranked_cooldown_until = Some(Utc::now() + chrono::Duration::minutes(42) + chrono::Duration::seconds(30));
        h.add(&u[0]);
        h.connect(1, 41001);
        let out = h.ranked(1, &u[0]);
        assert_eq!(sent(&out, 1)[0]["error"], msg::ranked_cooldown(43));
        // Unranked and Direct are not touched, nor a cooldown that is over.
        h.now += Duration::from_secs(120);
        h.connect(2, 41002);
        assert_eq!(sent(&h.unranked(2, &u[0]), 2), vec![json!({"type": "create-ticket-resp"})]);
        u[0].ranked_cooldown_until = Some(Utc::now() - chrono::Duration::seconds(1));
        h.add(&u[0]);
        h.now += Duration::from_secs(120);
        h.connect(3, 41003);
        assert_eq!(sent(&h.ranked(3, &u[0]), 3), vec![json!({"type": "create-ticket-resp"})]);
        // A cooldown for desyncs (card 1012) says so in Sarah's words; one from pp-admin how long.
        u[0].ranked_cooldown_until = Some(Utc::now() + chrono::Duration::hours(11) + chrono::Duration::minutes(59));
        u[0].ranked_cooldown_reason = Some(cooldown::REASON_DESYNC.into());
        h.add(&u[0]);
        h.now += Duration::from_secs(120);
        h.connect(4, 41004);
        let out = h.ranked(4, &u[0]);
        assert_eq!(sent(&out, 4)[0]["error"], "Ranked cooldown: 12 hours.\nSubmit a bug report.");
        u[0].ranked_cooldown_until = Some(Utc::now() + chrono::Duration::minutes(29) + chrono::Duration::seconds(10));
        u[0].ranked_cooldown_reason = Some(cooldown::REASON_ADMIN.into());
        h.add(&u[0]);
        h.now += Duration::from_secs(120);
        h.connect(5, 41005);
        let out = h.ranked(5, &u[0]);
        assert_eq!(sent(&out, 5)[0]["error"], "Ranked cooldown: 30 minutes.");
    }

    #[test]
    fn unranked_matches_chat_and_room_games_make_no_group() {
        let mut h = Harness::new(EngineConfig { rulesets: Rulesets::load(None).unwrap(), ..Default::default() });
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        h.connect(11, 11);
        h.connect(12, 12);
        h.unranked(11, &a);
        let out = h.unranked(12, &b);
        let g = chat_group(&out, 1).unwrap();
        assert!(g["group"].as_str().unwrap().starts_with("mode.unranked-"));
        assert_eq!(chat_members(&g).len(), 2);

        // A room's game: the room's group stays, no match group.
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        let out = h.room(2, json!({"type": "room-join", "code": code}));
        let room_id = format!("room-{code}-1");
        assert_eq!(chat_group(&out, 2).unwrap()["group"], room_id.as_str());
        h.room(1, json!({"type": "room-ready", "ready": true}));
        h.room(2, json!({"type": "room-ready", "ready": true}));
        h.now += Duration::from_secs(3);
        h.connect(21, 21);
        h.connect(22, 22);
        let mut out = h.raw(21, h.ticket_json(&a, &code, 3).to_string().as_bytes());
        out.extend(h.raw(22, h.ticket_json(&b, &code, 3).to_string().as_bytes()));
        assert!(sent(&out, 21).iter().any(|m| m["type"] == "get-ticket-resp" && m["matchId"].is_string()));
        assert!(chat_group(&out, 1).is_none() && chat_group(&out, 2).is_none(), "nothing changed in the chat");
        assert_eq!(h.e.chat_group_count(), 1);
        assert_eq!(h.e.chat.group_of(a.uid), Some(room_id.as_str()));
        // The ticket connections closing does not touch it either.
        h.input(Input::Disconnected { conn: 21 });
        assert_eq!(h.e.chat.members(&room_id), [a.uid, b.uid]);
    }

    #[test]
    fn chat_refusals_rate_limit_and_reports() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-join", "code": code}));
        let id = format!("room-{code}-1");
        let refused = |out: &[Output], why: &str| {
            assert_eq!(chat_errors(out, 1), [("chat-send".to_string(), why.to_string())]);
            assert!(chat_msgs(out, 2).is_empty());
        };
        // b has no key yet; to oneself; another group; a box that is too long or no hex.
        refused(&h.chat_send(1, &id, &[&b]), msg::CHAT_NO_KEY);
        h.chat_key(2, &id);
        refused(&h.chat_send(1, &id, &[&a]), msg::CHAT_NOT_A_MEMBER);
        refused(&h.chat_send(1, "room-ZZZZ-1", &[&b]), msg::CHAT_NOT_IN_GROUP);
        let long = json!({"type": "chat-send", "group": id, "boxes": {b.uid.to_string(): "00".repeat(513)}});
        refused(&h.raw(1, long.to_string().as_bytes()), msg::CHAT_INVALID);
        let not_hex = json!({"type": "chat-send", "group": id, "boxes": {b.uid.to_string(): "zz".repeat(200)}});
        refused(&h.raw(1, not_hex.to_string().as_bytes()), msg::CHAT_INVALID);
        let none = json!({"type": "chat-send", "group": id, "boxes": {}});
        refused(&h.raw(1, none.to_string().as_bytes()), msg::CHAT_INVALID);
        // 5 in 5 s, per account.
        for _ in 0..5 {
            assert_eq!(chat_msgs(&h.chat_send(1, &id, &[&b]), 2).len(), 1);
        }
        refused(&h.chat_send(1, &id, &[&b]), msg::CHAT_TOO_FAST);
        h.now += Duration::from_secs(5);
        assert_eq!(chat_msgs(&h.chat_send(1, &id, &[&b]), 2).len(), 1);

        // A report: answered, handed to the database task.
        let sig = "cd".repeat(64);
        let report = json!({"type": "chat-report", "group": id, "from": b.uid.to_string(), "reason": "spam",
                            "messages": [{"seq": 1, "text": "hi", "sig": sig}]});
        let out = h.raw(1, report.to_string().as_bytes());
        assert_eq!(sent(&out, 1), vec![json!({"type": "chat-reported", "from": b.uid.to_string()})]);
        let rec = out
            .iter()
            .find_map(|o| match o {
                Output::ChatReport(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (rec.reporter, rec.reported, rec.group.as_str(), rec.reason.as_str()),
            (a.uid, b.uid, id.as_str(), "spam")
        );
        assert_eq!(rec.messages[0].text, "hi");
        let mut myself = report.clone();
        myself["from"] = json!(a.uid.to_string());
        let out = h.raw(1, myself.to_string().as_bytes());
        assert_eq!(chat_errors(&out, 1), [("chat-report".to_string(), msg::CHAT_INVALID.to_string())]);
        for _ in 0..4 {
            h.raw(1, report.to_string().as_bytes());
        }
        let out = h.raw(1, report.to_string().as_bytes());
        assert_eq!(chat_errors(&out, 1), [("chat-report".to_string(), msg::CHAT_REPORTS_TOO_OFTEN.to_string())]);
        assert!(!out.iter().any(|o| matches!(o, Output::ChatReport(_))));
    }

    // ---- 2v2 (docs/design/2v2.md)

    impl Harness {
        /// A 2v2 ticket (mode 5) naming a party (`party`, "" for none), with more `search` fields.
        fn twos(&mut self, conn: ConnId, u: &MmUser, party: &str, more: Value) -> Vec<Output> {
            let mut v = self.ticket_json(u, party, 5);
            if let (Some(search), Value::Object(more)) = (v["search"].as_object_mut(), more) {
                search.extend(more);
            }
            self.raw(conn, v.to_string().as_bytes())
        }
        /// An online connection with a 2v2 party of its own: the party's code.
        fn party(&mut self, conn: ConnId, u: &MmUser) -> String {
            self.connect(conn, 9);
            self.hello(conn, u, "3.4.0");
            let out = self.room(conn, json!({"type": "room-create", "kind": "twos"}));
            state_of(&out, conn)["code"].as_str().unwrap().to_string()
        }
    }

    fn resp(out: &[Output], conn: ConnId) -> Value {
        sent(out, conn).into_iter().rev().find(|m| m["type"] == "get-ticket-resp").expect("get-ticket-resp")
    }

    fn searches(out: &[Output]) -> Vec<(Uuid, &'static str, u32, bool, bool)> {
        out.iter()
            .filter_map(|o| match o {
                Output::QueueSearch(r) => Some((r.uid, r.mode, r.waited_ms, r.matched, r.requeue)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn queue_searches_are_recorded_when_they_end() {
        let mut h = Harness::new(EngineConfig::default());
        let u = h.users(5);
        for c in 1..=7 {
            h.connect(c, 41000 + c as u16);
        }
        // 1 waits 20 s and is matched with 2, who has just come: both matched.
        assert!(searches(&h.unranked(1, &u[0])).is_empty());
        h.now += Duration::from_secs(20);
        let mut s = searches(&h.unranked(2, &u[1]));
        s.sort_by_key(|r| r.2);
        assert_eq!(s, vec![(u[1].uid, "unranked", 0, true, false), (u[0].uid, "unranked", 20_000, true, false)]);
        // 3 closes the game after 5 s: given up.
        assert!(searches(&h.unranked(3, &u[2])).is_empty());
        h.now += Duration::from_secs(5);
        assert_eq!(
            searches(&h.input(Input::Disconnected { conn: 3 })),
            vec![(u[2].uid, "unranked", 5_000, false, false)]
        );
        // 4's Ranked search is replaced by a newer one: the older one ended unmatched. (Its wait is
        // read from the clock in `finish`, which this test's clock does not move.)
        assert!(searches(&h.ranked(4, &u[3])).is_empty());
        h.now += Duration::from_secs(3);
        let s: Vec<_> = searches(&h.ranked(5, &u[3])).into_iter().map(|(uid, m, _, ok, re)| (uid, m, ok, re)).collect();
        assert_eq!(s, vec![(u[3].uid, "ranked", false, false)]);
        // A 2v2 search that started again after its group broke up says so.
        h.twos(6, &u[4], "", json!({"requeue": true}));
        h.now += Duration::from_secs(1);
        assert_eq!(searches(&h.input(Input::Disconnected { conn: 6 })), vec![(u[4].uid, "twos", 1_000, false, true)]);
        // A Direct ticket waits for a friend, not a queue: no record.
        h.ticket(7, &u[4], "ZZ#9");
        assert!(searches(&h.input(Input::Disconnected { conn: 7 })).is_empty());
    }

    #[test]
    fn four_players_make_a_2v2_match_with_every_split() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(4);
        for (i, u) in us.iter().enumerate().take(3) {
            h.connect(i as ConnId + 1, 1);
            let out = h.twos(i as ConnId + 1, u, "", json!({}));
            assert!(matches(&out).is_empty());
        }
        assert_eq!(h.e.status(Utc::now()).queues.twos, 3);
        h.connect(4, 1);
        let out = h.twos(4, &us[3], "", json!({}));
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].mode, m[0].players.len(), m[0].pairs), (Mode::Twos, 4, [0, 0, 0, 0]));
        let r = resp(&out, 1);
        assert_eq!(r["players"].as_array().unwrap().len(), 4);
        let splits: Vec<Vec<u8>> = serde_json::from_value(r["splits"].clone()).unwrap();
        assert_eq!(splits.len(), 3, "four players who searched alone: every split");
        assert!(splits.iter().all(|s| s[0] == 0 && s.iter().filter(|t| **t == 0).count() == 2));
        // Unranked's rules and stages.
        assert_eq!(r["stages"], json!(h.e.cfg.rulesets.for_mode(Mode::Unranked).stages));
        assert_eq!(h.e.status(Utc::now()).queues.twos, 0);
    }

    #[test]
    fn a_party_searches_as_one_and_plays_on_one_team() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(4);
        let code = h.party(11, &us[0]);
        h.connect(12, 9);
        h.hello(12, &us[1], "3.4.0");
        h.room(12, json!({"type": "room-join", "code": code}));
        // The two others and one of the party: the party waits for its second player.
        for (conn, u, party) in [(1, &us[0], code.as_str()), (3, &us[2], ""), (4, &us[3], "")] {
            h.connect(conn, 1);
            assert!(matches(&h.twos(conn, u, party, json!({}))).is_empty());
        }
        h.connect(2, 1);
        let out = h.twos(2, &us[1], &code, json!({}));
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        let ports: Vec<Uuid> = m[0].players.clone();
        let pa = ports.iter().position(|u| *u == us[0].uid).unwrap();
        let pb = ports.iter().position(|u| *u == us[1].uid).unwrap();
        let pairs = m[0].pairs;
        assert!(pairs[pa] != 0 && pairs[pa] == pairs[pb]);
        assert_eq!(pairs.iter().filter(|p| **p == 0).count(), 2);
        let splits: Vec<Vec<u8>> = serde_json::from_value(resp(&out, 1)["splits"].clone()).unwrap();
        assert_eq!(splits.len(), 1, "a pair and two others: one split");
        assert_eq!(splits[0][pa], splits[0][pb]);
        // The party is in the match.
        assert_eq!(state_of(&out, 11)["status"], "in-game");
    }

    #[test]
    fn status_names_a_searching_partys_partner() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(2);
        let code = h.party(11, &us[0]);
        h.connect(12, 9);
        h.hello(12, &us[1], "3.4.0");
        h.room(12, json!({"type": "room-join", "code": code}));
        h.connect(1, 1);
        let wall = Utc::now();
        h.twos(1, &us[0], &code, json!({}));
        let s = h.e.status(wall);
        assert_eq!(s.searching.len(), 1);
        assert_eq!(
            (s.searching[0].uid.as_str(), s.searching[0].mode.as_str()),
            (us[0].uid.to_string().as_str(), "twos")
        );
        let partner = s.searching[0].partner.as_ref().expect("the party's other player");
        assert_eq!(
            (partner.uid.clone(), partner.display_name.clone()),
            (us[1].uid.to_string(), us[1].display_name.clone())
        );
        // The internal lists never reach a launcher as such: accounts drops them from /v1/rooms.
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["searching"][0]["partner"]["connectCode"], us[1].connect_code.clone().unwrap());
    }

    #[test]
    fn status_lists_searches_and_matches_for_the_queue_box() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AA#1", "a"), user("BB#1", "b"));
        h.chatter(1, &a);
        h.chatter(2, &b);
        h.connect(11, 11);
        h.connect(12, 12);
        let wall = Utc::now();
        h.unranked(11, &a);
        let s = h.e.status(wall);
        assert_eq!(s.searching.len(), 1);
        assert_eq!((s.searching[0].uid.clone(), s.searching[0].mode.as_str()), (a.uid.to_string(), "unranked"));
        assert!(s.searching[0].partner.is_none());
        let since = DateTime::parse_from_rfc3339(&s.searching[0].since).unwrap();
        assert!((since.with_timezone(&Utc) - wall).num_seconds().abs() < 60, "{since}");
        assert!(s.matched.is_empty());
        // Paired: no search, one match of the two at game 1, 0-0.
        assert!(!matches(&h.unranked(12, &b)).is_empty());
        let s = h.e.status(Utc::now());
        assert!(s.searching.is_empty());
        assert_eq!(s.matched.len(), 1);
        let m = &s.matched[0];
        assert_eq!((m.mode.as_str(), m.game, m.live_id.clone()), ("unranked", 1, None));
        let mut uids: Vec<String> = m.players.iter().map(|p| p.player.uid.clone()).collect();
        uids.sort();
        let mut want = vec![a.uid.to_string(), b.uid.to_string()];
        want.sort();
        assert_eq!(uids, want);
        assert!(m.players.iter().all(|p| p.wins == 0 && p.team.is_none() && p.pair == 0));
        assert!(m.players.iter().any(|p| p.player.display_name == a.display_name && p.player.connect_code == "AA#1"));
        // b plays on a real Wii: a's launcher shows it.
        assert!(m.players.iter().all(|p| !p.player.wii) && s.on_wii.is_empty());
        if let State::Online(o) = &mut h.e.conns.get_mut(&2).unwrap().state {
            o.client.platform = crate::versions::WII.into();
        }
        let on_wii = |p: &&QueueMatchPlayer| p.player.wii;
        let s = h.e.status(Utc::now());
        assert_eq!(s.matched[0].players.iter().filter(on_wii).map(|p| &p.player.uid).collect::<Vec<_>>(), [&b.uid.to_string()]);
        assert_eq!(s.on_wii, [b.uid.to_string()]);
        // b's game leaves the CSS: the match is over for the queue box.
        h.raw(2, json!({"type": "chat-leave", "group": h.e.chat.group_of(b.uid).unwrap()}).to_string().as_bytes());
        assert!(h.e.status(Utc::now()).matched.is_empty());
    }

    #[test]
    fn a_searching_partys_party_tickets_meet_beside_its_2v2_tickets() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(2);
        // Both games play the pair room (their hellos say so).
        h.connect(11, 9);
        let mut hello = json!({
            "type": "hello",
            "user": {"uid": us[0].uid.to_string(), "playKey": h.secret.derive(us[0].uid, us[0].play_key_version)},
            "appVersion": "3.4.0",
            "pairRoom": true,
        });
        h.raw(11, hello.to_string().as_bytes());
        let out = h.room(11, json!({"type": "room-create", "kind": "twos"}));
        let code = state_of(&out, 11)["code"].as_str().unwrap().to_string();
        h.connect(12, 9);
        hello["user"] =
            json!({"uid": us[1].uid.to_string(), "playKey": h.secret.derive(us[1].uid, us[1].play_key_version)});
        h.raw(12, hello.to_string().as_bytes());
        h.room(12, json!({"type": "room-join", "code": code}));
        h.connect(1, 1);
        h.connect(2, 1);
        h.twos(1, &us[0], &code, json!({}));
        let out = h.twos(2, &us[1], &code, json!({}));
        assert_eq!(state_of(&out, 11)["pairRoom"], true);
        // Each game's party ticket: a room game ticket (mode 3) naming the party.
        h.connect(21, 1);
        h.connect(22, 1);
        let t = h.ticket_json(&us[0], &code, 3);
        let out = h.raw(21, t.to_string().as_bytes());
        assert!(sent(&out, 21).iter().all(|m| m["type"] != "get-ticket-resp"), "waits for the partner's");
        let t = h.ticket_json(&us[1], &code, 3);
        let out = h.raw(22, t.to_string().as_bytes());
        assert!(matches(&out).is_empty(), "nothing recorded");
        let (a, b) = (resp(&out, 21), resp(&out, 22));
        assert_eq!(a["matchId"], b["matchId"]);
        assert!(a["matchId"].as_str().unwrap().starts_with("mode.pair-"));
        assert_eq!((a["isHost"].as_bool(), b["isHost"].as_bool()), (Some(true), Some(false)));
        // The 2v2 tickets still search: neither was replaced.
        assert!(sent(&out, 1).iter().chain(sent(&out, 2).iter()).all(|m| m["type"] != "get-ticket-resp"));
        assert_eq!(h.e.status(Utc::now()).queues.twos, 2);
        assert_eq!(state_of(&h.room(11, json!({"type": "room-back"})), 11)["status"], "searching");
    }

    #[test]
    fn a_partners_cancel_ends_the_partys_search() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(2);
        let code = h.party(11, &us[0]);
        h.connect(12, 9);
        h.hello(12, &us[1], "3.4.0");
        h.room(12, json!({"type": "room-join", "code": code}));
        h.connect(1, 1);
        h.connect(2, 1);
        h.twos(1, &us[0], &code, json!({}));
        h.twos(2, &us[1], &code, json!({}));
        let out = h.input(Input::Disconnected { conn: 1 });
        assert_eq!(resp(&out, 2)["error"], msg::partner("p0", "cancelled"));
        assert!(disconnected(&out, 2));
        assert_eq!(state_of(&out, 12)["status"], "waiting");
        // A ticket naming a party the player is not in.
        let other = h.users(3).pop().unwrap();
        h.connect(3, 1);
        let out = h.twos(3, &other, &code, json!({}));
        assert_eq!(sent(&out, 3)[0]["error"], msg::NOT_IN_PARTY);
    }

    #[test]
    fn a_search_after_a_broken_group_goes_first() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(2);
        h.connect(1, 1);
        h.connect(2, 1);
        h.twos(1, &us[0], "", json!({}));
        h.twos(2, &us[1], "", json!({"requeue": true}));
        assert_eq!(h.e.twos, vec![2, 1]);
    }

    #[test]
    fn players_who_could_not_connect_are_kept_apart_and_the_match_is_off() {
        let mut h = Harness::new(EngineConfig::default());
        let us = h.users(5);
        // Four online players matched.
        for (i, u) in us.iter().enumerate().take(4) {
            let (online, ticket) = (i as ConnId + 11, i as ConnId + 1);
            h.connect(online, 9);
            h.hello(online, u, "3.4.0");
            h.connect(ticket, 1);
        }
        let mut out = vec![];
        for (i, u) in us.iter().enumerate().take(4) {
            out = h.twos(i as ConnId + 1, u, "", json!({}));
        }
        let match_id = matches(&out)[0].match_id.clone();
        // p0 could not connect to p1: it searches again (8 s later), and the others are told the
        // match is off.
        h.advance(Duration::from_secs(8));
        h.connect(21, 1);
        let out = h.twos(21, &us[0], "", json!({"avoid": [us[1].uid.to_string()], "after": match_id}));
        for conn in [12, 13, 14] {
            assert_eq!(sent(&out, conn), vec![json!({"type": "twos-off", "matchId": match_id})], "{conn}");
        }
        assert!(sent(&out, 11).iter().all(|m| m["type"] != "twos-off"));
        // p1, p2, p3 search again too: p0 and p1 are not grouped, so the four wait for a fifth.
        for (conn, u) in [(22, &us[1]), (23, &us[2]), (24, &us[3])] {
            h.connect(conn, 1);
            assert!(matches(&h.twos(conn, u, "", json!({"requeue": true}))).is_empty());
        }
        h.connect(25, 1);
        let m = matches(&h.twos(25, &us[4], "", json!({})));
        assert_eq!(m.len(), 1);
        assert!(!(m[0].players.contains(&us[0].uid) && m[0].players.contains(&us[1].uid)));
        // The pair is kept apart for `twos_avoid`, then may meet again.
        h.advance(Duration::from_secs(601));
        assert!(h.e.twos_avoid.is_empty());
    }

    #[test]
    fn teams_are_balanced_and_an_uneven_group_waits_for_the_band() {
        let mut h = Harness::new(EngineConfig::default());
        let mut us = h.users(4);
        for (u, r) in us.iter_mut().zip([1800.0, 1800.0, 1000.0, 1000.0]) {
            u.twos_rating = r;
            h.add(u);
        }
        let mut out = vec![];
        for (i, u) in us.iter().enumerate() {
            h.connect(i as ConnId + 1, 1);
            out = h.twos(i as ConnId + 1, u, "", json!({}));
        }
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        let splits: Vec<Vec<u8>> = serde_json::from_value(resp(&out, 1)["splits"].clone()).unwrap();
        let rating = |uid: Uuid| us.iter().find(|u| u.uid == uid).unwrap().twos_rating;
        let team_avg = |split: &[u8], t: u8| {
            let r: Vec<f64> = (0..4).filter(|&i| split[i] == t).map(|i| rating(m[0].players[i])).collect();
            r.iter().sum::<f64>() / 2.0
        };
        // The first split pairs a 1800 with a 1000 on each team.
        assert_eq!(team_avg(&splits[0], 0), team_avg(&splits[0], 1));
        assert!(team_avg(&splits[2], 0) != team_avg(&splits[2], 1));

        // Three 2400s and a 1000 can't be split within the band (700 apart): they wait, until the
        // longest-waiting has waited 15 s and any gap is allowed (Unranked's 30 s does not apply).
        let mut h = Harness::new(EngineConfig::default());
        let mut us = h.users(4);
        for (u, r) in us.iter_mut().zip([2400.0, 2400.0, 2400.0, 1000.0]) {
            u.twos_rating = r;
            h.add(u);
        }
        for (i, u) in us.iter().enumerate() {
            h.connect(i as ConnId + 1, 1);
            assert!(matches(&h.twos(i as ConnId + 1, u, "", json!({}))).is_empty());
        }
        assert!(matches(&h.advance(Duration::from_secs(14))).is_empty());
        assert_eq!(matches(&h.advance(Duration::from_secs(1))).len(), 1);
    }

    #[test]
    fn the_2v2_splits_keep_pairs_together_most_even_first() {
        let all = twos_splits(&[1400.0, 1400.0, 1400.0, 1400.0], &[0, 1, 2, 3]);
        assert_eq!(all.iter().map(|s| s.0).collect::<Vec<_>>(), TWOS_SPLITS.to_vec());
        // Players 0 and 2 queued together: only the split with them on one team.
        let pair = twos_splits(&[1400.0, 1400.0, 1400.0, 1400.0], &[0, 1, 0, 3]);
        assert_eq!(pair.len(), 1);
        assert_eq!(pair[0].0, [0, 1, 0, 1]);
        assert_eq!(pair[0].1, common::twos::PAIR_BONUS);
        // Two pairs: the one split, even.
        let pairs = twos_splits(&[1500.0, 1300.0, 1400.0, 1400.0], &[0, 0, 1, 1]);
        assert_eq!(pairs.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(), vec![([0, 0, 1, 1], 0.0)]);
        // Most even first.
        let r = twos_splits(&[2000.0, 1000.0, 1900.0, 1100.0], &[0, 1, 2, 3]);
        assert_eq!(r[0].0, [0, 0, 1, 1]);
        assert!(r[0].1 <= r[1].1 && r[1].1 <= r[2].1);
    }

    // ---- Netcode: games that cannot play each other are never paired (bug report #406) ----

    /// A ticket of a game of release `version` that says its netcode (None: a build from before
    /// the field, whose release says it).
    fn netcode_ticket(
        h: &mut Harness,
        conn: ConnId,
        u: &MmUser,
        target: &str,
        mode: u8,
        version: &str,
        netcode: Option<u32>,
    ) -> Vec<Output> {
        let mut v = h.ticket_json(u, target, mode);
        v["appVersion"] = json!(version);
        if let Some(n) = netcode {
            v["netcode"] = json!(n);
        }
        h.raw(conn, v.to_string().as_bytes())
    }

    fn errors_sent(out: &[Output], conn: ConnId) -> Vec<String> {
        sent(out, conn).iter().filter_map(|m| m["error"].as_str().map(String::from)).collect()
    }

    #[test]
    fn queues_pair_only_games_of_the_same_netcode() {
        let mut h = Harness::new(default_rules());
        let u = h.users(3);
        for c in 1..=3 {
            h.connect(c, 41000 + c as u16);
        }
        // A 0.2.16 (netcode 1, from before the field) and today's (2) wait; a 0.2.17 that does
        // not say it (2: the first release of netcode 2, and the recomp of its core) is paired
        // with today's.
        assert!(matches(&netcode_ticket(&mut h, 1, &u[0], "", 1, "0.2.16", None)).is_empty());
        h.now += Duration::from_secs(1);
        assert!(matches(&netcode_ticket(&mut h, 2, &u[1], "", 1, "0.2.18", Some(2))).is_empty());
        assert_eq!(h.e.waiting_count(), 2);
        h.now += Duration::from_secs(1);
        let m = matches(&netcode_ticket(&mut h, 3, &u[2], "", 1, "0.2.17", None));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[2].uid));
        assert_eq!(h.e.waiting_count(), 1);
    }

    #[test]
    fn direct_tells_both_when_the_netcodes_differ() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        netcode_ticket(&mut h, 1, &a, "BB#22", 2, "0.2.16", None);
        let out = netcode_ticket(&mut h, 2, &b, "AAAA#1", 2, "0.2.18", Some(2));
        assert!(matches(&out).is_empty());
        assert_eq!(errors_sent(&out, 1), vec![msg::netcode_differs("BB#22", true)]);
        assert_eq!(errors_sent(&out, 2), vec![msg::netcode_differs("AAAA#1", false)]);
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn a_room_starts_only_with_games_of_the_same_netcode() {
        let mut h = Harness::new(EngineConfig { rulesets: Rulesets::load(None).unwrap(), ..Default::default() });
        let (a, b, c) = (user("AA#1", "alice"), user("BB#1", "bob"), user("CC#1", "carol"));
        for u in [&a, &b, &c] {
            h.add(u);
        }
        // alice and carol play today's netcode, bob a 0.2.16 (from before the field: 1).
        for (conn, u, version, netcode) in
            [(1, &a, "0.2.18", Some(2)), (2, &b, "0.2.16", None), (3, &c, "0.2.17", None)]
        {
            h.connect(conn, conn as u16);
            let mut v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": version,
            });
            if let Some(n) = netcode {
                v["netcode"] = json!(n);
            }
            h.raw(conn, v.to_string().as_bytes());
        }
        let started = |out: &[Output], conn| sent(out, conn).iter().any(|m| m["type"] == "room-start");
        let ready_error = |out: &[Output], conn| {
            sent(out, conn)
                .into_iter()
                .find(|m| m["type"] == "room-error" && m["op"] == "room-ready")
                .map(|m| m["error"].as_str().unwrap().to_string())
        };

        // bob's room: he readies alone; alice sits down and readies: no game, bob is not ready
        // any more and is told alice's game is newer.
        let out = h.room(2, json!({"type": "room-create"}));
        let code = state_of(&out, 2)["code"].as_str().unwrap().to_string();
        h.room(2, json!({"type": "room-ready", "ready": true}));
        h.room(1, json!({"type": "room-join", "code": code}));
        let out = h.room(1, json!({"type": "room-ready", "ready": true}));
        assert!(!started(&out, 1) && !started(&out, 2));
        assert_eq!(ready_error(&out, 2), Some(msg::netcode_differs("alice", true)));
        assert_eq!(ready_error(&out, 1), None);
        let slots = state_of(&out, 1)["slots"].clone();
        assert_eq!((&slots[0]["player"]["ready"], &slots[1]["player"]["ready"]), (&json!(false), &json!(true)));

        // bob's ready again is refused while alice plays.
        let out = h.room(2, json!({"type": "room-ready", "ready": true}));
        assert_eq!(ready_error(&out, 2), Some(msg::netcode_differs("alice", true)));
        assert!(!started(&out, 1) && !started(&out, 2));

        // carol (today's) joins; once bob sits out, the room's game starts without him.
        h.room(2, json!({"type": "room-slot", "slot": 3, "open": true}));
        h.room(3, json!({"type": "room-join", "code": code}));
        h.room(3, json!({"type": "room-ready", "ready": true}));
        let out = h.room(2, json!({"type": "room-sit-out", "slot": 1, "sitOut": true}));
        assert!(started(&out, 1) && started(&out, 3));
        assert!(!started(&out, 2));
    }

    /// 2026-12-23: vBrawl's new rules went live with the server, before any launcher that knows them, and every
    /// vBrawl game was refused ("Update to play with these rules."). A game with an older build plays without them.
    #[test]
    fn a_game_with_an_older_build_leaves_out_the_rules_it_does_not_know() {
        const VBRAWL: &str = "vBrawl:674a794ad300efdf60d8ee38928479a0";
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        let clauses = |rules: &serde_json::Value| (rules["icsFdClause"] == true, rules["ledgeGrabLimit"] == 30);
        // (each player's release, whether the game has the two rules; 0.1.0: a development build)
        let cases = [("0.2.64", "0.2.64", false), ("0.2.65", "0.2.64", false), ("0.2.65", "0.2.66", true), ("0.1.0", "0.1.0", true)];
        for (n, (one, two, known)) in cases.into_iter().enumerate() {
            let base = 10 * (n as ConnId + 1);
            h.now += Duration::from_secs(3600);
            for (c, u, version) in [(1, &u[0], one), (2, &u[1], two)] {
                h.connect(base + c, 41000 + c as u16);
                let mut v = h.ticket_json(u, "", 0);
                v["appVersion"] = json!(version);
                v["netcode"] = json!(2);
                v["game"] = json!(VBRAWL);
                let out = h.raw(base + c, v.to_string().as_bytes());
                if c == 2 {
                    assert_eq!(matches(&out).len(), 1, "{one} {two}");
                    for c in [1, 2] {
                        let resp = sent(&out, base + c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
                        assert_eq!(clauses(&resp["rules"]), (known, known), "{one} {two}");
                        assert_eq!(resp["rules"]["mkStageClause"], true);
                    }
                }
            }
        }

        // A room: each member's state has what their own game knows; the room's game what both do.
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        for (c, u, version) in [(1, &u[0], "0.2.65"), (2, &u[1], "0.2.64")] {
            h.connect(c, c as u16);
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                "appVersion": version, "netcode": 2, "game": VBRAWL,
            });
            h.raw(c, v.to_string().as_bytes());
        }
        let out = h.room(1, json!({"type": "room-create"}));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        let out = h.room(2, json!({"type": "room-join", "code": code}));
        assert_eq!(clauses(&state_of(&out, 1)["rules"]), (true, true));
        assert_eq!(clauses(&state_of(&out, 2)["rules"]), (false, false));
        h.room(1, json!({"type": "room-ready", "ready": true}));
        h.room(2, json!({"type": "room-ready", "ready": true}));
        h.connect(11, 41011);
        h.connect(12, 41012);
        h.ticket_of(11, &u[0], &code, 3, VBRAWL);
        let out = h.ticket_of(12, &u[1], &code, 3, VBRAWL);
        for c in [11, 12] {
            let resp = sent(&out, c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
            assert_eq!(clauses(&resp["rules"]), (false, false));
            assert_eq!(resp["rules"]["mkStageClause"], true);
        }
    }

    /// 2026-12-25: Meta Knight against Ice Climbers strikes as usual, only when every game knows it
    /// (each works out the steps itself).
    #[test]
    fn mk_against_ics_strikes_as_usual_when_every_build_knows_it() {
        const VBRAWL: &str = "vBrawl:674a794ad300efdf60d8ee38928479a0";
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        let yes = json!(true);
        let cases = [
            ("0.2.75", "0.2.75", Some(&yes)),
            ("0.2.75", "0.2.74", None),
            ("0.2.64", "0.2.75", None),
            ("0.1.0", "0.2.76", Some(&yes)),
        ];
        for (n, (one, two, known)) in cases.into_iter().enumerate() {
            let base = 10 * (n as ConnId + 1);
            h.now += Duration::from_secs(3600);
            for (c, u, version) in [(1, &u[0], one), (2, &u[1], two)] {
                h.connect(base + c, 41000 + c as u16);
                let mut v = h.ticket_json(u, "", 0);
                v["appVersion"] = json!(version);
                v["netcode"] = json!(2);
                v["game"] = json!(VBRAWL);
                let out = h.raw(base + c, v.to_string().as_bytes());
                if c == 2 {
                    for c in [1, 2] {
                        let resp = sent(&out, base + c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
                        assert_eq!(resp.get("mkIcsStrikes"), known, "{one} {two}");
                    }
                }
            }
        }

        // A room's game the same.
        for (n, (two, known)) in [("0.2.75", Some(&yes)), ("0.2.74", None)].into_iter().enumerate() {
            let mut h = Harness::new(default_rules());
            let u = h.users(2);
            for (c, u, version) in [(1, &u[0], "0.2.75"), (2, &u[1], two)] {
                h.connect(c, c as u16);
                let v = json!({
                    "type": "hello",
                    "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                    "appVersion": version, "netcode": 2, "game": VBRAWL,
                });
                h.raw(c, v.to_string().as_bytes());
            }
            let out = h.room(1, json!({"type": "room-create"}));
            let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
            h.room(2, json!({"type": "room-join", "code": code}));
            h.room(1, json!({"type": "room-ready", "ready": true}));
            h.room(2, json!({"type": "room-ready", "ready": true}));
            h.connect(11, 41011);
            h.connect(12, 41012);
            h.ticket_of(11, &u[0], &code, 3, VBRAWL);
            let out = h.ticket_of(12, &u[1], &code, 3, VBRAWL);
            for c in [11, 12] {
                let resp = sent(&out, c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
                assert_eq!(resp.get("mkIcsStrikes"), known, "room {n} {two}");
            }
        }
    }

    /// Brawl Minus (2026-12-25): Ranked's three bans and Lucario's 999% taunt off, in every mode and in rooms, only
    /// when every player's build knows them: each game works both out itself.
    #[test]
    fn minus_bans_three_and_stops_max_aura_when_every_build_can() {
        const MINUS: &str = "Minusery:79c664131758faa3c12f093162b6d4dd";
        let (three, yes) = (json!(3), json!(true));
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        let cases = [
            (0, "0.2.76", "0.2.76", MINUS, Some(&three), Some(&yes)),
            (0, "0.2.76", "0.2.75", MINUS, None, None),
            (0, "0.2.75", "0.2.76", MINUS, None, None),
            (0, "0.1.0", "0.2.76", MINUS, Some(&three), Some(&yes)),
            (1, "0.2.76", "0.2.76", MINUS, None, Some(&yes)),
            (2, "0.2.76", "0.2.76", MINUS, None, Some(&yes)),
            (2, "0.2.76", "0.2.75", MINUS, None, None),
            (0, "0.2.76", "0.2.76", COBALT, None, None),
        ];
        for (n, (mode, one, two, game, bans, off)) in cases.into_iter().enumerate() {
            let base = 10 * (n as ConnId + 1);
            h.now += Duration::from_secs(3600);
            for (c, u, other, version) in [(1, &u[0], &u[1], one), (2, &u[1], &u[0], two)] {
                h.connect(base + c, 41000 + c as u16);
                let code = if mode == 2 { other.connect_code.as_deref().unwrap() } else { "" };
                let mut v = h.ticket_json(u, code, mode);
                v["appVersion"] = json!(version);
                v["netcode"] = json!(2);
                v["game"] = json!(game);
                let out = h.raw(base + c, v.to_string().as_bytes());
                if c == 2 {
                    for c in [1, 2] {
                        let resp = sent(&out, base + c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
                        assert_eq!((resp.get("bans"), resp.get("noMaxAura")), (bans, off), "{mode} {one} {two} {game}");
                    }
                }
            }
        }

        // A room's game: the taunt whatever its ruleset; its bans are its ruleset's.
        for (two, off) in [("0.2.76", Some(&yes)), ("0.2.75", None)] {
            let mut h = Harness::new(default_rules());
            let u = h.users(2);
            for (c, u, version) in [(1, &u[0], "0.2.76"), (2, &u[1], two)] {
                h.connect(c, c as u16);
                let v = json!({
                    "type": "hello",
                    "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
                    "appVersion": version, "netcode": 2, "game": MINUS,
                });
                h.raw(c, v.to_string().as_bytes());
            }
            let out = h.room(1, json!({"type": "room-create"}));
            let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
            h.room(2, json!({"type": "room-join", "code": code}));
            h.room(1, json!({"type": "room-ready", "ready": true}));
            h.room(2, json!({"type": "room-ready", "ready": true}));
            h.connect(11, 41011);
            h.connect(12, 41012);
            h.ticket_of(11, &u[0], &code, 3, MINUS);
            let out = h.ticket_of(12, &u[1], &code, 3, MINUS);
            for c in [11, 12] {
                let resp = sent(&out, c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
                assert_eq!((resp.get("bans"), resp.get("noMaxAura")), (None, off), "room {two}");
                assert_eq!(resp["rules"]["ledgeGrabLimit"], 40);
            }
        }
    }

    /// Bug report #1049: a Ranked and 2v2 list with a frozen Pokémon Stadium 2 (Brawl Minus's until 2026-12-25) keeps
    /// it from transforming, only when every player's game code does; its Direct transforms.
    #[test]
    fn minus_ranked_and_2v2_freeze_stadium_2_when_every_build_can() {
        const MINUS: &str = "Minusery:79c664131758faa3c12f093162b6d4dd";
        let mut table: Value = serde_json::from_str(crate::games::DEFAULT_GAMES).unwrap();
        let minus = table["games"].as_array_mut().unwrap().iter_mut().find(|g| g["id"] == "minus-5.1.5").unwrap();
        for mode in ["ranked", "twos"] {
            minus["rulesets"][mode]["rules"]["hazardStages"] = json!([0x14]);
        }
        let games = Games::parse(&table.to_string()).unwrap();
        let mut h = Harness::new(EngineConfig { games: games.clone(), ..default_rules() });
        let u = h.users(2);
        let frozen = json!([0x14]);
        let cases = [
            (0, "0.2.75", "0.2.75", Some(&frozen)),
            (0, "0.2.75", "0.2.74", None),
            (0, "0.2.64", "0.2.75", None),
            (0, "0.1.0", "0.2.76", Some(&frozen)),
            (2, "0.2.75", "0.2.75", None),
        ];
        for (n, (mode, one, two, want)) in cases.into_iter().enumerate() {
            let base = 10 * (n as ConnId + 1);
            h.now += Duration::from_secs(3600);
            for (c, u, other, version) in [(1, &u[0], &u[1], one), (2, &u[1], &u[0], two)] {
                h.connect(base + c, 41000 + c as u16);
                let code = if mode == 2 { other.connect_code.as_deref().unwrap() } else { "" };
                let mut v = h.ticket_json(u, code, mode);
                v["appVersion"] = json!(version);
                v["netcode"] = json!(2);
                v["game"] = json!(MINUS);
                let out = h.raw(base + c, v.to_string().as_bytes());
                if c == 2 {
                    for c in [1, 2] {
                        let resp = sent(&out, base + c).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
                        assert_eq!(resp["rules"]["hazards"], true);
                        assert_eq!(resp["rules"].get("hazardStages"), want, "{mode} {one} {two}");
                    }
                }
            }
        }

        // 2v2 the same: all four players' game code.
        for (last, want) in [("0.2.75", Some(&frozen)), ("0.2.74", None)] {
            let mut h = Harness::new(EngineConfig { games: games.clone(), ..Default::default() });
            let us = h.users(4);
            let mut out = Vec::new();
            for (c, (u, version)) in (1..).zip(us.iter().zip(["0.2.75", "0.2.75", "0.2.75", last])) {
                h.connect(c, 1);
                let mut v = h.ticket_json(u, "", 5);
                v["appVersion"] = json!(version);
                v["netcode"] = json!(2);
                v["game"] = json!(MINUS);
                out = h.raw(c, v.to_string().as_bytes());
            }
            for c in 1..=4 {
                assert_eq!(resp(&out, c)["rules"].get("hazardStages"), want, "2v2 {last}");
            }
        }
    }

    // ---- The builds of the game (`crate::games`, docs/design/pplus-mods.md §3) ----

    const COBALT: &str = "Cobalt:ebd84436bb4cfa166beb80d998d6f602";
    const PEX: &str = "P+Ex:812d2df3a26681ce57c335c54e675a8a";
    const PPLUS: &str = "Project+:bc298983bc1e2e55afc2156e77069341";

    impl Harness {
        /// A ticket of `mode` from a Dolphin that runs the build `game` ("": none named).
        fn ticket_of(&mut self, conn: ConnId, u: &MmUser, target: &str, mode: u8, game: &str) -> Vec<Output> {
            let mut v = self.ticket_json(u, target, mode);
            if !game.is_empty() {
                v["game"] = json!(game);
            }
            self.raw(conn, v.to_string().as_bytes())
        }
        fn hello_of(&mut self, conn: ConnId, u: &MmUser, game: &str) -> Vec<Output> {
            let v = json!({
                "type": "hello",
                "user": {"uid": u.uid.to_string(), "playKey": self.secret.derive(u.uid, u.play_key_version)},
                "appVersion": "3.4.0",
                "game": game,
            });
            self.raw(conn, v.to_string().as_bytes())
        }
    }

    #[test]
    fn a_search_records_its_game_and_ladder() {
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        for c in 1..=2 {
            h.connect(c, 41000 + c as u16);
        }
        let record = |out: Vec<Output>| {
            out.into_iter()
                .find_map(|o| match o {
                    Output::QueueSearch(r) => Some((r.game, r.ladder)),
                    _ => None,
                })
                .expect("a search record")
        };
        // Cobalt's search: its build and its ladder (games.json's `ladder`: its first release's id).
        h.ticket_of(1, &u[0], "", 1, COBALT);
        assert_eq!(h.e.cfg.games.ladder("cobalt-1.35.2"), "cobalt-1.34");
        assert_eq!(
            record(h.input(Input::Disconnected { conn: 1 })),
            ("cobalt-1.35.2".to_string(), "cobalt-1.34".to_string())
        );
        // P+'s: both empty, as every row before the columns.
        h.ticket_of(2, &u[1], "", 1, PPLUS);
        assert_eq!(record(h.input(Input::Disconnected { conn: 2 })), (String::new(), String::new()));
    }

    #[test]
    fn unranked_pairs_only_within_one_build_of_the_game() {
        let mut h = Harness::new(default_rules());
        let u = h.users(6);
        for c in 1..=6 {
            h.connect(c, 41000 + c as u16);
        }
        // P+ (named or not), Cobalt and P+Ex wait side by side: nobody is paired across.
        assert!(matches(&h.ticket_of(1, &u[0], "", 1, "")).is_empty());
        assert!(matches(&h.ticket_of(2, &u[1], "", 1, COBALT)).is_empty());
        assert!(matches(&h.ticket_of(3, &u[2], "", 1, PEX)).is_empty());
        assert!(matches(&h.advance(Duration::from_secs(5))).is_empty());
        assert_eq!(h.e.waiting_count(), 3);
        // Each game's own counts for Home's chips (MmStatus::by_game), P+'s as `pplus`.
        let by = h.e.status(Utc::now()).by_game;
        let searching = |g: &str| by.get(g).map(|c| c.queues.unranked);
        assert_eq!((searching("pplus"), searching("cobalt-1.35.2"), searching("pex-1.8")), (Some(1), Some(1), Some(1)));
        // A second Cobalt player: Cobalt's match, with Cobalt's stages and rules.
        let out = h.ticket_of(4, &u[3], "", 1, COBALT);
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
        assert_eq!(m[0].game, "cobalt-1.35.2");
        let cobalt = json!([42, 25, 71, 73, 19, 21, 70, 24, 7, 23, 82, 35, 2, 12, 30, 76, 41, 37, 9, 33, 1, 46, 74, 31, 51, 22, 34, 79, 80]);
        assert_eq!(serde_json::to_value(&m[0].stages).unwrap(), cobalt);
        for g in [&sent(&out, 2)[0], &sent(&out, 4)[1]] {
            assert_eq!(g["type"], "get-ticket-resp");
            assert_eq!(g["stages"], cobalt);
            let rules: common::rules::MatchRules = serde_json::from_value(g["rules"].clone()).unwrap();
            // (auto L-cancel on: Cobalt's default, board card 2026-12-09)
            let hold = common::rules::Pause::Hold;
            assert_eq!(rules, common::rules::MatchRules { pause: hold, auto_l_cancel: true, ..Default::default() });
        }
        // P+ named by its key pairs with the P+ that named nothing (a build before the field);
        // P+Ex plays P+'s stage lists.
        let out = h.ticket_of(5, &u[4], "", 1, PPLUS);
        let m = matches(&out);
        assert_eq!(m.len(), 1);
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[4].uid));
        assert_eq!(m[0].game, "");
        assert_eq!(sent(&out, 1)[0]["stages"], json!([1, 2, 4, 5, 6, 9, 12, 13, 28, 31, 33, 35, 45, 46]));
        let out = h.ticket_of(6, &u[5], "", 1, PEX);
        let m = matches(&out);
        assert_eq!((m.len(), m[0].game.as_str()), (1, "pex-1.8"));
        assert_eq!(sent(&out, 3)[0]["stages"], json!([1, 2, 4, 5, 6, 9, 12, 13, 28, 31, 33, 35, 45, 46]));
        assert_eq!(h.e.waiting_count(), 0);
    }

    #[test]
    fn a_build_mm_does_not_know_and_a_mode_a_mod_does_not_play_are_refused() {
        // The table's `modes` are each game's switch (docs/design/every-game.md): P+Ex with Ranked and 2v2 off.
        let mut cfg = default_rules();
        let mut table: serde_json::Value = serde_json::from_str(crate::games::DEFAULT_GAMES).unwrap();
        for g in table["games"].as_array_mut().unwrap() {
            if g["id"] == "pex-1.8" {
                g["modes"] = json!(["direct", "unranked", "teams"]);
            }
        }
        cfg.games = crate::games::Games::parse(&table.to_string()).unwrap();
        let mut h = Harness::new(cfg);
        let u = h.users(2);
        for c in 1..=8 {
            h.connect(c, 41000 + c as u16);
        }
        // Another release of Cobalt, another mod, something that is no key at all.
        for (conn, game, error) in [
            (1, "Cobalt:00000000000000000000000000000000", "This version of Cobalt\ncan't play online here yet."),
            (2, "REX:812d2df3a26681ce57c335c54e675a8a", "This version of REX\ncan't play online here yet."),
            (3, "nonsense", "This version of nonsense\ncan't play online here yet."),
        ] {
            let out = h.ticket_of(conn, &u[0], "", 1, game);
            assert_eq!(sent(&out, conn)[0]["error"], error, "{game}");
            assert!(disconnected(&out, conn));
            let out = h.hello_of(conn + 3, &u[0], game);
            assert_eq!(sent(&out, conn + 3)[0]["error"], error, "{game}");
            assert!(disconnected(&out, conn + 3));
        }
        assert_eq!((h.e.waiting_count(), h.e.online_count()), (0, 0));
        // A mode a game's switch has off is refused.
        let out = h.ticket_of(7, &u[0], "", 0, PEX);
        assert_eq!(sent(&out, 7)[0]["error"], "Ranked isn't on Project+ Ex 1.8 yet.");
        let out = h.ticket_of(8, &u[1], "", 5, PEX);
        assert_eq!(sent(&out, 8)[0]["error"], "2v2 isn't on Project+ Ex 1.8 yet.");
        assert_eq!(h.e.waiting_count(), 0);
        // A `game` that is not a string reads as none: P+ (never a reason to refuse).
        h.connect(9, 41009);
        let mut v = h.ticket_json(&u[0], "", 1);
        v["game"] = json!({"id": 5});
        let out = h.raw(9, v.to_string().as_bytes());
        assert_eq!(sent(&out, 9), vec![json!({"type": "create-ticket-resp"})]);
    }

    #[test]
    fn a_games_table_published_while_mm_runs_plays_at_once() {
        // `pp-admin games publish` (crate::server reads it): a new release of Cobalt with its own keys, the one before
        // it retired. Tickets made after it take it; no restart.
        const NEW: &str = "Cobalt:11111111111111111111111111111111";
        let mut h = Harness::new(default_rules());
        let u = h.users(4);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        let out = h.ticket_of(1, &u[0], "", 1, NEW);
        assert_eq!(sent(&out, 1)[0]["error"], "This version of Cobalt\ncan't play online here yet.");

        let mut table: serde_json::Value = serde_json::from_str(crate::games::DEFAULT_GAMES).unwrap();
        table["version"] = json!(table["version"].as_u64().unwrap() + 1);
        let games = table["games"].as_array_mut().unwrap();
        let at = games.iter().position(|g| g["id"] == "cobalt-1.35.2").unwrap();
        let mut new = games[at].clone();
        games[at]["retired"] = json!(true);
        games[at]["catalogRelease"] = json!("1.35.2");
        new["id"] = json!("cobalt-1.36");
        new["name"] = json!("Cobalt 1.36");
        new["codes"] = json!(["11111111111111111111111111111111", "22222222222222222222222222222222"]);
        games.insert(at, new);
        let table = crate::games::Games::parse(&table.to_string()).unwrap();
        assert!(h.input(Input::GamesTable(Box::new(table))).is_empty());

        h.ticket_of(2, &u[0], "", 1, NEW);
        let out = h.ticket_of(3, &u[1], "", 1, NEW);
        let m = matches(&out);
        assert_eq!((m.len(), m[0].game.as_str()), (1, "cobalt-1.36"));
        // Ranked keeps Cobalt's ladder (the entry's).
        assert_eq!(h.e.cfg.games.ladder("cobalt-1.36"), "cobalt-1.34");
        // The release it retired no longer plays.
        let out = h.ticket_of(4, &u[2], "", 1, COBALT);
        assert_eq!(sent(&out, 4)[0]["error"], "This version of Cobalt\ncan't play online here yet.");
    }

    #[test]
    fn a_mods_ranked_pairs_and_ranks_by_its_own_rating() {
        let mut h = Harness::new(default_rules());
        // P+ ratings 1400 and 1900 (500 apart: never paired in P+'s Ranked), Cobalt ratings 1600
        // and 1650: paired in Cobalt's, each sent with their Cobalt rating and sets.
        let u = h.rated(&[1400.0, 1900.0]);
        let mut cob = u.clone();
        for (x, r) in cob.iter_mut().zip([1600.0, 1650.0]) {
            x.mod_ratings.0.insert("cobalt-1.34".into(), (r, 7));
            x.ranked_rank = Some(3);
            h.add(x);
        }
        // Cobalt's held rank, not P+'s: the first Emerald 2 (index 10) there, the second placing.
        cob[0].mod_ranks.0.insert("cobalt-1.34".into(), 10);
        h.add(&cob[0]);
        h.connect(1, 41001);
        h.connect(2, 41002);
        assert!(matches(&h.ticket_of(1, &cob[0], "", 0, COBALT)).is_empty());
        let out = h.ticket_of(2, &cob[1], "", 0, COBALT);
        let m = matches(&out);
        assert_eq!((m.len(), m[0].mode, m[0].game.as_str()), (1, Mode::Ranked, "cobalt-1.35.2"));
        let g = &sent(&out, 2)[1];
        assert_eq!(g["starters"], json!([25, 33, 1, 46, 74]));
        for p in g["players"].as_array().unwrap() {
            let want = if p["uid"] == cob[0].uid.to_string() { 1600.0 } else { 1650.0 };
            assert_eq!(p["rank"]["rating"].as_f64().unwrap(), want);
            assert_eq!(p["rank"]["updateCount"], 7);
            let index = if p["uid"] == cob[0].uid.to_string() { json!(10) } else { Value::Null };
            assert_eq!(p["rank"]["index"], index, "{p}");
        }
        // A P+ ticket of the same player is held to the P+ rating; a game not played yet to the
        // default.
        assert_eq!(cob[0].ranked_standing(""), (1400.0, 12));
        assert_eq!(cob[0].ranked_standing("rex-0.5"), (common::ranked::DEFAULT_RATING, 0));
    }

    #[test]
    fn direct_between_two_builds_tells_both() {
        let mut h = Harness::new(EngineConfig::default());
        let (a, b) = (user("AAAA#1", "alice"), user("BB#22", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 41001);
        h.connect(2, 41002);
        h.ticket_of(1, &a, "BB#22", 2, COBALT);
        let out = h.ticket_of(2, &b, "AAAA#1", 2, "");
        assert!(matches(&out).is_empty());
        assert_eq!(sent(&out, 1)[0]["error"], "BB#22 is playing\nProject+.");
        assert_eq!(sent(&out, 2).last().unwrap()["error"], "AAAA#1 is playing\nCobalt 1.35.2.");
        assert!(disconnected(&out, 1) && disconnected(&out, 2));
        // On one build they are matched, with that build's Direct rules.
        h.connect(3, 41003);
        h.connect(4, 41004);
        h.now += Duration::from_secs(5);
        h.ticket_of(3, &a, "BB#22", 2, COBALT);
        let out = h.ticket_of(4, &b, "AAAA#1", 2, COBALT);
        let m = matches(&out);
        assert_eq!((m.len(), m[0].game.as_str(), m[0].stages.len()), (1, "cobalt-1.35.2", 29));
        let rules: common::rules::MatchRules = serde_json::from_value(sent(&out, 3)[0]["rules"].clone()).unwrap();
        assert_eq!(rules, common::rules::MatchRules { auto_l_cancel: true, ..Default::default() });
    }

    #[test]
    fn a_builds_hello_resp_names_the_characters_it_does_not_play() {
        let mut h = Harness::new(EngineConfig { rulesets: Rulesets::load(None).unwrap(), ..Default::default() });
        let (a, b) = (user("AA#1", "alice"), user("BB#1", "bob"));
        h.add(&a);
        h.add(&b);
        h.connect(1, 1);
        h.connect(2, 2);
        // REX's Metal Mario and Cobalt's L-loads and hidden fighters (games.json `bannedCharacters`).
        let out = h.hello_of(1, &a, "rex_:747b3fc31200c2aea36293fa91b2c657");
        assert_eq!(sent(&out, 1)[0]["game"], json!("rex-0.5"));
        assert_eq!(sent(&out, 1)[0]["bannedCharacters"], json!([161]));
        let out = h.hello_of(2, &b, COBALT);
        let cobalt = json!([71, 73, 74, 75, 76, 84, 90, 92, 94, 95, 96, 97, 106, 113, 122, 123, 124]);
        assert_eq!(sent(&out, 2)[0]["bannedCharacters"], cobalt);
    }

    #[test]
    fn a_room_plays_its_creators_build_of_the_game() {
        let mut h = Harness::new(EngineConfig { rulesets: Rulesets::load(None).unwrap(), ..Default::default() });
        let (a, b, c) = (user("AA#1", "alice"), user("BB#1", "bob"), user("CC#1", "carol"));
        for u in [&a, &b, &c] {
            h.add(u);
        }
        h.connect(1, 1);
        h.connect(2, 2);
        h.connect(3, 3);
        // A Cobalt game is told where its stage select has room for the turn line; P+'s is not
        // told anything (its own place).
        let out = h.hello_of(1, &a, COBALT);
        // (Cobalt's own places on its screens, as numbers: games.json `layout`, with its auto
        // L-cancel, on, for its waiting room; and its id, which the game asks accounts for its
        // player's Cobalt rank by)
        let resp = sent(&out, 1)[0].clone();
        assert_eq!(
            (&resp["type"], &resp["gameAlive"], &resp["game"]),
            (&json!("hello-resp"), &json!(true), &json!("cobalt-1.35.2"))
        );
        let mut want = h.e.cfg.games.get("cobalt-1.35.2").layout.clone().unwrap();
        assert!(want.sss_line.is_some() && want.auto_l_cancel.is_none(), "{want:?}");
        want.auto_l_cancel = Some([1.0]);
        assert_eq!(serde_json::from_value::<common::rooms::Layout>(resp["layout"].clone()).unwrap(), want);
        let out = h.hello_of(2, &b, "");
        assert_eq!(sent(&out, 2)[0], json!({"type": "hello-resp", "gameAlive": true}));
        h.hello_of(3, &c, COBALT);
        // The game's own Create Room asks for the account's remembered ruleset: looked up for a
        // Cobalt room as one of Cobalt's (rooms.rs: a_room_plays_rulesets_of_its_own_build).
        let out = h.room(1, json!({"type": "room-create", "remembered": true}));
        let asked = out.iter().find_map(|o| match o {
            Output::FetchRuleset(f) => Some(f.game.clone()),
            _ => None,
        });
        assert_eq!(asked.as_deref(), Some("cobalt-1.35.2"));
        let code = state_of(&out, 1)["code"].as_str().unwrap().to_string();
        // Its default ruleset is Cobalt's: five starters struck 1-2-1, their partners and the
        // counterpicks after game 1.
        let listed = h.e.status(Utc::now()).rooms;
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].game.as_deref(), listed[0].game_name.as_deref()), (Some("cobalt-1.35.2"), Some("Cobalt 1.35.2")));
        // A P+ game can't join; a Cobalt game can.
        let out = h.room(2, json!({"type": "room-join", "code": code}));
        assert_eq!(sent(&out, 2).last().unwrap()["error"], msg::ROOM_OTHER_GAME);
        let out = h.room(3, json!({"type": "room-join", "code": code}));
        assert_eq!(state_of(&out, 1)["slots"][1]["player"]["connectCode"], "CC#1");
        // A P+ room shows no game, and a Cobalt game can't join it.
        let out = h.room(2, json!({"type": "room-create"}));
        let pplus = state_of(&out, 2)["code"].as_str().unwrap().to_string();
        let listed = h.e.status(Utc::now()).rooms;
        let entry = listed.iter().find(|r| r.code == pplus).unwrap();
        assert_eq!((entry.game.as_deref(), entry.game_name.as_deref()), (None, None));
        assert!(serde_json::to_value(entry).unwrap().get("game").is_none());
        // The game: Cobalt's casual stages, its Direct rules; a ticket from a P+ game is refused.
        h.room(1, json!({"type": "room-ready", "ready": true}));
        let out = h.room(3, json!({"type": "room-ready", "ready": true, "character": 3, "costume": 1}));
        assert!(sent(&out, 1).iter().any(|m| m["type"] == "room-start"));
        h.connect(11, 41011);
        h.connect(12, 41012);
        h.connect(13, 41013);
        let out = h.ticket_of(13, &a, &code, 3, "");
        assert_eq!(sent(&out, 13)[0]["error"], msg::ROOM_OTHER_GAME);
        h.ticket_of(11, &a, &code, 3, COBALT);
        let out = h.ticket_of(12, &c, &code, 3, COBALT);
        let resp = sent(&out, 11).into_iter().find(|m| m["type"] == "get-ticket-resp").unwrap();
        assert_eq!(resp["stages"], json!([42, 25, 71, 73, 19, 21, 70, 24, 7, 23, 82, 35, 2, 12, 30, 76, 41, 37, 9, 33, 1, 46, 74, 31, 51, 22, 34, 79, 80]));
        let direct = common::rules::MatchRules { auto_l_cancel: true, ..Default::default() };
        assert_eq!(resp["rules"], serde_json::to_value(direct).unwrap());
        let rec = matches(&out);
        assert_eq!((rec.len(), rec[0].game.as_str(), rec[0].mode), (1, "cobalt-1.35.2", Mode::Teams));
    }

    /// A search of several games (`docs/design/game-switch.md` §4.2): `games` are the other games it plays.
    fn search_of(h: &mut Harness, conn: ConnId, u: &MmUser, mode: u8, game: &str, games: &[&str]) -> Vec<Output> {
        let mut v = h.ticket_json(u, "", mode);
        v["game"] = json!(game);
        v["search"]["games"] = json!(games);
        h.raw(conn, v.to_string().as_bytes())
    }

    /// The `play-in` a ticket ended with, if it did.
    fn play_in(out: &[Output], conn: ConnId) -> Option<Value> {
        sent(out, conn).into_iter().find_map(|m| m.get("playIn").cloned())
    }

    /// A search of several games is in each one's counts, not only the game it runs (bug report #1177); it is one
    /// player in the queue's total, and once matched only in the game played.
    #[test]
    fn a_search_of_several_games_counts_in_each_of_them() {
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        h.connect(1, 41001);
        h.connect(2, 41002);
        assert!(matches(&search_of(&mut h, 1, &u[0], 1, COBALT, &[PPLUS, PEX])).is_empty());
        let s = h.e.status(Utc::now());
        let searching: Vec<_> = s.by_game.iter().map(|(g, c)| (g.as_str(), c.queues.unranked)).collect();
        assert_eq!(searching, [("cobalt-1.35.2", 1), ("pex-1.8", 1), ("pplus", 1)]);
        assert_eq!(s.queues.unranked, 1);
        assert_eq!(matches(&h.ticket_of(2, &u[1], "", 1, COBALT)).len(), 1);
        let s = h.e.status(Utc::now());
        assert!(s.by_game.values().all(|c| c.queues.unranked == 0), "{:?}", s.by_game);
    }

    /// Two searches that both run a game they play meet there as any two of the queue (no switch).
    #[test]
    fn a_search_of_several_games_plays_the_game_both_run() {
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        h.connect(1, 41001);
        h.connect(2, 41002);
        assert!(matches(&search_of(&mut h, 1, &u[0], 1, COBALT, &[PPLUS])).is_empty());
        let out = search_of(&mut h, 2, &u[1], 1, COBALT, &[PEX]);
        let m = matches(&out);
        assert_eq!((m.len(), m[0].game.as_str()), (1, "cobalt-1.35.2"));
        assert!(play_in(&out, 1).is_none() && play_in(&out, 2).is_none());
        assert!(h.e.reserved.is_empty());
    }

    /// `u`'s running game: an online connection on `conn` whose `hello` says it sends `game-alive`.
    fn running_game(h: &mut Harness, conn: ConnId, u: &MmUser) {
        h.connect(conn, 40000 + conn as u16);
        let v = json!({
            "type": "hello",
            "user": {"uid": u.uid.to_string(), "playKey": h.secret.derive(u.uid, u.play_key_version)},
            "appVersion": "3.4.0",
            "gameAlive": true,
        });
        h.raw(conn, v.to_string().as_bytes());
    }

    /// The game on `conn` runs (`game-alive`).
    fn game_alive(h: &mut Harness, conn: ConnId) {
        h.raw(conn, json!({"type": "game-alive"}).to_string().as_bytes());
    }

    /// u0 searches Cobalt alone; u1 trains in P+ (its game running on connection 10) and searches P+ and Cobalt:
    /// paired in Cobalt, u1 switches. Connections 3 and up are free.
    fn switch_to_cobalt(h: &mut Harness, u: &[MmUser]) {
        for c in 1..=6 {
            h.connect(c, 41000 + c as u16);
        }
        running_game(h, 10, &u[1]);
        assert!(matches(&h.ticket_of(1, &u[0], "", 1, COBALT)).is_empty());
        let out = search_of(h, 2, &u[1], 1, PPLUS, &[COBALT]);
        assert_eq!(play_in(&out, 2).unwrap()["game"], COBALT);
    }

    /// Found in the game one of them runs: the other's ticket ends with `play-in` (that game's key as it named it,
    /// its name, the opponent), the one who runs it keeps waiting, held for the other, who then searches there.
    #[test]
    fn a_search_of_several_games_found_in_another_game_switches_and_is_held() {
        let mut h = Harness::new(default_rules());
        let u = h.users(3);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        // u1's game runs (it is on its way to Cobalt while it switches).
        running_game(&mut h, 10, &u[1]);
        // u0 trains in Cobalt and searches Cobalt alone; u1 trains in P+ and searches P+ and Cobalt.
        assert!(matches(&h.ticket_of(1, &u[0], "", 1, COBALT)).is_empty());
        let out = search_of(&mut h, 2, &u[1], 1, PPLUS, &[COBALT]);
        assert!(matches(&out).is_empty());
        let p = play_in(&out, 2).expect("u1 is told to play in Cobalt");
        assert_eq!(p, json!({"game": COBALT, "name": "Cobalt 1.35.2", "opponentName": u[0].display_name,
                             "opponentCode": u[0].connect_code}));
        assert!(disconnected(&out, 2));
        assert!(!disconnected(&out, 1), "u0 runs Cobalt: it keeps waiting");
        assert_eq!(h.e.reserved.get(&u[0].uid).map(|r| (r.partner, r.game.as_str())), Some((u[1].uid, "cobalt-1.35.2")));
        // Not a search given up: no `queue_searches` record for u1's ticket.
        assert!(!out.iter().any(|o| matches!(o, Output::QueueSearch(r) if r.uid == u[1].uid)));
        // A third Cobalt player does not take u0 meanwhile.
        assert!(matches(&h.ticket_of(3, &u[2], "", 1, COBALT)).is_empty());
        // u1's game switched to Cobalt and searches there: the held pair is made.
        let out = h.ticket_of(4, &u[1], "", 1, COBALT);
        let m = matches(&out);
        assert_eq!((m.len(), m[0].game.as_str()), (1, "cobalt-1.35.2"));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
        assert!(h.e.reserved.is_empty());
    }

    /// Two who just played each other, paired in another game once both had waited the rematch hold: the one who
    /// switched searches on from when its search started, so the pair is made at its ticket in that game, not
    /// after a second rematch hold.
    #[test]
    fn a_rematch_found_in_another_game_is_made_after_the_switch() {
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        h.connect(1, 41001);
        h.connect(2, 41002);
        assert!(matches(&h.ticket_of(1, &u[0], "", 1, COBALT)).is_empty());
        assert_eq!(matches(&h.ticket_of(2, &u[1], "", 1, COBALT)).len(), 1);
        h.now += Duration::from_secs(300);
        h.advance(Duration::ZERO);
        h.connect(3, 41003);
        h.connect(4, 41004);
        // u1 trains in P+ and searches P+ and Cobalt; u0 searches Cobalt alone.
        assert!(matches(&search_of(&mut h, 3, &u[1], 1, PPLUS, &[COBALT])).is_empty());
        assert!(matches(&h.ticket_of(4, &u[0], "", 1, COBALT)).is_empty());
        let out = h.advance(Duration::from_secs(59));
        assert!(play_in(&out, 3).is_none(), "the rematch hold first");
        let out = h.advance(Duration::from_secs(1));
        assert_eq!(play_in(&out, 3).unwrap()["game"], COBALT);
        // u1's game switches to Cobalt and searches there 10 s later: the pair is made at once.
        h.now += Duration::from_secs(10);
        h.connect(5, 41005);
        let m = matches(&h.ticket_of(5, &u[1], "", 1, COBALT));
        assert_eq!((m.len(), m[0].game.as_str()), (1, "cobalt-1.35.2"));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    /// A partner whose game closes while it switches holds nobody up: the held player is free at once.
    #[test]
    fn a_held_player_is_free_when_the_partners_game_closes() {
        let mut h = Harness::new(default_rules());
        let u = h.users(3);
        switch_to_cobalt(&mut h, &u);
        h.advance(Duration::from_secs(1));
        assert!(matches(&h.ticket_of(3, &u[2], "", 1, COBALT)).is_empty(), "u1 is on its way");
        h.input(Input::Disconnected { conn: 10 });
        let m = matches(&h.advance(Duration::from_millis(100)));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    /// A partner whose game stops running without a word (no `game-alive`, its connection still up) holds the
    /// other for at most HOLD_ALIVE after its last one.
    #[test]
    fn a_held_player_is_free_when_the_partners_game_stops_running() {
        let mut h = Harness::new(default_rules());
        let u = h.users(3);
        switch_to_cobalt(&mut h, &u);
        assert!(matches(&h.ticket_of(3, &u[2], "", 1, COBALT)).is_empty());
        game_alive(&mut h, 10);
        assert!(matches(&h.advance(HOLD_ALIVE - Duration::from_millis(100))).is_empty());
        let m = matches(&h.advance(Duration::from_millis(100)));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
    }

    /// A partner whose game runs but does not search holds the other for at most HOLD_ARRIVAL; when it does
    /// search, it pairs with whoever is there.
    #[test]
    fn a_held_player_waits_for_a_running_partner_only_until_it_should_have_searched() {
        let mut h = Harness::new(default_rules());
        let u = h.users(4);
        switch_to_cobalt(&mut h, &u);
        assert!(matches(&h.ticket_of(3, &u[2], "", 1, COBALT)).is_empty());
        let mut seen = Vec::new();
        for _ in 0..9 {
            game_alive(&mut h, 10);
            seen.extend(matches(&h.advance(Duration::from_secs(2))));
        }
        assert!(seen.is_empty(), "18 s: u1 is still on its way");
        game_alive(&mut h, 10);
        let m = matches(&h.advance(Duration::from_secs(2)));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[2].uid));
        // u1 searches at last: with anyone.
        h.connect(7, 41007);
        h.connect(8, 41008);
        assert!(matches(&h.ticket_of(7, &u[3], "", 1, COBALT)).is_empty());
        let m = matches(&h.ticket_of(8, &u[1], "", 1, COBALT));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[3].uid));
    }

    /// A partner that searched and stopped (cancelled) holds nobody up, though its game still runs.
    #[test]
    fn a_held_player_is_free_when_the_partner_cancels_its_search() {
        let mut h = Harness::new(default_rules());
        let u = h.users(3);
        switch_to_cobalt(&mut h, &u);
        // u0 (the one who stayed) leaves; u1 arrives to nobody, and a stranger is paired with it.
        h.input(Input::Disconnected { conn: 1 });
        assert!(matches(&h.ticket_of(3, &u[1], "", 1, COBALT)).is_empty());
        let m = matches(&h.ticket_of(4, &u[2], "", 1, COBALT));
        assert_eq!(pair_of(&m[0]), pair_key(u[1].uid, u[2].uid));
    }

    /// The one who stayed cancels and searches again while the other is on its way: held again, the stranger who
    /// came meanwhile does not take it, and the pair is made when the other arrives.
    #[test]
    fn a_held_player_searching_again_is_held_again() {
        let mut h = Harness::new(default_rules());
        let u = h.users(3);
        switch_to_cobalt(&mut h, &u);
        h.input(Input::Disconnected { conn: 1 });
        assert!(matches(&h.ticket_of(3, &u[2], "", 1, COBALT)).is_empty());
        assert!(matches(&h.ticket_of(4, &u[0], "", 1, COBALT)).is_empty(), "u1 is on its way");
        let m = matches(&h.ticket_of(5, &u[1], "", 1, COBALT));
        assert_eq!(pair_of(&m[0]), pair_key(u[0].uid, u[1].uid));
    }

    /// Neither runs the game they meet in: both tickets end with `play-in`, each naming the key it sent.
    #[test]
    fn a_search_of_several_games_where_neither_runs_the_game_switches_both() {
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        for c in 1..=4 {
            h.connect(c, 41000 + c as u16);
        }
        const COBALT_OTHER_BOOT: &str = "Cobalt:87845816f72b1a5c3dd1c9f816c3bcff";
        assert!(matches(&search_of(&mut h, 1, &u[0], 1, PPLUS, &[COBALT])).is_empty());
        let out = search_of(&mut h, 2, &u[1], 1, PEX, &[COBALT_OTHER_BOOT]);
        assert_eq!(play_in(&out, 1).unwrap()["game"], COBALT);
        assert_eq!(play_in(&out, 2).unwrap()["game"], COBALT_OTHER_BOOT);
        assert!(disconnected(&out, 1) && disconnected(&out, 2));
        assert!(matches(&h.ticket_of(3, &u[1], "", 1, COBALT_OTHER_BOOT)).is_empty());
        let m = matches(&h.ticket_of(4, &u[0], "", 1, COBALT));
        assert_eq!((m.len(), m[0].game.as_str()), (1, "cobalt-1.35.2"));
    }

    /// The older search's own game first, then the other's own game, then the older's list.
    #[test]
    fn a_search_of_several_games_prefers_the_games_they_run() {
        let mut h = Harness::new(default_rules());
        let u = h.users(2);
        h.connect(1, 41001);
        h.connect(2, 41002);
        // Both play P+ and Cobalt; u0 (older) runs P+: P+ it is, so only u1 switches.
        assert!(matches(&search_of(&mut h, 1, &u[0], 1, PPLUS, &[COBALT])).is_empty());
        let out = search_of(&mut h, 2, &u[1], 1, COBALT, &[PPLUS]);
        assert_eq!(play_in(&out, 2).unwrap()["game"], PPLUS);
        assert!(play_in(&out, 1).is_none());
        assert_eq!(h.e.reserved.get(&u[0].uid).map(|r| r.game.clone()), Some(String::new()));
    }

    /// Ranked compares the ratings of the game the pair would play: 500 apart in P+, 50 in Cobalt.
    #[test]
    fn a_ranked_search_of_several_games_pairs_by_the_ratings_of_the_game_it_plays() {
        let mut h = Harness::new(default_rules());
        let mut u = h.rated(&[1400.0, 1900.0]);
        for (x, r) in u.iter_mut().zip([1600.0, 1650.0]) {
            x.mod_ratings.0.insert("cobalt-1.34".into(), (r, 7));
            h.add(x);
        }
        h.connect(1, 41001);
        h.connect(2, 41002);
        assert!(matches(&search_of(&mut h, 1, &u[0], 0, PPLUS, &[COBALT])).is_empty());
        let out = h.ticket_of(2, &u[1], "", 0, COBALT);
        assert_eq!(play_in(&out, 1).unwrap()["game"], COBALT);
        assert_eq!(h.e.reserved.get(&u[1].uid).map(|r| r.partner), Some(u[0].uid));
    }

    /// Games in the list that mm does not know, that do not play the mode, or that are the ticket's own are left
    /// out (the search goes on with the rest), never a reason to refuse it.
    #[test]
    fn a_search_of_several_games_leaves_out_games_it_cannot_play() {
        let mut h = Harness::new(default_rules());
        let u = h.users(1);
        h.connect(1, 41001);
        // P+Ex has no Ranked; the unknown key and P+ itself are left out: u0 searches P+ alone.
        let out = search_of(&mut h, 1, &u[0], 0, PPLUS, &["nonsense", PEX, PPLUS]);
        assert_eq!(sent(&out, 1), vec![json!({"type": "create-ticket-resp"})]);
        let w = h.e.conns.values().find_map(|c| match &c.state {
            State::Waiting(w) if w.user.uid == u[0].uid => Some(w.also.clone()),
            _ => None,
        });
        assert_eq!(w, Some(vec![]));
    }
}
