// A stand-in for Brawlback's matchmaking server, for staging (docs/design/brawlback-crossplay.md;
// the launcher's tests have one that answers the same way, FakeBrawlback in
// launcher/src-tauri/crates/brawlback/src/testing.rs). It speaks what Brawlback's client v1.0.0 speaks:
//
//   HTTP   POST /v1/test/session {player, name?} -> {token, user}   (numbered test players)
//          POST /v1/accounts/session {code, ...}  -> {token, user}   (any code: test player 1)
//          GET  /v1/account/profile               -> {user}
//          DELETE /v1/accounts/session
//          POST /v1/ws-ticket                     -> {ticket}
//   WS     /v1/ws?ticket=   hello, queue, match_probe, match_found, match_cancelled
//          actions queue_join, queue_leave, match_probe_result, match_ended, availability_update
//          rooms: game_lobbies_list, game_lobby_create / join / leave / kick / start ->
//          game_lobby_list, game_lobby_snapshot, game_lobby_left, game_lobby_closed, match_found
//   UDP    the rendezvous: {"type":"register", match_id, player_id, token, local_endpoint}
//          answered with {"type":"manifest", match_id, players:[{player_id, seat, endpoint}]}
//          once every player of that match (or connection check) has registered.
//
// Two queued players pair when each one's accepted game hashes include the other's game hash (or
// the hashes are equal), as Brawlback's game-configs README says its server does. What the real
// server does beyond that (ping limits, rating, timeouts) is not copied.
//
// Run:  node tools/staging/fake_brawlback.mjs [--port 18590] [--host 127.0.0.1]
// It prints one JSON line with its addresses, then a line per event.

import { createHash, randomBytes } from "node:crypto";
import dgram from "node:dgram";
import http from "node:http";
import { pathToFileURL } from "node:url";

const WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

function encodeFrame(opcode, payload) {
  const length = payload.length;
  let header;
  if (length < 126) {
    header = Buffer.from([0x80 | opcode, length]);
  } else if (length < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x80 | opcode;
    header[1] = 126;
    header.writeUInt16BE(length, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x80 | opcode;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(length), 2);
  }
  return Buffer.concat([header, payload]);
}

/** Whole frames off the front of `buffer` (clients mask theirs), and the rest. */
function decodeFrames(buffer) {
  const frames = [];
  let offset = 0;
  for (;;) {
    if (buffer.length - offset < 2) break;
    const masked = (buffer[offset + 1] & 0x80) !== 0;
    let length = buffer[offset + 1] & 0x7f;
    let header = 2;
    if (length === 126) {
      if (buffer.length - offset < 4) break;
      length = buffer.readUInt16BE(offset + 2);
      header = 4;
    } else if (length === 127) {
      if (buffer.length - offset < 10) break;
      length = Number(buffer.readBigUInt64BE(offset + 2));
      header = 10;
    }
    if (length > 1024 * 1024) throw new Error("frame too long");
    const total = header + (masked ? 4 : 0) + length;
    if (buffer.length - offset < total) break;
    const payload = Buffer.from(buffer.subarray(offset + header + (masked ? 4 : 0), offset + total));
    if (masked) {
      const key = buffer.subarray(offset + header, offset + header + 4);
      for (let i = 0; i < length; i++) payload[i] ^= key[i & 3];
    }
    frames.push({ opcode: buffer[offset] & 0x0f, payload });
    offset += total;
  }
  return { frames, rest: buffer.subarray(offset) };
}

const id = (bytes = 12) => randomBytes(bytes).toString("hex");

/**
 * Starts the stand-in. `host` is what clients are told the rendezvous is at.
 * Returns its addresses, `close()`, and `events` (what happened, for tests).
 */
