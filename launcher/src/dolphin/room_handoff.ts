/**
 * Handing a room code from the launcher to the game (docs/rooms-protocol.md, "Launcher and game").
 *
 * Two small files in Dolphin's online folder (`<User>/Online/`, next to `user.json`, which
 * Dolphin already watches):
 *
 * - `join-room.json`, launcher -> game: `{version, id, code, createdAt}`. Written (atomically) when
 *   a room in the list is clicked. A running game picks it up, deletes it and jumps to the room's
 *   character select; a game that is starting reads it once it reaches the menus.
 * - `game-status.json`, game -> launcher: `{version, state, screen, room, updatedAt, pid,
 *   lastRequest, inputDelay, scene, game}` (`scene` and `game` for the Discord activity,
 *   social/discord/setup.ts). Rewritten on every change and at least every 5 s. `state` is `idle` (menus, an
 *   idle online character select, a room) or `busy` (a match, a search, a single-player mode);
 *   `lastRequest` answers the last `join-room.json` by its `id`.
 *
 * A Direct request (a launcher invite to a Direct 1v1, docs/social-protocol.md §5) is the same
 * file with `{version, id, kind: "direct", connectCode, createdAt}`: the game goes to Direct's
 * character select and, on lock-in, searches that code. Every function here that takes a room code
 * also takes a connect code (`ABCD#123`) for that, and `CREATE_ROOM` for a create request
 * (`{version, id, kind: "create", ruleset?, createdAt}`: the game creates a room as WITH FRIENDS >
 * Create Room does, from Home's "Create room" button or a `brawlonline://room/create` link;
 * `ruleset` is the code in Home's ruleset box, absent for P+ default; docs/rulesets-protocol.md §4;
 * `public: false` makes the room private (the website's CREATE PRIVATE ROOM), absent public).
 * `QUEUE_UNRANKED` / `QUEUE_RANKED` / `QUEUE_TWOS` make a queue request (`{version, id, kind: "queue",
 * queue, createdAt}`, Home's Play unranked / Play ranked / Play 2v2): the game goes to that mode's
 * character select (2v2's: the player's party, docs/design/2v2.md). `QUEUE_UNRANKED_PAIRED` /
 * `QUEUE_RANKED_PAIRED` (a launcher search found the opponent, docs/design/every-game.md §6) add
 * `paired: true`: its search skips the waiting room. A Dolphin without it reads a plain queue request.
 *
 * Dolphin builds without this (everything before the rooms phase) write no status. Then the
 * launcher still writes the request, and when nothing answers it within a few seconds it takes
 * the request back and tells the player the code to type in game.
 */

import { randomUUID } from "crypto";
import { readFile, rename, unlink, writeFile } from "fs/promises";
import path from "path";

import {
  type QueueTarget,
  CREATE_ROOM,
  isQueueTarget,
  isRoomCode,
  QUEUE_RANKED,
  QUEUE_TWOS,
  QUEUE_UNRANKED,
  queueOf,
} from "./hand_off_target";

export { CREATE_ROOM, isRoomCode, QUEUE_RANKED, QUEUE_TWOS, QUEUE_UNRANKED };

export const ROOM_REQUEST_FILE = "join-room.json";
export const GAME_STATUS_FILE = "game-status.json";
/** A status older than this is from a game that is gone (or one that does not write it). */
export const STATUS_FRESH_MS = 15_000;
/** How long a running game has to answer a request. */
export const ACK_TIMEOUT_MS = 5_000;
const ACK_POLL_MS = 200;
/**
 * A create is answered `accepted` at once and `failed` (same id) when mm refuses it, within about a
 * second ("Too many rooms. Wait a moment."). Slower failures (no server for 20 s) show in game.
 */
export const FAILED_WATCH_MS = 3_000;

export type RoomRequest =
  | { version: 1; id: string; code: string; createdAt: string }
  | { version: 1; id: string; kind: "direct"; connectCode: string; createdAt: string }
  | { version: 1; id: string; kind: "create"; ruleset?: string; public?: false; createdAt: string }
  | {
      version: 1;
      id: string;
      kind: "queue";
      queue: "unranked" | "ranked" | "twos";
      paired?: true;
      createdAt: string;
    };

