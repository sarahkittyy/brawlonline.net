// What Brawlback's server and its Dolphin expect, as Brawlback's own client (v1.0.0,
// github.com/Brawlback-Team/brawlback-client) says it: the matchmaking messages (src/types.ts,
// src/api.ts), the game hash and the launch ticket (src-tauri/src/lib.rs,
// protocol/managed-launch-v1.schema.json). Pure functions only: brawlback.test.ts holds a ticket
// Brawlback's client wrote, and these must reproduce it.

import { createHash } from "crypto";

/** Brawlback's matchmaking key for Project+ (its GameConfigs/project-plus/game.json `key`). */
export const BRAWLBACK_PPLUS_GAME = "project-plus";
/** Dolphin's ID for a launcher DOL: `ID-` + the file's name without its extension. */
export const BRAWLBACK_PPLUS_GAME_ID = "ID-Project+ Netplay Launcher";
export const BRAWLBACK_PPLUS_LAUNCHER = "Project+ Netplay Launcher.dol";
/** Project+ v3.2.1's sd.raw, byte for byte (Brawlback's src-tauri/resources/project-plus-sd.json). */
export const BRAWLBACK_PPLUS_CARD = {
  bytes: 2_097_152_000,
  sha256: "c0bb317ac40e50ab5fb30b0af42cfa292226088c7c8c016b330417dcf5c7043a",
};

export type BrawlbackControllerType = "gamecube" | "wiimote";
export type BrawlbackDelayMode = "safe" | "normal" | "aggressive";

/** game.json `frame_boundary` names, by the number the server and the ticket carry. */
export const FRAME_BOUNDARIES = [
  "brawl_hook",
  "vi_begin_field",
  "vi_end_field",
  "vi_new_field",
  "vi_pre_new_field",
  "vi_pre_si_poll",
] as const;

export type RosterPlayer = {
  player_id: string;
  display_name: string;
  seat: number;
  controller_type: BrawlbackControllerType;
  controller_tag: string;
  controller_profile: string;
};

/** The server's `match_found`: both players get one, each with its own seat and token. */
export type MatchFound = {
  type: "match_found";
  contract_version: 1;
  match_id: string;
  player_id: string;
  seat: number;
  players: RosterPlayer[];
  rendezvous_addr: string;
  rendezvous_token: string;
  expires_at: string;
  test_solo: boolean;
  game: string;
  input_delay_mode: BrawlbackDelayMode;
  rollback_window_override?: number;
  frame_boundary: number;
};

/** The server's `match_probe`: ping the candidate before the match is made. */
export type MatchProbe = {
  type: "match_probe";
  candidate_id: string;
  ping_probe_id: string;
  ping_probe_token: string;
  ping_probe_secret: string;
  ping_rendezvous_addr: string;
  ping_player_id: string;
  expires_at: string;
};

export type BrawlbackUser = {
  id: string;
  username: string;
  display_name: string;
  avatar_url?: string;
};

/** The server events the launcher acts on; every other type is ignored (chat, lobbies, challenges). */
export type ServerEvent =
  | { type: "hello"; user: BrawlbackUser; online_count: number }
  | { type: "presence_summary"; online_count: number }
  | { type: "queue"; state: "idle" | "searching" | "checking" }
  | MatchProbe
  | MatchFound
  | { type: "match_cancelled"; match_id: string; reason: string }
  | { type: "moderation_notice"; command: "mute" | "ban"; reason: string; expires_at?: string }
  | { type: "game_lobby_list"; lobbies: LobbySummary[] }
  | { type: "game_lobby_snapshot"; lobby: LobbySummary; hostId: string; members: BrawlbackUser[] }
  | { type: "game_lobby_left" }
  | { type: "game_lobby_closed"; lobbyId: string; reason: string }
  | { type: "error"; error: string }
  | { type: "other"; name: string };

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isText = (value: unknown): value is string => typeof value === "string" && value.length > 0;
const isInt = (value: unknown, min: number, max: number): value is number =>
  Number.isInteger(value) && (value as number) >= min && (value as number) <= max;

