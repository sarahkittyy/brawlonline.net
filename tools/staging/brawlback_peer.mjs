// A Brawlback player for staging: someone on Brawlback's own client for a staging launcher to be
// matched with (docs/design/brawlback-crossplay.md, docs/staging.md "Brawlback"). It signs in to
// the stand-in server (fake_brawlback.mjs) as a numbered test player, joins the Project+ queue,
// answers the connection check, and on a match has Brawlback's own client program write the
// launch ticket and starts Brawlback's Dolphin on it, as that client would.
//
//   node tools/staging/brawlback_peer.mjs --server ws://127.0.0.1:18590 --player 9
//        --client "<folder Brawlback Client>" --card <sd.raw> --iso <Brawl disc image>
//        --dir <scratch folder> [--x 760] [--once] [--room project-plus|brawl] [--password <pw>]
//
// Without --room it searches the Project+ queue. With --room it opens a room for that game
// (Brawlback's "lobby") and starts it as soon as someone joins.
//
// `--card` is Project+ v3.2.1's unchanged sd.raw (this player gets a copy in --dir). Needs Node 22+
// (its own WebSocket). Windows only, like the client it drives.

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import dgram from "node:dgram";
import fs from "node:fs";
import path from "node:path";

const arg = (name, fallback = "") => {
  const at = process.argv.indexOf(`--${name}`);
  return at >= 0 && process.argv[at + 1] ? process.argv[at + 1] : fallback;
};
const flag = (name) => process.argv.includes(`--${name}`);
const say = (message) => console.log(`${new Date().toISOString().slice(11, 19)} ${message}`);

const server = arg("server", "ws://127.0.0.1:18590");
const player = Number(arg("player", "9"));
const client = arg("client");
const card = arg("card");
const iso = arg("iso");
const dir = arg("dir");
const once = flag("once");
const room = arg("room");
const password = arg("password");
if (!client || !card || !iso || !dir) {
  console.error("usage: brawlback_peer.mjs --client <Brawlback Client folder> --card <sd.raw> --iso <disc> --dir <folder>");
  process.exit(2);
}
const http = server.replace(/^ws/, "http");
const dolphin = path.join(client, "Dolphin", "Dolphin.exe");
const launcher = path.join(client, "Dolphin", "User", "Launcher", "Project+ Netplay Launcher.dol");
const config = JSON.parse(fs.readFileSync(path.join(client, "GameConfigs", "project-plus", "game.json"), "utf8"));
/** The frame boundary a game's config names, as the number the server carries. */
const boundaryOf = (game) => {
  const folders = fs.readdirSync(path.join(client, "GameConfigs"), { withFileTypes: true }).filter((e) => e.isDirectory());
  for (const folder of folders) {
    try {
      const found = JSON.parse(fs.readFileSync(path.join(client, "GameConfigs", folder.name, "game.json"), "utf8"));
      if (found.key === game) return found.frame_boundary === undefined ? 5 : BOUNDARIES.indexOf(found.frame_boundary);
    } catch {
      // Not a game config.
    }
  }
  return 5;
};
const CARD_SHA256 = "c0bb317ac40e50ab5fb30b0af42cfa292226088c7c8c016b330417dcf5c7043a";
const BOUNDARIES = ["brawl_hook", "vi_begin_field", "vi_end_field", "vi_new_field", "vi_pre_new_field", "vi_pre_si_poll"];

fs.mkdirSync(path.join(dir, "User", "Config"), { recursive: true });
fs.mkdirSync(path.join(dir, "nand"), { recursive: true });
// Brawlback keeps game settings (determinism) in its User folder.
fs.cpSync(path.join(client, "Dolphin", "User", "GameSettings"), path.join(dir, "User", "GameSettings"), { recursive: true });
fs.writeFileSync(
  path.join(dir, "User", "Config", "Dolphin.ini"),
  [
    "[Display]",
    `RenderWindowXPos = ${Number(arg("x", "760"))}`,
    "RenderWindowYPos = 60",
    "RenderWindowWidth = 660",
    "RenderWindowHeight = 560",
    "RenderWindowAutoSize = False",
    "[DSP]",
    "Volume = 0",
    "Backend = No Audio Output",
    "[Core]",
    "SIDevice0 = 6",
    "SIDevice1 = 0",
    "SIDevice2 = 0",
    "SIDevice3 = 0",
    "[Interface]",
    "ConfirmStop = False",
    "[Analytics]",
    "PermissionAsked = True",
    "",
  ].join("\r\n"),
);
const ownCard = path.join(dir, "sd.raw");
if (!fs.existsSync(ownCard) || fs.statSync(ownCard).size !== fs.statSync(card).size) {
  say("copying the card");
  fs.copyFileSync(card, ownCard);
}