export type GameStatus = {
  version: number;
  state: "idle" | "busy";
  /** What the game shows: `menus`, `online-css`, `room`, `match`, `searching`, `single-player`, `other`. */
  screen?: string;
  /** The room the player is in, if any. */
  room?: string | null;
  updatedAt: string;
  pid?: number;
  lastRequest?: { id: string; result: "accepted" | "refused" | "failed"; message?: string } | null;
  /** A search's match is in a game this one can't switch to by itself: the launcher starts it (game-switch.md §4.3). */
  switchTo?: { game?: string; name?: string; mode?: string; at?: string } | null;
};

/** What happened to a room click while the game runs. */
export type RoomHandOffResult =
  /** The game took the code and is going to the room. */
  | { outcome: "accepted" }
  /** The game is busy (a match, a search, a single-player mode): nothing was sent. */
  | { outcome: "busy" }
  /** The game read the request and said no (`message` is its reason, if it gave one). */
  | { outcome: "refused"; message?: string }
  /** No game answered (an older build, or a game stuck loading): the request was taken back. */
  | { outcome: "no-response" }
  /** No netplay Dolphin is running: the caller starts one with Play. */
  | { outcome: "not-running" }
  /**
   * The open Dolphin plays another game (`game`: a Brawl Mods build's name, or Project Punch),
   * which can't go to P+'s rooms: nothing was sent, the player closes it first (bug report #281).
   */
  | { outcome: "other-game"; game: string };

export type StatusRead =
  | { kind: "missing" }
  | { kind: "stale"; status: GameStatus }
  | { kind: "fresh"; status: GameStatus };

export function requestPath(onlineDir: string): string {
  return path.join(onlineDir, ROOM_REQUEST_FILE);
}

export function statusPath(onlineDir: string): string {
  return path.join(onlineDir, GAME_STATUS_FILE);
}

/** Connect codes: a 2-4 letter prefix, `#`, a number; 8 characters at most. */
export function isConnectCode(code: string): boolean {
  return code.length <= 8 && /^[A-Z]{2,4}#[1-9][0-9]{0,3}$/.test(code);
}

/** Ruleset codes: 6 letters of the room codes' alphabet (docs/rulesets-protocol.md). */
export function isRulesetCode(code: string): boolean {
  return /^[BCDFGHJKLMNPQRSTVWXZ]{6}$/.test(code);
}

/** A room code, a connect code (Direct), `CREATE_ROOM`, `QUEUE_UNRANKED` or `QUEUE_RANKED`. */
export function isHandOffCode(code: string): boolean {
  return isRoomCode(code) || isConnectCode(code) || code === CREATE_ROOM || isQueueTarget(code);
}

/**
 * Writes `join-room.json` atomically (a reader never sees half a file): a room request for a room
 * code, a Direct request for a connect code, a create request (with the ruleset code, if any) for
 * `CREATE_ROOM`, a queue request for `QUEUE_UNRANKED` / `QUEUE_RANKED`.
 */
export async function writeRoomRequest(
  onlineDir: string,
  code: string,
  now = new Date(),
  ruleset?: string,
  isPrivate?: boolean,
): Promise<RoomRequest> {
  if (!isHandOffCode(code)) {
    throw new Error(`Not a room or connect code: ${code}`);
  }
  if (ruleset !== undefined && (code !== CREATE_ROOM || !isRulesetCode(ruleset))) {
    throw new Error(`Not a ruleset code for a create request: ${ruleset}`);
  }
  if (isPrivate && code !== CREATE_ROOM) {
    throw new Error(`Only a create request can be private: ${code}`);
  }
  const id = randomUUID();
  const createdAt = now.toISOString();
  const req: RoomRequest =
    code === CREATE_ROOM
      ? {
          version: 1,
          id,
          kind: "create",
          ...(ruleset !== undefined ? { ruleset } : {}),
          ...(isPrivate ? { public: false as const } : {}),
          createdAt,
        }
      : isQueueTarget(code)
      ? queueRequest(id, code, createdAt)
      : isRoomCode(code)
      ? { version: 1, id, code, createdAt }
      : { version: 1, id, kind: "direct", connectCode: code, createdAt };
  const file = requestPath(onlineDir);
  const tmp = `${file}.${id}.tmp`;
  await writeFile(tmp, JSON.stringify(req, null, 2));
  await rename(tmp, file);
  return req;
}

function queueRequest(id: string, code: QueueTarget, createdAt: string): RoomRequest {
  const { queue, paired } = queueOf(code);
  return { version: 1, id, kind: "queue", queue, ...(paired ? { paired: true as const } : {}), createdAt };
}

