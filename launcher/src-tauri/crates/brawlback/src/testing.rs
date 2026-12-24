//! Helpers for this crate's tests. A zip written by hand, a wait for a condition, a Brawl save with
//! name tags, and the stand-in for Brawlback's server (as `tools/staging/fake_brawlback.mjs`, the one
//! staging runs, so that the Rust tests need no node): an HTTP server, its WebSocket, matchmaking,
//! rooms and the UDP rendezvous, on 127.0.0.1.

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::mpsc;

/// One entry of `make_zip`. `packed` and `method`: the entry's bytes as some other tool packed them
/// (Deflate64: 9).
#[derive(Debug, Clone, Default)]
pub struct ZipSource {
    pub name: String,
    pub data: Vec<u8>,
    pub store: bool,
    pub packed: Option<Vec<u8>>,
    pub method: Option<u16>,
}

impl ZipSource {
    /// `{ name, data }`: deflated.
    pub fn new(name: &str, data: impl Into<Vec<u8>>) -> Self {
        ZipSource { name: name.into(), data: data.into(), ..Default::default() }
    }
    /// `{ name, data, store: true }`.
    pub fn stored(name: &str, data: impl Into<Vec<u8>>) -> Self {
        ZipSource { store: true, ..Self::new(name, data) }
    }
}

