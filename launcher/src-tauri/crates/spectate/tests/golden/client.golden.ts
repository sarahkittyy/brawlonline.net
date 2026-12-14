/**
 * What src/spectate's SpectateClient does in fixed runs against a plain TCP server on this computer, with the
 * launcher's SpectatorChat in some of them: after each step its state and what the listeners were told, the requests
 * as their lines arrived, the playback requests (comms), the games' files on disk, the waits between reconnects, the
 * timers set, the chat's files and the log lines, for crates/spectate (tests/client_golden.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/client.golden.ts > src-tauri/crates/spectate/tests/golden/client.json
 *
 * The requests go over a named pipe (fetchOver). The clock is the script's: the client's timers (the status poll, Auto play's wait, a silent stream's limit), its
 * waits between reconnects and `Date.now()` are held here and let go by a step.
 */
import electronLog from "electron-log";
import { mkdtemp, readdir, readFile, rm, writeFile } from "fs/promises";
import net from "net";
import os from "os";
import path from "path";
import { deflateSync } from "zlib";

import { crc32 } from "../../../../../src/replays/replay_format";
import { SpectateClient } from "../../../../../src/spectate/spectate_client";
import { SpectatorChat } from "../../../../../src/spectate/spectator_chat";

/**
 * Node's own fetch with its connections made to `pipe` (a named pipe, a Unix socket elsewhere), whatever address the
 * URL has: this computer's TCP loopback fails at times while other work fills it (`connect ETIMEDOUT 127.0.0.1` after
 * 0.3 s), and a pipe does not. The requests are the bytes Node's fetch writes to any connection.
 */
async function fetchOver(pipe: string): Promise<typeof fetch> {
  // The class of Node's own dispatcher: its undici is no module a script can import. It is there after a first fetch.
  await fetch("data:,");
  const globalDispatcher = (globalThis as unknown as Record<symbol, object>)[Symbol.for("undici.globalDispatcher.1")];
  const Dispatcher = globalDispatcher.constructor as new (options: unknown) => unknown;
  const dispatcher = new Dispatcher({ connect: { socketPath: pipe } });
  return (input, init) => fetch(input, { ...init, dispatcher } as RequestInit);
}
const pipeName = (name: string) =>
  process.platform === "win32"
    ? `\\\\.\\pipe\\${name}-${process.pid}`
    : path.join(os.tmpdir(), `${name}-${process.pid}.sock`);
const PORT = 4321;

const uidOf = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, BOB] = ["a", "b"].map(uidOf);
const STREAM = "3fa9c0d1e2b4";
const OTHER = "bbbbbbbbbbbb";
const THIRD = "cccccccccccc";
const UID = "00112233445566778899aabbccddeeff";

// ---------------------------------------------------------------- the clock

type Kind = "idle" | "status" | "wait" | "sleep" | "token" | "play";
type Held = { kind: Kind; fn: () => void; repeat: boolean };
const held: Held[] = [];
let timersSet: string[] = [];
const real = {
  setTimeout: global.setTimeout,
  setInterval: global.setInterval,
  clearTimeout: global.clearTimeout,
  clearInterval: global.clearInterval,
};
const kindOf = (ms: unknown): Kind | null =>
  ms === 250 ? "status" : ms === 3000 ? "wait" : ms === 45000 ? "idle" : null;
const hold = (kind: Kind, fn: () => void, repeat: boolean, ms: number) => {
  const t: Held = { kind, fn, repeat };
  held.push(t);
  if (kind !== "idle") {
    timersSet.push(`${kind} ${ms}`);
  }
  return t;
};
const letGo = (t: unknown): boolean => {
  const i = held.indexOf(t as Held);
  if (i >= 0) {
    held.splice(i, 1);
  }
  return i >= 0;
};
global.setTimeout = ((fn: () => void, ms: number, ...args: unknown[]) => {
  const kind = kindOf(ms);
  return kind === "wait" || kind === "idle"
    ? hold(kind, fn, false, ms)
    : (real.setTimeout as (...a: unknown[]) => unknown)(fn, ms, ...args);
}) as unknown as typeof setTimeout;
global.setInterval = ((fn: () => void, ms: number, ...args: unknown[]) =>
  kindOf(ms) === "status"
    ? hold("status", fn, true, ms)
    : (real.setInterval as (...a: unknown[]) => unknown)(fn, ms, ...args)) as unknown as typeof setInterval;
global.clearTimeout = ((t: unknown) => {
  if (!letGo(t)) {
    real.clearTimeout(t as NodeJS.Timeout);
  }
}) as typeof clearTimeout;
global.clearInterval = ((t: unknown) => {
  if (!letGo(t)) {
    real.clearInterval(t as NodeJS.Timeout);
  }
}) as typeof clearInterval;
/** Lets the oldest held thing of a kind go. False when nothing of it is held. */
function fire(kind: Kind): boolean {
  const t = held.find((h) => h.kind === kind);
  if (!t) {
    return false;
  }
  if (!t.repeat) {
    letGo(t);
  }
  t.fn();
  return true;
}
const gate = (kind: Kind) => new Promise<void>((resolve) => held.push({ kind, fn: resolve, repeat: false }));
const pause = (ms: number) => new Promise((resolve) => real.setTimeout(resolve, ms));
let now = 0;
Date.now = () => now;

// ---------------------------------------------------------------- what a run has

/** A chunk as the replay writer stores it (ReplayFile EncodeChunk). */
function chunk(type: string, raw: Buffer, deflate = false): Buffer {
  const stored = deflate ? deflateSync(raw) : raw;
  const h = Buffer.alloc(20);
  h.write(type, 0, "latin1");
  h.writeUInt32LE(deflate ? 1 : 0, 4);
  h.writeUInt32LE(stored.length, 8);
  h.writeUInt32LE(raw.length, 12);
  h.writeUInt32LE(crc32(stored), 16);
  return Buffer.concat([h, stored]);
}
function frms(first: number, count: number): Buffer {
  const raw = Buffer.alloc(16);
  raw.writeUInt32LE(first, 0);
  raw.writeUInt16LE(count, 4);
  return chunk("FRMS", raw, true);
}
const INFO = chunk("INFO", Buffer.from("{}")).toString("base64");
const ENDG = chunk("ENDG", Buffer.from('{"endMethod":"game"}')).toString("base64");
const frames = (first: number, count: number) => frms(first, count).toString("base64");