/** Removes `join-room.json` if it is still this request (or any request, without `id`). */
export async function clearRoomRequest(onlineDir: string, id?: string): Promise<boolean> {
  const file = requestPath(onlineDir);
  try {
    if (id) {
      const current = JSON.parse(await readFile(file, "utf8")) as Partial<RoomRequest>;
      if (current.id !== id) {
        return false;
      }
    }
    await unlink(file);
    return true;
  } catch {
    return false;
  }
}

/** Reads `game-status.json`. Anything unreadable counts as missing. */
export async function readGameStatus(onlineDir: string, now = Date.now()): Promise<StatusRead> {
  let status: GameStatus;
  try {
    status = JSON.parse(await readFile(statusPath(onlineDir), "utf8")) as GameStatus;
  } catch {
    return { kind: "missing" };
  }
  if (!status || typeof status !== "object" || (status.state !== "idle" && status.state !== "busy")) {
    return { kind: "missing" };
  }
  const at = Date.parse(status.updatedAt);
  if (!Number.isFinite(at) || now - at > STATUS_FRESH_MS) {
    return { kind: "stale", status };
  }
  return { kind: "fresh", status };
}

export type HandOffOptions = {
  /** A create request's ruleset code (absent: P+ default). */
  ruleset?: string;
  /** A create request makes a private room. */
  isPrivate?: boolean;
  ackTimeoutMs?: number;
  /** How long to keep watching after `accepted` (default: a create's FAILED_WATCH_MS, else 0). */
  watchAfterAcceptMs?: number;
  pollMs?: number;
  sleep?: (ms: number) => Promise<void>;
  now?: () => number;
};

/**
 * A game that is playing or searching ("Finish your current game first."). `busy` on another screen
 * (`other`: a menu page under the main menu's, a rules or controls page) is the game's to answer:
 * it says "Go back to the menus first." there, which the launcher showed as "Finish your current
 * game first." (bug report #224, on the main menu's VERSUS page).
 */
function isBusy(status: GameStatus): boolean {
  return status.state === "busy" && status.screen !== "other";
}

/**
 * Hands `code` (a room code, or a connect code for Direct) to a running game: refuses at once when its status says busy, else writes the
 * request and waits for the game's answer. Without an answer the request is taken back, so a later
 * game start does not act on it.
 */
export async function handOffRoom(
  onlineDir: string,
  code: string,
  opts: HandOffOptions = {},
): Promise<RoomHandOffResult> {
  const sleep = opts.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  const now = opts.now ?? Date.now;
  const before = await readGameStatus(onlineDir, now());
  if (before.kind === "fresh" && isBusy(before.status)) {
    return { outcome: "busy" };
  }
  const req = await writeRoomRequest(onlineDir, code, new Date(now()), opts.ruleset, opts.isPrivate);
  const deadline = now() + (opts.ackTimeoutMs ?? ACK_TIMEOUT_MS);
  while (now() < deadline) {
    await sleep(opts.pollMs ?? ACK_POLL_MS);
    const s = await readGameStatus(onlineDir, now());
    const answer = s.kind === "missing" ? null : s.status.lastRequest;
    if (answer?.id === req.id) {
      switch (answer.result) {
        case "accepted":
          return await watchAfterAccept(onlineDir, req.id, opts, code === CREATE_ROOM ? FAILED_WATCH_MS : 0);
        case "refused":
          return s.kind === "fresh" && isBusy(s.status)
            ? { outcome: "busy" }
            : { outcome: "refused", message: answer.message };
        default:
          return { outcome: "refused", message: answer.message };
      }
    }
  }
  await clearRoomRequest(onlineDir, req.id);
  return { outcome: "no-response" };
}

/** Keeps reading the status for `watchMs` after `accepted`: a `failed` for the same request wins. */
async function watchAfterAccept(
  onlineDir: string,
  id: string,
  opts: HandOffOptions,
  defaultMs: number,
): Promise<RoomHandOffResult> {
  const sleep = opts.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  const now = opts.now ?? Date.now;
  const until = now() + (opts.watchAfterAcceptMs ?? defaultMs);
  while (now() < until) {
    await sleep(opts.pollMs ?? ACK_POLL_MS);
    const s = await readGameStatus(onlineDir, now());
    const answer = s.kind === "missing" ? null : s.status.lastRequest;
    if (answer?.id === id && answer.result !== "accepted") {
      return { outcome: "refused", message: answer.message };
    }
  }
  return { outcome: "accepted" };
}