/// `zlib.deflateRawSync(data)` (the bytes are flate2's, not Node's: the zip's reader takes either).
fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// A plain zip of `files`, written by hand: local headers, data, the central directory, the end record.
pub fn make_zip(files: &[ZipSource]) -> Vec<u8> {
    let mut parts: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut offset: u32 = 0;
    for file in files {
        let name = file.name.as_bytes();
        let packed = file.packed.clone().unwrap_or_else(|| if file.store { file.data.clone() } else { deflate_raw(&file.data) });
        let method = file.method.unwrap_or(if file.store { 0 } else { 8 });
        let crc = ppo_dolphin_install::remote_zip::crc32(&file.data, 0);
        let mut local = [0u8; 30];
        local[0..4].copy_from_slice(&0x04034b50u32.to_le_bytes());
        local[4..6].copy_from_slice(&20u16.to_le_bytes());
        local[8..10].copy_from_slice(&method.to_le_bytes());
        local[14..18].copy_from_slice(&crc.to_le_bytes());
        local[18..22].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        local[22..26].copy_from_slice(&(file.data.len() as u32).to_le_bytes());
        local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
        // An extra field in the local header only: its length must come from the local header.
        let extra = [0x99u8, 0x99, 0x02, 0x00, 0xab, 0xcd];
        local[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        let mut header = [0u8; 46];
        header[0..4].copy_from_slice(&0x02014b50u32.to_le_bytes());
        header[4..6].copy_from_slice(&20u16.to_le_bytes());
        header[6..8].copy_from_slice(&20u16.to_le_bytes());
        header[10..12].copy_from_slice(&method.to_le_bytes());
        header[16..20].copy_from_slice(&crc.to_le_bytes());
        header[20..24].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        header[24..28].copy_from_slice(&(file.data.len() as u32).to_le_bytes());
        header[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&header);
        central.extend_from_slice(name);
        parts.extend_from_slice(&local);
        parts.extend_from_slice(name);
        parts.extend_from_slice(&extra);
        parts.extend_from_slice(&packed);
        offset += (local.len() + name.len() + extra.len() + packed.len()) as u32;
    }
    let mut end = [0u8; 22];
    end[0..4].copy_from_slice(&0x06054b50u32.to_le_bytes());
    end[8..10].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[10..12].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[12..16].copy_from_slice(&(central.len() as u32).to_le_bytes());
    end[16..20].copy_from_slice(&offset.to_le_bytes());
    parts.extend_from_slice(&central);
    parts.extend_from_slice(&end);
    parts
}

/// `until(check, what, timeoutMs)`: waits until `check` holds (it is polled every 10 ms), or panics with
/// "Timed out waiting for <what>" after `timeout_ms`.
pub async fn until(mut check: impl FnMut() -> bool, what: &str, timeout_ms: u64) {
    let end = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if check() {
            return;
        }
        if Instant::now() > end {
            panic!("Timed out waiting for {what}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// One name tag of `save_with_tags`.
#[derive(Debug, Clone, Default)]
pub struct TagSpec {
    pub name: String,
    pub rumble: bool,
    pub tap_jump: bool,
}

impl TagSpec {
    pub fn named(name: &str) -> Self {
        TagSpec { name: name.into(), ..Default::default() }
    }
}

/// A Brawl save's autosv0.bin with these name tags (name, rumble, tap jump), from record `first` on.
pub fn save_with_tags(tags: &[TagSpec], first: usize) -> Vec<u8> {
    let mut save = vec![0u8; 0xc680];
    for (i, tag) in tags.iter().enumerate() {
        let at = 0x3dd8 + (first + i) * 0x124;
        // `character.charCodeAt(0)` of each code point: its first UTF-16 unit.
        for (n, c) in tag.name.chars().enumerate() {
            let mut units = [0u16; 2];
            let unit = c.encode_utf16(&mut units)[0];
            save[at + n * 2..at + n * 2 + 2].copy_from_slice(&unit.to_be_bytes());
        }
        save[at + 0x0c] = if tag.rumble { 1 } else { 0 };
        // GameCube: L R Z, the three taunts, A B C-stick Y X, then the flags (P+'s "controls set", tap jump).
        let gc = [3, 3, 4, 0x0a, 0x0b, 0x0c, 0, 1, 5, 2, 2, 0x70 | if tag.tap_jump { 0x80 } else { 0 }];
        save[at + 0x14..at + 0x14 + 12].copy_from_slice(&gc);
        // Wii Remote, Nunchuk, Classic Controller.
        save[at + 0x20..at + 0x28].copy_from_slice(&[1, 0, 5, 9, 3, 4, 2, 4]);
        save[at + 0x28..at + 0x34].copy_from_slice(&[0x0a, 0x0c, 0x0b, 0, 1, 4, 3, 2, 2, 4, 3, 0]);
        save[at + 0x34..at + 0x41].copy_from_slice(&[3, 3, 4, 4, 0x0a, 0x0b, 0x0c, 0, 1, 5, 2, 2, 0]);
    }
    save
}

// ---- the stand-in server (fake_brawlback.mjs) ----

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

fn encode_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    crate::ws_client::encode_frame(opcode, payload, false)
}

/// `randomBytes(bytes).toString("hex")`.
fn id(bytes: usize) -> String {
    let mut raw = vec![0u8; bytes];
    getrandom::fill(&mut raw).expect("random bytes");
    hex::encode(raw)
}

fn now_ms() -> f64 {
    ppo_common::js::date_now()
}

fn iso_in(ms: f64) -> String {
    ppo_common::js_date::to_iso_string((now_ms() + ms).floor()).unwrap_or_default()
}

/// A player connected right now, and what they are doing (`players()`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakePlayer {
    pub id: String,
    /// "idle" | "searching" | "checking"
    pub queue: String,
    pub r#match: Option<String>,
    pub availability: String,
}

enum Out {
    Frame(Vec<u8>),
    /// `socket.end(bytes)`.
    End(Vec<u8>),
    /// `socket.destroy()`.
    Destroy,
}

struct Client {
    user: Value,
    queue: Option<(Map<String, Value>, Option<String>)>,
    r#match: Option<String>,
    availability: String,
    out: mpsc::UnboundedSender<Out>,
    destroyed: bool,
}

struct Member {
    client: u64,
    proposal: Map<String, Value>,
}

struct Lobby {
    id: String,
    name: String,
    game: String,
    game_name: String,
    max_players: f64,
    password: String,
    members: Vec<Member>,
}

#[derive(Default)]
struct Meeting {
    /// player id -> (token, seat), in the order they were set.
    players: Vec<(String, String, Option<i64>)>,
    /// player id -> (source, local endpoint), in the order they first registered.
    registered: Vec<(String, SocketAddr, Value)>,
    announced: bool,
}

struct Candidate {
    a: u64,
    b: u64,
    answers: Vec<(String, bool)>,
}

#[derive(Default)]
struct FakeState {
    sessions: HashMap<String, Value>,
    tickets: HashMap<String, String>,
    clients: HashMap<u64, Client>,
    next_client: u64,
    /// user id -> client, in the order of first connection (a JavaScript Map).
    online: Vec<(String, u64)>,
    rendezvous: HashMap<String, Meeting>,
    lobbies: Vec<Lobby>,
    candidates: HashMap<String, Candidate>,
    declined: HashMap<String, f64>,
    events: Vec<Value>,
    /// Messages from launchers whose text is not what JSON.stringify writes of them (a number as
    /// `1.0` or `5e-6`): the events keep only the values.
    not_javascripts_text: Vec<String>,
}

struct Fake {
    state: Mutex<FakeState>,
    rendezvous_addr: String,
    match_seconds: f64,
    tasks: Mutex<Vec<tokio::task::AbortHandle>>,
}

/// The stand-in Brawlback server (`startFakeBrawlback()`), on free ports of 127.0.0.1.
pub struct FakeBrawlback {
    pub port: u16,
    pub server_url: String,
    pub http_url: String,
    pub rendezvous_addr: String,
    fake: Arc<Fake>,
}

fn user_of(player: i64, name: Option<&str>) -> Value {
    json!({
        "id": format!("test-player-{player}"),
        "username": name.map_or(format!("player{player}"), |n| n.to_lowercase()),
        "display_name": name.map_or(format!("Player {player}"), str::to_string),
        "country_code": "US",
    })
}

fn user_id(user: &Value) -> String {
    user["id"].as_str().unwrap_or("").to_string()
}

impl FakeState {
    fn note(&mut self, event: Value) {
        self.events.push(event);
    }

    fn send(&self, client: u64, message: Value) {
        if let Some(c) = self.clients.get(&client) {
            if !c.destroyed {
                let _ = c.out.send(Out::Frame(encode_frame(0x1, message.to_string().as_bytes())));
            }
        }
    }

    fn uid(&self, client: u64) -> String {
        self.clients.get(&client).map(|c| user_id(&c.user)).unwrap_or_default()
    }

    fn new_session(&mut self, player: i64, name: Option<&str>) -> Value {
        let token = id(24);
        let user = user_of(player, name);
        self.sessions.insert(token.clone(), user.clone());
        json!({ "token": token, "user": user })
    }

    fn pairs(&self, a: u64, b: u64) -> bool {
        let mut key = [self.uid(a), self.uid(b)];
        key.sort();
        if self.declined.get(&key.join("|")).is_some_and(|until| *until > now_ms()) {
            return false;
        }
        let (Some((qa, ca)), Some((qb, cb))) = (&self.clients[&a].queue, &self.clients[&b].queue) else { return false };
        if ca.is_some() || cb.is_some() {
            return false;
        }
        if qa.get("game") != qb.get("game") || qa.get("players") != qb.get("players") {
            return false;
        }
        let accepts = |mine: &Map<String, Value>, theirs: &Map<String, Value>| {
            mine.get("game_hash") == theirs.get("game_hash")
                || mine.get("accepted_game_hashes").and_then(Value::as_array).is_some_and(|list| theirs.get("game_hash").is_some_and(|h| list.contains(h)))
        };
        accepts(qa, qb) && accepts(qb, qa)
    }

    fn propose(&mut self, rendezvous_addr: &str) {
        loop {
            let searching: Vec<u64> = self
                .online
                .iter()
                .map(|(_, c)| *c)
                .filter(|c| self.clients[c].queue.as_ref().is_some_and(|(_, candidate)| candidate.is_none()))
                .collect();
            let mut found = None;
            'outer: for i in 0..searching.len() {
                for j in i + 1..searching.len() {
                    if self.pairs(searching[i], searching[j]) {
                        found = Some((searching[i], searching[j]));
                        break 'outer;
                    }
                }
            }
            let Some((a, b)) = found else { return };
            let candidate_id = id(12);
            let probe_id = id(12);
            let secret = id(12);
            let expires = iso_in(15_000.0);
            let mut meeting = Meeting::default();
            for client in [a, b] {
                let token = id(12);
                meeting.players.push((self.uid(client), token.clone(), None));
                self.clients.get_mut(&client).unwrap().queue.as_mut().unwrap().1 = Some(candidate_id.clone());
                self.send(client, json!({ "type": "queue", "state": "checking" }));
                self.send(
                    client,
                    json!({
                        "type": "match_probe",
                        "candidate_id": candidate_id,
                        "ping_probe_id": probe_id,
                        "ping_probe_token": token,
                        "ping_probe_secret": secret,
                        "ping_rendezvous_addr": rendezvous_addr,
                        "ping_player_id": self.uid(client),
                        "expires_at": expires,
                    }),
                );
            }
            self.rendezvous.insert(probe_id, meeting);
            self.candidates.insert(candidate_id.clone(), Candidate { a, b, answers: Vec::new() });
            let players = json!([self.uid(a), self.uid(b)]);
            self.note(json!({ "event": "match_probe", "candidate": candidate_id, "players": players }));
        }
    }

    fn settle(&mut self, candidate_id: &str, fake: &Fake) {
        let Some(candidate) = self.candidates.get(candidate_id) else { return };
        if candidate.answers.len() < 2 {
            return;
        }
        let candidate = self.candidates.remove(candidate_id).unwrap();
        let (a, b) = (candidate.a, candidate.b);
        if !candidate.answers.iter().all(|(_, ok)| *ok) {
            let mut key = [self.uid(a), self.uid(b)];
            key.sort();
            self.declined.insert(key.join("|"), now_ms() + 10_000.0);
            for client in [a, b] {
                if self.release_candidate(client, candidate_id) {
                    self.send(client, json!({ "type": "queue", "state": "searching" }));
                }
            }
            self.note(json!({ "event": "match_declined", "candidate": candidate_id }));
            self.propose(&fake.rendezvous_addr);
            return;
        }
        let seats: Vec<(u64, Map<String, Value>)> = [a, b].iter().map(|c| (*c, self.clients[c].queue.as_ref().map(|q| q.0.clone()).unwrap_or_default())).collect();
        let game = seats[0].1.get("game").cloned().unwrap_or(Value::Null);
        self.start_match(&seats, game, fake);
    }

    /// Sends `match_found` to `seats` (the first one hosts): a queue's pair, or a room's members.
    fn start_match(&mut self, seats: &[(u64, Map<String, Value>)], game: Value, fake: &Fake) {
        let match_id = id(12);
        let expires = iso_in(fake.match_seconds * 1000.0);
        let roster: Vec<Value> = seats
            .iter()
            .enumerate()
            .map(|(index, (client, proposal))| {
                let user = &self.clients[client].user;
                json!({
                    "player_id": user_id(user),
                    "display_name": user["display_name"],
                    "seat": index + 1,
                    "controller_type": if proposal.get("controller_type") == Some(&json!("wiimote")) { "wiimote" } else { "gamecube" },
                    "controller_tag": proposal.get("controller_tag").filter(|v| !v.is_null()).cloned().unwrap_or(json!("")),
                    "controller_profile": proposal.get("controller_profile").filter(|v| !v.is_null()).cloned().unwrap_or(json!("")),
                })
            })
            .collect();
        let mut meeting = Meeting::default();
        // The host's frame boundary is every peer's; the most careful of the delay modes.
        let frame_boundary = seats[0].1.get("frame_boundary").cloned();
        let modes: Vec<Option<&Value>> = seats.iter().map(|(_, p)| p.get("input_delay_mode")).collect();
        let has = |m: &str| modes.iter().any(|v| *v == Some(&json!(m)));
        let delay_mode = if has("safe") {
            "safe"
        } else if has("normal") {
            "normal"
        } else {
            "aggressive"
        };
        // Buffer frames (rollback_window_override): the largest any player proposed, none when nobody did.
        let buffers: Vec<f64> =
            seats.iter().filter_map(|(_, p)| p.get("rollback_window_override").and_then(Value::as_f64)).filter(|f| f.fract() == 0.0 && f.is_finite()).collect();
        let buffer = buffers.iter().copied().fold(None, |max: Option<f64>, f| Some(max.map_or(f, |m| m.max(f))));
        for (index, (client, _)) in seats.iter().enumerate() {
            let token = id(12);
            meeting.players.push((self.uid(*client), token.clone(), Some(index as i64 + 1)));
            let c = self.clients.get_mut(client).unwrap();
            c.queue = None;
            c.r#match = Some(match_id.clone());
            self.send(*client, json!({ "type": "queue", "state": "idle" }));
            let mut found = Map::new();
            found.insert("type".into(), json!("match_found"));
            found.insert("contract_version".into(), json!(1));
            found.insert("match_id".into(), json!(match_id));
            found.insert("player_id".into(), json!(self.uid(*client)));
            found.insert("seat".into(), json!(index + 1));
            found.insert("players".into(), Value::Array(roster.clone()));
            found.insert("rendezvous_addr".into(), json!(fake.rendezvous_addr));
            found.insert("rendezvous_token".into(), json!(token));
            found.insert("expires_at".into(), json!(expires));
            found.insert("test_solo".into(), json!(false));
            found.insert("game".into(), game.clone());
            found.insert("input_delay_mode".into(), json!(delay_mode));
            if let Some(buffer) = buffer {
                found.insert("rollback_window_override".into(), crate::protocol::num(buffer));
            }
            if let Some(fb) = &frame_boundary {
                found.insert("frame_boundary".into(), fb.clone());
            }
            self.send(*client, Value::Object(found));
        }
        self.rendezvous.insert(match_id.clone(), meeting);
        let players: Vec<Value> = roster.iter().map(|p| p["player_id"].clone()).collect();
        self.note(json!({ "event": "match_found", "match": match_id, "game": game, "players": players }));
    }

    fn lobby_summary(&self, lobby: &Lobby) -> Value {
        json!({
            "id": lobby.id,
            "name": lobby.name,
            "game": lobby.game,
            "game_name": lobby.game_name,
            "players": lobby.members.len(),
            "max_players": crate::protocol::num(lobby.max_players),
            "password_protected": !lobby.password.is_empty(),
            "members": lobby.members.iter().map(|m| self.clients[&m.client].user.clone()).collect::<Vec<_>>(),
        })
    }

    fn send_lobbies(&self, client: u64, query: &str) {
        let wanted = query.trim().to_lowercase();
        let lobbies: Vec<Value> = self.lobbies.iter().filter(|l| wanted.is_empty() || l.name.to_lowercase().contains(&wanted)).map(|l| self.lobby_summary(l)).collect();
        self.send(client, json!({ "type": "game_lobby_list", "query": query, "lobbies": lobbies }));
    }

    fn send_snapshot(&self, at: usize) {
        let lobby = &self.lobbies[at];
        for member in &lobby.members {
            self.send(
                member.client,
                json!({
                    "type": "game_lobby_snapshot",
                    "lobby": self.lobby_summary(lobby),
                    "host_id": self.uid(lobby.members[0].client),
                    "members": lobby.members.iter().map(|m| self.clients[&m.client].user.clone()).collect::<Vec<_>>(),
                }),
            );
        }
    }

    fn lobby_of(&self, client: u64) -> Option<usize> {
        self.lobbies.iter().position(|l| l.members.iter().any(|m| m.client == client))
    }

    /// Takes a player out of their room; the host leaving closes it.
    fn leave_lobby(&mut self, client: u64, tell: bool) {
        let Some(at) = self.lobby_of(client) else { return };
        let was_host = self.lobbies[at].members[0].client == client;
        self.lobbies[at].members.retain(|m| m.client != client);
        if tell {
            self.send(client, json!({ "type": "game_lobby_left" }));
        }
        let (lobby_id, player) = (self.lobbies[at].id.clone(), self.uid(client));
        self.note(json!({ "event": "game_lobby_leave", "player": player, "lobby": lobby_id }));
        if was_host || self.lobbies[at].members.is_empty() {
            let lobby = self.lobbies.remove(at);
            for member in &lobby.members {
                self.send(member.client, json!({ "type": "game_lobby_closed", "lobby_id": lobby.id, "reason": "The host closed the lobby" }));
            }
            self.note(json!({ "event": "game_lobby_closed", "lobby": lobby.id }));
        } else {
            self.send_snapshot(at);
        }
    }

    /// `if (client.queue?.candidate === candidateId) client.queue.candidate = null`: whether it was.
    fn release_candidate(&mut self, client: u64, candidate_id: &str) -> bool {
        match self.clients.get_mut(&client).and_then(|c| c.queue.as_mut()) {
            Some((_, cand)) if cand.as_deref() == Some(candidate_id) => {
                *cand = None;
                true
            }
            _ => false,
        }
    }

    fn leave_queue(&mut self, client: u64, tell: bool) {
        let Some(c) = self.clients.get_mut(&client) else { return };
        let Some((_, candidate_id)) = c.queue.take() else { return };
        if tell {
            self.send(client, json!({ "type": "queue", "state": "idle" }));
        }
        let player = self.uid(client);
        self.note(json!({ "event": "queue_leave", "player": player }));
        if let Some(candidate_id) = candidate_id {
            if let Some(candidate) = self.candidates.remove(&candidate_id) {
                let other = if candidate.a == client { candidate.b } else { candidate.a };
                if self.release_candidate(other, &candidate_id) {
                    self.send(other, json!({ "type": "queue", "state": "searching" }));
                }
            }
        }
    }

    fn on_action(&mut self, client: u64, message: Map<String, Value>, fake: &Fake) {
        let action = message.get("action").and_then(Value::as_str).unwrap_or("").to_string();
        let text = |key: &str| message.get(key).and_then(Value::as_str).map(str::to_string);
        let proposal_of = |m: &Map<String, Value>| {
            let mut p = Map::new();
            for key in ["input_delay_mode", "rollback_window_override", "frame_boundary", "controller_type", "controller_tag", "controller_profile"] {
                if let Some(v) = m.get(key) {
                    p.insert(key.into(), v.clone());
                }
            }
            p
        };
        match action.as_str() {
            "queue_join" => {
                let players = message.get("players").and_then(Value::as_f64);
                if text("mode").as_deref() != Some("unranked") || (players != Some(2.0) && players != Some(4.0)) {
                    return self.send(client, json!({ "type": "error", "error": "Unsupported queue" }));
                }
                let hash = text("game_hash").unwrap_or_default();
                if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                    return self.send(client, json!({ "type": "error", "error": "Invalid game hash" }));
                }
                let accepted = message.get("accepted_game_hashes").and_then(Value::as_array).map_or(0, Vec::len);
                let rollback = message.get("rollback_window_override").cloned().unwrap_or(Value::Null);
                let game = message.get("game").cloned().unwrap_or(Value::Null);
                self.clients.get_mut(&client).unwrap().queue = Some((message, None));
                self.send(client, json!({ "type": "queue", "state": "searching" }));
                let player = self.uid(client);
                self.note(json!({ "event": "queue_join", "player": player, "game": game, "game_hash": hash, "accepted": accepted, "rollback_window_override": rollback }));
                self.propose(&fake.rendezvous_addr);
            }
            "queue_leave" => self.leave_queue(client, true),
            "match_probe_result" => {
                let candidate_id = text("candidate_id").unwrap_or_default();
                let player = self.uid(client);
                let accepted = message.get("accepted") == Some(&Value::Bool(true));
                let Some(candidate) = self.candidates.get_mut(&candidate_id) else { return };
                match candidate.answers.iter_mut().find(|(p, _)| *p == player) {
                    Some(answer) => answer.1 = accepted,
                    None => candidate.answers.push((player.clone(), accepted)),
                }
                let ping = message.get("ping_ms").cloned().unwrap_or(Value::Null);
                self.note(json!({ "event": "match_probe_result", "player": player, "accepted": accepted, "ping_ms": ping }));
                self.settle(&candidate_id, fake);
            }
            "match_ended" => {
                let match_id = message.get("match_id").cloned().unwrap_or(Value::Null);
                let c = self.clients.get_mut(&client).unwrap();
                if c.r#match.as_ref().map(|m| json!(m)) == Some(match_id.clone()) {
                    c.r#match = None;
                }
                let player = self.uid(client);
                self.note(json!({ "event": "match_ended", "player": player, "match": match_id }));
            }
            "game_lobbies_list" => self.send_lobbies(client, &text("query").unwrap_or_default()),
            "game_lobby_create" => {
                if self.lobby_of(client).is_some() {
                    return self.send(client, json!({ "type": "error", "error": "You are already in a lobby" }));
                }
                let max = message.get("max_players").and_then(Value::as_f64).filter(|m| [2.0, 3.0, 4.0].contains(m)).unwrap_or(2.0);
                let Some(game) = text("game").filter(|g| !g.is_empty()) else {
                    return self.send(client, json!({ "type": "error", "error": "Invalid game" }));
                };
                self.leave_queue(client, true);
                let as_text = |v: Option<&Value>| match v {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(s.clone()),
                    Some(other) => Some(other.to_string()),
                };
                let name: String = as_text(message.get("name")).unwrap_or_default().encode_utf16().take(32).collect::<Vec<u16>>().pipe(|u| String::from_utf16_lossy(&u));
                let display = self.clients[&client].user["display_name"].as_str().unwrap_or("").to_string();
                let lobby = Lobby {
                    id: id(12),
                    name: if name.is_empty() { format!("{display}'s Lobby") } else { name },
                    game_name: as_text(message.get("game_name")).unwrap_or_else(|| game.clone()),
                    game,
                    max_players: max,
                    password: as_text(message.get("password")).unwrap_or_default(),
                    members: vec![Member { client, proposal: proposal_of(&message) }],
                };
                let note = json!({ "event": "game_lobby_create", "player": self.uid(client), "lobby": lobby.id, "game": lobby.game });
                self.lobbies.push(lobby);
                self.note(note);
                self.send_snapshot(self.lobbies.len() - 1);
            }
            "game_lobby_join" => {
                let wanted = text("lobby_id").unwrap_or_default();
                let Some(at) = self.lobbies.iter().position(|l| l.id == wanted) else {
                    return self.send(client, json!({ "type": "error", "error": "Lobby not found" }));
                };
                if self.lobby_of(client).is_some() {
                    return self.send(client, json!({ "type": "error", "error": "You are already in a lobby" }));
                }
                let password = match message.get("password") {
                    None | Some(Value::Null) => String::new(),
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => other.to_string(),
                };
                if !self.lobbies[at].password.is_empty() && self.lobbies[at].password != password {
                    return self.send(client, json!({ "type": "error", "error": "Incorrect lobby password" }));
                }
                if self.lobbies[at].members.len() as f64 >= self.lobbies[at].max_players {
                    return self.send(client, json!({ "type": "error", "error": "Lobby is full" }));
                }
                self.leave_queue(client, true);
                let at = self.lobbies.iter().position(|l| l.id == wanted).unwrap();
                self.lobbies[at].members.push(Member { client, proposal: proposal_of(&message) });
                let note = json!({ "event": "game_lobby_join", "player": self.uid(client), "lobby": wanted });
                self.note(note);
                self.send_snapshot(at);
            }
            "game_lobby_leave" => self.leave_lobby(client, true),
            "game_lobby_kick" => {
                let Some(at) = self.lobby_of(client) else { return };
                let target_id = message.get("player_id").cloned();
                let target = self.lobbies[at].members.iter().find(|m| Some(json!(self.uid(m.client))) == target_id).map(|m| m.client);
                if self.lobbies[at].members[0].client != client || target.is_none() || target == Some(client) {
                    return;
                }
                self.leave_lobby(target.unwrap(), true);
            }
            "game_lobby_start" => {
                let at = self.lobby_of(client);
                let Some(at) = at.filter(|at| self.lobbies[*at].members[0].client == client) else {
                    return self.send(client, json!({ "type": "error", "error": "Only the host can start the lobby" }));
                };
                if self.lobbies[at].members.len() < 2 {
                    return self.send(client, json!({ "type": "error", "error": "The lobby needs another player" }));
                }
                let lobby = self.lobbies.remove(at);
                self.note(json!({ "event": "game_lobby_start", "lobby": lobby.id, "game": lobby.game }));
                let seats: Vec<(u64, Map<String, Value>)> = lobby.members.iter().map(|m| (m.client, m.proposal.clone())).collect();
                self.start_match(&seats, json!(lobby.game), fake);
            }
            "availability_update" => {
                let availability = if text("availability").as_deref() == Some("away") { "away" } else { "online" };
                self.clients.get_mut(&client).unwrap().availability = availability.into();
                let player = self.uid(client);
                self.note(json!({ "event": "availability", "player": player, "availability": availability }));
            }
            _ => {}
        }
    }

    /// The connection is gone (`gone()`).
    fn gone(&mut self, client: u64) {
        let uid = self.uid(client);
        if !self.online.iter().any(|(u, c)| *u == uid && *c == client) {
            return;
        }
        self.leave_queue(client, false);
        self.leave_lobby(client, false);
        self.online.retain(|(u, _)| *u != uid);
        self.note(json!({ "event": "disconnected", "player": uid }));
    }
}

