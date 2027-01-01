//! Brawl Mods rooms (`common::mods`, `docs/design/brawl-mods.md` §5): in memory, like P+ rooms
//! (`rooms.rs`), with no rules or sets. A lobby (`docs/design/room-lobby.md`) waits for its host's
//! start; any other room's game runs from its creation. A room is its build (every member has the same),
//! up to four members in slots, and each member's public P2P endpoint, which its session reports
//! with a probe from its own UDP socket (`mods-endpoint`, on a connection of its own) carrying the
//! token only that member got in `mods-state`. Every member gets the room's state after every
//! change; their Dolphins connect to each other from the endpoints in it.
//!
//! A restart of mm (every deploy) drops every member's online connection. As with P+ rooms (bug
//! report #178), the rooms are saved when mm is stopped ([`ModRoomBook::save`]) and put back by
//! the next mm ([`ModRoomBook::restore`]): each member keeps their slot for
//! [`ModRoomsConfig::restore_grace`] and gets it back when their game joins the room again, as it
//! does by itself after a dropped connection. Before, the room was gone and every member's game
//! opened a new room of its own, so a room of three became three rooms of one while the game went
//! on between them, each with a new, empty chat (bug report #199). The saved form is the serde
//! form of [`Room`]: a field added to it (or to [`Member`]) needs a `#[serde(default)]` for the
//! rooms an older mm saved.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use common::mods::{
    self, Build, Controller, Endpoint, ModsPlayer, ModsRequest, ModsSlot, ModsStart, ModsState, PublicModRoom,
};
use common::ratelimit::{RateLimiter, Window};
use common::rooms::{ModRoomMember, RoomError};
use rand::Rng;
use uuid::Uuid;

use crate::engine::{ConnId, Output};
use crate::rooms::MemberInfo;

pub const NOT_FOUND: &str = "Room not found.";
/// `mods-create` for a tournament's set whose room one of its players already opened.
pub const SET_ROOM_OPEN: &str = "This set's room is open. Join it.";
/// `mods-create` for a tournament's set with other codes than the event's.
pub const SET_CODES: &str = "Use the tournament's codes.";
pub const ROOM_FULL: &str = "This room is full.";
pub const NOT_HOST: &str = "Only the host can do that.";
pub const NOT_IN_ROOM: &str = "You are not in a room.";
pub const KICKED: &str = "You were removed from this room.";
pub const SLOT_EMPTY: &str = "Nobody is in that slot.";
pub const SLOT_CLOSED: &str = "That slot is closed.";
pub const OWN_SLOT: &str = "You cannot do that to your own slot.";
pub const TOO_MANY: &str = "Too many requests. Wait a moment.";
pub const REMOVED: &str = "Removed from the room.";
pub const STARTED: &str = "The game has already started.";
pub const NO_STARTERS: &str = "Nobody in the room can start the game.";


#[derive(Debug, Clone)]
pub struct ModRoomsConfig {
    /// How long a kicked player cannot join the same room again.
    pub kick_ban: Duration,
    pub create_windows: Vec<Window>,
    pub join_windows: Vec<Window>,
    pub request_windows: Vec<Window>,
    /// How long a member of a room put back after a restart keeps their slot for their game to
    /// join again ([`ModRoomBook::restore`]).
    pub restore_grace: Duration,
}

impl Default for ModRoomsConfig {
    fn default() -> Self {
        let minute = Duration::from_secs(60);
        ModRoomsConfig {
            kick_ban: Duration::from_secs(600),
            create_windows: vec![Window::new(5, minute), Window::new(30, Duration::from_secs(3600))],
            join_windows: vec![Window::new(20, minute)],
            request_windows: vec![Window::new(40, Duration::from_secs(10))],
            restore_grace: Duration::from_secs(60),
        }
    }
}