type Json = unknown;
function entry(id: string, startedAt: string, patch: Record<string, Json> = {}, game: Record<string, Json> = {}) {
  return {
    id,
    mode: "direct",
    room: null,
    isTeams: false,
    startedAt,
    spectators: 0,
    game: { number: 1, place: 1, startedAt, stageId: 3, state: "playing", ...game },
    players: [
      { uid: "p1", displayName: "ann", connectCode: "ANN#1", characterId: 2, costume: 0, teamId: null, wins: 0 },
      { uid: "p2", displayName: "bob", connectCode: "BOB#2", characterId: 9, costume: 0, teamId: null, wins: 0 },
    ],
    ...patch,
  };
}
const FIRST = entry(STREAM, "2026-10-14T01:00:00Z");
const SECOND = entry(OTHER, "2026-10-14T01:05:00Z");
const chatLine = (id: number, who: string, displayName: string, text: string) => ({
  id,
  uid: who,
  displayName,
  connectCode: `${displayName.slice(0, 3).toUpperCase()}#1`,
  text,
  at: "2026-11-15T20:00:00.000Z",
});

type Reply = { status: number; body: string | null };
type Set = {
  /** What /v1/live answers: the list, or the answer itself (status 0: the server lets go). */
  list?: Json;
  listReply?: Reply | null;
  /** Answers for the next requests for a watch stream, in place of a stream. */
  refuse?: Reply[];
  status?: Json;
  open?: boolean;
  closeOnEnd?: boolean;
  token?: string | null;
  /** What the next calls for a token give, before `token`. */
  tokens?: (string | null)[];
  holdToken?: boolean;
  holdPlay?: boolean;
  playFail?: string | null;
  now?: number;
  /** spectateDir() throws this. */
  dirFails?: string | null;
  /** spectateDir() is a file. */
  dirIsFile?: boolean;
};
type Act =
  | { do: "list"; uid: string }
  | { do: "watch"; uid: string; stream?: Json }
  | { do: "stop" | "end" | "drop" | "settle" }
  | { do: "setAutoPlay"; on?: Json }
  | { do: "setAutoPlayGames"; games?: Json }
  /** `fill`: what stands where the text says <fill>, so many times. */
  | { do: "push"; text?: string; hex?: string; fill?: { text: string; times: number } }
  | { do: "fire"; kind: Kind }
  | ({ do: "set" } & Set);
type Step = { name: string; act: Act };
type Scenario = { name: string; chat?: boolean; windows?: boolean; set?: Set; steps: Step[] };

const json = (status: number, body: Json): Reply => ({ status, body: JSON.stringify(body) });
const sse = (...evs: Json[]) => evs.map((ev) => `data: ${JSON.stringify(ev)}\n\n`).join("");
const watch = (stream?: Json, uid = ME): Act =>
  stream === undefined ? { do: "watch", uid } : { do: "watch", uid, stream };
const push = (...evs: Json[]): Act => ({ do: "push", text: sse(...evs) });
const raw = (text: string): Act => ({ do: "push", text });
const filled = (text: string, fill: string, times: number): Act => ({ do: "push", text, fill: { text: fill, times } });
const set = (s: Set): Act => ({ do: "set", ...s });
const fireOf = (kind: Kind): Act => ({ do: "fire", kind });
const welcome = (stream: Json = FIRST, more: Record<string, Json> = {}) => ({
  type: "welcome",
  stream,
  you: ME,
  chat: [],
  ...more,
});
const game = (place: Json, uid: Json = UID) => ({ type: "game", game: place, number: place, uid });
const piece = (place: Json, i: Json, b: Json) => ({ type: "chunk", game: place, i, b });
/** The steps every watching run starts with. */
const started = (stream: Json = FIRST, id = STREAM): Step[] => [
  { name: "watched", act: watch(id) },
  { name: "welcomed", act: push(welcome(stream)) },
];
const T0 = 1_765_000_000_000;
const idOf = (id = STREAM, at = T0) => `spectate-${id}-${at.toString(36)}`;
const status = (state: string, more: Record<string, Json> = {}, id = STREAM, at = T0) =>
  set({ status: { commandId: idOf(id, at), state, ...more } });
// An event whose text is cut inside a character.
const cutEvent = Buffer.from(sse({ type: "chat", line: chatLine(3, BOB, "bob", "ねこ") }));
const cutAt = cutEvent.indexOf(Buffer.from("ね")) + 1;