/** The checks Brawlback's client makes on a `match_found` (api.ts parseMatchFound), plus its roster's. */
function parseMatchFound(value: Record<string, unknown>): MatchFound {
  const invalid: string[] = [];
  if (value.contract_version !== 1) {
    invalid.push("contract_version");
  }
  for (const field of ["match_id", "player_id", "rendezvous_addr", "rendezvous_token", "expires_at", "game"]) {
    if (!isText(value[field])) {
      invalid.push(field);
    }
  }
  if (!isInt(value.seat, 1, 4)) {
    invalid.push("seat");
  }
  if (typeof value.test_solo !== "boolean") {
    invalid.push("test_solo");
  }
  if (!["safe", "normal", "aggressive"].includes(String(value.input_delay_mode))) {
    invalid.push("input_delay_mode");
  }
  if (value.rollback_window_override !== undefined && !isInt(value.rollback_window_override, 1, 10)) {
    invalid.push("rollback_window_override");
  }
  if (!isInt(value.frame_boundary, 0, 5)) {
    invalid.push("frame_boundary");
  }
  const players = value.players;
  if (!Array.isArray(players) || players.length < 1 || players.length > 4) {
    invalid.push("players");
  } else {
    const seats = new Set<number>();
    const ids = new Set<string>();
    players.forEach((player, index) => {
      if (
        !isRecord(player) ||
        !isText(player.player_id) ||
        !isText(player.display_name) ||
        !isInt(player.seat, 1, 4) ||
        (player.controller_type !== "gamecube" && player.controller_type !== "wiimote") ||
        typeof player.controller_tag !== "string" ||
        typeof player.controller_profile !== "string"
      ) {
        invalid.push(`players[${index}]`);
        return;
      }
      seats.add(player.seat);
      ids.add(player.player_id);
    });
    if (
      seats.size !== players.length ||
      ids.size !== players.length ||
      players.some((_, index) => !seats.has(index + 1))
    ) {
      invalid.push("players.seats");
    }
    if (
      !players.some((player) => isRecord(player) && player.player_id === value.player_id && player.seat === value.seat)
    ) {
      invalid.push("player_id/seat");
    }
    if (value.test_solo !== (players.length === 1)) {
      invalid.push("test_solo/players");
    }
  }
  if (invalid.length > 0) {
    throw new Error(`Brawlback's server sent an invalid match_found: ${[...new Set(invalid)].join(", ")}`);
  }
  return value as unknown as MatchFound;
}

function parseMatchProbe(value: Record<string, unknown>): MatchProbe {
  const fields = [
    "candidate_id",
    "ping_probe_id",
    "ping_probe_token",
    "ping_probe_secret",
    "ping_rendezvous_addr",
    "ping_player_id",
    "expires_at",
  ];
  const invalid = fields.filter((field) => !isText(value[field]) || (value[field] as string).length > 512);
  if (invalid.length > 0) {
    throw new Error(`Brawlback's server sent an invalid match_probe: ${invalid.join(", ")}`);
  }
  return value as unknown as MatchProbe;
}

function parseUser(value: unknown): BrawlbackUser {
  if (!isRecord(value) || !isText(value.id) || typeof value.username !== "string") {
    throw new Error("Brawlback's server sent an invalid user");
  }
  return {
    id: value.id,
    username: value.username,
    display_name: isText(value.display_name) ? value.display_name : value.username,
    ...(isText(value.avatar_url) ? { avatar_url: value.avatar_url } : {}),
  };
}