/// `x.pipe(f)`: `f(x)`.
trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> Pipe for T {}

/// A connection the stand-in took: TCP, or a named pipe ([`FakeBrawlback::start_on_pipe`]).
trait Socket: AsyncRead + AsyncWrite + Send + Unpin + 'static {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin + 'static> Socket for T {}

impl FakeBrawlback {
    /// `startFakeBrawlback({ port: 0 })`.
    pub async fn start() -> FakeBrawlback {
        let listener = TcpListener::bind("0.0.0.0:0").await.expect("the server's socket");
        let port = listener.local_addr().unwrap().port();
        Self::start_with(port, move |fake| async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { continue };
                let _ = stream.set_nodelay(true);
                let task = tokio::spawn(serve(fake.clone(), stream));
                fake.tasks.lock().unwrap().push(task.abort_handle());
            }
        })
        .await
    }

    /// The same behind a named pipe: `behind(port, pipe)` is to have connections to that port of 127.0.0.1 go to
    /// the pipe (ppo-http's `conn::test_ports`, a feature only tests have; tests/fake). The rendezvous stays UDP.
    #[cfg(windows)]
    pub async fn start_on_pipe(behind: impl FnOnce(u16, String)) -> FakeBrawlback {
        use std::sync::atomic::{AtomicU16, Ordering};
        use tokio::net::windows::named_pipe::ServerOptions;
        static NEXT: AtomicU16 = AtomicU16::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let pipe = format!(r"\\.\pipe\ppo-brawlback-test-{}-{n}", std::process::id());
        let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&pipe).expect("the server's pipe");
        let port = 42000 + n;
        behind(port, pipe.clone());
        Self::start_with(port, move |fake| async move {
            loop {
                let connected = waiting.connect().await;
                let next = ServerOptions::new().create(&pipe).expect("the server's next pipe");
                let stream = std::mem::replace(&mut waiting, next);
                if connected.is_ok() {
                    let task = tokio::spawn(serve(fake.clone(), stream));
                    fake.tasks.lock().unwrap().push(task.abort_handle());
                }
            }
        })
        .await
    }

    async fn start_with<A: std::future::Future<Output = ()> + Send + 'static>(port: u16, accept: impl FnOnce(Arc<Fake>) -> A) -> FakeBrawlback {
        let udp = Arc::new(UdpSocket::bind("0.0.0.0:0").await.expect("the rendezvous' socket"));
        let udp_port = udp.local_addr().unwrap().port();
        let rendezvous_addr = format!("127.0.0.1:{udp_port}");
        let fake = Arc::new(Fake { state: Mutex::default(), rendezvous_addr: rendezvous_addr.clone(), match_seconds: 120.0, tasks: Mutex::default() });
        let udp_task = tokio::spawn(rendezvous(fake.clone(), udp));
        let accept = tokio::spawn(accept(fake.clone()));
        fake.tasks.lock().unwrap().extend([udp_task.abort_handle(), accept.abort_handle()]);
        FakeBrawlback { port, server_url: format!("ws://127.0.0.1:{port}"), http_url: format!("http://127.0.0.1:{port}"), rendezvous_addr, fake }
    }

    /// What happened so far (`events`).
    pub fn events(&self) -> Vec<Value> {
        self.fake.state.lock().unwrap().events.clone()
    }

    /// The messages launchers sent whose text is not what JavaScript's `JSON.stringify` writes of
    /// them (`ws.send(JSON.stringify(message))`); none for a launcher that writes as JavaScript does.
    pub fn messages_not_as_javascript_writes(&self) -> Vec<String> {
        self.fake.state.lock().unwrap().not_javascripts_text.clone()
    }

    /// Players connected right now, and what each is doing.
    pub fn players(&self) -> Vec<FakePlayer> {
        let state = self.fake.state.lock().unwrap();
        state
            .online
            .iter()
            .map(|(_, c)| {
                let client = &state.clients[c];
                FakePlayer {
                    id: user_id(&client.user),
                    queue: match &client.queue {
                        Some((_, Some(_))) => "checking",
                        Some(_) => "searching",
                        None => "idle",
                    }
                    .into(),
                    r#match: client.r#match.clone(),
                    availability: client.availability.clone(),
                }
            })
            .collect()
    }

    /// The rooms open right now.
    pub fn lobbies(&self) -> Vec<Value> {
        let state = self.fake.state.lock().unwrap();
        state.lobbies.iter().map(|l| state.lobby_summary(l)).collect()
    }

    /// Ends a match from the server's side, as when the other player never shows up.
    pub fn cancel_match(&self, match_id: &str, reason: Option<&str>) {
        let mut state = self.fake.state.lock().unwrap();
        let ids: Vec<u64> = state.online.iter().map(|(_, c)| *c).collect();
        for c in ids {
            if state.clients[&c].r#match.as_deref() == Some(match_id) {
                state.clients.get_mut(&c).unwrap().r#match = None;
                state.send(c, json!({ "type": "match_cancelled", "match_id": match_id, "reason": reason.unwrap_or("The match was cancelled") }));
            }
        }
    }

    /// Drops every connection and stops listening.
    pub async fn close(&self) {
        {
            let mut state = self.fake.state.lock().unwrap();
            let ids: Vec<u64> = state.online.iter().map(|(_, c)| *c).collect();
            for c in ids {
                let client = state.clients.get_mut(&c).unwrap();
                client.destroyed = true;
                let _ = client.out.send(Out::Destroy);
            }
        }
        // Let the writers see it before their tasks go.
        tokio::time::sleep(Duration::from_millis(20)).await;
        for task in self.fake.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

impl Drop for FakeBrawlback {
    fn drop(&mut self) {
        for task in self.fake.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

async fn rendezvous(fake: Arc<Fake>, udp: Arc<UdpSocket>) {
    let mut buffer = vec![0u8; 65536];
    loop {
        let Ok((n, source)) = udp.recv_from(&mut buffer).await else { continue };
        let Ok(message) = serde_json::from_slice::<Value>(&buffer[..n]) else { continue };
        if message["type"] != "register" {
            continue;
        }
        let mut sends: Vec<(Vec<u8>, SocketAddr)> = Vec::new();
        {
            let mut guard = fake.state.lock().unwrap();
            let state = &mut *guard;
            let match_id = message["match_id"].as_str().unwrap_or("").to_string();
            let player = message["player_id"].as_str().unwrap_or("").to_string();
            let Some(meeting) = state.rendezvous.get_mut(&match_id) else { continue };
            let Some((_, token, _)) = meeting.players.iter().find(|(p, _, _)| *p == player) else { continue };
            if message["token"].as_str() != Some(token.as_str()) {
                continue;
            }
            let local = message.get("local_endpoint").cloned().unwrap_or(Value::Null);
            let mut note = None;
            let mut announced = None;
            match meeting.registered.iter_mut().find(|(p, _, _)| *p == player) {
                Some(entry) => {
                    entry.1 = source;
                    entry.2 = local;
                }
                None => {
                    note = Some(json!({ "event": "register", "id": match_id, "player": player, "from": source.to_string() }));
                    meeting.registered.push((player.clone(), source, local));
                }
            }
            if meeting.registered.len() >= meeting.players.len() {
                // Players behind one address (one PC, one home network) reach each other at their own
                // addresses; everyone else at the address the server saw them from.
                let first_ip = meeting.registered[0].1.ip();
                let same_address = meeting.registered.iter().all(|(_, s, _)| s.ip() == first_ip);
                let players: Vec<Value> = meeting
                    .players
                    .iter()
                    .map(|(id, _, seat)| {
                        let (_, seen, local) = meeting.registered.iter().find(|(p, _, _)| p == id).unwrap();
                        let endpoint = match local {
                            Value::String(l) if same_address && !l.is_empty() => l.clone(),
                            _ => seen.to_string(),
                        };
                        let mut p = Map::new();
                        p.insert("player_id".into(), json!(id));
                        if let Some(seat) = seat {
                            p.insert("seat".into(), json!(seat));
                        }
                        p.insert("endpoint".into(), json!(endpoint));
                        Value::Object(p)
                    })
                    .collect();
                let manifest = json!({ "type": "manifest", "match_id": match_id, "players": players }).to_string().into_bytes();
                for (_, source, _) in &meeting.registered {
                    sends.push((manifest.clone(), *source));
                }
                if !meeting.announced {
                    meeting.announced = true;
                    announced = Some(players);
                }
            }
            if let Some(n) = note {
                state.note(n);
            }
            if let Some(players) = announced {
                state.note(json!({ "event": "manifest", "id": match_id, "players": players }));
            }
        }
        for (bytes, to) in sends {
            let _ = udp.send_to(&bytes, to).await;
        }
    }
}

/// An HTTP request's head and body as the server reads it.
struct HttpRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

async fn read_request(stream: &mut impl Socket, buffer: &mut Vec<u8>) -> Option<HttpRequest> {
    let head_end = loop {
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let mut piece = [0u8; 4096];
        let n = stream.read(&mut piece).await.ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&piece[..n]);
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let length: usize = headers.iter().find(|(n, _)| n == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut rest = buffer.split_off(head_end + 4);
    while rest.len() < length {
        let mut piece = [0u8; 4096];
        let n = stream.read(&mut piece).await.ok()?;
        if n == 0 {
            return None;
        }
        rest.extend_from_slice(&piece[..n]);
    }
    *buffer = rest.split_off(length);
    Some(HttpRequest { method, target, headers, body: rest })
}

fn reply(status: u16, body: &Value) -> Vec<u8> {
    let text = body.to_string();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        _ => "Not Found",
    };
    format!("HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nConnection: keep-alive\r\n\r\n{text}", text.len()).into_bytes()
}

fn bearer(request: &HttpRequest) -> String {
    let auth = request.header("authorization").unwrap_or("");
    auth.strip_prefix("Bearer ").unwrap_or(auth).to_string()
}

async fn serve(fake: Arc<Fake>, mut stream: impl Socket) {
    let mut buffer = Vec::new();
    loop {
        let Some(request) = read_request(&mut stream, &mut buffer).await else { return };
        if request.header("upgrade").is_some() {
            return upgrade(fake, stream, request, buffer).await;
        }
        let path = request.target.split('?').next().unwrap_or("").to_string();
        let body: Value = serde_json::from_slice(if request.body.is_empty() { b"{}" } else { &request.body }).unwrap_or(json!({}));
        let answer = {
            let mut state = fake.state.lock().unwrap();
            match (request.method.as_str(), path.as_str()) {
                ("POST", "/v1/test/session") => {
                    let player = body.get("player").and_then(Value::as_f64).unwrap_or(f64::NAN);
                    if player.fract() != 0.0 || !(1.0..=99.0).contains(&player) {
                        reply(400, &json!({ "error": "Invalid player" }))
                    } else {
                        let name: String = body.get("name").and_then(Value::as_str).map(|n| n.trim().chars().take(32).collect()).unwrap_or_default();
                        let session = state.new_session(player as i64, (!name.is_empty()).then_some(name.as_str()));
                        reply(200, &session)
                    }
                }
                ("POST", "/v1/accounts/session") => match body.get("code").and_then(Value::as_str) {
                    Some(code) if !code.is_empty() => reply(200, &state.new_session(1, None)),
                    _ => reply(400, &json!({ "error": "Authentication failed" })),
                },
                ("GET", "/v1/account/profile") => match state.sessions.get(&bearer(&request)) {
                    Some(user) => reply(200, &json!({ "user": user })),
                    None => reply(401, &json!({ "error": "unauthorized" })),
                },
                ("DELETE", "/v1/accounts/session") => {
                    state.sessions.remove(&bearer(&request));
                    reply(200, &json!({}))
                }
                ("POST", "/v1/ws-ticket") => {
                    let token = bearer(&request);
                    if state.sessions.contains_key(&token) {
                        let ticket = id(16);
                        state.tickets.insert(ticket.clone(), token);
                        reply(200, &json!({ "ticket": ticket }))
                    } else {
                        reply(401, &json!({ "error": "unauthorized" }))
                    }
                }
                _ => reply(404, &json!({ "error": "not found" })),
            }
        };
        if stream.write_all(&answer).await.is_err() {
            return;
        }
    }
}

async fn upgrade(fake: Arc<Fake>, mut stream: impl Socket, request: HttpRequest, leftover: Vec<u8>) {
    use base64::Engine;
    use sha1::Digest;
    let url = url::Url::parse(&format!("http://localhost{}", request.target)).ok();
    let ticket = url.as_ref().and_then(|u| u.query_pairs().find(|(k, _)| k == "ticket").map(|(_, v)| v.into_owned())).unwrap_or_default();
    let (tx, mut rx) = mpsc::unbounded_channel::<Out>();
    let client = {
        let mut state = fake.state.lock().unwrap();
        let user = state.tickets.get(&ticket).and_then(|token| state.sessions.get(token)).cloned();
        let key = request.header("sec-websocket-key");
        match (url.as_ref().map(|u| u.path() == "/v1/ws"), user, key) {
            (Some(true), Some(user), Some(key)) => {
                state.tickets.remove(&ticket);
                let accept = base64::engine::general_purpose::STANDARD.encode(sha1::Sha1::digest(format!("{key}{WS_GUID}").as_bytes()));
                let _ = tx.send(Out::Frame(
                    format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").into_bytes(),
                ));
                state.next_client += 1;
                let cid = state.next_client;
                let uid = user_id(&user);
                state.clients.insert(cid, Client { user: user.clone(), queue: None, r#match: None, availability: "online".into(), out: tx.clone(), destroyed: false });
                // One connection per account: a newer one replaces the older.
                if let Some(&(_, previous)) = state.online.iter().find(|(u, _)| *u == uid) {
                    state.leave_queue(previous, false);
                    state.leave_lobby(previous, false);
                    let p = state.clients.get_mut(&previous).unwrap();
                    p.destroyed = true;
                    let _ = p.out.send(Out::Destroy);
                    state.online.iter_mut().find(|(u, _)| *u == uid).unwrap().1 = cid;
                } else {
                    state.online.push((uid.clone(), cid));
                }
                state.note(json!({ "event": "connected", "player": uid }));
                let users: Vec<Value> = state.online.iter().map(|(_, c)| state.clients[c].user.clone()).collect();
                let count = state.online.len();
                state.send(
                    cid,
                    json!({
                        "type": "hello",
                        "user": user,
                        "status": { "activity": "available", "availability": "online" },
                        "lobby": "global",
                        "rendezvous": fake.rendezvous_addr,
                        "users": users,
                        "online_count": count,
                        "history": [],
                        "chat_enabled": true,
                    }),
                );
                Some(cid)
            }
            _ => None,
        }
    };
    let Some(client) = client else {
        let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\n\r\n").await;
        let _ = stream.shutdown().await;
        return;
    };
    let (mut reader, mut writer) = tokio::io::split(stream);
    let writer_task = tokio::spawn(async move {
        while let Some(out) = rx.recv().await {
            match out {
                Out::Frame(bytes) => {
                    if writer.write_all(&bytes).await.is_err() {
                        return;
                    }
                }
                Out::End(bytes) => {
                    let _ = writer.write_all(&bytes).await;
                    let _ = writer.shutdown().await;
                    return;
                }
                Out::Destroy => {
                    let _ = writer.shutdown().await;
                    return;
                }
            }
        }
    });
    let mut buffered = leftover;
    let mut piece = vec![0u8; 16384];
    'read: loop {
        let (frames, rest) = match crate::ws_client::decode_frames(&buffered, 1024 * 1024) {
            Ok(decoded) => decoded,
            Err(_) => {
                let _ = tx.send(Out::Destroy);
                break 'read;
            }
        };
        buffered.drain(..buffered.len() - rest);
        for frame in frames {
            match frame.opcode {
                0x8 => {
                    let _ = tx.send(Out::End(encode_frame(0x8, &[])));
                    break 'read;
                }
                0x9 => {
                    let _ = tx.send(Out::Frame(encode_frame(0xa, &frame.payload)));
                }
                0x1 => {
                    let mut state = fake.state.lock().unwrap();
                    let text = String::from_utf8_lossy(&frame.payload);
                    if !ppo_common::js_json::is_stringify_text(&text, 0) {
                        state.not_javascripts_text.push(text.into_owned());
                    }
                    match serde_json::from_slice::<Value>(&frame.payload) {
                        Err(_) => state.send(client, json!({ "type": "error", "error": "Invalid message" })),
                        Ok(Value::Object(message)) if message.get("action").is_some_and(Value::is_string) => state.on_action(client, message, &fake),
                        Ok(_) => {}
                    }
                }
                _ => {}
            }
        }
        if tx.is_closed() {
            break;
        }
        tokio::select! {
            read = reader.read(&mut piece) => match read {
                Ok(0) | Err(_) => break,
                Ok(n) => buffered.extend_from_slice(&piece[..n]),
            },
            _ = tx.closed() => break,
        }
    }
    {
        let mut state = fake.state.lock().unwrap();
        state.gone(client);
        if let Some(c) = state.clients.get_mut(&client) {
            c.destroyed = true;
        }
    }
    let _ = writer_task.await;
}