const scenarios: Scenario[] = [
  {
    name: "the list",
    steps: [
      { name: "the list as the server gave it", act: { do: "list", uid: ME } },
      {
        name: "a list with what this launcher does not know, in the server's order",
        act: set({
          list: {
            later: { a: [1, 2.5, -0, 1e21, "x"], b: null },
            games: [entry(STREAM, "2026-10-14T01:00:00Z", { build: "rex-0.5", more: true }), 5, null],
            count: 1.0,
          },
        }),
      },
      { name: "asked again", act: { do: "list", uid: BOB } },
      { name: "an answer that is no JSON", act: set({ listReply: { status: 200, body: "<html>" } }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "an answer with no body", act: set({ listReply: { status: 200, body: null } }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "an answer that is a text", act: set({ listReply: json(200, "text") }) },
      { name: "asked", act: { do: "list", uid: ME } },
      {
        name: "refused with a message",
        act: set({ listReply: json(503, { error: { message: "Try again later." } }) }),
      },
      { name: "asked", act: { do: "list", uid: ME } },
      {
        name: "refused with a message that is a number",
        act: set({ listReply: json(500, { error: { message: 5 } }) }),
      },
      { name: "asked", act: { do: "list", uid: ME } },
      {
        name: "refused with a message that is a list",
        act: set({ listReply: json(500, { error: { message: [1, null, "a"] } }) }),
      },
      { name: "asked", act: { do: "list", uid: ME } },
      {
        name: "refused with a message that is an object",
        act: set({ listReply: json(400, { error: { message: {} } }) }),
      },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "refused with no message", act: set({ listReply: json(401, { error: {} }) }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "refused with no JSON", act: set({ listReply: { status: 404, body: "Not found" } }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "refused with nothing", act: set({ listReply: { status: 500, body: null } }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "the server lets go", act: set({ listReply: { status: 0, body: null } }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "not logged in", act: set({ listReply: null, token: null }) },
      { name: "asked", act: { do: "list", uid: ME } },
      { name: "an empty token", act: set({ token: "" }) },
      { name: "asked", act: { do: "list", uid: ME } },
    ],
  },
  {
    name: "a set watched from its first game to the stream's end, with the chat",
    chat: true,
    steps: [
      {
        name: "the page's games filter and Auto play before anything is watched",
        act: { do: "setAutoPlayGames", games: [] },
      },
      { name: "watched", act: watch(STREAM) },
      {
        name: "the welcome",
        act: push(
          welcome(
            { ...FIRST, spectators: 3 },
            {
              chat: [chatLine(1, BOB, "bob", "hi all"), chatLine(2, BOB, "bob", "ねこ \u{1f600}")],
              spectators: [{ uid: BOB, displayName: "bob", connectCode: "BOB#1" }],
            },
          ),
        ),
      },
      { name: "the first game", act: push(game(1)) },
      {
        name: "two chunks and who watches in one piece",
        act: push(piece(1, 0, INFO), piece(1, 1, frames(600, 60)), { type: "spectators", count: 4 }),
      },
      {
        name: "a ping, and an event cut inside a character",
        act: {
          do: "push",
          hex: Buffer.concat([Buffer.from(": ping\n\n"), cutEvent.subarray(0, cutAt)]).toString("hex"),
        },
      },
      {
        name: "its rest, with line ends of another kind",
        act: {
          do: "push",
          hex: Buffer.concat([
            cutEvent.subarray(cutAt, cutEvent.length - 2),
            Buffer.from(
              `\r\n\r\ndata: {"type":\r\ndata: "spectators",\r\ndata:"count":5}\r\revent: x\nid: 7\ndata: \n\n`,
            ),
          ]).toString("hex"),
        },
      },
      { name: "a carriage return at a piece's end", act: raw(`data: {"type":"spectators","count":6}\r`) },
      { name: "and the line feed after it", act: raw(`\ndata: {"type":"spectators","count":7}\n\n`) },
      {
        name: "the game's end and the next game",
        act: push(piece(1, 2, frames(660, 23)), piece(1, 3, ENDG), { type: "end", game: 1 }, game(2)),
      },
      { name: "the second game's chunks", act: push(piece(2, 0, INFO), piece(2, 1, frames(600, 10))) },
      {
        name: "its uploader stopped",
        act: push({ type: "bad", game: 2, error: "The rest of this game wasn't streamed." }),
      },
      { name: "a third game", act: push(game(3), piece(3, 0, INFO)) },
      { name: "playback's status is read", act: fireOf("status") },
      {
        name: "the spectator typed a line",
        act: status("playing", { chat: { run: "r1", out: [{ seq: 1, stream: STREAM, send: "gg" }] } }),
      },
      { name: "it is read", act: fireOf("status") },
      { name: "read again", act: fireOf("status") },
      {
        name: "the stream is over, with more after it in the same piece",
        act: push({ type: "over" }, { type: "spectators", count: 99 }, game(4)),
      },
      { name: "read at the end", act: fireOf("status") },
      { name: "Dolphin asks to be closed", act: status("close") },
      { name: "it is closed", act: fireOf("status") },
      { name: "the next reading stops the readings", act: fireOf("status") },
      { name: "no more readings", act: fireOf("status") },
    ],
  },
  {
    name: "a stream that drops, is refused and comes back",
    steps: [
      ...started(),
      { name: "a game and two chunks", act: push(game(1), piece(1, 0, INFO), piece(1, 1, frames(600, 60))) },
      { name: "the server ends the stream", act: { do: "end" } },
      { name: "busy", act: set({ refuse: [json(500, { error: { message: "busy" } })] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "no JSON", act: set({ refuse: [{ status: 502, body: "<html>" }] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "a message that is a number", act: set({ refuse: [json(503, { error: { message: 7 } })] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "a message that is null", act: set({ refuse: [json(500, { error: { message: null } })] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "nothing at all", act: set({ refuse: [{ status: 429, body: null }] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "the wait is over: a stream again", act: fireOf("sleep") },
      { name: "a chunk before any welcome", act: push(piece(1, 2, frames(660, 60))) },
      { name: "the server lets go of it", act: { do: "drop" } },
      { name: "the wait is over: a stream", act: fireOf("sleep") },
      { name: "welcomed again", act: push(welcome({ ...FIRST, spectators: 9 })) },
      { name: "the server lets go", act: { do: "drop" } },
      { name: "an answer with no stream", act: set({ refuse: [{ status: 204, body: null }] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      {
        name: "an answer with a whole body",
        act: set({ refuse: [{ status: 200, body: sse(welcome(), piece(1, 3, frames(720, 60))) }] }),
      },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "an empty answer", act: set({ refuse: [{ status: 200, body: "" }] }) },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "the wait is over: a stream", act: fireOf("sleep") },
      { name: "it says nothing for 45 s", act: fireOf("idle") },
      { name: "the wait is over: a stream", act: fireOf("sleep") },
      {
        name: "an event that is large in bytes only",
        act: filled(`data: ${JSON.stringify({ type: "spectators", count: 11, pad: "<fill>" })}\n\n`, "é", 140_000),
      },
      { name: "an event that never ends", act: filled(`data: {"type":"chat","x":"<fill>`, "x", 263_000) },
      { name: "the wait is over: a stream", act: fireOf("sleep") },
      {
        name: "an event of the largest size",
        act: filled(`data: ${JSON.stringify({ type: "spectators", count: 12, pad: "<fill>" })}\n\n`, "x", 250_000),
      },
      {
        name: "the stream is gone for good",
        act: set({ refuse: [json(404, { error: { code: "not_found", message: "This game has ended." } })] }),
      },
      { name: "the server lets go", act: { do: "drop" } },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "nothing waits any more", act: fireOf("sleep") },
    ],
  },
  {
    name: "a first connection that fails",
    steps: [
      {
        name: "refused: not allowed",
        act: set({ refuse: [json(403, { error: { message: "You can't watch this game." } })] }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "refused: no session", act: set({ refuse: [{ status: 401, body: null }] }) },
      { name: "watched", act: watch(STREAM) },
      {
        name: "refused: gone, with a message that is no text",
        act: set({ refuse: [json(404, { error: { message: { a: 1 } } })] }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "no token for the stream", act: set({ tokens: ["t", null] }) },
      { name: "watched", act: watch(STREAM) },
      { name: "an empty token for the stream", act: set({ tokens: ["t", ""] }) },
      { name: "watched", act: watch(STREAM) },
      { name: "a server error first", act: set({ refuse: [json(500, { error: { message: "busy" } })] }) },
      { name: "watched", act: watch(STREAM) },
      { name: "the wait is over: a stream", act: fireOf("sleep") },
      { name: "welcomed", act: push(welcome()) },
      { name: "stopped", act: { do: "stop" } },
      { name: "watched again", act: watch(STREAM) },
      { name: "stopped while connecting", act: { do: "stop" } },
      { name: "watched again", act: watch(STREAM) },
      { name: "another game watched while connecting", act: set({ list: { games: [FIRST, SECOND] } }) },
      { name: "watched", act: watch(OTHER) },
      { name: "welcomed", act: push(welcome(SECOND)) },
      { name: "the server lets go while a first connection waits", act: set({ refuse: [{ status: 0, body: null }] }) },
      { name: "watched", act: watch(STREAM) },
      { name: "stopped during the wait", act: { do: "stop" } },
      { name: "nothing waits", act: fireOf("sleep") },
    ],
  },
  {
    name: "what watch refuses, and where it starts",
    steps: [
      { name: "no stream id", act: watch() },
      { name: "a word", act: watch("nope") },
      { name: "capital letters", act: watch("3FA9C0D1E2B4") },
      { name: "13 characters", act: watch("3fa9c0d1e2b40") },
      { name: "an id and a line end", act: watch("3fa9c0d1e2b4\n") },
      { name: "null", act: watch(null) },
      { name: "a number", act: watch(5) },
      { name: "a number of 12 digits", act: watch(123456789012) },
      { name: "a list with the id", act: watch([STREAM]) },
      { name: "a game that is not live", act: watch("000000000000") },
      { name: "not logged in", act: set({ token: null }) },
      { name: "watched", act: watch(STREAM) },
      {
        name: "the list is refused",
        act: set({ token: "t", listReply: json(503, { error: { message: "Try again later." } }) }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "the list cannot be had", act: set({ listReply: { status: 0, body: null } }) },
      { name: "watched", act: watch(STREAM) },
      { name: "the list is null", act: set({ listReply: json(200, null) }) },
      { name: "watched", act: watch(STREAM) },
      { name: "the list has no games", act: set({ listReply: json(200, {}) }) },
      { name: "watched", act: watch(STREAM) },
      { name: "the games are a number", act: set({ listReply: json(200, { games: 5 }) }) },
      { name: "watched", act: watch(STREAM) },
      { name: "the games are null", act: set({ listReply: json(200, { games: null }) }) },
      { name: "watched", act: watch(STREAM) },
      { name: "a game that is null", act: set({ listReply: json(200, { games: [5, "x", null, FIRST] }) }) },
      { name: "watched", act: watch(STREAM) },
      {
        name: "the player plays in it",
        act: set({
          listReply: null,
          list: { games: [entry(STREAM, "2026-10-14T01:00:00Z", { players: [{ uid: "p1" }, { uid: ME }] })] },
        }),
      },
      { name: "watched", act: watch(STREAM) },
      {
        name: "its players are null",
        act: set({ list: { games: [entry(STREAM, "2026-10-14T01:00:00Z", { players: null })] } }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "it has no players", act: set({ list: { games: [{ id: STREAM }] } }) },
      { name: "watched", act: watch(STREAM) },
      { name: "its players are a text", act: set({ list: { games: [{ id: STREAM, players: "none" }] } }) },
      { name: "watched", act: watch(STREAM) },
      { name: "a player that is null", act: set({ list: { games: [{ id: STREAM, players: [null] }] } }) },
      { name: "watched", act: watch(STREAM) },
      { name: "it has no game", act: set({ list: { games: [{ id: STREAM, players: [] }] } }) },
      { name: "watched", act: watch(STREAM) },
      { name: "its game is null", act: set({ list: { games: [{ id: STREAM, players: [], game: null }] } }) },
      { name: "watched", act: watch(STREAM) },
      {
        name: "between games",
        act: set({
          now: 1_765_000_000_001,
          list: { games: [entry(STREAM, "2026-10-14T01:00:00Z", { spectators: 12 }, { place: 2, state: "between" })] },
        }),
      },
      { name: "watched", act: watch(STREAM) },
      {
        name: "over",
        act: set({
          now: 1_765_000_000_002,
          list: { games: [entry(STREAM, "2026-10-14T01:00:00Z", { spectators: null }, { place: 3, state: "over" })] },
        }),
      },
      { name: "watched", act: watch(STREAM) },
      {
        name: "no place",
        act: set({
          now: 1_765_000_000_003,
          list: { games: [{ id: STREAM, players: [], game: {}, spectators: "many" }] },
        }),
      },
      { name: "watched", act: watch(STREAM) },
      {
        name: "a place that is a text, between games",
        act: set({ now: 99, list: { games: [{ id: STREAM, players: [], game: { place: "2", state: "between" } }] } }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "welcomed", act: push(welcome()) },
      {
        name: "a large place",
        act: set({ now: 0, list: { games: [{ id: STREAM, players: [], game: { place: 1e21 } }] } }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "welcomed", act: push(welcome()) },
      {
        name: "a game whose id is a number",
        act: set({ list: { games: [{ id: 123456789012, players: [], game: {} }] } }),
      },
      { name: "watched by that number", act: watch(123456789012) },
      {
        name: "the Spectate folder cannot be named",
        act: set({ list: { games: [FIRST] }, dirFails: "No Dolphin installation" }),
      },
      { name: "watched", act: watch(STREAM) },
      { name: "stopped", act: { do: "stop" } },
    ],
  },
  {
    name: "the Spectate folder is a file",
    windows: true,
    steps: [
      { name: "a file where the folder would be", act: set({ dirIsFile: true }) },
      { name: "watched", act: watch(STREAM) },
    ],
  },
  {
    name: "games that are not what was expected",
    steps: [
      { name: "watched", act: watch(STREAM) },
      { name: "the welcome and another game than the expected one, in one piece", act: push(welcome(), game(2)) },
      { name: "its chunks", act: push(piece(2, 0, INFO), piece(2, 1, frames(600, 60))) },
      { name: "the same game again", act: push(game(2)) },
      { name: "a chunk for it", act: push(piece(2, 0, INFO)) },
      {
        name: "games that are none",
        act: push(
          game(0),
          game(-1),
          game(1.5),
          game("3"),
          game(null),
          game(3, 5),
          { type: "game", game: 3 },
          { type: "game", uid: UID },
        ),
      },
      {
        name: "what is no chunk",
        act: push(piece(2, 2, Buffer.from("not a chunk at all, really").toString("base64"))),
      },
      {
        name: "base64 with what is none in it",
        act: push(piece(2, 3, `!${INFO.slice(0, 10)} \n${INFO.slice(10)}==junk`)),
      },
      {
        name: "an end for a game that has no file, and ends that name none",
        act: push({ type: "end", game: 9 }, { type: "end", game: "2" }, { type: "end" }),
      },
      { name: "the game's end without its ENDG", act: push({ type: "end", game: 2 }) },
      { name: "a chunk after the end", act: push(piece(2, 4, INFO)) },
      {
        name: "bad for a game that ended, for one that has no file, and for none",
        act: push(
          { type: "bad", game: 2, error: "late" },
          { type: "bad", game: 9 },
          { type: "bad" },
          { type: "bad", game: { a: 1 }, error: [1, null] },
        ),
      },
      { name: "a game whose id is no game id", act: push(game(3, "../../etc")) },
      {
        name: "chunks that are none",
        act: push(
          piece(1.5, 0, INFO),
          piece(2, "1", INFO),
          piece(2, 1, 5),
          piece("2", 1, INFO),
          { type: "chunk", game: 2, i: 1 },
          { type: "chunk" },
        ),
      },
      { name: "a chunk for a game that has no file", act: push(piece(9, 0, INFO)) },
      { name: "after it the stream is asked from there", act: { do: "end" } },
      { name: "the wait is over", act: fireOf("sleep") },
      { name: "welcomed, with a stream that is a list", act: push(welcome([1, 2])) },
      { name: "welcomed, with a stream that is a text", act: push(welcome("text")) },
      { name: "welcomed, with no stream", act: push({ type: "welcome" }) },
      { name: "welcomed, with spectators that are null", act: push(welcome({ ...FIRST, spectators: null })) },
      { name: "welcomed, with spectators that are a text", act: push(welcome({ id: STREAM, spectators: "some" })) },
      {
        name: "who watches: counts that are none",
        act: push({ type: "spectators", count: 1.5 }, { type: "spectators", count: "4" }, { type: "spectators" }),
      },
      { name: "who watches: a large count, and minus zero", act: push({ type: "spectators", count: 1e21 }) },
      { name: "minus zero", act: raw(`data: {"type":"spectators","count":-0}\n\n`) },
      { name: "a game far ahead", act: push(game(1e21)) },
      { name: "an earlier game after it", act: push(game(5), piece(5, 0, INFO)) },
      { name: "a later game cuts the open ones before it", act: push(game(7)) },
      {
        name: "what is no event",
        act: raw(
          `data: null\n\ndata: 5\n\ndata: "welcome"\n\ndata: []\n\ndata: {}\n\ndata: {"type":"Welcome"}\n\ndata: {"type":["over"]}\n\n` +
            `data: {not json}\n\ndata:\n\n\n\nevent: over\n\ndata:{"type":"spectators","count":21}\n\ndata:  {"type":"spectators","count":22}\n\n`,
        ),
      },
      { name: "over", act: push({ type: "over" }) },
      { name: "stopped", act: { do: "stop" } },
    ],
  },
  {
    name: "the expected game comes, then a set's later games",
    steps: [
      {
        name: "between games: the next one is expected",
        act: set({ list: { games: [entry(STREAM, "2026-10-14T01:00:00Z", {}, { place: 2, state: "between" })] } }),
      },
      ...started(entry(STREAM, "2026-10-14T01:00:00Z", { build: "rex-0.5" }, { place: 2, state: "between" })),
      { name: "the expected game", act: push(game(3), piece(3, 0, INFO)) },
      { name: "the next", act: push(piece(3, 1, ENDG), { type: "end", game: 3 }, game(4)) },
      { name: "a welcome that names another build", act: push(welcome({ ...FIRST, build: 5 })) },
      { name: "the next game is written for it", act: push(game(5)) },
      { name: "a welcome that names no build", act: push(welcome({ ...FIRST, build: "" })) },
      { name: "Close Dolphin after a spectated game ends is off", act: set({ closeOnEnd: false }) },
      { name: "the stream's end", act: push({ type: "over" }) },
    ],
  },
  {
    name: "Auto play",
    steps: [
      { name: "two games are live", act: set({ list: { games: [FIRST, SECOND] } }) },
      ...started(),
      { name: "Auto play on", act: { do: "setAutoPlay", on: true } },
      { name: "on, as a number", act: { do: "setAutoPlay", on: 1 } },
      { name: "on, as a text", act: { do: "setAutoPlay", on: "yes" } },
      { name: "off, as zero", act: { do: "setAutoPlay", on: 0 } },
      { name: "off, as null", act: { do: "setAutoPlay", on: null } },
      { name: "off, as nothing", act: { do: "setAutoPlay" } },
      { name: "off", act: { do: "setAutoPlay", on: false } },
      { name: "on", act: { do: "setAutoPlay", on: true } },
      { name: "the stream's end", act: push({ type: "over" }) },
      { name: "Dolphin counts down", act: status("ended", { nextIn: 3 }) },
      { name: "read", act: fireOf("status") },
      { name: "the countdown ran out", act: set({ now: T0 + 100, status: { commandId: idOf(), state: "next" } }) },
      { name: "read: the other game is watched", act: fireOf("status") },
      { name: "welcomed", act: push(welcome(SECOND)) },
      { name: "read", act: fireOf("status") },
      { name: "its end", act: push({ type: "over" }) },
      {
        name: "the first game is over in the list; Dolphin says next for the new request",
        act: set({
          list: { games: [entry(STREAM, "2026-10-14T01:00:00Z", {}, { state: "over" }), SECOND] },
          status: { commandId: idOf(OTHER, T0 + 100), state: "next" },
        }),
      },
      { name: "read: nothing else is live", act: fireOf("status") },
      { name: "read while it waits", act: fireOf("status") },
      { name: "the wait is over: still nothing", act: fireOf("wait") },
      { name: "the list cannot be had", act: set({ listReply: json(500, { error: { message: "busy" } }) }) },
      { name: "the wait is over", act: fireOf("wait") },
      { name: "the list is null", act: set({ listReply: json(200, null) }) },
      { name: "the wait is over", act: fireOf("wait") },
      {
        name: "the list is as before; Dolphin's X keeps the game",
        act: set({ listReply: null, status: { commandId: idOf(OTHER, T0 + 100), state: "ended" } }),
      },
      { name: "read: it stays", act: fireOf("status") },
      { name: "no wait is left", act: fireOf("wait") },
      { name: "next again", act: status("next", {}, OTHER, T0 + 100) },
      { name: "read: it waits", act: fireOf("status") },
      { name: "Auto play off while it waits", act: { do: "setAutoPlay", on: false } },
      { name: "the wait is over: it no longer waits", act: fireOf("wait") },
      { name: "read", act: fireOf("status") },
      { name: "Auto play on again", act: { do: "setAutoPlay", on: true } },
      { name: "read: it waits", act: fireOf("status") },
      {
        name: "a game of the player's own, and one between games that cannot be watched",
        act: set({
          refuse: [json(404, { error: { message: "This game has ended." } })],
          list: {
            games: [
              entry(THIRD, "2026-10-14T01:30:00Z", { players: [{ uid: ME }] }),
              entry("dddddddddddd", "2026-10-14T01:20:00Z", {}, { state: "between" }),
              SECOND,
            ],
          },
        }),
      },
      { name: "the wait is over: it is tried", act: fireOf("wait") },
      { name: "the wait is over: nothing is watched", act: fireOf("wait") },
      { name: "read: the readings stop", act: fireOf("status") },
      { name: "no more readings", act: fireOf("status") },
      { name: "stopped", act: { do: "stop" } },
    ],
  },
  {
    name: "Auto play and the page's games filter",
    steps: [
      { name: "games that are no list", act: { do: "setAutoPlayGames" } },
      { name: "null", act: { do: "setAutoPlayGames", games: null } },
      { name: "a number", act: { do: "setAutoPlayGames", games: 5 } },
      { name: "an object", act: { do: "setAutoPlayGames", games: { 0: "pplus" } } },
      { name: "a text", act: { do: "setAutoPlayGames", games: "ab" } },
      {
        name: "three games are live",
        act: set({
          list: {
            games: [
              FIRST,
              entry(OTHER, "2026-10-14T01:05:00Z", { build: "rex-0.5" }),
              entry(THIRD, "2026-10-14T01:02:00Z"),
            ],
          },
        }),
      },
      ...started(),
      { name: "Auto play on", act: { do: "setAutoPlay", on: true } },
      { name: "the stream's end", act: push({ type: "over" }) },
      { name: "next", act: status("next") },
      { name: "read: no game of the letters a and b", act: fireOf("status") },
      {
        name: "the filter picks what is no game, and Project+",
        act: { do: "setAutoPlayGames", games: [5, null, "pplus"] },
      },
      { name: "the wait is over: the Project+ game", act: fireOf("wait") },
      { name: "welcomed", act: push(welcome(entry(THIRD, "2026-10-14T01:02:00Z"))) },
      { name: "stopped", act: { do: "stop" } },
    ],
  },
  {
    name: "the playback Dolphin",
    chat: true,
    steps: [
      {
        name: "it cannot open",
        act: set({ playFail: "Another Dolphin is using the game files. Close it, then try again." }),
      },
      ...started(),
      { name: "a game event after that", act: push(game(1)) },
      { name: "it opens slowly", act: set({ playFail: null, holdPlay: true, list: { games: [FIRST, SECOND] } }) },
      ...started(),
      { name: "a game while it opens", act: push(game(2)) },
      { name: "another game clicked meanwhile", act: watch(OTHER) },
      { name: "welcomed", act: push(welcome(SECOND)) },
      { name: "the first start is done", act: fireOf("play") },
      { name: "the second", act: fireOf("play") },
      { name: "nothing else opens", act: fireOf("play") },
      { name: "it opens at once again", act: set({ holdPlay: false }) },
      { name: "read: it is open", act: fireOf("status") },
      {
        name: "a status for another request",
        act: set({ status: { commandId: "spectate-000000000000-x", state: "close" } }),
      },
      { name: "read", act: fireOf("status") },
      { name: "a status with no request", act: set({ status: { state: "close" } }) },
      { name: "read", act: fireOf("status") },
      { name: "a status that is no object", act: set({ status: 5 }) },
      { name: "read", act: fireOf("status") },
      { name: "the spectator closed it", act: set({ status: null, open: false }) },
      { name: "a game event while it is closed", act: push(game(2)) },
      { name: "read: watching stops", act: fireOf("status") },
      { name: "read: the readings stop", act: fireOf("status") },
    ],
  },
  {
    name: "stopped while the session's token is asked for",
    steps: [
      { name: "the token for the stream is slow", act: set({ holdToken: true }) },
      { name: "watched", act: watch(STREAM) },
      { name: "the list's token", act: fireOf("token") },
      { name: "stopped", act: { do: "stop" } },
      { name: "the stream's token comes", act: fireOf("token") },
      { name: "the stream is welcomed all the same", act: push(welcome(), game(1), piece(1, 0, INFO)) },
      { name: "its end", act: push({ type: "over" }) },
    ],
  },
];

// ---------------------------------------------------------------- running them

const mark = (_key: string, value: unknown) => (value === undefined ? { $ppo: "undefined" } : value);
const slashes = (text: string) => text.replace(/\\/g, "/");

async function filesOf(dir: string, under = ""): Promise<Record<string, Buffer>> {
  const out: Record<string, Buffer> = {};
  for (const item of await readdir(path.join(dir, under), { withFileTypes: true }).catch(() => [])) {
    const rel = under ? `${under}/${item.name}` : item.name;
    if (item.isDirectory()) {
      Object.assign(out, await filesOf(dir, rel));
    } else {
      out[rel] = await readFile(path.join(dir, rel)).catch(() => Buffer.alloc(0));
    }
  }
  return out;
}

let runs = 0;

async function run(sc: Scenario, logs: string[]): Promise<{ steps: unknown[]; asked: number; arrived: number }> {
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-spectate-client-"));
  const spectateDir = path.join(dir, "Spectate");
  const tidy = (text: string) => slashes(text.split(dir).join("<dir>"));
  held.length = 0;
  timersSet = [];
  now = T0;
  const world: Required<Set> = {
    list: { games: [FIRST] },
    listReply: null,
    refuse: [],
    status: null,
    open: false,
    closeOnEnd: true,
    token: "token-of-the-session",
    tokens: [],
    holdToken: false,
    holdPlay: false,
    playFail: null,
    now,
    dirFails: null,
    dirIsFile: false,
  };
  const requests: { line: string; headers: string[]; body: string }[] = [];
  const sockets = new Set<net.Socket>();
  let stream: net.Socket | null = null;
  let nextLine = 500;
  const send = (socket: net.Socket, reply: Reply) => {
    if (reply.status === 0) {
      socket.destroy();
    } else if (reply.body === null) {
      socket.write(
        reply.status === 204
          ? `HTTP/1.1 204 Status\r\n\r\n`
          : `HTTP/1.1 ${reply.status} Status\r\ncontent-length: 0\r\n\r\n`,
      );
    } else {
      socket.write(
        `HTTP/1.1 ${reply.status} Status\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(
          reply.body,
        )}\r\n\r\n${reply.body}`,
      );
    }
  };
  const server = net.createServer((socket) => {
    sockets.add(socket);
    let buf = Buffer.alloc(0);
    socket.on("error", () => undefined);
    socket.on("close", () => sockets.delete(socket));
    socket.on("data", (data: Buffer) => {
      buf = Buffer.concat([buf, data]);
      for (;;) {
        const end = buf.indexOf("\r\n\r\n");
        if (end < 0) {
          return;
        }
        const [first, ...headers] = buf.subarray(0, end).toString("latin1").split("\r\n");
        const length = Number(headers.find((h) => /^content-length:/i.test(h))?.split(":")[1] ?? 0);
        if (buf.length < end + 4 + length) {
          return;
        }
        const body = buf.subarray(end + 4, end + 4 + length).toString("utf8");
        buf = buf.subarray(end + 4 + length);
        requests.push({ line: first, headers, body });
        const target = first.split(" ")[1];
        const p = target.split("?")[0];
        if (p === "/v1/live") {
          send(socket, world.listReply ?? json(200, world.list));
        } else if (p.endsWith("/watch")) {
          const refusal = world.refuse.shift();
          if (refusal) {
            send(socket, refusal);
          } else {
            stream = socket;
            socket.write("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n");
          }
        } else if (p.endsWith("/chat")) {
          send(
            socket,
            json(200, { line: { ...chatLine(nextLine++, ME, "me", JSON.parse(body).text), connectCode: "ME#1" } }),
          );
        } else {
          send(socket, { status: 200, body: null });
        }
        if (socket.destroyed) {
          return;
        }
      }
    });
  });
  const pipe = pipeName(`golden-spectate-client-${runs++}`);
  await new Promise<void>((resolve) => server.listen(pipe, resolve));
  const port = PORT;
  const baseUrl = `http://127.0.0.1:${port}`;
  const piped = await fetchOver(pipe);
  let asked = 0;
  const counted: typeof fetch = (...args) => {
    asked += 1;
    return piped(...args);
  };

  const states: string[] = [];
  const comms: { comm: string; build: string }[] = [];
  const sleeps: number[] = [];
  const results: { id: number; result: string }[] = [];
  const chatWrites: string[] = [];
  const chatLists: string[] = [];
  let statusReads = 0;
  let closed = 0;
  let tokenCalls = 0;
  const getToken = async () => {
    tokenCalls += 1;
    if (world.holdToken) {
      await gate("token");
    }
    return (world.tokens.length > 0 ? world.tokens.shift() : world.token) ?? undefined;
  };
  const chat = sc.chat
    ? new SpectatorChat({
        baseUrl,
        userAgent: "brawl-online-launcher/0.2.44",
        getToken,
        write: async (file) => {
          if (!world.open) {
            return false;
          }
          chatWrites.push(JSON.stringify(file));
          return true;
        },
        writeList: async (list) => {
          chatLists.push(JSON.stringify(list));
          return true;
        },
        readHidden: async () => [],
        setHidden: async () => undefined,
        disabled: () => false,
        fetch: counted,
      })
    : undefined;
  const client = new SpectateClient({
    baseUrl,
    userAgent: "brawl-online-launcher/0.2.44",
    getToken,
    spectateDir: () => {
      if (world.dirFails !== null) {
        throw new Error(world.dirFails);
      }
      return world.dirIsFile ? path.join(dir, "a-file") : spectateDir;
    },
    play: async (comm, build) => {
      const copy = JSON.parse(JSON.stringify(comm)) as { queue: { path: string }[] };
      copy.queue = copy.queue.map((q) => ({ ...q, path: tidy(q.path) }));
      comms.push({ comm: JSON.stringify(copy), build: JSON.stringify(build, mark) });
      if (world.holdPlay) {
        await gate("play");
      }
      if (world.playFail !== null) {
        throw new Error(world.playFail);
      }
      world.open = true;
    },
    playbackStatus: async () => {
      statusReads += 1;
      return world.status as never;
    },
    isPlaybackOpen: () => world.open,
    closePlayback: async () => {
      closed += 1;
      world.open = false;
    },
    closeOnEnd: () => world.closeOnEnd,
    chat,
    fetch: counted,
    sleep: (ms, signal) =>
      new Promise((resolve) => {
        sleeps.push(ms);
        const t: Held = { kind: "sleep", fn: resolve, repeat: false };
        held.push(t);
        signal.addEventListener(
          "abort",
          () => {
            letGo(t);
            resolve();
          },
          { once: true },
        );
      }),
  });
  client.onState((s) => states.push(JSON.stringify(s, mark)));
  await writeFile(path.join(dir, "a-file"), "");

  const sizes = async () => Object.values(await filesOf(dir)).reduce((sum, b) => sum + b.length + 1, 0);
  const activity = async () =>
    states.length +
    comms.length +
    requests.length +
    logs.length +
    sleeps.length +
    timersSet.length +
    results.length +
    chatWrites.length +
    chatLists.length +
    statusReads +
    closed +
    tokenCalls +
    asked +
    held.length +
    (await sizes());
  /** Until nothing has happened for a while. */
  const settle = async () => {
    let last = await activity();
    for (let quiet = 0, turns = 0; quiet < 5 && turns < 400; turns++) {
      await pause(10);
      const next = await activity();
      quiet = next === last ? quiet + 1 : 0;
      last = next;
    }
  };
  const failure = (err: unknown) =>
    err instanceof Error ? { name: err.name, message: tidy(err.message) } : { name: "", message: String(err) };

  const out: unknown[] = [];
  const seen = {
    states: 0,
    comms: 0,
    requests: 0,
    logs: logs.length,
    sleeps: 0,
    timers: 0,
    results: 0,
    chatWrites: 0,
    chatLists: 0,
  };
  let watches = 0;
  for (const step of sc.steps) {
    const act = step.act;
    let fired: boolean | undefined;
    let result: unknown;
    if (act.do === "list") {
      result = await client.list(act.uid).then(
        (list) => ({ value: JSON.stringify(list, mark) }),
        (err) => ({ error: failure(err) }),
      );
    } else if (act.do === "watch") {
      const id = ++watches;
      void client.watch(act.uid, act.stream as string).then(
        (r) => results.push({ id, result: JSON.stringify(r, mark) }),
        (err) => results.push({ id, result: JSON.stringify({ error: failure(err) }) }),
      );
    } else if (act.do === "stop") {
      client.stop();
    } else if (act.do === "setAutoPlay") {
      client.setAutoPlay(act.on as boolean);
    } else if (act.do === "setAutoPlayGames") {
      try {
        client.setAutoPlayGames(act.games as string[]);
        result = { value: "undefined" };
      } catch (err) {
        result = { error: failure(err) };
      }
    } else if (act.do === "push") {
      const text = (act.text ?? "").replace("<fill>", act.fill ? act.fill.text.repeat(act.fill.times) : "");
      const bytes = act.hex !== undefined ? Buffer.from(act.hex, "hex") : Buffer.from(text, "utf8");
      stream?.write(Buffer.concat([Buffer.from(`${bytes.length.toString(16)}\r\n`), bytes, Buffer.from("\r\n")]));
    } else if (act.do === "end") {
      stream?.write("0\r\n\r\n");
      stream = null;
    } else if (act.do === "drop") {
      stream?.destroy();
      stream = null;
    } else if (act.do === "fire") {
      fired = fire(act.kind);
    } else if (act.do === "set") {
      const { do: _do, ...changes } = act;
      // (A copy: the server takes the answers and the tokens out of their lists.)
      Object.assign(world, JSON.parse(JSON.stringify(changes)));
      now = world.now;
    }
    await settle();
    const files = await filesOf(dir);
    delete files["a-file"];
    out.push({
      name: step.name,
      act,
      fired,
      result,
      state: JSON.stringify(client.getState(), mark),
      states: states.slice(seen.states),
      comms: comms.slice(seen.comms),
      files: Object.fromEntries(
        Object.entries(files).map(([name, b]) => [name, `${b.length} ${crc32(b).toString(16)}`]),
      ),
      requests: requests.slice(seen.requests).map((r) => ({
        line: r.line,
        headers: r.headers.map((h) => h.replace(`127.0.0.1:${port}`, "127.0.0.1:<port>")),
        body: r.body,
      })),
      logs: logs.slice(seen.logs).map(tidy),
      sleeps: sleeps.slice(seen.sleeps),
      timers: timersSet.slice(seen.timers),
      watches: results.slice(seen.results),
      chatWrites: chatWrites.slice(seen.chatWrites),
      chatLists: chatLists.slice(seen.chatLists),
      statusReads,
      closed,
    });
    seen.states = states.length;
    seen.comms = comms.length;
    seen.requests = requests.length;
    seen.logs = logs.length;
    seen.sleeps = sleeps.length;
    seen.timers = timersSet.length;
    seen.results = results.length;
    seen.chatWrites = chatWrites.length;
    seen.chatLists = chatLists.length;
  }
  // The run's end: nothing of it may reach the next one.
  client.stop();
  fire("status");
  await settle();
  const last = await filesOf(dir);
  delete last["a-file"];
  for (const socket of sockets) {
    socket.destroy();
  }
  server.close();
  await settle();
  await rm(dir, { recursive: true, force: true }).catch(() => undefined);
  out.push({
    name: "the files at the end",
    files: Object.fromEntries(Object.entries(last).map(([name, b]) => [name, b.toString("hex")])),
  });
  // A request the server let go of on purpose arrived too; one that did not arrive is this computer's doing.
  return { steps: out, asked, arrived: requests.length };
}

async function main() {
  const logs: string[] = [];
  electronLog.transports.console.level = false;
  electronLog.transports.file.level = false;
  const capture = (message: { level: string; scope?: string; data: unknown[] }) => {
    logs.push(`${message.level} (${message.scope ?? ""}) ${message.data.map(String).join(" ")}`);
  };
  (electronLog.transports as unknown as Record<string, unknown>).capture = Object.assign(capture, { level: "silly" });

  const out: unknown[] = [];
  for (const sc of scenarios) {
    const { steps, asked, arrived } = await run(sc, logs);
    // A run in which a request did not arrive is no golden file.
    if (asked !== arrived) {
      process.stderr.write(`${sc.name}: ${asked - arrived} of ${asked} requests did not arrive: run it again\n`);
      process.exit(1);
    }
    out.push({ name: sc.name, chat: sc.chat ?? false, windows: sc.windows ?? false, steps });
  }
  process.stdout.write(`${JSON.stringify({ scenarios: out }, null, 1)}\n`);
  process.exit(0);
}

void main();