/** One WebSocket message from Brawlback's server. Throws on a malformed one of a type we act on. */
export function parseServerEvent(value: unknown): ServerEvent {
  if (!isRecord(value) || typeof value.type !== "string") {
    throw new Error("Brawlback's server sent an invalid message");
  }
  const count = isInt(value.online_count, 0, 10_000_000) ? value.online_count : 0;
  switch (value.type) {
    case "match_found":
      return parseMatchFound(value);
    case "match_probe":
      return parseMatchProbe(value);
    case "hello":
      return { type: "hello", user: parseUser(value.user), online_count: count };
    case "presence_summary":
      return { type: "presence_summary", online_count: count };
    case "queue":
      if (value.state !== "idle" && value.state !== "searching" && value.state !== "checking") {
        throw new Error("Brawlback's server sent an invalid queue state");
      }
      return { type: "queue", state: value.state };
    case "match_cancelled":
      return {
        type: "match_cancelled",
        match_id: String(value.match_id ?? ""),
        reason: String(value.reason ?? ""),
      };
    case "moderation_notice":
      return {
        type: "moderation_notice",
        command: value.command === "ban" ? "ban" : "mute",
        reason: String(value.reason ?? ""),
        ...(isText(value.expires_at) ? { expires_at: value.expires_at } : {}),
      };
    case "game_lobby_list": {
      const lobbies = Array.isArray(value.lobbies) ? value.lobbies : [];
      return {
        type: "game_lobby_list",
        lobbies: lobbies.slice(0, 500).flatMap((lobby) => parseLobby(lobby) ?? []),
      };
    }
    case "game_lobby_snapshot": {
      const lobby = parseLobby(value.lobby);
      if (!lobby || !isText(value.host_id) || !Array.isArray(value.members)) {
        throw new Error("Brawlback's server sent an invalid room");
      }
      return {
        type: "game_lobby_snapshot",
        lobby,
        hostId: value.host_id,
        members: value.members.slice(0, 4).map(parseUser),
      };
    }
    case "game_lobby_left":
      return { type: "game_lobby_left" };
    case "game_lobby_closed":
      return {
        type: "game_lobby_closed",
        lobbyId: String(value.lobby_id ?? ""),
        reason: String(value.reason ?? ""),
      };
    case "error":
      return { type: "error", error: String(value.error ?? "") };
    default:
      return { type: "other", name: value.type };
  }
}

/** The game hash this setup has, and the ones it would have with each disc its config lists. */
export type GameHashes = { gameHash: string; acceptedGameHashes: string[] };

/**
 * Brawlback's matchmaking identity of a launcher game (lib.rs game_hashes): SHA-256 over the
 * launcher's digest (the SHA-256 of the DOL with its SD card's SHA-256 in front as a salt) and,
 * in v1.0.0 only (`discInGameHash`), the disc's MD5. Two players pair when each one's accepted
 * hashes include the other's game hash. `discMd5` null: the launcher alone, nothing else accepted.
 */
export function gameHashes(opts: {
  launcher: Buffer;
  cardSha256: string;
  discMd5: string | null;
  knownGoodDiscs: readonly string[];
}): GameHashes {
  const launcherDigest = createHash("sha256")
    .update(Buffer.from(opts.cardSha256, "hex"))
    .update(opts.launcher)
    .digest();
  const combined = (md5: string | null) =>
    createHash("sha256")
      .update(launcherDigest)
      .update(md5 === null ? Buffer.alloc(0) : Buffer.from(md5, "hex"))
      .digest("hex");
  if (opts.discMd5 === null) {
    return { gameHash: combined(null), acceptedGameHashes: [] };
  }
  return {
    gameHash: combined(opts.discMd5),
    acceptedGameHashes: opts.knownGoodDiscs.map(combined),
  };
}

/**
 * Whether Brawlback's own client in `release` (its tag) puts the disc's MD5 into a launcher game's
 * queue identity, so only the discs its config lists pair: v1.0.0 only. Since v1.0.1 (client
 * a80087a, "Fixed matchmaking not finding games due to separating queues based on the brawl .iso
 * hash") the launcher and its card alone are hashed, and any dump of the config's base disc plays.
 */