/** The disc's MD5 as Brawlback's Dolphin computes it (kept beside the scratch files). */
function discMd5() {
  const cache = path.join(dir, "disc-md5.json");
  const stat = fs.statSync(iso);
  try {
    const cached = JSON.parse(fs.readFileSync(cache, "utf8"));
    if (cached.iso === iso && cached.size === stat.size && cached.mtimeMs === stat.mtimeMs) return cached.md5;
  } catch {
    // Not read yet.
  }
  say("reading the disc image");
  const out = path.join(dir, "disc-hash.json");
  execFileSync(dolphin, ["--user", path.join(dir, "User"), "--brawlback-disc-hash", iso, "--brawlback-disc-hash-output", out]);
  const { md5 } = JSON.parse(fs.readFileSync(out, "utf8"));
  fs.writeFileSync(cache, JSON.stringify({ iso, size: stat.size, mtimeMs: stat.mtimeMs, md5 }));
  return md5;
}

function gameHashes(md5) {
  const launcherDigest = createHash("sha256").update(Buffer.from(CARD_SHA256, "hex")).update(fs.readFileSync(launcher)).digest();
  const combined = (disc) => createHash("sha256").update(launcherDigest).update(Buffer.from(disc, "hex")).digest("hex");
  return { game_hash: combined(md5), accepted_game_hashes: (config.known_good_hashes ?? []).map(combined) };
}

/** The connection check: register with the rendezvous, ping the other player, say how it went. */
function peerPing(probe) {
  return new Promise((resolve) => {
    const [host, port] = probe.ping_rendezvous_addr.split(":");
    const socket = dgram.createSocket("udp4");
    const peers = [];
    const sent = new Map();
    const trips = [];
    const send = (payload, toPort, toHost) => socket.send(Buffer.from(JSON.stringify(payload)), toPort, toHost);
    socket.on("message", (data, source) => {
      let packet;
      try {
        packet = JSON.parse(data.toString("utf8"));
      } catch {
        return;
      }
      if (packet.type === "manifest" && packet.match_id === probe.ping_probe_id && peers.length === 0) {
        for (const other of packet.players ?? []) {
          if (other.player_id === probe.ping_player_id) continue;
          const [peerHost, peerPort] = String(other.endpoint).split(":");
          peers.push({ host: peerHost, port: Number(peerPort) });
        }
      } else if (packet.probe_id === probe.ping_probe_id && packet.secret === probe.ping_probe_secret) {
        if (packet.type === "ping") {
          send({ type: "pong", probe_id: packet.probe_id, secret: packet.secret, nonce: packet.nonce }, source.port, source.address);
        } else if (packet.type === "pong" && sent.has(packet.nonce)) {
          trips.push(Date.now() - sent.get(packet.nonce));
        }
      }
    });
    socket.bind(0, () => {
      const local = `127.0.0.1:${socket.address().port}`;
      let ticks = 0;
      let nonce = 0;
      const timer = setInterval(() => {
        ticks++;
        if (peers.length === 0) {
          send({ type: "register", match_id: probe.ping_probe_id, player_id: probe.ping_player_id, token: probe.ping_probe_token, local_endpoint: local }, Number(port), host);
        } else if (nonce < 10) {
          nonce++;
          sent.set(nonce, Date.now());
          for (const peer of peers) send({ type: "ping", probe_id: probe.ping_probe_id, secret: probe.ping_probe_secret, nonce }, peer.port, peer.host);
        }
        if (ticks >= 45) {
          clearInterval(timer);
          socket.close();
          trips.sort((a, b) => a - b);
          resolve(trips.length > 0 ? { accepted: true, ping_ms: trips[Math.floor(trips.length / 2)] } : { accepted: false });
        }
      }, 120);
    });
  });
}