export async function startFakeBrawlback({ port = 0, host = "127.0.0.1", log = () => {}, matchSeconds = 120 } = {}) {
  /** token -> user */
  const sessions = new Map();
  /** ws ticket -> token */
  const tickets = new Map();
  /** user id -> {user, send, queue: null | {...}, socket} */
  const online = new Map();
  /** rendezvous id (a match's or a connection check's) -> {players: Map<player_id, {token, seat}>, registered: Map} */
  const rendezvous = new Map();
  /** room id -> {id, name, game, gameName, maxPlayers, password, members: [{client, proposal}]} (the first hosts) */
  const lobbies = new Map();
  /** candidate id -> {a, b, answers: Map<user id, boolean>} */
  const candidates = new Map();
  /** pairs that declined each other: not proposed again for a while. "a|b" -> until (ms) */
  const declined = new Map();
  const events = [];
  const note = (event) => {
    events.push(event);
    log(JSON.stringify(event));
  };

  // A name (staging: the profile's staging account) in place of "Player N".
  const userOf = (player, name) => ({
    id: `test-player-${player}`,
    username: name ? name.toLowerCase() : `player${player}`,
    display_name: name || `Player ${player}`,
    country_code: "US",
  });
  const newSession = (player, name) => {
    const token = id(24);
    const user = userOf(player, name);
    sessions.set(token, user);
    return { token, user };
  };

  // ---- UDP rendezvous ----
  const udp = dgram.createSocket("udp4");
  await new Promise((resolve, reject) => {
    udp.once("error", reject);
    udp.bind(port, resolve);
  });
  const udpPort = udp.address().port;
  const rendezvousAddr = `${host}:${udpPort}`;
  udp.on("message", (data, source) => {
    let message;
    try {
      message = JSON.parse(data.toString("utf8"));
    } catch {
      return;
    }
    if (message?.type !== "register") return;
    const meeting = rendezvous.get(message.match_id);
    const expected = meeting?.players.get(message.player_id);
    if (!meeting || !expected || expected.token !== message.token) return;
    if (!meeting.registered.has(message.player_id)) {
      note({ event: "register", id: message.match_id, player: message.player_id, from: `${source.address}:${source.port}` });
    }
    meeting.registered.set(message.player_id, { source, local: message.local_endpoint });
    if (meeting.registered.size < meeting.players.size) return;
    // Players behind one address (one PC, one home network) reach each other at their own
    // addresses; everyone else at the address the server saw them from.
    const addresses = new Set([...meeting.registered.values()].map((entry) => entry.source.address));
    const sameAddress = addresses.size === 1;
    const players = [...meeting.players.entries()].map(([playerId, { seat }]) => {
      const entry = meeting.registered.get(playerId);
      const seen = `${entry.source.address}:${entry.source.port}`;
      return {
        player_id: playerId,
        ...(seat ? { seat } : {}),
        endpoint: sameAddress && typeof entry.local === "string" && entry.local ? entry.local : seen,
      };
    });
    const manifest = Buffer.from(JSON.stringify({ type: "manifest", match_id: message.match_id, players }));
    for (const entry of meeting.registered.values()) {
      udp.send(manifest, entry.source.port, entry.source.address);
    }
    if (!meeting.announced) {
      meeting.announced = true;
      note({ event: "manifest", id: message.match_id, players });
    }
  });

  // ---- matchmaking ----
  const pairs = (a, b) => {
    const until = declined.get([a.user.id, b.user.id].sort().join("|"));
    if (until && until > Date.now()) return false;
    const qa = a.queue;
    const qb = b.queue;
    if (!qa || !qb || qa.candidate || qb.candidate) return false;
    if (qa.game !== qb.game || qa.players !== qb.players) return false;
    const accepts = (mine, theirs) =>
      mine.game_hash === theirs.game_hash || (mine.accepted_game_hashes ?? []).includes(theirs.game_hash);
    return accepts(qa, qb) && accepts(qb, qa);
  };
  const propose = () => {
    const searching = [...online.values()].filter((client) => client.queue && !client.queue.candidate);
    for (let i = 0; i < searching.length; i++) {
      for (let j = i + 1; j < searching.length; j++) {
        const a = searching[i];
        const b = searching[j];
        if (!pairs(a, b)) continue;
        const candidateId = id();
        const probeId = id();
        const secret = id();
        const expires = new Date(Date.now() + 15_000).toISOString();
        const meeting = { players: new Map(), registered: new Map() };
        rendezvous.set(probeId, meeting);
        candidates.set(candidateId, { a, b, answers: new Map() });
        for (const client of [a, b]) {
          const token = id();
          meeting.players.set(client.user.id, { token });
          client.queue.candidate = candidateId;
          client.send({ type: "queue", state: "checking" });
          client.send({
            type: "match_probe",
            candidate_id: candidateId,
            ping_probe_id: probeId,
            ping_probe_token: token,
            ping_probe_secret: secret,
            ping_rendezvous_addr: rendezvousAddr,
            ping_player_id: client.user.id,
            expires_at: expires,
          });
        }
        note({ event: "match_probe", candidate: candidateId, players: [a.user.id, b.user.id] });
        return propose();
      }
    }
  };
  const settle = (candidateId) => {
    const candidate = candidates.get(candidateId);
    if (!candidate || candidate.answers.size < 2) return;
    candidates.delete(candidateId);
    const { a, b } = candidate;
    const accepted = [...candidate.answers.values()].every(Boolean);
    if (!accepted) {
      declined.set([a.user.id, b.user.id].sort().join("|"), Date.now() + 10_000);
      for (const client of [a, b]) {
        if (client.queue?.candidate === candidateId) {
          client.queue.candidate = null;
          client.send({ type: "queue", state: "searching" });
        }
      }
      note({ event: "match_declined", candidate: candidateId });
      propose();
      return;
    }
    startMatch(
      [a, b].map((client) => ({ client, proposal: client.queue })),
      a.queue.game,
    );
  };
  /** Sends `match_found` to `seats` (the first one hosts): a queue's pair, or a room's members. */
  const startMatch = (seats, game) => {
    const matchId = id();
    const expires = new Date(Date.now() + matchSeconds * 1000).toISOString();
    const roster = seats.map(({ client, proposal }, index) => ({
      player_id: client.user.id,
      display_name: client.user.display_name,
      seat: index + 1,
      controller_type: proposal.controller_type === "wiimote" ? "wiimote" : "gamecube",
      controller_tag: proposal.controller_tag ?? "",
      controller_profile: proposal.controller_profile ?? "",
    }));
    const meeting = { players: new Map(), registered: new Map() };
    rendezvous.set(matchId, meeting);
    // The host's frame boundary is every peer's; the most careful of the delay modes.
    const frameBoundary = seats[0].proposal.frame_boundary;
    const modes = seats.map(({ proposal }) => proposal.input_delay_mode);
    const delayMode = modes.includes("safe") ? "safe" : modes.includes("normal") ? "normal" : "aggressive";
    // Buffer frames (rollback_window_override): the largest any player proposed, none when nobody did. How
    // Brawlback's own server settles them is not public; their own test proposes the same value for everyone.
    const buffers = seats
      .map(({ proposal }) => proposal.rollback_window_override)
      .filter((frames) => Number.isInteger(frames));
    const buffer = buffers.length > 0 ? Math.max(...buffers) : undefined;
    seats.forEach(({ client }, index) => {
      const token = id();
      meeting.players.set(client.user.id, { token, seat: index + 1 });
      client.queue = null;
      client.match = matchId;
      client.send({ type: "queue", state: "idle" });
      client.send({
        type: "match_found",
        contract_version: 1,
        match_id: matchId,
        player_id: client.user.id,
        seat: index + 1,
        players: roster,
        rendezvous_addr: rendezvousAddr,
        rendezvous_token: token,
        expires_at: expires,
        test_solo: false,
        game,
        input_delay_mode: delayMode,
        ...(buffer !== undefined ? { rollback_window_override: buffer } : {}),
        frame_boundary: frameBoundary,
      });
    });
    note({ event: "match_found", match: matchId, game, players: roster.map((player) => player.player_id) });
  };

  // ---- rooms ("game lobbies") ----
  const lobbySummary = (lobby) => ({
    id: lobby.id,
    name: lobby.name,
    game: lobby.game,
    game_name: lobby.gameName,
    players: lobby.members.length,
    max_players: lobby.maxPlayers,
    password_protected: lobby.password !== "",
    members: lobby.members.map((member) => member.client.user),
  });
  const sendLobbies = (client, query = "") => {
    const wanted = query.trim().toLowerCase();
    client.send({
      type: "game_lobby_list",
      query,
      lobbies: [...lobbies.values()]
        .filter((lobby) => !wanted || lobby.name.toLowerCase().includes(wanted))
        .map(lobbySummary),
    });
  };
  const sendSnapshot = (lobby) => {
    for (const member of lobby.members) {
      member.client.send({
        type: "game_lobby_snapshot",
        lobby: lobbySummary(lobby),
        host_id: lobby.members[0].client.user.id,
        members: lobby.members.map((other) => other.client.user),
      });
    }
  };
  const lobbyOf = (client) => [...lobbies.values()].find((lobby) => lobby.members.some((m) => m.client === client));
  /** Takes a player out of their room; the host leaving closes it. */
  const leaveLobby = (client, tell) => {
    const lobby = lobbyOf(client);
    if (!lobby) return;
    const wasHost = lobby.members[0].client === client;
    lobby.members = lobby.members.filter((member) => member.client !== client);
    if (tell) client.send({ type: "game_lobby_left" });
    note({ event: "game_lobby_leave", player: client.user.id, lobby: lobby.id });
    if (wasHost || lobby.members.length === 0) {
      lobbies.delete(lobby.id);
      for (const member of lobby.members) {
        member.client.send({ type: "game_lobby_closed", lobby_id: lobby.id, reason: "The host closed the lobby" });
      }
      note({ event: "game_lobby_closed", lobby: lobby.id });
    } else {
      sendSnapshot(lobby);
    }
  };
  const proposalOf = (message) => ({
    input_delay_mode: message.input_delay_mode,
    rollback_window_override: message.rollback_window_override,
    frame_boundary: message.frame_boundary,
    controller_type: message.controller_type,
    controller_tag: message.controller_tag,
    controller_profile: message.controller_profile,
  });
  const leaveQueue = (client, tell) => {
    if (!client.queue) return;
    const candidateId = client.queue.candidate;
    client.queue = null;
    if (tell) client.send({ type: "queue", state: "idle" });
    note({ event: "queue_leave", player: client.user.id });
    const candidate = candidateId ? candidates.get(candidateId) : null;
    if (candidate) {
      candidates.delete(candidateId);
      const other = candidate.a === client ? candidate.b : candidate.a;
      if (other.queue?.candidate === candidateId) {
        other.queue.candidate = null;
        other.send({ type: "queue", state: "searching" });
      }
    }
  };
  const onAction = (client, message) => {
    switch (message.action) {
      case "queue_join": {
        if (message.mode !== "unranked" || (message.players !== 2 && message.players !== 4)) {
          client.send({ type: "error", error: "Unsupported queue" });
          return;
        }
        if (typeof message.game_hash !== "string" || !/^[0-9a-f]{64}$/.test(message.game_hash)) {
          client.send({ type: "error", error: "Invalid game hash" });
          return;
        }
        client.queue = { ...message, candidate: null };
        client.send({ type: "queue", state: "searching" });
        note({
          event: "queue_join",
          player: client.user.id,
          game: message.game,
          game_hash: message.game_hash,
          accepted: (message.accepted_game_hashes ?? []).length,
          rollback_window_override: message.rollback_window_override ?? null,
        });
        propose();
        return;
      }
      case "queue_leave":
        leaveQueue(client, true);
        return;
      case "match_probe_result": {
        const candidate = candidates.get(message.candidate_id);
        if (!candidate) return;
        candidate.answers.set(client.user.id, message.accepted === true);
        note({
          event: "match_probe_result",
          player: client.user.id,
          accepted: message.accepted === true,
          ping_ms: message.ping_ms ?? null,
        });
        settle(message.candidate_id);
        return;
      }
      case "match_ended":
        if (client.match === message.match_id) client.match = null;
        note({ event: "match_ended", player: client.user.id, match: message.match_id });
        return;
      case "game_lobbies_list":
        sendLobbies(client, typeof message.query === "string" ? message.query : "");
        return;
      case "game_lobby_create": {
        if (lobbyOf(client)) return client.send({ type: "error", error: "You are already in a lobby" });
        const maxPlayers = [2, 3, 4].includes(message.max_players) ? message.max_players : 2;
        if (typeof message.game !== "string" || !message.game) {
          return client.send({ type: "error", error: "Invalid game" });
        }
        leaveQueue(client, true);
        const lobby = {
          id: id(),
          name: String(message.name ?? "").slice(0, 32) || `${client.user.display_name}'s Lobby`,
          game: message.game,
          gameName: String(message.game_name ?? message.game),
          maxPlayers,
          password: String(message.password ?? ""),
          members: [{ client, proposal: proposalOf(message) }],
        };
        lobbies.set(lobby.id, lobby);
        note({ event: "game_lobby_create", player: client.user.id, lobby: lobby.id, game: lobby.game });
        sendSnapshot(lobby);
        return;
      }
      case "game_lobby_join": {
        const lobby = lobbies.get(message.lobby_id);
        if (!lobby) return client.send({ type: "error", error: "Lobby not found" });
        if (lobbyOf(client)) return client.send({ type: "error", error: "You are already in a lobby" });
        if (lobby.password !== "" && lobby.password !== String(message.password ?? "")) {
          return client.send({ type: "error", error: "Incorrect lobby password" });
        }
        if (lobby.members.length >= lobby.maxPlayers) return client.send({ type: "error", error: "Lobby is full" });
        leaveQueue(client, true);
        lobby.members.push({ client, proposal: proposalOf(message) });
        note({ event: "game_lobby_join", player: client.user.id, lobby: lobby.id });
        sendSnapshot(lobby);
        return;
      }
      case "game_lobby_leave":
        leaveLobby(client, true);
        return;
      case "game_lobby_kick": {
        const lobby = lobbyOf(client);
        const target = lobby?.members.find((member) => member.client.user.id === message.player_id);
        if (!lobby || lobby.members[0].client !== client || !target || target.client === client) return;
        leaveLobby(target.client, true);
        return;
      }
      case "game_lobby_start": {
        const lobby = lobbyOf(client);
        if (!lobby || lobby.members[0].client !== client) {
          return client.send({ type: "error", error: "Only the host can start the lobby" });
        }
        if (lobby.members.length < 2) return client.send({ type: "error", error: "The lobby needs another player" });
        lobbies.delete(lobby.id);
        note({ event: "game_lobby_start", lobby: lobby.id, game: lobby.game });
        startMatch(lobby.members, lobby.game);
        return;
      }
      case "availability_update":
        client.availability = message.availability === "away" ? "away" : "online";
        note({ event: "availability", player: client.user.id, availability: client.availability });
        return;
      default:
        return;
    }
  };

  // ---- HTTP + WebSocket ----
  const readBody = (request) =>
    new Promise((resolve) => {
      const parts = [];
      request.on("data", (part) => parts.push(part));
      request.on("end", () => {
        try {
          resolve(JSON.parse(Buffer.concat(parts).toString("utf8") || "{}"));
        } catch {
          resolve({});
        }
      });
    });
  const reply = (response, status, body) => {
    const text = JSON.stringify(body);
    response.writeHead(status, { "content-type": "application/json", "content-length": Buffer.byteLength(text) });
    response.end(text);
  };
  const bearer = (request) => sessions.get((request.headers.authorization ?? "").replace(/^Bearer /, ""));

  const server = http.createServer(async (request, response) => {
    const url = new URL(request.url ?? "/", "http://localhost");
    const route = `${request.method} ${url.pathname}`;
    if (route === "POST /v1/test/session") {
      const body = await readBody(request);
      const player = Number(body.player);
      if (!Number.isInteger(player) || player < 1 || player > 99) return reply(response, 400, { error: "Invalid player" });
      const name = typeof body.name === "string" ? body.name.trim().slice(0, 32) : "";
      return reply(response, 200, newSession(player, name || undefined));
    }
    if (route === "POST /v1/accounts/session") {
      const body = await readBody(request);
      if (typeof body.code !== "string" || !body.code) return reply(response, 400, { error: "Authentication failed" });
      return reply(response, 200, newSession(1));
    }
    if (route === "GET /v1/account/profile") {
      const user = bearer(request);
      return user ? reply(response, 200, { user }) : reply(response, 401, { error: "unauthorized" });
    }
    if (route === "DELETE /v1/accounts/session") {
      sessions.delete((request.headers.authorization ?? "").replace(/^Bearer /, ""));
      return reply(response, 200, {});
    }
    if (route === "POST /v1/ws-ticket") {
      const token = (request.headers.authorization ?? "").replace(/^Bearer /, "");
      if (!sessions.has(token)) return reply(response, 401, { error: "unauthorized" });
      const ticket = id(16);
      tickets.set(ticket, token);
      return reply(response, 200, { ticket });
    }
    return reply(response, 404, { error: "not found" });
  });
  server.on("upgrade", (request, socket) => {
    const url = new URL(request.url ?? "/", "http://localhost");
    const token = tickets.get(url.searchParams.get("ticket") ?? "");
    const user = token ? sessions.get(token) : null;
    const key = request.headers["sec-websocket-key"];
    if (url.pathname !== "/v1/ws" || !user || typeof key !== "string") {
      socket.end("HTTP/1.1 401 Unauthorized\r\n\r\n");
      return;
    }
    tickets.delete(url.searchParams.get("ticket"));
    const accept = createHash("sha1").update(key + WS_GUID).digest("base64");
    socket.write(
      `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
    );
    const client = {
      user,
      queue: null,
      match: null,
      availability: "online",
      socket,
      send: (message) => {
        if (!socket.destroyed) socket.write(encodeFrame(0x1, Buffer.from(JSON.stringify(message))));
      },
    };
    // One connection per account: a newer one replaces the older.
    const previous = online.get(user.id);
    if (previous) {
      leaveQueue(previous, false);
      leaveLobby(previous, false);
      previous.socket.destroy();
    }
    online.set(user.id, client);
    note({ event: "connected", player: user.id });
    client.send({
      type: "hello",
      user,
      status: { activity: "available", availability: "online" },
      lobby: "global",
      rendezvous: rendezvousAddr,
      users: [...online.values()].map((other) => other.user),
      online_count: online.size,
      history: [],
      chat_enabled: true,
    });
    let buffered = Buffer.alloc(0);
    const gone = () => {
      if (online.get(user.id) !== client) return;
      leaveQueue(client, false);
      leaveLobby(client, false);
      online.delete(user.id);
      note({ event: "disconnected", player: user.id });
    };
    socket.on("data", (chunk) => {
      let frames;
      try {
        const decoded = decodeFrames(Buffer.concat([buffered, chunk]));
        frames = decoded.frames;
        buffered = decoded.rest;
      } catch {
        socket.destroy();
        return;
      }
      for (const frame of frames) {
        if (frame.opcode === 0x8) {
          socket.end(encodeFrame(0x8, Buffer.alloc(0)));
          gone();
          return;
        }
        if (frame.opcode === 0x9) {
          socket.write(encodeFrame(0xa, frame.payload));
          continue;
        }
        if (frame.opcode !== 0x1) continue;
        let message;
        try {
          message = JSON.parse(frame.payload.toString("utf8"));
        } catch {
          client.send({ type: "error", error: "Invalid message" });
          continue;
        }
        if (message && typeof message.action === "string") onAction(client, message);
      }
    });
    socket.on("close", gone);
    socket.on("error", gone);
  });
  try {
    await new Promise((resolve, reject) => {
      server.once("error", reject);
      // A chosen port is the same number for TCP and UDP: one address to configure.
      server.listen(port === 0 ? 0 : udpPort, "0.0.0.0", resolve);
    });
  } catch (err) {
    udp.close();
    throw err;
  }
  const tcpPort = server.address().port;

  return {
    port: tcpPort,
    /** What PPO_BRAWLBACK_SERVER is set to. */
    serverUrl: `ws://127.0.0.1:${tcpPort}`,
    httpUrl: `http://127.0.0.1:${tcpPort}`,
    rendezvousAddr,
    events,
    /** Players connected right now, and what each is doing. */
    players: () =>
      [...online.values()].map((client) => ({
        id: client.user.id,
        queue: client.queue ? (client.queue.candidate ? "checking" : "searching") : "idle",
        match: client.match,
        availability: client.availability,
      })),
    /** The rooms open right now. */
    lobbies: () => [...lobbies.values()].map(lobbySummary),
    /** Ends a match from the server's side, as when the other player never shows up. */
    cancelMatch: (matchId, reason = "The match was cancelled") => {
      for (const client of online.values()) {
        if (client.match === matchId) {
          client.match = null;
          client.send({ type: "match_cancelled", match_id: matchId, reason });
        }
      }
    },
    close: async () => {
      for (const client of online.values()) client.socket.destroy();
      await new Promise((resolve) => udp.close(resolve));
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const arg = (name, fallback) => {
    const at = process.argv.indexOf(`--${name}`);
    return at >= 0 && process.argv[at + 1] ? process.argv[at + 1] : fallback;
  };
  const fake = await startFakeBrawlback({
    port: Number(arg("port", "18590")),
    host: arg("host", "127.0.0.1"),
    log: (line) => console.log(line),
  });
  console.log(JSON.stringify({ event: "listening", serverUrl: fake.serverUrl, rendezvous: fake.rendezvousAddr }));
}