export function discInGameHash(release: string | undefined): boolean {
  return /^v?1\.0\.0$/.test(release ?? "");
}

/** What the player proposes for a session; the server settles the match's values. */
export type SessionProposal = {
  input_delay_mode: BrawlbackDelayMode;
  /** The player's buffer frames (1-10), when they picked some; the server settles the match's. */
  rollback_window_override?: number;
  frame_boundary: number;
  controller_type: BrawlbackControllerType;
  /** The player's name tag and its controls (controls.ts), for a game that takes them; "" for none. */
  controller_tag?: string;
  controller_profile?: string;
};

/** `queue_join` (matchmaking-contract.ts buildQueueJoinRequest). */
export function queueJoinRequest(game: string, hashes: GameHashes, players: 2 | 4, proposal: SessionProposal) {
  return {
    action: "queue_join" as const,
    game,
    game_hash: hashes.gameHash,
    accepted_game_hashes: hashes.acceptedGameHashes,
    mode: "unranked" as const,
    players,
    ...proposal,
  };
}

/** The launch ticket Brawlback's Dolphin reads (`--brawlback-ticket`, Managed Launch V1, netplay). */
export type LaunchTicket = {
  schema_version: 1;
  mode: "netplay";
  match_id: string;
  player_id: string;
  seat: number;
  players: RosterPlayer[];
  rendezvous_addr: string;
  rendezvous_token: string;
  expires_at: string;
  test_solo: boolean;
  game: string;
  input_delay_mode: BrawlbackDelayMode;
  /** The player's own input delay (0-10 frames) instead of their Dolphin's pick from the ping. Not fingerprinted. */
  input_delay_override?: number;
  rollback_window_override?: number;
  enable_deep_logging: boolean;
  enable_netplay_replays: boolean;
  enable_random_inputs: boolean;
  remote_ram_match: boolean;
  aspect_ratio: number;
  video_backend: "D3D" | "D3D12" | "Vulkan" | "OGL";
  internal_resolution: number;
  frame_boundary: number;
  gecko_codes_path: string;
  wii_save_data_bin_path: string;
  disable_project_plus_music: boolean;
  brawl_iso_path: string;
  project_plus_sd_path: string;
  sd_card_path: string;
  game_path: string;
  game_id: string;
  game_revision: number;
  game_platform: number;
  status_path: string;
  replay_output_path: string;
  save_replays: boolean;
  start_fullscreen: boolean;
  gamecube_memory_card_path: string;
  wii_nand_path: string;
  base_disc_path: string;
  replay_game_name: string;
  session_fingerprint: string;
};

/**
 * How a game's Gecko codes file goes into the session fingerprint (`codesHashing`): as v1.0.0's
 * Windows zip has it, or with every CRLF as LF.
 */
export type CodesHashing = "windows-1.0.0" | "lf";

/**
 * Brawlback v1.0.0's Windows zip ships Project+'s codes.ini with CRLF line ends, its Linux zip the
 * same lines with LF (vBrawl's is LF in both), and v1.0.0's client hashes the file as it lies:
 * this is the Windows one's SHA-256, by its LF form's.
 */
const V1_0_0_WINDOWS_CODES = new Map([
  [
    "0c81dc78e161849f66ec74353b4b6c1f7be4a75c693917e6e2dc31d9d6871280",
    "0a188972ed39ed5bf8df22ebf20cc531e95dc51bfdb94864aff2db08570cb43c",
  ],
]);

/**
 * How Brawlback's own client in `release` (its tag) hashes the codes file. v1.0.0's tickets
 * differ between Windows and Linux players (the joining one's Dolphin is refused with "This
 * player is not part of the managed match roster.", bug #435), so ours hash the Windows zip's
 * file on every system: a Linux player here plays Brawlback's Windows players (most of them) and
 * every player of ours. Later releases hash every CRLF as LF (client c29ed8f, "Fix for line
 * endings causing missmatches on linux vs win", in 1.0.1), and so do ours with them.
 */