let child = null;
function play(match) {
  const request = path.join(dir, "request.json");
  const ticket = path.join(dir, `ticket-${Date.now()}.json`);
  fs.writeFileSync(
    request,
    JSON.stringify({
      assignment: match,
      saveReplays: false,
      enableDeepLogging: false,
      enableNetplayReplays: false,
      enableRandomInputs: false,
      remoteRamMatch: false,
      disableProjectPlusMusic: false,
      startFullscreen: false,
      aspectRatio: 5,
      videoBackend: "D3D",
      internalResolution: 1,
      latencyOverrideEnabled: false,
      latencyOverrideDelay: 1,
      baseDiscPath: iso,
      projectPlusSdPath: match.game === "project-plus" ? ownCard : "",
      gamecubeMemoryCardPath: "",
      wiiNandPath: "",
      customGamePath: "",
      customGameId: "",
      customGameRevision: 0,
      customGamePlatform: 2,
    }),
  );
  // Brawlback's own client writes the ticket (and its session fingerprint).
  execFileSync(path.join(client, "Brawlback Client.exe"), ["--build-brawlback-ticket-from-launch-request", request, ticket]);
  const written = JSON.parse(fs.readFileSync(ticket, "utf8"));
  // Project+ plays from an empty NAND folder: this player's own, since the staging launcher's
  // player may be on this PC too. Another game's NAND is its config's.
  if (match.game === "project-plus") written.wii_nand_path = path.join(dir, "nand");
  fs.writeFileSync(ticket, JSON.stringify(written));
  say(`match ${match.match_id}: seat ${match.seat}, against ${match.players.filter((p) => p.player_id !== match.player_id).map((p) => p.display_name).join(", ")}`);
  child = spawn(dolphin, ["--user", path.join(dir, "User"), "--batch", "--brawlback-ticket", ticket], { stdio: "ignore" });
  return new Promise((resolve) => child.once("exit", (code) => resolve(code)));
}

const md5 = discMd5();
const hashes = gameHashes(md5);
const session = await (await fetch(`${http}/v1/test/session`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ player }) })).json();
say(`signed in as ${session.user.display_name}; disc ${md5}, game hash ${hashes.game_hash.slice(0, 12)}`);
const { ticket } = await (await fetch(`${http}/v1/ws-ticket`, { method: "POST", headers: { authorization: `Bearer ${session.token}` } })).json();
const socket = new WebSocket(`${server}/v1/ws?ticket=${ticket}`);
const send = (message) => socket.send(JSON.stringify(message));
const join = () => {
  send({
    action: "queue_join",
    game: "project-plus",
    ...hashes,
    mode: "unranked",
    players: 2,
    input_delay_mode: "safe",
    frame_boundary: config.frame_boundary === undefined ? 5 : BOUNDARIES.indexOf(config.frame_boundary),
    controller_type: "gamecube",
  });
  say("searching");
};
const openRoom = () => {
  send({
    action: "game_lobby_create",
    name: `${session.user.display_name}'s Lobby`,
    game: room,
    game_name: room === "project-plus" ? "Project+" : room === "brawl" ? "Super Smash Bros. Brawl" : room,
    max_players: 2,
    password,
    input_delay_mode: "safe",
    frame_boundary: boundaryOf(room),
    controller_type: "gamecube",
  });
};
let starting = false;
socket.addEventListener("message", async (message) => {
  const event = JSON.parse(String(message.data));
  if (event.type === "hello") {
    if (room) openRoom();
    else join();
  } else if (event.type === "game_lobby_snapshot") {
    say(`room "${event.lobby.name}" (${event.lobby.game}): ${event.members.map((m) => m.display_name).join(", ")}`);
    if (event.members.length >= 2 && event.host_id === session.user.id && !starting) {
      starting = true;
      setTimeout(() => {
        starting = false;
        send({ action: "game_lobby_start" });
      }, 2000);
    }
  } else if (event.type === "match_probe") {
    const result = await peerPing(event);
    say(`connection check: ${result.accepted ? `${result.ping_ms} ms` : "no answer"}`);
    send({ action: "match_probe_result", candidate_id: event.candidate_id, ...result });
  } else if (event.type === "match_found") {
    const code = await play(event);
    say(`Dolphin closed (${code})`);
    send({ action: "match_ended", match_id: event.match_id });
    if (once) {
      socket.close();
      process.exit(0);
    }
    if (room) openRoom();
    else join();
  } else if (event.type === "error") {
    say(`server: ${event.error}`);
  }
});
socket.addEventListener("close", () => {
  say("link closed");
  child?.kill();
  process.exit(0);
});
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    child?.kill();
    process.exit(0);
  });
}