fn endpoint_of(a: SocketAddr) -> Endpoint {
    Endpoint { host: a.ip().to_canonical().to_string(), port: a.port() }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Member {
    conn: ConnId,
    info: MemberInfo,
    controller: Controller,
    endpoint: Option<SocketAddr>,
    lan: Option<SocketAddr>,
    /// Where its session's IPv6 probe came from (`common::probe6`, sent with its token).
    #[serde(default)]
    endpoint6: Option<SocketAddr>,
    /// Not saved: a member put back gets a new one when their game joins again.
    #[serde(skip)]
    token: String,
    joined: u64,
    /// In a lobby before its start: boots with the others at the start (its join said it can).
    #[serde(default)]
    starter: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Room {
    code: String,
    /// Rooms created before this one since mm started, plus one: the `n` of its chat group
    /// (`mods-<CODE>-<n>`), so a new room that reuses a code gets a group of its own.
    serial: u64,
    build: Build,
    /// The name its host gave it (`users.mods_room_name`), as P+ rooms' (`rooms.rs`).
    name: Option<String>,
    public: bool,
    /// Index of the host's slot.
    host: usize,
    slots: [Option<Member>; mods::MAX_PLAYERS],
    open: [bool; mods::MAX_PLAYERS],
    /// A tournament set's room (`docs/design/tournaments.md` §19): the set's key. Private; only
    /// the set's players and the tournament's staff join it; its slots are not its host's to
    /// change. Gone when the set is over: the room is an ordinary private room from then on.
    #[serde(default)]
    tournament: Option<String>,
    /// The set this room was for, once that set is over: staff may open the set again, and the
    /// room is the set's again while one of its players is still in it. Players who are both still in
    /// it and meet again in the event (a grand final's reset) play that set in it too.
    #[serde(default)]
    former: Option<String>,
    /// Made as a lobby: its game waits for the host's start.
    #[serde(default)]
    lobby: bool,
    /// Its game runs (a lobby's from its start; any other room's from its creation).
    #[serde(default = "yes")]
    started: bool,
    /// A lobby's start: the slots of its players who booted together.
    #[serde(default)]
    start: Option<ModsStart>,
}

impl Room {
    fn slot_of(&self, conn: ConnId) -> Option<usize> {
        self.slots.iter().position(|m| m.as_ref().is_some_and(|m| m.conn == conn))
    }

    fn members(&self) -> impl Iterator<Item = (usize, &Member)> {
        self.slots.iter().enumerate().filter_map(|(i, m)| m.as_ref().map(|m| (i, m)))
    }

    fn free_slot(&self) -> Option<usize> {
        (0..mods::MAX_PLAYERS).find(|&i| self.open[i] && self.slots[i].is_none())
    }

    fn state_for(&self, slot: usize) -> Option<ModsState> {
        let me = self.slots[slot].as_ref()?;
        Some(ModsState {
            kind: mods::MODS_STATE.into(),
            code: self.code.clone(),
            public: self.public,
            build: self.build.clone(),
            host: self.host as u8 + 1,
            you: slot as u8 + 1,
            token: me.token.clone(),
            slots: (0..mods::MAX_PLAYERS)
                .map(|i| ModsSlot {
                    slot: i as u8 + 1,
                    open: self.open[i],
                    player: self.slots[i].as_ref().map(|m| ModsPlayer {
                        display_name: m.info.display_name.clone(),
                        connect_code: m.info.connect_code.clone(),
                        controller: m.controller,
                        endpoint: m.endpoint.map(endpoint_of),
                        lan: m.lan.map(endpoint_of),
                        endpoint6: m.endpoint6.map(endpoint_of),
                        starter: !self.started && m.starter,
                    }),
                })
                .collect(),
            lobby: self.lobby,
            started: self.started,
            start: self.start.clone(),
        })
    }

    fn listed(&self) -> PublicModRoom {
        PublicModRoom {
            code: self.code.clone(),
            build: self.build.clone(),
            host_name: self.slots[self.host].as_ref().map(|m| m.info.display_name.clone()).unwrap_or_default(),
            host_uid: self.slots[self.host].as_ref().map(|m| m.info.uid.to_string()).unwrap_or_default(),
            host_country: None,
            host_badges: Vec::new(),
            players: self.members().count() as u8,
            open: self.open.iter().filter(|&&o| o).count() as u8,
            player_names: self.members().map(|(_, m)| m.info.display_name.clone()).collect(),
            name: self.name.clone(),
            started: self.started,
        }
    }
}

pub struct ModRoomBook {
    /// The rooms tournaments' sets may be played in, by their key ([`Self::reconcile_tournaments`]).
    reserved: HashMap<String, common::rooms::TournamentModRoomSpec>,
    cfg: ModRoomsConfig,
    rooms: HashMap<String, Room>,
    member_of: HashMap<ConnId, String>,
    /// Endpoint token → (room code, member's connection).
    tokens: HashMap<String, (String, ConnId)>,
    /// (room code, account) → until when it cannot join that room.
    banned: HashMap<(String, Uuid), Instant>,
    join_seq: u64,
    room_seq: u64,
    /// Rooms whose members changed since the engine last asked ([`ModRoomBook::take_changed`]):
    /// their chat groups follow them.
    changed: Vec<(String, u64)>,
    /// Members of rooms put back after a restart whose game has not joined again: their stand-in
    /// connection (no real one has it) → (room code, until when their slot is kept).
    away: HashMap<ConnId, (String, Instant)>,
    next_away: ConnId,
    create_limiter: RateLimiter<Uuid>,
    join_limiter: RateLimiter<Uuid>,
    request_limiter: RateLimiter<ConnId>,
}

fn send(out: &mut Vec<Output>, conn: ConnId, m: &impl serde::Serialize) {
    let json = serde_json::to_string(m).expect("mod room messages serialize");
    out.push(Output::Send { conn, json });
}

fn mods_error(out: &mut Vec<Output>, conn: ConnId, op: &str, error: &str) {
    send(out, conn, &RoomError { kind: mods::MODS_ERROR.into(), op: op.into(), error: error.into() });
}

fn new_token() -> String {
    let bytes: [u8; 16] = rand::thread_rng().gen();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl ModRoomBook {
    pub fn new(cfg: ModRoomsConfig) -> Self {
        ModRoomBook {
            create_limiter: RateLimiter::new(&cfg.create_windows),
            join_limiter: RateLimiter::new(&cfg.join_windows),
            request_limiter: RateLimiter::new(&cfg.request_windows),
            cfg,
            reserved: HashMap::new(),
            rooms: HashMap::new(),
            member_of: HashMap::new(),
            tokens: HashMap::new(),
            banned: HashMap::new(),
            join_seq: 0,
            room_seq: 0,
            changed: Vec::new(),
            away: HashMap::new(),
            // Below the P+ rooms' stand-ins (`rooms.rs`, from ConnId::MAX down).
            next_away: ConnId::MAX - (1 << 32),
        }
    }

    /// Every room, to put back after mm restarts ([`Self::restore`]).
    pub fn save(&self) -> Vec<serde_json::Value> {
        self.rooms
            .values()
            .filter_map(|r| match serde_json::to_value(r) {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::error!(code = %r.code, "mod room not saved: {e}");
                    None
                }
            })
            .collect()
    }

    /// Puts back the rooms the last mm saved ([`Self::save`]), before anyone is online: every
    /// member's slot is kept for [`ModRoomsConfig::restore_grace`] (`away`), with the endpoint the
    /// others' games reach it at, and is theirs again when their game joins the room. Rooms that
    /// cannot be read are logged and left out.
    pub fn restore(&mut self, now: Instant, saved: Vec<serde_json::Value>) {
        for v in saved {
            let mut room: Room = match serde_json::from_value(v) {
                Ok(r) => r,
                Err(e) => {
                    tracing::error!("a saved mod room could not be read: {e}");
                    continue;
                }
            };
            if self.rooms.contains_key(&room.code) || room.members().next().is_none() {
                continue;
            }
            let until = now + self.cfg.restore_grace;
            for m in room.slots.iter_mut().flatten() {
                m.conn = self.next_away;
                self.next_away -= 1;
                self.member_of.insert(m.conn, room.code.clone());
                self.away.insert(m.conn, (room.code.clone(), until));
                self.join_seq = self.join_seq.max(m.joined);
            }
            self.room_seq = self.room_seq.max(room.serial);
            tracing::info!(code = %room.code, players = room.members().count(), "mod room put back after the restart");
            self.rooms.insert(room.code.clone(), room);
        }
    }

    pub fn room_count(&self) -> usize {
        self.rooms.len()
    }

    pub fn has_code(&self, code: &str) -> bool {
        self.rooms.contains_key(code)
    }

    pub fn room_of(&self, conn: ConnId) -> Option<&str> {
        self.member_of.get(&conn).map(String::as_str)
    }

    /// Public rooms with an open, empty slot, newest first is not tracked: by code.
    pub fn public_rooms(&self, limit: usize) -> Vec<PublicModRoom> {
        let mut list: Vec<PublicModRoom> = self
            .rooms
            .values()
            .filter(|r| r.public && r.free_slot().is_some())
            .map(Room::listed)
            .collect();
        // Fuller first (a room about to fill), then by code so the list stays put.
        list.sort_by(|a, b| b.players.cmp(&a.players).then_with(|| a.code.cmp(&b.code)));
        list.truncate(limit);
        list
    }

    /// Every room, private and full ones too (for a lookup by code: never listed).
    pub fn all_rooms(&self, limit: usize) -> Vec<PublicModRoom> {
        self.rooms.values().take(limit).map(Room::listed).collect()
    }

    /// The Other Games rooms tournaments' sets may be played in, the whole list from accounts
    /// ([`common::rooms::TournamentModRoomSpec`]). A set's room whose set is no longer in it (it
    /// has its result) is an ordinary private room from then on, and the set's again if the set
    /// is back in the list (staff opened it again) while one of its players is still in the room.
    /// Players who are both still in it and meet again in the event play that set in it too.
    /// A member who is not one of its set's players or the tournament's staff (a substitute took
    /// their place; someone who came in while it was an ordinary room) is taken out.
    pub fn reconcile_tournaments(&mut self, specs: Vec<common::rooms::TournamentModRoomSpec>, out: &mut Vec<Output>) {
        self.reserved = specs.into_iter().map(|spec| (spec.key.clone(), spec)).collect();
        let mut held: std::collections::HashSet<String> = self.rooms.values().filter_map(|r| r.tournament.clone()).collect();
        let codes: Vec<String> =
            self.rooms.values().filter(|r| r.tournament.is_some() || r.former.is_some()).map(|r| r.code.clone()).collect();
        for code in codes {
            let Some(room) = self.rooms.get_mut(&code) else { continue };
            let mut back = false;
            if room.tournament.is_none() {
                // Its set was opened again: the set's room again, unless its players have gone
                // (the next of them to press Play opens a new one). Or its players meet again.
                let Some(former) = room.former.clone() else { continue };
                let event = |key: &str| key.rsplit_once('/').map(|(event, _)| event.to_string());
                let next = || {
                    self.reserved.values().find(|spec| {
                        event(&spec.key) == event(&former)
                            && !held.contains(&spec.key)
                            && (spec.build.hash == room.build.hash && spec.codes == room.build.codes)
                            && spec.players.iter().all(|uid| room.members().any(|(_, m)| m.info.uid == *uid))
                    })
                };
                let Some(spec) = self.reserved.get(&former).or_else(next) else { continue };
                let key = spec.key.clone();
                room.former = None;
                if held.contains(&key) || !room.members().any(|(_, m)| spec.players.contains(&m.info.uid)) {
                    continue;
                }
                tracing::info!(%code, "mod room is its tournament set's again");
                held.insert(key.clone());
                room.tournament = Some(key);
                room.public = false;
                back = true;
                // Its slots as when it was opened: its players' and one more, counting who of
                // them is in it (anyone else is taken out below).
                let theirs: Vec<bool> = room
                    .slots
                    .iter()
                    .map(|m| m.as_ref().is_some_and(|m| spec.players.contains(&m.info.uid) || spec.staff.contains(&m.info.uid)))
                    .collect();
                let mut spare = (spec.players.len() + 1).min(mods::MAX_PLAYERS).saturating_sub(theirs.iter().filter(|t| **t).count());
                for (slot, theirs) in theirs.into_iter().enumerate() {
                    room.open[slot] = theirs || spare > 0;
                    spare -= (!theirs && spare > 0) as usize;
                }
            }
            let Some(spec) = room.tournament.as_ref().and_then(|key| self.reserved.get(key)) else {
                tracing::info!(%code, "tournament set's mod room is an ordinary room now");
                room.former = room.tournament.take();
                continue;
            };
            let gone: Vec<usize> = room
                .members()
                .filter(|(_, m)| !spec.players.contains(&m.info.uid) && !spec.staff.contains(&m.info.uid))
                .map(|(slot, _)| slot)
                .collect();
            if gone.is_empty() {
                // Nobody to take out of a room that is the set's again: its members hear of it.
                if back {
                    self.broadcast(&code, out);
                }
                continue;
            }
            let taken: Vec<Member> = gone.into_iter().filter_map(|slot| room.slots[slot].take()).collect();
            for m in taken {
                self.remove_member(&code, m, REMOVED, out);
            }
            let Some(room) = self.rooms.get_mut(&code) else { continue };
            if room.members().next().is_none() {
                self.changed.push((code.clone(), room.serial));
                self.rooms.remove(&code);
                continue;
            }
            if room.slots[room.host].is_none() {
                room.host = room.members().min_by_key(|(_, m)| m.joined).map(|(i, _)| i).expect("not empty");
            }
            self.broadcast(&code, out);
        }
    }

    /// The tournament sets' rooms that are open, for accounts
    /// ([`common::rooms::MmStatus::tournament_mod_rooms`]).
    pub fn tournament_status(&self) -> Vec<common::rooms::TournamentModRoomStatus> {
        let mut rooms: Vec<common::rooms::TournamentModRoomStatus> = self
            .rooms
            .values()
            .filter_map(|room| {
                Some(common::rooms::TournamentModRoomStatus {
                    key: room.tournament.clone()?,
                    code: room.code.clone(),
                    here: room.members().map(|(_, m)| m.info.uid).collect(),
                    build: room.build.clone(),
                })
            })
            .collect();
        rooms.sort_by(|a, b| a.key.cmp(&b.key));
        rooms
    }

    fn broadcast(&mut self, code: &str, out: &mut Vec<Output>) {
        let Some(room) = self.rooms.get(code) else { return };
        self.changed.push((code.to_string(), room.serial));
        for (slot, m) in room.members() {
            if let Some(state) = room.state_for(slot) {
                send(out, m.conn, &state);
            }
        }
    }

    /// A request on an online connection. `taken` says whether a code is in use elsewhere (P+
    /// rooms share the codes).
    pub fn request(
        &mut self,
        now: Instant,
        conn: ConnId,
        who: &MemberInfo,
        req: ModsRequest,
        taken: &dyn Fn(&str) -> bool,
        out: &mut Vec<Output>,
    ) {
        if self.request_limiter.check(&conn, now).is_err() {
            return mods_error(out, conn, "invalid", TOO_MANY);
        }
        match req {
            ModsRequest::Create { build, public, controller, lobby, tournament } => {
                if self.create_limiter.check(&who.uid, now).is_err() {
                    return mods_error(out, conn, mods::MODS_CREATE, TOO_MANY);
                }
                // A tournament set's room: one of the set's players opens it, with the event's
                // game and codes (the card is their own), once.
                let mut slots_open = [true; mods::MAX_PLAYERS];
                if let Some(key) = &tournament {
                    let Some(spec) = self.reserved.get(key).filter(|spec| spec.players.contains(&who.uid)) else {
                        return mods_error(out, conn, mods::MODS_CREATE, NOT_FOUND);
                    };
                    if self.rooms.values().any(|r| r.tournament.as_ref() == Some(key)) {
                        return mods_error(out, conn, mods::MODS_CREATE, SET_ROOM_OPEN);
                    }
                    let theirs = mods::BuildKey { hash: build.hash.clone(), disc: build.disc.clone(), sd: build.sd.clone() };
                    if let Some(why) = mods::join_mismatch(&spec.build, &theirs) {
                        return mods_error(out, conn, mods::MODS_CREATE, &why);
                    }
                    let names = |codes: &[String]| codes.iter().cloned().collect::<std::collections::BTreeSet<_>>();
                    if names(&build.codes) != names(&spec.codes) {
                        return mods_error(out, conn, mods::MODS_CREATE, SET_CODES);
                    }
                    // Its players, and one more slot for the tournament's staff where there is one.
                    for (slot, open) in slots_open.iter_mut().enumerate() {
                        *open = slot < spec.players.len() + 1;
                    }
                }
                let public = public && tournament.is_none();
                self.leave(conn, out);
                let code = {
                    let mut rng = rand::thread_rng();
                    loop {
                        let c = common::rooms::random_room_code(&mut rng);
                        if !self.rooms.contains_key(&c) && !taken(&c) {
                            break c;
                        }
                    }
                };
                let mut member = self.new_member(conn, who, controller, &code);
                // A lobby's host has the game as the room plays it: it boots at the start.
                member.starter = lobby;
                let mut slots: [Option<Member>; mods::MAX_PLAYERS] = Default::default();
                slots[0] = Some(member);
                self.room_seq += 1;
                let serial = self.room_seq;
                self.rooms.insert(
                    code.clone(),
                    Room {
                        code: code.clone(),
                        serial,
                        build,
                        name: who.room_name.clone(),
                        public,
                        host: 0,
                        slots,
                        open: slots_open,
                        tournament,
                        former: None,
                        lobby,
                        started: !lobby,
                        start: None,
                    },
                );
                self.member_of.insert(conn, code.clone());
                tracing::info!(conn, %code, lobby, "mod room created");
                self.broadcast(&code, out);
            }
            ModsRequest::Join { code, build: key, controller, slot: prefer, starter } => {
                if self.join_limiter.check(&who.uid, now).is_err() {
                    return mods_error(out, conn, mods::MODS_JOIN, TOO_MANY);
                }
                let Some(code) = common::rooms::parse_typed_room_code(&code) else {
                    return mods_error(out, conn, mods::MODS_JOIN, NOT_FOUND);
                };
                if self.member_of.get(&conn) == Some(&code) {
                    return self.broadcast(&code, out);
                }
                let Some(room) = self.rooms.get(&code) else {
                    return mods_error(out, conn, mods::MODS_JOIN, NOT_FOUND);
                };
                // Back after mm restarted: their own slot, as it was (`restore`).
                let back = room
                    .members()
                    .find(|(_, m)| m.info.uid == who.uid && self.away.contains_key(&m.conn))
                    .map(|(i, m)| (i, m.conn));
                if let Some((slot, stand_in)) = back {
                    self.leave(conn, out);
                    self.away.remove(&stand_in);
                    self.member_of.remove(&stand_in);
                    let token = new_token();
                    self.tokens.insert(token.clone(), (code.clone(), conn));
                    let Some(m) = self.rooms.get_mut(&code).and_then(|r| r.slots[slot].as_mut()) else { return };
                    m.conn = conn;
                    m.info = who.clone();
                    m.controller = controller;
                    m.token = token;
                    self.member_of.insert(conn, code.clone());
                    tracing::info!(%code, player = %who.connect_code, slot = slot + 1, "back in the mod room after the restart");
                    return self.broadcast(&code, out);
                }
                // A tournament set's room: its players and the tournament's staff, nobody else.
                if let Some(set) = &room.tournament {
                    let let_in = self
                        .reserved
                        .get(set)
                        .is_some_and(|spec| spec.players.contains(&who.uid) || spec.staff.contains(&who.uid));
                    if !let_in {
                        return mods_error(out, conn, mods::MODS_JOIN, NOT_FOUND);
                    }
                }
                if let Some(why) = mods::join_mismatch(&room.build, &key) {
                    return mods_error(out, conn, mods::MODS_JOIN, &why);
                }
                if let Some(&until) = self.banned.get(&(code.clone(), who.uid)).filter(|&&until| until > now) {
                    // When they can come back, in whole minutes (rounded up).
                    let mins = until.duration_since(now).as_secs().div_ceil(60).max(1);
                    let unit = if mins == 1 { "minute" } else { "minutes" };
                    let why = format!("{KICKED} You can join it again in {mins} {unit}.");
                    return mods_error(out, conn, mods::MODS_JOIN, &why);
                }
                let preferred = prefer.map(|s| s as usize - 1).filter(|&i| room.open[i] && room.slots[i].is_none());
                let Some(slot) = preferred.or_else(|| room.free_slot()) else {
                    return mods_error(out, conn, mods::MODS_JOIN, ROOM_FULL);
                };
                self.leave(conn, out);
                let mut member = self.new_member(conn, who, controller, &code);
                let room = self.rooms.get_mut(&code).expect("checked above");
                member.starter = starter && !room.started;
                room.slots[slot] = Some(member);
                self.member_of.insert(conn, code.clone());
                self.broadcast(&code, out);
            }
            ModsRequest::Leave => {
                if self.member_of.contains_key(&conn) {
                    self.leave(conn, out);
                    send(out, conn, &serde_json::json!({"type": mods::MODS_LEFT}));
                } else {
                    mods_error(out, conn, mods::MODS_LEAVE, NOT_IN_ROOM);
                }
            }
            ModsRequest::Slot { slot, open } => {
                let Some((code, idx)) = self.host_request(conn, mods::MODS_SLOT, out) else { return };
                let target = slot as usize - 1;
                if target == idx {
                    return mods_error(out, conn, mods::MODS_SLOT, OWN_SLOT);
                }
                let room = self.rooms.get_mut(&code).expect("host_request found it");
                room.open[target] = open;
                if !open {
                    if let Some(m) = room.slots[target].take() {
                        self.remove_member(&code, m, REMOVED, out);
                    }
                }
                self.broadcast(&code, out);
            }
            ModsRequest::Kick { slot } => {
                let Some((code, idx)) = self.host_request(conn, mods::MODS_KICK, out) else { return };
                let target = slot as usize - 1;
                if target == idx {
                    return mods_error(out, conn, mods::MODS_KICK, OWN_SLOT);
                }
                let room = self.rooms.get_mut(&code).expect("host_request found it");
                let Some(m) = room.slots[target].take() else {
                    return mods_error(out, conn, mods::MODS_KICK, SLOT_EMPTY);
                };
                self.banned.insert((code.clone(), m.info.uid), now + self.cfg.kick_ban);
                self.remove_member(&code, m, REMOVED, out);
                self.broadcast(&code, out);
            }
            ModsRequest::Public { public } => {
                let Some((code, _)) = self.host_request(conn, mods::MODS_PUBLIC, out) else { return };
                self.rooms.get_mut(&code).expect("host_request found it").public = public;
                self.broadcast(&code, out);
            }
            ModsRequest::Move { from, to } => {
                let Some((code, _)) = self.host_request(conn, mods::MODS_MOVE, out) else { return };
                let room = self.rooms.get_mut(&code).expect("host_request found it");
                let (a, b) = (from as usize - 1, to as usize - 1);
                if room.slots[a].is_none() && room.slots[b].is_none() {
                    return mods_error(out, conn, mods::MODS_MOVE, SLOT_EMPTY);
                }
                // Any slot, a closed one too: the two swap whether they are open with their
                // players, so a player moved into a closed slot leaves its old one closed (as
                // many slots stay open).
                room.slots.swap(a, b);
                room.open.swap(a, b);
                if room.host == a {
                    room.host = b;
                } else if room.host == b {
                    room.host = a;
                }
                self.broadcast(&code, out);
            }
            ModsRequest::Start { rtc } => {
                let Some((code, _)) = self.host_request(conn, mods::MODS_START, out) else { return };
                let room = self.rooms.get_mut(&code).expect("host_request found it");
                if room.started {
                    return mods_error(out, conn, mods::MODS_START, STARTED);
                }
                // Its starters (a host who took over from the one who made it may not be one: it
                // joins the running game like any other member who is not).
                let slots: Vec<u8> = room.members().filter(|(_, m)| m.starter).map(|(i, _)| i as u8 + 1).collect();
                if slots.is_empty() {
                    return mods_error(out, conn, mods::MODS_START, NO_STARTERS);
                }
                // The game's clock, the same for every starter: the host's (its local time), else
                // this server's (an older Dolphin sends none). A start of its own each time, so the
                // game's random draws differ from one start to the next.
                let rtc = rtc.unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(mods::RTC_MIN, |d| d.as_secs().clamp(mods::RTC_MIN, mods::RTC_MAX))
                });
                tracing::info!(%code, ?slots, rtc, "mod room lobby started");
                room.started = true;
                room.start = Some(ModsStart { slots, rtc: Some(rtc) });
                self.broadcast(&code, out);
            }
            ModsRequest::Controller { controller } => {
                let Some(code) = self.member_of.get(&conn).cloned() else {
                    return mods_error(out, conn, mods::MODS_CONTROLLER, NOT_IN_ROOM);
                };
                let Some(room) = self.rooms.get_mut(&code) else { return };
                let Some(idx) = room.slot_of(conn) else { return };
                let Some(m) = room.slots[idx].as_mut() else { return };
                if m.controller != controller {
                    m.controller = controller;
                    self.broadcast(&code, out);
                }
            }
        }
    }

    fn new_member(&mut self, conn: ConnId, who: &MemberInfo, controller: Controller, code: &str) -> Member {
        let token = new_token();
        self.tokens.insert(token.clone(), (code.to_string(), conn));
        self.join_seq += 1;
        Member {
            conn,
            info: who.clone(),
            controller,
            endpoint: None,
            lan: None,
            endpoint6: None,
            token,
            joined: self.join_seq,
            starter: false,
        }
    }

    /// The host's room and slot, or an error to the sender.
    fn host_request(&self, conn: ConnId, op: &str, out: &mut Vec<Output>) -> Option<(String, usize)> {
        let Some(code) = self.member_of.get(&conn) else {
            mods_error(out, conn, op, NOT_IN_ROOM);
            return None;
        };
        let room = self.rooms.get(code)?;
        let idx = room.slot_of(conn)?;
        if idx != room.host {
            mods_error(out, conn, op, NOT_HOST);
            return None;
        }
        // A tournament set's room: who is in it and that it is private are the tournament's.
        if room.tournament.is_some() {
            mods_error(out, conn, op, crate::messages::TOURNAMENT_SET);
            return None;
        }
        Some((code.clone(), idx))
    }

    /// A member taken out by the host (kick, closed slot): told, and forgotten.
    fn remove_member(&mut self, code: &str, m: Member, why: &str, out: &mut Vec<Output>) {
        self.member_of.remove(&m.conn);
        self.tokens.remove(&m.token);
        send(out, m.conn, &serde_json::json!({"type": mods::MODS_LEFT, "reason": why}));
        tracing::info!(conn = m.conn, %code, "removed from mod room");
    }

    /// The connection leaves its room (if any): the earliest other member becomes host; an empty
    /// room closes.
    fn leave(&mut self, conn: ConnId, out: &mut Vec<Output>) {
        let Some(code) = self.member_of.remove(&conn) else { return };
        let Some(room) = self.rooms.get_mut(&code) else { return };
        let Some(idx) = room.slot_of(conn) else { return };
        if let Some(m) = room.slots[idx].take() {
            self.tokens.remove(&m.token);
        }
        if room.members().next().is_none() {
            self.changed.push((code.clone(), room.serial));
            self.rooms.remove(&code);
            self.banned.retain(|(c, _), _| c != &code);
            tracing::info!(%code, "mod room closed");
            return;
        }
        if room.host == idx {
            room.host = room.members().min_by_key(|(_, m)| m.joined).map(|(i, _)| i).expect("not empty");
        }
        self.broadcast(&code, out);
    }

    /// A probe from a member's P2P socket: records where it came from (and the LAN address it
    /// reported). False for an unknown token.
    pub fn endpoint(&mut self, token: &str, addr: SocketAddr, lan: Option<SocketAddr>, out: &mut Vec<Output>) -> bool {
        let Some((code, conn)) = self.tokens.get(token).cloned() else { return false };
        let Some(room) = self.rooms.get_mut(&code) else { return false };
        let Some(idx) = room.slot_of(conn) else { return false };
        let member = room.slots[idx].as_mut().expect("slot_of found it");
        if member.endpoint == Some(addr) && member.lan == lan {
            return true;
        }
        member.endpoint = Some(addr);
        member.lan = lan;
        self.broadcast(&code, out);
        true
    }

    /// An IPv6 probe (`common::probe6`) came with `token`: if it is a member's endpoint token,
    /// records where it came from. False for any other token.
    pub fn endpoint6(&mut self, token: &str, addr: std::net::SocketAddrV6, out: &mut Vec<Output>) -> bool {
        let Some((code, conn)) = self.tokens.get(token).cloned() else { return false };
        let Some(room) = self.rooms.get_mut(&code) else { return false };
        let Some(idx) = room.slot_of(conn) else { return false };
        let member = room.slots[idx].as_mut().expect("slot_of found it");
        let addr = SocketAddr::V6(addr);
        if member.endpoint6 != Some(addr) {
            member.endpoint6 = Some(addr);
            self.broadcast(&code, out);
        }
        true
    }

    pub fn conn_gone(&mut self, conn: ConnId, out: &mut Vec<Output>) {
        self.leave(conn, out);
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

    /// The account named its rooms (`users.mods_room_name`): the room it hosts takes the name.
    pub fn set_name(&mut self, uid: Uuid, name: Option<&str>) {
        for room in self.rooms.values_mut() {
            let hosts = room.slots[room.host].as_ref().is_some_and(|h| h.info.uid == uid);
            if hosts && room.name.as_deref() != name {
                tracing::info!(code = %room.code, ?name, "mod room named");
                room.name = name.map(str::to_string);
            }
        }
    }

    /// Every member's room, for accounts (`MmStatus::mod_members`), at most `limit`.
    pub fn member_rooms(&self, limit: usize) -> Vec<ModRoomMember> {
        let mut list = Vec::new();
        for room in self.rooms.values() {
            for (i, m) in room.members() {
                if list.len() >= limit {
                    return list;
                }
                list.push(ModRoomMember {
                    uid: m.info.uid.to_string(),
                    code: room.code.clone(),
                    host: i == room.host,
                    name: room.name.clone(),
                });
            }
        }
        list
    }

    /// The rooms whose members changed since the last call (each once), for their chat groups.
    pub fn take_changed(&mut self) -> Vec<(String, u64)> {
        let mut changed = std::mem::take(&mut self.changed);
        let mut seen = std::collections::HashSet::new();
        changed.retain(|c| seen.insert(c.clone()));
        changed
    }

    /// The online connections of a room's members in joining order, if the room with this code
    /// is still the one with this serial (none once it closed).
    pub fn players(&self, code: &str, serial: u64) -> Vec<ConnId> {
        let Some(room) = self.rooms.get(code).filter(|r| r.serial == serial) else { return Vec::new() };
        let mut members: Vec<&Member> =
            room.members().map(|(_, m)| m).filter(|m| !self.away.contains_key(&m.conn)).collect();
        members.sort_by_key(|m| m.joined);
        members.into_iter().map(|m| m.conn).collect()
    }

    /// Kick bans run out; members of a room put back after a restart who did not come back leave.
    pub fn tick(&mut self, now: Instant, out: &mut Vec<Output>) {
        self.banned.retain(|_, until| *until > now);
        let gone: Vec<ConnId> =
            self.away.iter().filter(|(_, (_, until))| now >= *until).map(|(c, _)| *c).collect();
        for conn in gone {
            if let Some((code, _)) = self.away.remove(&conn) {
                tracing::info!(%code, "a mod room member did not come back after the restart");
            }
            self.leave(conn, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const HASH: &str = "3f9a1c07aa00000000000000000000000000000000000000000000000000beef";

    fn key(hash: &str) -> mods::BuildKey {
        mods::BuildKey { hash: hash.into(), disc: None, sd: None }
    }

    fn who(n: u8) -> MemberInfo {
        MemberInfo {
            uid: Uuid::from_bytes([n; 16]),
            display_name: format!("player{n}"),
            connect_code: format!("P{n}#1"),
            room_name: None,
            pair_room: false,
            netcode: common::client_engine::NETCODE,
            release: common::rules::VBRAWL_CLAUSES_RELEASE,
            game: String::new(),
            wii: false,
        }
    }

    fn build() -> Build {
        Build { hash: HASH.into(), name: "Brawl Minus 5.1".into(), ..Default::default() }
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
        msgs(out, conn).into_iter().rev().find(|m| m["type"] == "mods-state").expect("mods-state")
    }

    fn req(b: &mut ModRoomBook, conn: ConnId, n: u8, r: ModsRequest) -> Vec<Output> {
        let mut out = vec![];
        b.request(Instant::now(), conn, &who(n), r, &|_| false, &mut out);
        out
    }

    fn create(b: &mut ModRoomBook, conn: ConnId) -> String {
        let out = req(b, conn, conn as u8, ModsRequest::Create { build: build(), public: true, controller: Controller::Gc, lobby: false, tournament: None });
        last_state(&out, conn)["code"].as_str().unwrap().to_string()
    }

    fn join(b: &mut ModRoomBook, conn: ConnId, code: &str) -> Vec<Output> {
        req(b, conn, conn as u8, ModsRequest::Join { code: code.into(), build: key(HASH), controller: Controller::Wiimote, slot: None, starter: false })
    }

    #[test]
    fn the_list_names_its_players() {
        // The launcher shows them over a public room's count (Sarah's board, 2026-12-04).
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        join(&mut b, 2, &code);
        join(&mut b, 3, &code);
        assert_eq!(b.public_rooms(10)[0].player_names, vec!["player1", "player2", "player3"]);
        req(&mut b, 2, 2, ModsRequest::Leave);
        assert_eq!(b.public_rooms(10)[0].player_names, vec!["player1", "player3"]);
    }

    #[test]
    fn a_lobby_starts_with_its_starters() {
        // docs/design/room-lobby.md: a lobby waits for its host's start; then the host and every
        // member whose join said it can start boot together, the rest join the running game.
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let out = req(&mut b, 1, 1, ModsRequest::Create { build: build(), public: true, controller: Controller::Gc, lobby: true, tournament: None });
        let s = last_state(&out, 1);
        assert_eq!((s["lobby"].clone(), s["started"].clone(), s.get("start").cloned()), (json!(true), json!(false), None));
        let code = s["code"].as_str().unwrap().to_string();
        assert!(!b.public_rooms(10)[0].started);
        let starter = |starter| ModsRequest::Join { code: code.clone(), build: key(HASH), controller: Controller::Gc, slot: None, starter };
        req(&mut b, 2, 2, starter(true));
        let out = req(&mut b, 3, 3, starter(false));
        let s = last_state(&out, 3);
        assert_eq!(s["slots"][1]["player"]["starter"], true);
        assert_eq!(s["slots"][2]["player"].get("starter"), None);
        // Only the host starts it.
        let out = req(&mut b, 2, 2, ModsRequest::Start { rtc: None });
        assert_eq!(msgs(&out, 2)[0]["error"], NOT_HOST);
        // The host's clock goes to every member: every starter's game boots on it.
        let out = req(&mut b, 1, 1, ModsRequest::Start { rtc: Some(1_796_857_731) });
        for conn in [1, 2, 3] {
            let s = last_state(&out, conn);
            assert_eq!(s["started"], true);
            assert_eq!(s["start"]["slots"], json!([1, 2]));
            assert_eq!(s["start"]["rtc"], 1_796_857_731u64);
            // Starters are a lobby's before its start only.
            assert_eq!(s["slots"][1]["player"].get("starter"), None);
        }
        assert!(b.public_rooms(10)[0].started);
        let out = req(&mut b, 1, 1, ModsRequest::Start { rtc: None });
        assert_eq!(msgs(&out, 1)[0]["error"], STARTED);
        // A host who took over and is no starter: the room starts with its starters; with none,
        // it cannot start.
        let mut c = ModRoomBook::new(ModRoomsConfig::default());
        let out = req(&mut c, 1, 1, ModsRequest::Create { build: build(), public: true, controller: Controller::Gc, lobby: true, tournament: None });
        let lobby = last_state(&out, 1)["code"].as_str().unwrap().to_string();
        let join = |starter| ModsRequest::Join { code: lobby.clone(), build: key(HASH), controller: Controller::Gc, slot: None, starter };
        req(&mut c, 2, 2, join(false));
        req(&mut c, 1, 1, ModsRequest::Leave);
        let out = req(&mut c, 2, 2, ModsRequest::Start { rtc: None });
        assert_eq!(msgs(&out, 2)[0]["error"], NO_STARTERS);
        req(&mut c, 3, 3, join(true));
        let out = req(&mut c, 2, 2, ModsRequest::Start { rtc: None });
        // (In the slot the first host left.) An older Dolphin's start has no clock: mm's.
        assert_eq!(last_state(&out, 2)["start"]["slots"], json!([1]));
        let rtc = last_state(&out, 2)["start"]["rtc"].as_u64().unwrap();
        assert!((mods::RTC_MIN..=mods::RTC_MAX).contains(&rtc) && rtc > 1_765_000_000, "{rtc}");
        // A join after the start is no starter, whatever it says; the start stays in the state.
        let out = req(&mut b, 4, 4, starter(true));
        let s = last_state(&out, 4);
        assert_eq!(s["start"]["slots"], json!([1, 2]));
        assert_eq!(s["slots"][3]["player"].get("starter"), None);
        // A room that is no lobby has started from its creation and cannot be started.
        let other = create(&mut b, 5);
        let out = req(&mut b, 5, 5, ModsRequest::Start { rtc: None });
        assert_eq!(msgs(&out, 5)[0]["error"], STARTED);
        assert!(b.public_rooms(10).iter().find(|r| r.code == other).unwrap().started);
        // Saved and put back after a restart: still started, with its start.
        let saved: Vec<Value> = serde_json::from_str(&serde_json::to_string(&b.save()).unwrap()).unwrap();
        let mut again = ModRoomBook::new(ModRoomsConfig::default());
        again.restore(Instant::now(), saved);
        let room = &again.rooms[&code];
        assert!(room.lobby && room.started && room.start.as_ref().unwrap().slots == vec![1, 2]);
    }

    #[test]
    fn create_join_and_state() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        let out = join(&mut b, 2, &code.to_lowercase());
        let s1 = last_state(&out, 1);
        let s2 = last_state(&out, 2);
        assert_eq!(s1["you"], 1);
        assert_eq!(s2["you"], 2);
        assert_eq!(s1["host"], 1);
        assert_ne!(s1["token"], s2["token"]);
        assert_eq!(s2["slots"][1]["player"]["controller"], "wiimote");
        assert_eq!(s2["slots"][0]["player"]["endpoint"], Value::Null);
        assert_eq!(b.public_rooms(10).len(), 1);
    }

    #[test]
    fn rooms_come_back_after_a_restart() {
        // Bug report #199: a deploy, and every member of a room opened a room of their own.
        let mut old = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut old, 1);
        join(&mut old, 2, &code);
        let out = join(&mut old, 3, &code);
        let token = last_state(&out, 1)["token"].as_str().unwrap().to_string();
        let addr: SocketAddr = "203.0.113.7:4077".parse().unwrap();
        assert!(old.endpoint(&token, addr, None, &mut vec![]));
        // The host moves player 2 to slot 4.
        req(&mut old, 1, 1, ModsRequest::Move { from: 2, to: 4 });
        let serial = old.rooms[&code].serial;
        let saved: Vec<Value> = serde_json::from_str(&serde_json::to_string(&old.save()).unwrap()).unwrap();

        let now = Instant::now();
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        b.restore(now, saved);
        // Listed with its three players while their games come back; nobody is in its chat yet.
        let listed = b.all_rooms(10);
        assert_eq!((listed[0].code.as_str(), listed[0].players), (code.as_str(), 3));
        assert!(b.players(&code, serial).is_empty());

        // Their games join it again on their new connections (player 2 asks for its old slot 4).
        let out = req(&mut b, 12, 2, ModsRequest::Join { code: code.clone(), build: key(HASH), controller: Controller::Gc, slot: Some(4), starter: false });
        let s = last_state(&out, 12);
        assert_eq!((s["you"].clone(), s["host"].clone()), (json!(4), json!(1)));
        assert_eq!(s["slots"][0]["player"]["endpoint"], json!({"host": "203.0.113.7", "port": 4077}));
        assert_eq!(s["slots"][2]["player"]["connectCode"], "P3#1", "still kept for player 3");
        assert!(msgs(&out, 12).iter().all(|m| m["type"] == "mods-state"));
        let out = req(&mut b, 11, 1, ModsRequest::Join { code: code.clone(), build: key(HASH), controller: Controller::Gc, slot: Some(1), starter: false });
        assert_eq!(last_state(&out, 11)["you"], 1);
        assert_eq!(last_state(&out, 12)["you"], 4, "the others are told");
        // The same room's chat group (same serial), with the members that are back, in joining order.
        assert_eq!(b.take_changed().last(), Some(&(code.clone(), serial)));
        assert_eq!(b.players(&code, serial), vec![11, 12]);
        // The host's requests work from its new connection; its new token reports its endpoint.
        let token = last_state(&out, 11)["token"].as_str().unwrap().to_string();
        assert!(b.endpoint(&token, addr, None, &mut vec![]));
        assert!(msgs(&req(&mut b, 11, 1, ModsRequest::Public { public: false }), 11)
            .iter()
            .all(|m| m["type"] == "mods-state"));
        // A room made now does not take the restored room's serial (its chat group).
        let other = create(&mut b, 20);
        assert!(b.rooms[&other].serial > serial);

        // Player 3's game never came back: it leaves once the grace is over.
        let mut out = vec![];
        b.tick(now + Duration::from_secs(59), &mut out);
        assert_eq!(b.all_rooms(10).iter().find(|r| r.code == code).unwrap().players, 3);
        b.tick(now + Duration::from_secs(61), &mut out);
        assert_eq!(b.all_rooms(10).iter().find(|r| r.code == code).unwrap().players, 2);
        assert_eq!(last_state(&out, 11)["slots"][2]["player"], Value::Null);

        // A room nobody comes back to closes.
        let mut c = ModRoomBook::new(ModRoomsConfig::default());
        c.restore(now, serde_json::from_str(&serde_json::to_string(&old.save()).unwrap()).unwrap());
        c.tick(now + Duration::from_secs(61), &mut vec![]);
        assert_eq!(c.room_count(), 0);
        // A saved room that cannot be read is left out.
        c.restore(now, vec![json!({"code": "ABCD"})]);
        assert_eq!(c.room_count(), 0);
    }

    #[test]
    fn a_member_back_gets_its_slot_if_free() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        join(&mut b, 2, &code);
        join(&mut b, 3, &code);
        // Player 2's connection to mm drops; it comes back asking for slot 2 (its session's).
        let _ = req(&mut b, 2, 2, ModsRequest::Leave);
        let out = req(&mut b, 4, 2, ModsRequest::Join { code: code.clone(), build: key(HASH), controller: Controller::Gc, slot: Some(2), starter: false });
        assert_eq!(last_state(&out, 4)["you"], 2);
        // A slot that is taken: the lowest free one instead.
        let out = req(&mut b, 5, 5, ModsRequest::Join { code, build: key(HASH), controller: Controller::Gc, slot: Some(3), starter: false });
        assert_eq!(last_state(&out, 5)["you"], 4);
    }

    #[test]
    fn a_room_compares_the_disc_and_syncs_the_card() {
        // The parts (§6.5): a joiner with another SD card joins (it gets the host's before it
        // plays); one with another disc is told to get the room's.
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let disc = "d".repeat(40);
        let room_build = Build {
            disc: Some(disc.clone()),
            disc_label: Some("RSBE01 Rev 1".into()),
            sd: Some("5".repeat(64)),
            codes: vec!["Faster Boot Time".into()],
            save: Some("7".repeat(64)),
            ..build()
        };
        let out = req(&mut b, 1, 1, ModsRequest::Create { build: room_build, public: true, controller: Controller::Gc, lobby: false, tournament: None });
        let state = last_state(&out, 1);
        assert_eq!(state["build"]["disc"], json!(disc));
        // The host's code names go to every member and to the public list (room-codes.md).
        assert_eq!(state["build"]["codes"], json!(["Faster Boot Time"]));
        assert_eq!(b.public_rooms(10)[0].build.codes, vec!["Faster Boot Time".to_string()]);
        // The save a lobby starts from is listed too (room-lobby.md): a member compares it.
        assert_eq!(b.public_rooms(10)[0].build.save, Some("7".repeat(64)));
        assert_eq!(state["build"]["discLabel"], json!("RSBE01 Rev 1"));
        let code = state["code"].as_str().unwrap().to_string();
        let other_card = mods::BuildKey { hash: "0".repeat(64), disc: Some(disc.clone()), sd: Some("6".repeat(64)) };
        let out = req(&mut b, 2, 2, ModsRequest::Join { code: code.clone(), build: other_card, controller: Controller::Gc, slot: None, starter: false });
        assert_eq!(last_state(&out, 2)["you"], json!(2));
        let other_disc = mods::BuildKey { hash: HASH.into(), disc: Some("e".repeat(40)), sd: Some("5".repeat(64)) };
        let out = req(&mut b, 3, 3, ModsRequest::Join { code, build: other_disc, controller: Controller::Gc, slot: None, starter: false });
        let m = &msgs(&out, 3)[0];
        assert_eq!(m["type"], "mods-error");
        assert!(m["error"].as_str().unwrap().contains("same version of the game"));
    }

    #[test]
    fn a_different_build_cannot_join() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        let out = req(&mut b, 2, 2, ModsRequest::Join { code, build: key(&"0".repeat(64)), controller: Controller::Gc, slot: None, starter: false });
        let m = &msgs(&out, 2)[0];
        assert_eq!(m["type"], "mods-error");
        assert!(m["error"].as_str().unwrap().contains("Brawl Minus 5.1"));
    }

    #[test]
    fn endpoints_reach_everyone_and_tokens_are_private() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        let out = join(&mut b, 2, &code);
        let token2 = last_state(&out, 2)["token"].as_str().unwrap().to_string();
        let mut out = vec![];
        assert!(b.endpoint(&token2, "198.51.100.7:40004".parse().unwrap(), Some("192.168.1.20:40004".parse().unwrap()), &mut out));
        let s1 = last_state(&out, 1);
        assert_eq!(s1["slots"][1]["player"]["endpoint"], json!({"host": "198.51.100.7", "port": 40004}));
        assert_eq!(s1["slots"][1]["player"]["lan"], json!({"host": "192.168.1.20", "port": 40004}));
        assert!(!s1.to_string().contains(&token2));
        assert!(!b.endpoint("nope", "198.51.100.7:1".parse().unwrap(), None, &mut vec![]));
        // No IPv6 probe yet: no endpoint6 key at all.
        assert!(s1["slots"][1]["player"].get("endpoint6").is_none());
        // Its IPv6 probe (with the same token) adds the IPv6 endpoint for everyone, once.
        let mut out = vec![];
        assert!(b.endpoint6(&token2, "[2600:1700::7]:40004".parse().unwrap(), &mut out));
        let s1 = last_state(&out, 1);
        assert_eq!(s1["slots"][1]["player"]["endpoint6"], json!({"host": "2600:1700::7", "port": 40004}));
        assert_eq!(s1["slots"][1]["player"]["endpoint"], json!({"host": "198.51.100.7", "port": 40004}));
        let mut again = vec![];
        assert!(b.endpoint6(&token2, "[2600:1700::7]:40004".parse().unwrap(), &mut again));
        assert!(again.is_empty(), "the same address again changes nothing");
        assert!(!b.endpoint6("nope-nope-nope", "[2600:1700::7]:1".parse().unwrap(), &mut vec![]));
    }

    #[test]
    fn host_kicks_closes_slots_and_hands_over() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        join(&mut b, 2, &code);
        join(&mut b, 3, &code);
        // Only the host kicks.
        let out = req(&mut b, 2, 2, ModsRequest::Kick { slot: 3 });
        assert_eq!(msgs(&out, 2)[0]["error"], NOT_HOST);
        let out = req(&mut b, 1, 1, ModsRequest::Kick { slot: 3 });
        assert_eq!(msgs(&out, 3)[0]["type"], "mods-left");
        assert_eq!(last_state(&out, 1)["slots"][2]["player"], Value::Null);
        // A kicked player cannot come back for a while.
        let out = join(&mut b, 3, &code);
        assert_eq!(msgs(&out, 3)[0]["error"], format!("{KICKED} You can join it again in 10 minutes."));
        // Closing an occupied slot removes its player.
        let out = req(&mut b, 1, 1, ModsRequest::Slot { slot: 2, open: false });
        assert_eq!(msgs(&out, 2)[0]["type"], "mods-left");
        // The host leaves: the earliest member left takes over; the room closes when empty.
        join(&mut b, 4, &code);
        let mut out = vec![];
        b.conn_gone(1, &mut out);
        assert_eq!(last_state(&out, 4)["host"], 3);
        b.conn_gone(4, &mut vec![]);
        assert_eq!(b.room_count(), 0);
    }

    #[test]
    fn full_rooms_and_private_rooms() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        for c in 2..=4 {
            join(&mut b, c, &code);
        }
        let out = join(&mut b, 5, &code);
        assert_eq!(msgs(&out, 5)[0]["error"], ROOM_FULL);
        assert!(b.public_rooms(10).is_empty());
        b.conn_gone(4, &mut vec![]);
        assert_eq!(b.public_rooms(10).len(), 1);
        req(&mut b, 1, 1, ModsRequest::Public { public: false });
        assert!(b.public_rooms(10).is_empty());
    }

    #[test]
    fn the_host_moves_players() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        join(&mut b, 2, &code);
        // Only the host.
        let out = req(&mut b, 2, 2, ModsRequest::Move { from: 2, to: 3 });
        assert_eq!(msgs(&out, 2)[0]["error"], NOT_HOST);
        // A player into an open, empty slot.
        let out = req(&mut b, 1, 1, ModsRequest::Move { from: 2, to: 3 });
        let st = last_state(&out, 2);
        assert!(st["slots"][1]["player"].is_null());
        assert_eq!(st["slots"][2]["player"]["controller"], "wiimote");
        assert_eq!(st["you"], 3);
        // The host swaps itself with that player: still the host, in its new slot.
        let out = req(&mut b, 1, 1, ModsRequest::Move { from: 1, to: 3 });
        let st = last_state(&out, 1);
        assert_eq!(st["you"], 3);
        assert_eq!(st["host"], 3);
        // Two empty slots move nothing.
        let out = req(&mut b, 1, 1, ModsRequest::Move { from: 2, to: 4 });
        assert_eq!(msgs(&out, 1)[0]["error"], SLOT_EMPTY);
        // A closed slot takes a player too, and the slot it left is the closed one now.
        req(&mut b, 1, 1, ModsRequest::Slot { slot: 4, open: false });
        let out = req(&mut b, 1, 1, ModsRequest::Move { from: 3, to: 4 });
        let st = last_state(&out, 1);
        assert_eq!(st["you"], 4);
        assert_eq!(st["host"], 4);
        assert_eq!(st["slots"][3]["open"], true);
        assert_eq!(st["slots"][2]["open"], false);
    }

    #[test]
    fn a_member_switches_controller() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let code = create(&mut b, 1);
        join(&mut b, 2, &code);
        let out = req(&mut b, 2, 2, ModsRequest::Controller { controller: Controller::Gc });
        let s1 = msgs(&out, 1);
        assert_eq!(s1.last().unwrap()["slots"][1]["player"]["controller"], "gc");
        // The same controller again: nothing to tell.
        assert!(req(&mut b, 2, 2, ModsRequest::Controller { controller: Controller::Gc }).is_empty());
        let out = req(&mut b, 9, 9, ModsRequest::Controller { controller: Controller::Gc });
        assert_eq!(msgs(&out, 9)[0]["error"], NOT_IN_ROOM);
    }

    // ---- a tournament set's room (docs/design/tournaments.md §19)

    fn set_spec(key: &str, players: &[u8], staff: &[u8], codes: &[&str]) -> common::rooms::TournamentModRoomSpec {
        common::rooms::TournamentModRoomSpec {
            key: key.into(),
            players: players.iter().map(|&n| who(n).uid).collect(),
            staff: staff.iter().map(|&n| who(n).uid).collect(),
            build: build(),
            codes: codes.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn host_set(b: &mut ModRoomBook, conn: ConnId, key: &str, with: Build) -> Vec<Output> {
        let create = ModsRequest::Create { build: with, public: true, controller: Controller::Gc, lobby: false, tournament: Some(key.into()) };
        req(b, conn, conn as u8, create)
    }

    fn error_of(out: &[Output], conn: ConnId) -> Option<String> {
        msgs(out, conn).into_iter().find(|m| m["type"] == "mods-error").map(|m| m["error"].as_str().unwrap().to_string())
    }

    #[test]
    fn a_tournament_sets_room_is_opened_by_one_of_its_players_for_them_and_the_staff() {
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        let key = "BCDFGH/1/0";
        // Nobody opens a room for a set the tournament has not named.
        assert_eq!(error_of(&host_set(&mut b, 1, key, build()), 1).as_deref(), Some(NOT_FOUND));
        let mut out = vec![];
        b.reconcile_tournaments(vec![set_spec(key, &[1, 2], &[9], &["Unlock everything"])], &mut out);
        // Not someone else, not staff, not another game, not other codes than the event's.
        let coded = || Build { codes: vec!["Unlock everything".into()], ..build() };
        assert_eq!(error_of(&host_set(&mut b, 3, key, coded()), 3).as_deref(), Some(NOT_FOUND));
        assert_eq!(error_of(&host_set(&mut b, 9, key, coded()), 9).as_deref(), Some(NOT_FOUND));
        assert_eq!(error_of(&host_set(&mut b, 1, key, build()), 1).as_deref(), Some(SET_CODES));
        let other = Build { hash: "1".repeat(64), ..coded() };
        assert!(error_of(&host_set(&mut b, 1, key, other), 1).is_some_and(|why| why.starts_with("You need")));
        // Player 2 is first: they host it. Private whatever was asked, three slots open.
        let s = last_state(&host_set(&mut b, 2, key, coded()), 2);
        let code = s["code"].as_str().unwrap().to_string();
        let open: Vec<bool> = s["slots"].as_array().unwrap().iter().map(|slot| slot["open"].as_bool().unwrap()).collect();
        assert_eq!((s["public"].as_bool(), s["host"].as_u64(), open), (Some(false), Some(1), vec![true, true, true, false]));
        assert!(b.public_rooms(10).is_empty());
        // The other player opening it too is told it is open; they join it. So does the TO, as
        // a third player. Nobody else finds it.
        assert_eq!(error_of(&host_set(&mut b, 1, key, coded()), 1).as_deref(), Some(SET_ROOM_OPEN));
        assert_eq!(last_state(&join(&mut b, 1, &code), 1)["you"], 2);
        assert_eq!(error_of(&join(&mut b, 3, &code), 3).as_deref(), Some(NOT_FOUND));
        assert_eq!(last_state(&join(&mut b, 9, &code), 9)["you"], 3);
        let status = b.tournament_status();
        assert_eq!((status.len(), status[0].key.as_str(), status[0].code.as_str(), status[0].here.len()), (1, key, code.as_str(), 3));
        // Its host does not close slots, remove anyone or make it public.
        for request in [ModsRequest::Slot { slot: 4, open: true }, ModsRequest::Kick { slot: 3 }, ModsRequest::Public { public: true }] {
            assert_eq!(error_of(&req(&mut b, 2, 2, request), 2).as_deref(), Some(crate::messages::TOURNAMENT_SET));
        }
        // Staff put player 4 in player 1's place: player 1 is out of the room, player 4 gets in.
        let mut out = vec![];
        b.reconcile_tournaments(vec![set_spec(key, &[4, 2], &[9], &["Unlock everything"])], &mut out);
        assert!(msgs(&out, 1).iter().any(|m| m["type"] == "mods-left"));
        assert_eq!(b.tournament_status()[0].here.len(), 2);
        assert_eq!(last_state(&join(&mut b, 4, &code), 4)["you"], 2);
        // The set is over: an ordinary private room, its host's to run, and anyone with the code
        // gets in.
        let mut out = vec![];
        b.reconcile_tournaments(vec![], &mut out);
        assert!(b.tournament_status().is_empty());
        assert!(error_of(&req(&mut b, 2, 2, ModsRequest::Slot { slot: 4, open: true }), 2).is_none());
        assert_eq!(last_state(&join(&mut b, 3, &code), 3)["you"], 4);
        // Staff open the set again: the room is the set's again, and player 3 is out of it.
        let mut out = vec![];
        b.reconcile_tournaments(vec![set_spec(key, &[4, 2], &[9], &["Unlock everything"])], &mut out);
        assert!(msgs(&out, 3).iter().any(|m| m["type"] == "mods-left"));
        let status = b.tournament_status();
        assert_eq!((status.len(), status[0].here.len()), (1, 3));
        let state = last_state(&out, 2);
        assert_eq!((state["public"].as_bool(), state["slots"][3]["open"].as_bool()), (Some(false), Some(false)));
        assert_eq!(error_of(&join(&mut b, 3, &code), 3).as_deref(), Some(NOT_FOUND));
        assert_eq!(
            error_of(&req(&mut b, 2, 2, ModsRequest::Slot { slot: 4, open: true }), 2).as_deref(),
            Some(crate::messages::TOURNAMENT_SET)
        );
        // Over again, and opened again when none of its players is in the room any more: the room
        // stays an ordinary one, and the set's next player opens a new one.
        b.reconcile_tournaments(vec![], &mut vec![]);
        b.reconcile_tournaments(vec![set_spec(key, &[1, 3], &[], &["Unlock everything"])], &mut vec![]);
        assert!(b.tournament_status().is_empty());
        assert!(last_state(&host_set(&mut b, 1, key, coded()), 1)["code"].as_str().is_some_and(|other| other != code));
        // Players who are both still in the room of their last set, and meet again in the event,
        // play the next one in it; one of them alone does not take it along.
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        b.reconcile_tournaments(vec![set_spec(key, &[1, 2], &[], &[])], &mut vec![]);
        let code = last_state(&host_set(&mut b, 1, key, build()), 1)["code"].as_str().unwrap().to_string();
        join(&mut b, 2, &code);
        b.reconcile_tournaments(vec![], &mut vec![]);
        b.reconcile_tournaments(vec![set_spec("BCDFGH/1/1", &[1, 3], &[], &[])], &mut vec![]);
        assert!(b.tournament_status().is_empty());
        b.reconcile_tournaments(vec![set_spec("BCDFGH/1/2", &[2, 1], &[], &[])], &mut vec![]);
        let status = b.tournament_status();
        assert_eq!((status.len(), status[0].key.as_str(), status[0].code.as_str()), (1, "BCDFGH/1/2", code.as_str()));
        // Saved and put back, a set's room is still the set's.
        let mut b = ModRoomBook::new(ModRoomsConfig::default());
        b.reconcile_tournaments(vec![set_spec(key, &[1, 2], &[], &[])], &mut vec![]);
        host_set(&mut b, 1, key, build());
        let saved = b.save();
        let mut back = ModRoomBook::new(ModRoomsConfig::default());
        back.restore(Instant::now(), saved);
        back.reconcile_tournaments(vec![set_spec(key, &[1, 2], &[], &[])], &mut vec![]);
        assert_eq!(back.tournament_status().len(), 1);
    }
}