export function codesHashing(release: string | undefined): CodesHashing {
  return /^v?1\.0\.0$/.test(release ?? "") ? "windows-1.0.0" : "lf";
}

function codesSha256(codes: Buffer, hashing: CodesHashing): string {
  const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");
  // Only CRLF pairs become LF; a lone CR stays, as in their client.
  const lf = sha256(Buffer.from(codes.toString("latin1").replace(/\r\n/g, "\n"), "latin1"));
  return hashing === "lf" ? lf : V1_0_0_WINDOWS_CODES.get(lf) ?? sha256(codes);
}

/**
 * What both players' tickets must agree on (lib.rs managed_session_fingerprint): Dolphin refuses
 * a peer whose fingerprint differs. Brawlback's client hashes a serde_json object, whose keys
 * come out sorted, so the keys here are in that order and must stay so.
 */
export function sessionFingerprint(opts: {
  game: string;
  gameId: string;
  gameRevision: number;
  gamePlatform: number;
  players: readonly RosterPlayer[];
  inputDelayMode: BrawlbackDelayMode;
  rollbackWindowOverride: number | undefined;
  frameBoundary: number;
  geckoCodes: Buffer | null;
  /** How they are hashed (`codesHashing`). */
  codesHashing: CodesHashing;
  /** The SD card's size, null for a game without one. */
  cardBytes: number | null;
  /** Project+'s card only (the one image every player must have): its SHA-256. Null for others. */
  cardSha256: string | null;
}): string {
  const shared = {
    contract: 1,
    frame_boundary: opts.frameBoundary,
    game: opts.game,
    game_id: opts.gameId,
    game_platform: opts.gamePlatform,
    game_revision: opts.gameRevision,
    gecko_codes_sha256: opts.geckoCodes ? codesSha256(opts.geckoCodes, opts.codesHashing) : null,
    input_delay_mode: opts.inputDelayMode,
    players: opts.players.map((player) => ({
      controller_profile: player.controller_profile,
      controller_tag: player.controller_tag,
      controller_type: player.controller_type,
      display_name: player.display_name,
      player_id: player.player_id,
      seat: player.seat,
    })),
    project_plus_sd_sha256: opts.cardSha256,
    rollback_window_override: opts.rollbackWindowOverride ?? null,
    // A launcher without a save of its own plays from an empty NAND folder of its own.
    save_mode: "wii_nand",
    sd_size: opts.cardBytes,
    wii_save_sha256: null,
  };
  return createHash("sha256").update(JSON.stringify(shared)).digest("hex");
}

export type TicketPaths = {
  /** Brawlback's `GameConfigs/project-plus/codes.ini`. */
  geckoCodes: string;
  /** Project+'s unchanged sd.raw. */
  card: string;
  /** `Project+ Netplay Launcher.dol` in Brawlback's Dolphin's User/Launcher. */
  launcher: string;
  /** The Brawl disc image the launcher DOL boots. */
  disc: string;
  /** An empty NAND folder of this game's own: every player then starts from Dolphin's bundled save. */
  nand: string;
  status: string;
  replays: string;
};

export type TicketVideo = {
  backend: LaunchTicket["video_backend"];
  internalResolution: number;
  /** Brawlback's aspect choices 0-5; 5 is its default. */
  aspectRatio: number;
  fullscreen: boolean;
};

/** A match's launch ticket for Project+ (lib.rs prepare_managed_launch_ticket). */
/** What of a ticket is the game's: Project+'s when not given. */
export type TicketGame = {
  /** Dolphin's ID for the launcher DOL. */
  gameId: string;
  /** The folder its in-game replays are saved under. */
  replayName: string;
  cardBytes: number | null;
  cardSha256: string | null;
};

export const PPLUS_TICKET_GAME: TicketGame = {
  gameId: BRAWLBACK_PPLUS_GAME_ID,
  replayName: "Project+",
  cardBytes: BRAWLBACK_PPLUS_CARD.bytes,
  cardSha256: BRAWLBACK_PPLUS_CARD.sha256,
};

export function launchTicket(opts: {
  match: MatchFound;
  paths: TicketPaths;
  video: TicketVideo;
  /** The game's Gecko codes file (`paths.geckoCodes`), null without one. */
  geckoCodes: Buffer | null;
  /** The installed Brawlback release's way of hashing them (`codesHashing`). */
  codesHashing: CodesHashing;
  saveReplays: boolean;
  /** The launcher's Music setting: off turns on their Dolphin's own music-off (only this player's). */
  music?: boolean;
  /** Settings `brawlbackDelay`: this player's input delay; null or not given = their Dolphin's own. */
  delay?: number | null;
  game?: TicketGame;
}): LaunchTicket {
  const game = opts.game ?? PPLUS_TICKET_GAME;
  const { match, paths, video } = opts;
  const ticket: LaunchTicket = {
    schema_version: 1,
    mode: "netplay",
    match_id: match.match_id,
    player_id: match.player_id,
    seat: match.seat,
    players: match.players.map((player) => ({
      player_id: player.player_id,
      display_name: player.display_name,
      seat: player.seat,
      controller_type: player.controller_type,
      controller_tag: player.controller_tag,
      controller_profile: player.controller_profile,
    })),
    rendezvous_addr: match.rendezvous_addr,
    rendezvous_token: match.rendezvous_token,
    expires_at: match.expires_at,
    test_solo: match.test_solo,
    game: match.game,
    input_delay_mode: match.input_delay_mode,
    ...(opts.delay != null ? { input_delay_override: opts.delay } : {}),
    ...(match.rollback_window_override !== undefined
      ? { rollback_window_override: match.rollback_window_override }
      : {}),
    enable_deep_logging: false,
    enable_netplay_replays: opts.saveReplays,
    enable_random_inputs: false,
    remote_ram_match: false,
    aspect_ratio: video.aspectRatio,
    video_backend: video.backend,
    internal_resolution: video.internalResolution,
    frame_boundary: match.frame_boundary,
    gecko_codes_path: paths.geckoCodes,
    wii_save_data_bin_path: "",
    disable_project_plus_music: opts.music === false,
    brawl_iso_path: "",
    project_plus_sd_path: "",
    sd_card_path: paths.card,
    game_path: paths.launcher,
    game_id: game.gameId,
    game_revision: 0,
    game_platform: 2,
    status_path: paths.status,
    replay_output_path: paths.replays,
    save_replays: opts.saveReplays,
    start_fullscreen: video.fullscreen,
    gamecube_memory_card_path: "",
    wii_nand_path: paths.nand,
    base_disc_path: paths.disc,
    replay_game_name: game.replayName,
    session_fingerprint: "",
  };
  ticket.session_fingerprint = sessionFingerprint({
    game: ticket.game,
    gameId: ticket.game_id,
    gameRevision: ticket.game_revision,
    gamePlatform: ticket.game_platform,
    players: ticket.players,
    inputDelayMode: ticket.input_delay_mode,
    rollbackWindowOverride: ticket.rollback_window_override,
    frameBoundary: ticket.frame_boundary,
    geckoCodes: opts.geckoCodes,
    codesHashing: opts.codesHashing,
    cardBytes: game.cardBytes,
    cardSha256: game.cardSha256,
  });
  return ticket;
}

/** What Brawlback's Dolphin writes to the ticket's `status_path` as it goes (Managed Status V1). */
export type DolphinStatus = {
  schemaVersion: 1;
  matchId: string;
  sequence: number;
  state: "preparing" | "connecting" | "synchronizing" | "started" | "failed" | "stopped";
  reason: string;
  errorCode?: string;
  processId?: number;
};

export function parseDolphinStatus(text: string, matchId: string): DolphinStatus | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (
    !isRecord(value) ||
    value.schemaVersion !== 1 ||
    value.matchId !== matchId ||
    !isInt(value.sequence, 1, Number.MAX_SAFE_INTEGER) ||
    !["preparing", "connecting", "synchronizing", "started", "failed", "stopped"].includes(String(value.state))
  ) {
    return null;
  }
  return {
    schemaVersion: 1,
    matchId,
    sequence: value.sequence,
    state: value.state as DolphinStatus["state"],
    reason: typeof value.reason === "string" ? value.reason : "",
    ...(isText(value.errorCode) ? { errorCode: value.errorCode } : {}),
    ...(isInt(value.processId, 1, 0xffffffff) ? { processId: value.processId } : {}),
  };
}

/** Brawlback's Project+ game config, as far as the launcher uses it. */
export type PPlusGameConfig = { frameBoundary: number; knownGoodDiscs: string[]; geckoCodes: string };

/** Reads `GameConfigs/project-plus/game.json`. */
export function parsePPlusGameConfig(text: string): PPlusGameConfig {
  const value: unknown = JSON.parse(text);
  if (!isRecord(value) || value.key !== BRAWLBACK_PPLUS_GAME || value.game_id !== BRAWLBACK_PPLUS_GAME_ID) {
    throw new Error("Brawlback's Project+ game config is not the one this launcher knows");
  }
  const boundary = FRAME_BOUNDARIES.indexOf(value.frame_boundary as (typeof FRAME_BOUNDARIES)[number]);
  if (value.frame_boundary !== undefined && boundary < 0) {
    throw new Error(`Brawlback's Project+ game config has an unknown frame boundary: ${String(value.frame_boundary)}`);
  }
  const discs = Array.isArray(value.known_good_hashes) ? value.known_good_hashes : [];
  return {
    // No frame_boundary in a config means vi_pre_si_poll (Brawlback's game-configs README).
    frameBoundary: value.frame_boundary === undefined ? 5 : boundary,
    knownGoodDiscs: discs.filter((hash): hash is string => typeof hash === "string" && /^[0-9a-f]{32}$/.test(hash)),
    geckoCodes: typeof value.gecko_codes === "string" ? value.gecko_codes : "",
  };
}

/**
 * One of Brawlback's game configs the launcher can start: a "Brawl mod" that boots a launcher DOL
 * shipped with its Dolphin (Project+, vanilla Brawl). Its rooms can be joined.
 */
export type GameConfig = {
  /** The matchmaking key rooms and the queue name the game by. */
  key: string;
  name: string;
  gameId: string;
  frameBoundary: number;
  /** The launcher DOL's file name in Dolphin's User/Launcher. */
  launcher: string;
  /** Disc IDs the launcher boots (the Brawl disc). */
  baseDiscs: string[];
  /** Its SD card: Project+'s (the player's own copy, one exact image), or a file of the config's folder. */
  card: { kind: "pplus" } | { kind: "file"; file: string } | null;
  /** Its Gecko codes file in the config's folder, "" without one. */
  geckoCodes: string;
  /** A Wii NAND folder of the config's own, or null: an empty one of the game's. */
  nand: string | null;
  knownGoodDiscs: string[];
  replayFolder: string;
  /** Its players' name tags and controls travel with a match (Brawl and its mods). */
  controllerTags: boolean;
};

/** A file of a config's own folder: a plain relative path, never out of it. */
const insideConfig = (value: unknown): value is string =>
  typeof value === "string" &&
  value.length > 0 &&
  !/^([A-Za-z]:|[\\/])/.test(value) &&
  !value.split(/[\\/]/).some((part) => part === ".." || part === "");

/**
 * Reads a `GameConfigs/<folder>/game.json`. Throws for what the launcher does not start: a plain
 * disc's config, a launcher of the player's own, a save other than a NAND folder.
 */
export function parseGameConfig(text: string): GameConfig {
  const value: unknown = JSON.parse(text);
  if (!isRecord(value) || value.type !== "brawl_mod" || !isText(value.key) || !isText(value.game_id)) {
    throw new Error("not a launcher game config");
  }
  const launcher = isRecord(value.launcher) ? value.launcher.bundled : undefined;
  if (!insideConfig(launcher) || launcher.includes("/") || launcher.includes("\\")) {
    throw new Error("its launcher is not one Brawlback ships");
  }
  if (value.game_id !== `ID-${launcher.replace(/\.[^.]+$/, "")}`) {
    throw new Error("its game ID is not its launcher's");
  }
  const boundary = FRAME_BOUNDARIES.indexOf(value.frame_boundary as (typeof FRAME_BOUNDARIES)[number]);
  if (value.frame_boundary !== undefined && boundary < 0) {
    throw new Error(`unknown frame boundary: ${String(value.frame_boundary)}`);
  }
  let card: GameConfig["card"] = null;
  if (isRecord(value.sd_card) && value.sd_card.user_file === "project_plus_sd") {
    card = { kind: "pplus" };
  } else if (insideConfig(value.sd_card)) {
    card = { kind: "file", file: value.sd_card };
  } else if (value.sd_card !== undefined) {
    throw new Error("its SD card is not a file of the config");
  }
  let nand: string | null = null;
  if (isRecord(value.save)) {
    if (value.save.type !== "wii_nand" || !insideConfig(value.save.path)) {
      throw new Error("its save is not a NAND folder of the config");
    }
    nand = value.save.path;
  } else if (value.save !== undefined) {
    throw new Error("its save is not a NAND folder of the config");
  }
  if (value.gecko_codes !== undefined && !insideConfig(value.gecko_codes)) {
    throw new Error("its Gecko codes are not a file of the config");
  }
  const discs = Array.isArray(value.known_good_hashes) ? value.known_good_hashes : [];
  const bases = Array.isArray(value.base_disc) ? value.base_disc : [];
  const name = isText(value.name) ? value.name : value.key;
  return {
    key: value.key,
    name,
    gameId: value.game_id,
    // No frame_boundary in a config means vi_pre_si_poll (Brawlback's game-configs README).
    frameBoundary: value.frame_boundary === undefined ? 5 : boundary,
    launcher,
    baseDiscs: bases.filter((id): id is string => typeof id === "string" && /^[A-Z0-9]{6}$/.test(id)),
    card,
    geckoCodes: typeof value.gecko_codes === "string" ? value.gecko_codes : "",
    nand,
    knownGoodDiscs: discs.filter((hash): hash is string => typeof hash === "string" && /^[0-9a-f]{32}$/.test(hash)),
    replayFolder: isText(value.replay_folder) ? value.replay_folder : name,
    controllerTags: value.controller_tags === true,
  };
}

/** A room as Brawlback's server lists it (`game_lobby_list`, `game_lobby_snapshot`). */
export type LobbySummary = {
  id: string;
  name: string;
  game: string;
  gameName: string;
  players: number;
  maxPlayers: number;
  locked: boolean;
};

export function parseLobby(value: unknown): LobbySummary | null {
  if (!isRecord(value) || !isText(value.id) || !isText(value.game)) {
    return null;
  }
  const max = isInt(value.max_players, 2, 4) ? value.max_players : 2;
  return {
    id: value.id,
    name: typeof value.name === "string" ? value.name.slice(0, 64) : "",
    game: value.game,
    gameName: typeof value.game_name === "string" ? value.game_name.slice(0, 120) : "",
    players: isInt(value.players, 0, 4) ? value.players : 0,
    maxPlayers: max,
    locked: value.password_protected === true,
  };
}
